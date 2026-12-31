#!/usr/bin/env python3
"""Local app-server protocol peer for the design tool round-trip test."""
import json
import sys
import os
from pathlib import Path
import subprocess


def send(**message):
    print(json.dumps(message), flush=True)


resumed = False
binary = Path(sys.argv[0])
login = binary.name.startswith("login-")
for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialized":
        continue
    if method in ("fixture/wait", "fixture/exit"):
        send(id="gate", method="item/commandExecution/requestApproval", params={"command":"sample"})
        send(id=msg["id"], result={})
        if method == "fixture/exit":
            # Inherit stdout to simulate a native subprocess outliving its CLI.
            subprocess.Popen(["sleep", "4"], stdin=subprocess.DEVNULL)
            break
        assert json.loads(sys.stdin.readline()) == {"id":"gate", "result":{"decision":"decline"}}
        send(method="serverRequest/resolved", params={"requestId":"gate"})
        break
    if method == "account/read":
        assert msg["params"] == {"refreshToken": False}
        if binary.name == "account-error":
            send(id=msg["id"], error={"code": -32000, "message": "token=SYNTH_AUTH_ERROR"})
            continue
        account = {"type": "chatgpt", "email": "never-return@example.invalid"}
        if login and not binary.with_suffix(".signed-in").exists():
            account = None
        elif binary.name.startswith("metered"):
            account = {"type": "apiKey"}
        result = {"account": account, "requiresOpenaiAuth": True}
    elif method == "account/login/start":
        assert login and msg["params"] == {"type": "chatgpt"}
        url = "https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"
        send(id=msg["id"], result={"loginId": "one", "type": "chatgpt", "authUrl": url})
        if binary.name != "login-wait":
            ok = binary.name == "login-ok"
            if ok:
                binary.with_suffix(".signed-in").touch()
            send(method="account/login/completed", params={"loginId": "one", "success": ok, "error": "PRIVATE_LOGIN_ERROR"})
            break
        continue
    elif method == "account/login/cancel":
        assert msg["params"] == {"loginId": "one"}
        binary.with_suffix(".cancelled").touch()
        result = {"status": "canceled"}
    elif method == "model/list":
        if msg["params"]["cursor"] is None:
            result = {"data": [{"model": "test", "displayName": "Test", "isDefault": True,
                                "supportedReasoningEfforts": [{"reasoningEffort": "medium"}, {"reasoningEffort": "xhigh"}],
                                "inputModalities": ["text", "image"]}], "nextCursor": "next"}
        else:
            assert msg["params"]["cursor"] == "next"
            result = {"data": [{"model": "text-only", "inputModalities": ["text"]}], "nextCursor": None}
    elif method == "account/rateLimits/read":
        if binary.name == "hold-limits":
            import time
            binary.with_suffix(".limits").touch()
            while not binary.with_suffix(".released").exists():
                time.sleep(0.01)
        if binary.name == "no-rate-limits":
            send(id=msg["id"], error={"code": -32601, "message": "unsupported"})
            continue
        result = {"rateLimits": {
            "primary": {"usedPercent": 42, "windowDurationMins": 300, "resetsAt": 1234},
            "secondary": {"usedPercent": 18, "windowDurationMins": 10080, "resetsAt": 5678},
        }}
    elif method == "config/read":
        assert msg["params"] == {"includeLayers": False, "cwd": os.getcwd()}
        if binary.name == "no-config":
            send(id=msg["id"], error={"code": -32601, "message": "PRIVATE_CONFIG"})
            continue
        configured = {"native-alias": "gpt-preview", "native-model": "text-only"}.get(binary.name)
        result = {"config": {"model": configured, "mcp_servers": {"external": {}}}}
        if binary.name == "metered-change":
            changed = Path("project-override").is_file() or binary.with_suffix(".changed").is_file()
            result["config"]["model_provider"] = "changed" if changed else "original"
    elif method == "thread/start":
        params = msg["params"]
        assert sys.argv[1:] == ["app-server", "--listen", "stdio://"], sys.argv
        assert not {"approvalPolicy", "sandbox", "environments", "selectedCapabilityRoots", "config"} & params.keys(), params
        assert params["cwd"] == os.getcwd()
        assert params["dynamicTools"][0]["name"] == "draw"
        assert not params.get("ephemeral") and params["approvalsReviewer"] == "user"
        model = "text-only" if binary.name == "wrong-model" else params.get("model", "test")
        reviewer = binary.name if binary.name in ("auto_review", "guardian_subagent", "future-reviewer") else "user"
        if binary.name == "refusal":
            assert "model" not in params
            model = "text-only"
        result = {"thread": {"id": "thread"}, "model": model, "approvalsReviewer": reviewer}
    elif method == "thread/resume":
        model = {"native-alias": "gpt-preview", "native-model": "text-only"}.get(binary.name, "test")
        assert msg["params"] == {"threadId": "thread", "model": model, "cwd": os.getcwd(), "excludeTurns": True, "approvalsReviewer": "user"}
        if binary.name == "expired":
            send(id=msg["id"], error={"code": -32600, "message": "No rollout found"})
            continue
        resumed = True
        result = {"thread": {"id": "thread"}, "model": "text-only" if model == "gpt-preview" else model}
    elif method == "turn/start" and binary.name.startswith("steer-"):
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(id=77, method="item/commandExecution/requestApproval",
             params={"threadId": "thread", "turnId": "turn", "command": "fixture"})
        # The client must not discard part of a line when steering.
        sys.stdout.write('{"method":"item/completed","params":{"item":{"type":"agentMessage",')
        sys.stdout.flush()
        update = json.loads(sys.stdin.readline())
        assert update["method"] == "turn/steer"
        assert update["params"] == {
            "threadId": "thread", "expectedTurnId": "turn",
            "input": [{"type": "text", "text": "  Keep the headline.\nThanks."}],
        }
        sys.stdout.write('"text":"Original answer"}}}\n')
        sys.stdout.flush()
        if binary.name == "steer-lost":
            break
        if binary.name in ("steer-finish", "steer-interrupt"):
            send(id=99, method="item/tool/call", params={"tool": "finish", "arguments": {}, "callId": "c1"})
            interrupt = json.loads(sys.stdin.readline())
            assert interrupt["method"] == "turn/interrupt"
            # The two acknowledgements may arrive in either order.
            answers = [(update["id"], {"turnId": "turn"}), (interrupt["id"], {})]
            if binary.name == "steer-interrupt":
                answers.reverse()
            for seq, reply in answers:
                send(id=seq, result=reply)
            send(method="turn/completed", params={"turn": {"id": "turn", "status": "interrupted"}})
            break
        if binary.name == "steer-declined":
            send(id=update["id"], error={"code": -32600, "message": "PRIVATE_STEER"})
        else:
            # A simultaneous server request can reuse a client's request id.
            send(id=update["id"], method="item/tool/requestUserInput", params={"threadId": "thread"})
            send(method="serverRequest/resolved", params={"requestId": update["id"]})
            turn = "other" if binary.name == "steer-stale" else "turn"
            send(id=update["id"], result={"turnId": turn})
        approval = json.loads(sys.stdin.readline())
        assert approval == {"id": 77, "result": {"decision": "decline"}}
        send(method="turn/completed", params={"turn": {"id": "turn", "status": "completed"}})
        break
    elif method == "turn/start" and binary.name == "rerouted":
        active = {"threadId": "thread", "turnId": "turn"}
        send(method="configWarning", params={"summary": "PRIVATE_CONFIG"})
        send(method="model/rerouted", params={**active, "fromModel": "test", "toModel": "selected-by-codex"})
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(method="model/rerouted", params={**active, "threadId": "child", "toModel": "PRIVATE_CHILD"})
        send(method="model/rerouted", params={**active, "turnId": "old", "toModel": "PRIVATE_OLD"})
        send(method="thread/tokenUsage/updated", params={**active, "tokenUsage": {"modelContextWindow": 8192}})
        send(method="item/completed", params={**active, "item": {"type": "agentMessage", "text": "Public answer"}})
        send(method="turn/completed", params={**active, "turn": {"id": "turn", "status": "completed"}})
        break
    elif method == "turn/start" and binary.name == "refusal":
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(method="turn/completed", params={"turn": {"id": "turn", "status": "interrupted",
             "error": {"message": "PRIVATE_POLICY", "codexErrorInfo": "inferenceHookDenied"}}})
        break
    elif method == "turn/start" and binary.name in ("wrong-model", "auto_review", "guardian_subagent", "future-reviewer", "metered-change"):
        binary.with_suffix(".prompt").touch()
        raise AssertionError("no input should be sent if the selected model was overridden")
    elif method == "turn/start" and binary.name in ("message-error", "turn-error"):
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        error = {"message": "SYNTH_AUTH_ERROR", "codexErrorInfo": "usageLimitExceeded"}
        if binary.name == "message-error":
            send(method="error", params={"willRetry": False, "error": error})
        else:
            send(method="turn/completed", params={"turn": {"status": "failed", "error": error}})
        continue
    elif method == "turn/start" and resumed:
        assert msg["params"]["input"] == [{"type": "text", "text": "Resume"}]
        send(method="thread/tokenUsage/updated", params={"threadId": "thread", "turnId": "previous",
             "tokenUsage": {"total": {"inputTokens": 9000}, "last": {"inputTokens": 1000}}})
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(method="thread/tokenUsage/updated", params={"threadId": "thread", "turnId": "turn",
             "tokenUsage": {"total": {"inputTokens": 9050}, "last": {"inputTokens": 50}, "modelContextWindow": 64000}})
        send(id=99, method="item/tool/call", params={"tool": "draw", "arguments": {"color": "red"}, "callId": "c1"})
        continue
    elif method == "turn/start" and msg["params"]["input"][0]["text"] == "Finish":
        assert msg["params"]["effort"] == "xhigh"
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(id=99, method="item/tool/call", params={"tool": "finish", "arguments": {}, "callId": "c1"})
        interrupt = json.loads(sys.stdin.readline())
        assert interrupt["method"] == "turn/interrupt"
        assert interrupt["params"] == {"threadId": "thread", "turnId": "turn"}
        send(method="thread/tokenUsage/updated", params={"threadId": "thread", "turnId": "turn",
             "tokenUsage": {"total": {"inputTokens": 40, "outputTokens": 8},
                            "last": {"inputTokens": 40, "outputTokens": 8}, "modelContextWindow": 64000}})
        send(method="account/rateLimits/updated", params={"rateLimits": {
            "primary": {"usedPercent": 45, "windowDurationMins": 300, "resetsAt": 1234}}})
        send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "interrupted"}})
        send(id=interrupt["id"], result={})
        break
    elif method == "turn/start" and msg["params"]["input"][0]["text"] == "Cancel":
        child = subprocess.Popen(["sleep", "30"], stdin=subprocess.DEVNULL)
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(id="gate", method="item/commandExecution/requestApproval",
             params={"command": "sample", "cwd": os.getcwd(), "child": child.pid})
        interrupt = json.loads(sys.stdin.readline())
        assert interrupt["method"] == "turn/interrupt", interrupt
        Path("interrupted").touch()
        break
    elif method == "turn/start" and msg["params"]["input"][0]["text"] == "First":
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(method="item/completed", params={"item": {"type": "agentMessage", "text": "First answer"}})
        send(method="turn/completed", params={"turn": {"status": "completed"}})
        break
    elif method == "turn/start" and msg["params"]["input"][0]["text"] == "Delegate":
        child = {"threadId": "child", "turnId": "nested"}
        for thread in ("child", "thread"):
            send(method="item/fileChange/patchUpdated", params={
                "threadId": thread, "itemId": "shared", "changes": [{"path": thread + ".txt"}]})
        send(id="approval", method="item/fileChange/requestApproval", params={**child, "itemId": "shared"})
        assert json.loads(sys.stdin.readline()) == {"id": "approval", "result": {"decision": "decline"}}
        send(method="item/completed", params={**child, "item": {
            "id": "shared", "type": "fileChange", "status": "declined"}})
        send(method="item/agentMessage/delta", params={**child, "delta": "private"})
        send(method="item/completed", params={**child, "item": {"type": "agentMessage", "text": "private"}})
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        send(id="child_finish", method="item/tool/call",
             params={**child, "tool": "finish", "callId": "child_finish", "arguments": {}})
        refusal = json.loads(sys.stdin.readline())
        assert refusal["id"] == "child_finish" and refusal["result"]["success"] is False
        send(method="thread/tokenUsage/updated", params={"threadId": "thread", "tokenUsage": {"total": {"inputTokens": 9}}})
        send(method="thread/tokenUsage/updated", params={**child, "tokenUsage": {"total": {"inputTokens": 1234}}})
        send(method="error", params={**child, "willRetry": False, "error": {"message": "Child failed"}})
        send(method="turn/completed", params={"threadId": "child", "turn": {"id": "nested", "status": "failed"}})
        send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "old", "status": "completed"}})
        send(method="item/completed", params={"threadId": "thread", "item": {"type": "agentMessage", "text": "Parent answer"}})
        send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "completed"}})
        break
    elif method == "turn/start":
        send(id=msg["id"], result={"turn": {"id": "turn"}})
        assert "environments" not in msg["params"]
        send(method="item/completed", params={"item": {"type": "webSearch", "query": "checkout", "id": "w1"}})
        send(id=99, method="item/tool/call", params={"tool": "draw", "arguments": {"color": "blue"}, "callId": "c1"})
        continue
    elif method is None:
        assert msg["id"] == 99 and msg["result"] == {
            "success": True, "contentItems": [{"type": "inputText", "text": "Drawn"},
                {"type": "inputText", "text": "Budget note from vanGogh: finish this edit."}]
        }
        send(method="item/agentMessage/delta", params={"delta": "Done"})
        send(method="item/completed", params={"item": {"type": "agentMessage", "text": "Done"}})
        send(method="turn/completed", params={"turn": {"status": "completed"}})
        break
    elif method == "turn/interrupt":
        break
    else:
        assert method == "initialize"
        result = {"userAgent": "vangogh/0.177.1 (fixture)"}
    send(id=msg["id"], result=result)
