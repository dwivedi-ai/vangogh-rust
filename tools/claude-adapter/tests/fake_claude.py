"""Stand-in for the ``claude`` CLI used by the offline tests.

The adapter passes only a whitelist of env vars through, so the test controls
this script through files in $HOME: ``scenario.json`` selects the scripted
behaviour, and each invocation's argv / stdin is appended to ``calls.jsonl``.
For tool scenarios it behaves like the real CLI: it launches the MCP server
from --mcp-config, calls the tool over MCP and continues with the result.
"""

import json
import os
import subprocess
import sys
import time
import uuid
from pathlib import Path

HOME = Path(os.environ["HOME"])


def out(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def ev(event: dict) -> None:
    out({"type": "stream_event", "event": event})


def message(msg_id: str, blocks: list[tuple[dict, list[dict]]], stop_reason: str, usage_in: int = 10, usage_out: int = 5) -> None:
    ev({"type": "message_start", "message": {
        "id": msg_id, "type": "message", "role": "assistant", "model": "claude-test", "content": [],
        "stop_reason": None, "stop_sequence": None, "container": None, "diagnostics": None,
        "usage": {"input_tokens": usage_in, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "output_tokens": 1, "inference_geo": "x"},
    }})
    for i, (start, deltas) in enumerate(blocks):
        ev({"type": "content_block_start", "index": i, "content_block": start})
        for d in deltas:
            ev({"type": "content_block_delta", "index": i, "delta": d})
        ev({"type": "content_block_stop", "index": i})
    ev({"type": "message_delta", "delta": {"stop_reason": stop_reason, "stop_sequence": None, "stop_details": None},
        "usage": {"input_tokens": usage_in, "output_tokens": usage_out, "iterations": []}})
    ev({"type": "message_stop"})


def text_block(*chunks: str) -> tuple[dict, list[dict]]:
    return {"type": "text", "text": ""}, [{"type": "text_delta", "text": c} for c in chunks]


def tool_block(tool_id: str, name: str, args_json: str) -> tuple[dict, list[dict]]:
    return ({"type": "tool_use", "id": tool_id, "name": mcp_name(name), "input": {}, "caller": {"type": "direct"}},
            [{"type": "input_json_delta", "partial_json": args_json}])


def mcp_name(name: str) -> str:
    servers = json.loads(sys.argv[sys.argv.index("--mcp-config") + 1])["mcpServers"]
    return f"mcp__{next(iter(servers))}__{name}"


def result(**kw) -> None:
    # modelUsage as Claude Code 2.1.x reports it (per model: token counts, contextWindow,
    # maxOutputTokens, canonicalModel, ...), when the test provides one.
    model_usage = HOME / "model_usage.json"
    if model_usage.exists():
        kw.setdefault("modelUsage", json.loads(model_usage.read_text()))
    out({"type": "result", "subtype": "success", "is_error": False, "num_turns": 1, **kw})


class Mcp:
    """Minimal MCP stdio client, like the CLI's."""

    def __init__(self, args: list[str]):
        config = next(iter(json.loads(args[args.index("--mcp-config") + 1])["mcpServers"].values()))
        self.proc = subprocess.Popen([config["command"], *config["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.next_id = 0
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}})
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.tools = self.request("tools/list", {})["tools"]

    def request(self, method: str, params: dict) -> dict:
        self.next_id += 1
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params}) + "\n")
        self.proc.stdin.flush()
        while True:
            reply = json.loads(self.proc.stdout.readline())
            if reply.get("id") == self.next_id:
                return reply["result"]

    def call(self, name: str, arguments: dict, tool_use_id: str | None) -> dict:
        params = {"name": name, "arguments": arguments}
        if tool_use_id:
            params["_meta"] = {"claudecode/toolUseId": tool_use_id, "progressToken": 1}
        return self.request("tools/call", params)


def initialize(call: dict, catalog: bool = False) -> None:
    assert call["type"] == "control_request" and call["request"]["subtype"] == "initialize"
    if catalog or "hooks" in call["request"]:
        name = "mcp__vg_catalog__finish" if catalog else mcp_name("finish")
        for event in ("PreToolUse", "PostToolUse"):
            assert call["request"]["hooks"][event] == [
                {"matcher": "^" + name + "$", "hookCallbackIds": [event], "onFailure": "block"}]
    payload = {"account": {"email": "PRIVATE"}}
    if not catalog and (HOME / "initialize.json").exists():
        payload.update(json.loads((HOME / "initialize.json").read_text()))
    if not (HOME / "old-cli").exists():
        payload.update(hooks_applied=True, hook_on_failure_supported=True)
    if catalog:
        payload["models"] = [
            {"value": "sonnet", "displayName": "Sonnet", "resolvedModel": "claude-sonnet-5",
             "supportsEffort": True, "supportedEffortLevels": ["low", "high"]},
            {"value": "opus", "displayName": "Opus", "supportsEffort": True, "supportedEffortLevels": ["high", "max"]},
            {"value": "haiku", "displayName": "Haiku", "supportsEffort": False},
        ]
    out({"type": "control_response", "response": {"request_id": call["request_id"], "subtype": "success",
                                                 "response": payload}})


def plan_usage() -> None:
    assert {"-p", "--no-session-persistence", "--strict-mcp-config"}.issubset(sys.argv)
    assert not os.getenv("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC")
    assert os.environ["CLAUDE_CODE_MAX_RETRIES"] == "0" and os.environ["API_TIMEOUT_MS"] == "5000"
    (HOME / "meter.pid").write_text(str(os.getpid()))

    def receive():
        row = json.loads(sys.stdin.readline())
        with (HOME / "meter.jsonl").open("a") as f:
            print(json.dumps(row), file=f)
        return row

    initialize(receive())
    row = receive()
    assert row["request"] == {"subtype": "get_usage", "skip_behaviors": True}
    assert not sys.stdin.read()
    while (HOME / "hold-meter").exists():
        time.sleep(.01)
    usage = json.loads((HOME / "meter.json").read_text())
    out({"type": "control_response", "response": {"request_id": row["request_id"], "subtype": "success",
                                                 "response": usage}})


def hook(event: str, key: str) -> dict:
    out({"type": "control_request", "request_id": "hook", "request": {
        "subtype": "hook_callback", "callback_id": event, "tool_use_id": key, "input": {
            "tool_use_id": key, "tool_name": mcp_name("finish"), "hook_event_name": event}}})
    reply = json.loads(sys.stdin.readline())["response"]
    assert reply["request_id"] == "hook" and reply["subtype"] == "success"
    return reply["response"]


def main() -> None:
    args = sys.argv[1:]
    if (HOME / "initialize.json").exists():
        for key in ("ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "CLAUDE_CODE_OAUTH_TOKEN",
                    "CLAUDE_ADAPTER_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "ANTHROPIC_BASE_URL"):
            assert key not in os.environ
    if args == ["--version"]:
        print("9.9.9 (Claude Code)")
        return
    if "--safe-mode" in args:
        plan_usage()
        return
    if "--bare" in args:
        assert "--no-session-persistence" in args and "--strict-mcp-config" in args
        assert not os.getenv("ANTHROPIC_API_KEY")
        initialize(json.loads(sys.stdin.read()), catalog=True)
        return
    if args[:2] == ["auth", "status"]:
        if (HOME / "initialize.json").exists() and Path("project-auth.json").exists():
            print(Path("project-auth.json").read_text())
            return
        if (HOME / "auth.json").exists():
            print((HOME / "auth.json").read_text())
            return
        for provider in ("bedrock", "vertex", "foundry"):
            if os.getenv("CLAUDE_CODE_USE_" + provider.upper()) == "1":
                assert not os.getenv("ANTHROPIC_API_KEY")
                print(json.dumps({"loggedIn": True, "authMethod": "third_party", "apiProvider": provider}))
                return
        if not os.getenv("ANTHROPIC_API_KEY"):
            out({"loggedIn": False, "authMethod": "none", "apiProvider": "firstParty"})
            sys.exit(1)
        assert os.getenv("ANTHROPIC_API_KEY") == "fake-test-key"
        print(json.dumps({"loggedIn": True, "authMethod": "api_key", "apiProvider": "firstParty",
                          "apiKeySource": "ANTHROPIC_API_KEY"}))
        return

    interactive = "--permission-prompt-tool" in args or (HOME / "initialize.json").exists()
    stdin = sys.stdin.readline() if interactive else sys.stdin.read()
    if stdin and json.loads(stdin).get("type") == "control_request":
        initialize(json.loads(stdin))
        stdin = sys.stdin.readline()
        if not stdin:
            return
    appended = None
    if "--append-system-prompt-file" in args:
        path = Path(args[args.index("--append-system-prompt-file") + 1])
        assert path.stat().st_mode & 0o777 == 0o600
        appended = path.read_text()
    system_file_bytes = Path(args[args.index("--system-prompt-file") + 1]).stat().st_size if "--system-prompt-file" in args else 0
    with open(HOME / "calls.jsonl", "a") as f:
        f.write(json.dumps({"cwd": str(Path.cwd()), "args": args, "stdin": stdin, "system_file_bytes": system_file_bytes,
                            "appended": appended, "env": {k: v for k, v in os.environ.items() if "TOKENS" in k}}) + "\n")

    if "--resume" in args and args[args.index("--resume") + 1] == "missing-session":
        sys.stderr.write("No conversation found with session ID: missing-session\n")
        sys.exit(1)

    scenario = json.loads((HOME / "scenario.json").read_text())["name"]
    session_id = str(uuid.uuid4())
    out({"type": "system", "subtype": "init", "session_id": session_id, "tools": []})
    rate = json.loads((HOME / "rate.json").read_text()) if (HOME / "rate.json").exists() else {"status": "allowed"}
    out({"type": "rate_limit_event", "rate_limit_info": rate})

    if scenario == "unhandled_dialog":
        (HOME / "dialog.pid").write_text(str(os.getpid()))
        out({"type": "control_request", "request_id": "dialog", "request": {
            "subtype": "request_user_dialog", "dialog_kind": "future", "payload": {"message": "PRIVATE"}}})
        if sys.stdin.readline():
            (HOME / "dialog.answered").touch()
        time.sleep(30)
    elif scenario == "text":
        message("msg_1", [text_block("Hello", " world")], "end_turn")
        result(result="Hello world", session_id=session_id)
    elif scenario.startswith("finish_"):
        mcp = Mcp(args)
        message("msg_f", [tool_block("done", "finish", "{}")], "tool_use")
        if scenario != "finish_no_pre":
            assert hook("PreToolUse", "done") == {}
        answer = mcp.call("finish", {}, "done")
        if answer.get("isError"):
            assert hook("PostToolUse", "done") == {}
            out({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "done", "content": [], "is_error": True}]}})
            message("retry", [text_block("Revising")], "end_turn")
        else:
            if scenario != "finish_no_post":
                response = hook("PostToolUse", "done")
                assert response["continue"] is False and "stopReason" in response
            if scenario != "finish_no_receipt":
                out({"type": "user", "message": {"content": [
                    {"type": "tool_result", "tool_use_id": "done", "content": answer["content"]}]}})
        if scenario == "finish_extra":
            message("extra", [text_block("Unexpected reply")], "end_turn")
        result(result="", session_id=session_id, stop_reason="tool_use", is_error=scenario == "finish_failed")
    elif scenario == "controls":
        assert args[args.index("--permission-prompt-tool") + 1] == "stdio"
        for key in ("gone", "first", "second"):
            out({"type": "control_request", "request_id": key, "request": {
                "subtype": "can_use_tool", "tool_name": "Bash",
                "input": {"command": "PRIVATE " + key}, "permission_suggestions": [{"type": "addRules"}]}})
        out({"type": "control_cancel_request", "request_id": "gone"})
        out({"type": "control_request", "request_id": "ask", "request": {
            "subtype": "can_use_tool", "tool_name": "AskUserQuestion",
            "input": {"questions": [{"question": "Color?"}]}}})
        for key in ("second", "first", "ask"):
            reply = json.loads(sys.stdin.readline())
            assert reply["type"] == "control_response" and reply["response"]["request_id"] == key
            data = reply["response"]["response"]
            if key == "second":
                assert data == {"behavior": "allow", "updatedInput": {"command": "PRIVATE second"}}
            elif key == "first":
                assert data["behavior"] == "deny"
            else:
                assert data["updatedInput"]["answers"] == {"Color?": "cyan"}
        message("msg_1", [text_block("Done")], "end_turn")
        result(result="Done", session_id=session_id)
    elif scenario == "background":
        mcp = Mcp(args)
        message("parent", [({"type": "tool_use", "id": "agent", "name": "Agent", "input": {}}, [])], "tool_use")
        out({"type": "system", "subtype": "background_tasks_changed", "tasks": [{"task_type": "local_agent"}]})
        out({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "agent"}]}})
        message("yield", [text_block("Working")], "end_turn")
        result(result="Working", session_id=session_id)
        out({"type": "assistant", "parent_tool_use_id": "agent", "message": {"content": [
            {"type": "tool_use", "id": "child", "name": mcp_name("get_weather"), "input": {"city": "Paris"}}]}})
        answer = mcp.call("get_weather", {"city": "Paris"}, "child")
        assert answer["content"][0]["text"] == "sunny"
        out({"type": "system", "subtype": "task_notification", "summary": "PRIVATE"})
        out({"type": "system", "subtype": "background_tasks_changed", "tasks": []})
        message("complete", [text_block("Finished")], "end_turn")
        result(result="Finished", session_id=session_id)
    elif scenario == "delegate":
        mcp = Mcp(args)
        message("parent", [({"type": "tool_use", "id": "agent", "name": "Agent", "input": {}}, [])], "tool_use")
        child = {"parent_tool_use_id": "agent", "session_id": "child-private"}
        out({**child, "type": "system", "subtype": "init"})
        out({**child, "type": "stream_event", "event": {"type": "message_start", "message": {
            "id": "child", "content": [], "usage": {"input_tokens": 800}}}})
        out({**child, "type": "stream_event", "event": {"type": "content_block_start", "index": 0,
                                                       "content_block": {"type": "text", "text": "private"}}})
        out({**child, "type": "stream_event", "event": {"type": "message_stop"}})
        out({**child, "type": "tool_progress", "text": "private"})
        for key, tool in (("denied", "get_weather"), ("early", "finish"), ("weather", "get_weather")):
            block = {"type": "tool_use", "id": key, "name": mcp_name(tool), "input": {"city": "Paris"}}
            out({**child, "type": "assistant", "message": {"content": [block]}})
            if key == "denied":
                continue  # the CLI denied the action, no call to MCP
            answer = mcp.call(tool, block["input"], key)
            if key == "early":
                assert answer["isError"]
            else:
                assert answer["content"][0]["text"] == "sunny"
        # A child and parent can report the same local ID. Keep both receipts.
        out({**child, "type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "agent", "name": "Bash", "input": {"command": "private"}}]}})
        out({**child, "type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "agent", "content": "private", "is_error": True}]}})
        assert mcp.call("get_weather", {"city": "Berlin"}, "unmatched")["isError"]
        out({**child, "type": "result", "result": "private"})
        out({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "agent", "content": "private"}]}})
        message("parent_done", [text_block("Parent answer")], "end_turn")
        result(result="Parent answer", session_id=session_id)
    elif scenario == "design_error":
        mcp = Mcp(args)
        message("msg_a", [tool_block("edit", "run_command", '{"command":"node_ungroup"}')], "tool_use")
        answer = mcp.call("run_command", {"command": "node_ungroup"}, "edit")
        # The CLI can echo the host error or fail *after* a successful edit.
        out({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "edit", "content": answer["content"], "is_error": True}]}})
        message("msg_b", [text_block("Revising")], "end_turn")
        result(result="Revising", session_id=session_id)
    elif scenario == "denied_design":
        message("msg_a", [tool_block("blocked", "get_weather", '{"city":"PRIVATE"}')], "tool_use")
        out({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "blocked", "content": "PRIVATE", "is_error": True}]}})
        message("msg_b", [text_block("Blocked by native policy")], "end_turn")
        result(result="Blocked by native policy", session_id=session_id)
    elif scenario == "native":
        message("msg_a", [({"type": "tool_use", "id": "shell", "name": "Bash", "input": {}},
                           [{"type": "input_json_delta", "partial_json": '{"command":"PRIVATE"}'}]),
                          text_block("Working")], "tool_use")
        out({"type": "user", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "shell", "content": "PRIVATE", "is_error": True}]}})
        message("msg_b", [text_block("Done")], "end_turn")
        result(result="Done", session_id=session_id)
    elif scenario == "invalid_event":
        out([])
    elif scenario in ("no_result", "failed_result"):
        message("partial", [text_block("Tentative")], "end_turn")
        if scenario == "failed_result":
            result(session_id=session_id, is_error=True, api_error_status=401, errors=["PRIVATE"])
    elif scenario == "denied_web":
        for name in ("WebFetch", "WebSearch"):
            message(name, [({"type": "tool_use", "id": name, "name": name, "input": {}},
                            [{"type": "input_json_delta", "partial_json": '{"url":"PRIVATE","query":"PRIVATE"}'}])],
                    "tool_use")
            out({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": name, "content": "PRIVATE", "is_error": True}]}})
        message("denied", [text_block("Declined")], "end_turn")
        result(result="Declined", session_id=session_id)
    elif scenario in ("tool_round_trip", "tool_round_trip_no_meta", "large_tool_round_trip"):
        arguments = {"city": "P" * 70000 if scenario == "large_tool_round_trip" else "Paris"}
        mcp = Mcp(args)
        assert [t["name"] for t in mcp.tools] == ["get_weather"], mcp.tools
        message("msg_2", [text_block("Checking."), tool_block("toolu_1", "get_weather", json.dumps(arguments))], "tool_use")
        tool_use_id = None if scenario.endswith("no_meta") else "toolu_1"
        answer = mcp.call("get_weather", arguments, tool_use_id)
        out({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": answer["content"]}]}})
        message("msg_3", [text_block(f"Result was: {answer['content'][0]['text']} error={answer.get('isError', False)}")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "silent":
        # The real CLI passes the API's keepalives on while the model thinks.
        for _ in range(20):
            ev({"type": "ping"})
            time.sleep(0.02)
        message("msg_q", [text_block("Thought about it.")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "two_tools":
        mcp = Mcp(args)
        pictures = []
        for n in (1, 2):
            message(f"msg_t{n}", [tool_block(f"toolu_{n}", "get_weather", "{}")], "tool_use")
            answer = mcp.call("get_weather", {}, f"toolu_{n}")
            pictures.append(sum(c["type"] == "image" for c in answer["content"]))
        message("msg_t9", [text_block(f"Pictures: {pictures[0]}, {pictures[1]}")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "vangogh_design":
        # vanGogh's end-to-end test (crates/vangogh-ai/tests/adapter_e2e.rs): design with vanGogh's own
        # tools over MCP — create a screen (a command that isn't listed, through run_command), look
        # at it (an image comes back), then finish — like the real CLI does.
        mcp = Mcp(args)
        names = [t["name"] for t in mcp.tools]
        assert "run_command" in names and "finish" in names and "get_snapshot" in names, names
        assert "frame_create" not in names, "vanGogh lists its core tools only"
        steps = [
            ("toolu_b1", "run_command", {"command": "frame_create", "args": {"device": "phone", "name": "Login"}}),
            ("toolu_b2", "get_snapshot", {"node": None, "marks": True}),
            ("toolu_b3", "finish", {"summary": "Added a Login screen."}),
        ]
        answers = []
        for n, (tool_id, name, arguments) in enumerate(steps):
            if name == "get_snapshot":
                arguments["node"] = answers[0].split("created ")[1].split()[0].rstrip(",")
            message(f"msg_b{n}", [tool_block(tool_id, name, json.dumps(arguments))], "tool_use")
            answer = mcp.call(name, arguments, tool_id)
            if name == "get_snapshot":
                # The snapshot reaches the CLI as MCP image content.
                assert any(c["type"] == "image" and c["mimeType"] == "image/png" for c in answer["content"]), answer
            answers.append(next(c["text"] for c in answer["content"] if c["type"] == "text"))
            out({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": answer["content"]}]}})
        # vanGogh's run ends at `finish`; it sends the closing request afterwards, which this answers
        # so the CLI ends cleanly and saves its session.
        message("msg_b9", [text_block(f"Done. {answers[0]}")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "vangogh_cut":
        # A reply cut at the output limit mid tool call (vanGogh's adapter_e2e.rs): the CLI's call is
        # dropped with the reply, so vanGogh must continue without a tool_result for it. The
        # continuation resumes the session, sends the call again in full, and finishes.
        if "--resume" not in args:
            message("msg_c1", [text_block("Making the screen."), tool_block("toolu_cut", "run_command", '{"command": "frame_cre')], "max_tokens")
            result(result="cut", session_id=session_id)
            return
        assert "was cut off" in stdin, stdin
        mcp = Mcp(args)
        steps = [
            ("toolu_c2", "run_command", {"command": "frame_create", "args": {"device": "phone", "name": "Login"}}),
            ("toolu_c3", "finish", {"summary": "Added a Login screen after a cut reply."}),
        ]
        for n, (tool_id, name, arguments) in enumerate(steps):
            message(f"msg_c{n + 2}", [tool_block(tool_id, name, json.dumps(arguments))], "tool_use")
            answer = mcp.call(name, arguments, tool_id)
            out({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": answer["content"]}]}})
        message("msg_c9", [text_block("Done.")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "web_research":
        # The CLI's own WebSearch (on with x-claude-adapter-builtin-tools): the CLI runs it itself
        # and calls the model again; then the model calls a client tool and, after its result, ends.
        assert "WebSearch" in args[args.index("--tools") + 1].split(","), args
        message("msg_w1", [text_block("Searching."), ({"type": "tool_use", "id": "toolu_ws", "name": "WebSearch", "input": {}, "caller": {"type": "direct"}},
                            [{"type": "input_json_delta", "partial_json": '{"query": "line length"}'}])], "tool_use", usage_in=100, usage_out=20)
        links = [{"title": "Line length", "url": "https://practicaltypography.com/line-length.html"}]
        out({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_ws",
             "content": f"Web search results for query: \"line length\"\n\nLinks: {json.dumps(links)}\n\nSome text."}]}})
        mcp = Mcp(args)
        message("msg_w2", [text_block("Found it."), tool_block("toolu_n", "save_note", '{"title": "Measure"}')], "tool_use", usage_in=200, usage_out=30)
        answer = mcp.call("save_note", {"title": "Measure"}, "toolu_n")
        out({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_n", "content": answer["content"]}]}})
        message("msg_w3", [text_block(f"Saved: {answer['content'][0]['text']}")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "web_beside_tool":
        # A web search in the same message as a client tool call: the CLI reports both results
        # together, after the client's tool result (so after that response has ended).
        mcp = Mcp(args)
        message("msg_p1", [({"type": "tool_use", "id": "toolu_ws", "name": "WebSearch", "input": {}, "caller": {"type": "direct"}},
                            [{"type": "input_json_delta", "partial_json": '{"query": "line length"}'}]),
                           tool_block("toolu_n", "save_note", '{"title": "Measure"}')], "tool_use")
        answer = mcp.call("save_note", {"title": "Measure"}, "toolu_n")
        links = [{"title": "Line length", "url": "https://practicaltypography.com/line-length.html"}]
        out({"type": "user", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_ws", "content": f"Links: {json.dumps(links)}"},
            {"type": "tool_result", "tool_use_id": "toolu_n", "content": answer["content"]}]}})
        message("msg_p2", [text_block("Done.")], "end_turn")
        result(result="done", session_id=session_id)
    elif scenario == "max_tokens_autocontinue":
        message("msg_4", [text_block("Rivers are")], "max_tokens")
        message("msg_5", [text_block(" long.")], "end_turn")  # the CLI's auto-continue; must never be forwarded
        result(result="Rivers are long.")
    elif scenario == "stop_sequence":
        message("msg_6", [text_block("1\n2\n3", "\n4\nEN", "D\n5")], "end_turn")
        result(result="...")
    elif scenario == "structured":
        message("msg_7", [({"type": "tool_use", "id": "toolu_s", "name": "StructuredOutput", "input": {}},
                           [{"type": "input_json_delta", "partial_json": '{"name": "Jo", "age": 4}'}])], "tool_use", usage_out=7)
        message("msg_8", [text_block("done")], "end_turn", usage_out=2)
        result(result="{}", structured_output={"name": "Jo", "age": 4})
    elif scenario == "model_not_found":
        out({"type": "assistant", "is_api_error_message": True, "error": "model_not_found",
             "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "bad model"}]}})
        result(is_error=True, result="There's an issue with the selected model.", api_error_status=404)
        sys.exit(1)
    elif scenario == "slash_command":
        result(result="/model isn't available", num_turns=0)
    elif scenario == "stubborn":
        child = subprocess.Popen([sys.executable, "-c", """
import os, signal, time
from pathlib import Path
signal.signal(signal.SIGTERM, signal.SIG_IGN)
(Path.home() / 'child-ready').write_text(str(os.getpid()))
time.sleep(300)
"""], stdin=subprocess.DEVNULL)
        while not (HOME / "child-ready").exists():
            time.sleep(.01)
        (HOME / "leader").write_text(str(os.getpid()))
        out({"type": "control_request", "request_id": "pending", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "PRIVATE"}}})
        sys.stdin.readline()
        child.wait()
    elif scenario == "slow":
        # Streams one chunk, then keeps "generating" for a long time, so tests can
        # cancel or disconnect mid-response. Records its pid; marks completion. (Two minutes: longer
        # than the tests wait, so it only ends by being stopped.)
        with open(HOME / "pids.jsonl", "a") as f:
            f.write(json.dumps({"pid": os.getpid()}) + "\n")
        ev({"type": "message_start", "message": {
            "id": "msg_slow", "type": "message", "role": "assistant", "model": "claude-test", "content": [],
            "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 10, "output_tokens": 1}}})
        ev({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
        for i in range(1200):
            ev({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": f"{i} "}})
            time.sleep(0.1)
        (HOME / "slow_finished").write_text("yes")
        ev({"type": "content_block_stop", "index": 0})
        ev({"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 1200}})
        ev({"type": "message_stop"})
        result(result="...", session_id=session_id)
    else:
        raise SystemExit(f"unknown scenario {scenario}")


if __name__ == "__main__":
    main()
