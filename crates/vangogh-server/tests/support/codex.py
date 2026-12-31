#!/usr/bin/env python3
"""Private stdio peer for a disposable project's native + staged edit journey."""
import base64
import json
import os
import re
from pathlib import Path
import sys


def send(**message):
    print(json.dumps(message), flush=True)


def request(id, method, **params):
    send(id=id, method=method, params=dict(threadId="thread", turnId="turn", **params))
    reply = json.loads(input())
    assert reply["id"] == id, reply
    return reply["result"]


def tool(rpc_id, name, **args):
    result = request(rpc_id, "item/tool/call", callId=rpc_id, tool=name, arguments=args)
    assert result["success"], result
    return result["contentItems"]


def snapshot(id, node):
    items = tool(id, "get_snapshot", node=node)
    url = next(i["imageUrl"] for i in items if i["type"] == "inputImage")
    assert url.startswith("data:image/png;base64,")
    png = base64.b64decode(url.split(",", 1)[1], validate=True)
    assert png.startswith(b"\x89PNG\r\n\x1a\n")
    return png


def complete(id, kind, **data):
    item = dict(id=id, type=kind, **data)
    send(method="item/completed", params=dict(threadId="thread", turnId="turn", item=item))


def run(params):
    context = "".join(entry["value"] for entry in params.get("additionalContext", {}).values())
    prompt = context + " " + " ".join(i.get("text", "") for i in params["input"])
    parent, excluded = "1:1", "1:2"
    if "Steer checkout" in prompt:
        send(method="item/agentMessage/delta", params={"delta": "Ready to steer."})
        update = json.loads(input())
        assert update["method"] == "turn/steer", update
        assert update["params"] == {
            "threadId": "thread", "expectedTurnId": "turn",
            "input": [{"type": "text", "text": "Keep the total visible."}]
        }, update
        send(id=update["id"], result={"turnId": "turn"})
        complete("done", "agentMessage", text="Kept the total.")
        send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "completed"}})
        return
    if "Interrupt task" in prompt:
        send(method="item/agentMessage/delta", params={"delta": "Waiting for interruption."})
        if line := sys.stdin.readline():
            interrupt = json.loads(line)
            assert interrupt["method"] == "turn/interrupt", interrupt
            send(id=interrupt["id"], result={})
            send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "interrupted"}})
        return
    if "Allow permission" in prompt:
        reply = request("gate", "item/commandExecution/requestApproval",
                        itemId="cmd", command="mkdir exports", cwd=os.getcwd())
        assert reply == {"decision": "accept"}, reply
        Path("exports").mkdir()
        complete("cmd", "commandExecution", command="mkdir exports", exitCode=0, status="completed")
        complete("done", "agentMessage", text="Created exports.")
        send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "completed"}})
        return
    if "Confirm continuity" in prompt:
        assert "Keep order total visible" in prompt and "Total stays visible." in prompt, prompt
        assert "R-001" in prompt and "Secure payment" in prompt
        complete("done", "agentMessage", text="Found both.")
        send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "completed"}})
        return
    if "Research accessible payment flows" in prompt:
        # Leave the run active until the designer edits the headline from another tab.
        reply = request("headline", "item/tool/requestUserInput", questions=[{
            "id": "review", "question": "Ready to inspect payment flows?",
            "options": [{"label": "Continue", "description": "Use the selected checkout"}],
        }])
        assert reply["answers"]["review"]["answers"] == ["Continue"], reply
        parent, excluded = re.search(r"Checkout (\d+:\d+), excluding (\d+:\d+)", prompt).groups()
        assert "Checkout" in str(tool("component", "get_node", id=parent))
        style = re.search(r"Inspect style (\d+:\d+)", prompt).group(1)
        assert "Heading" in str(tool("inspect-style", "get_node", id=style))
        complete("research", "webSearch", action={"type": "search", "queries": ["accessible payment flows"]},
                 results=[{"url": "https://example.invalid/checkout"}])
    if "Ask permission" in prompt:
        Path("peer.pid").write_text(str(os.getpid()))
        complete("earlier", "commandExecution", command="echo PRIVATE_ARG",
                 aggregatedOutput="PRIVATE_ARG", exitCode=0, status="completed")
        reply = request("gate", "item/commandExecution/requestApproval",
                        itemId="cmd", command="mkdir exports", cwd=os.getcwd())
        assert reply == {"decision": "decline"}, reply
        send(method="error", params={"willRetry": False, "error": {"message": "Permission declined"}})
        return

    send(method="item/started", params=dict(threadId="thread", turnId="turn", item={"id": "web", "type": "webSearch"}))
    path = Path("assets/reference.txt")
    path.parent.mkdir(exist_ok=True)
    with path.open("x") as file:
        file.write("Visible total")
    complete("saved", "fileChange", status="completed",
             changes=[{"kind": {"type": "add"}, "path": str(path), "diff": "+Visible total"}])
    assets = tool("asset", "find_project_assets", query="reference.txt")
    record = json.loads(assets[0]["text"])["assets"][0]
    assert record["path"] == "reference.txt" and len(record["hash"]) == 64 and not record["missing"], record
    pins = [dict(id=record["id"], hash=record["hash"])]
    if "Save a text reference" in prompt:
        saved = tool("reference", "save_reference", title="Payment labels", attribution="Example",
                     summary="Show the <strong>total</strong> before payment.",
                     url="https://name:private@example.invalid/checkout?token=private#private")
        pin = re.search(r"asset:([A-Z0-9]{26})@([a-f0-9]{64})", saved[0]["text"])
        assert pin, saved
        pins.append(dict(id=pin[1], hash=pin[2]))
    tool("cite", "save_research_note", title="Visible totals", question="Where is the total?",
         answer="Keep it visible.", confidence="moderate", appliesTo=["Layers " + parent], assets=pins,
         findings=[dict(finding="Persistent total", grade="C", source="assets/reference.txt",
                        url="https://example.invalid/pay?token=private", soWhat="Avoid surprises")])
    tool("read", "read_research_note", id="R-001")
    # Native saves remain possible with a selection. Canvas writes still respect it.
    blocked = request("outside", "item/tool/call", callId="outside", tool="node_setFill",
                      arguments={"ids": [excluded], "color": "#ff0000"})
    assert not blocked["success"] and "out_of_scope" in blocked["contentItems"][0]["text"], blocked
    before = snapshot("before", parent)
    tool("edit", "markup_apply", parent=parent,
         markup='<Rect name="Total" x=24 y=64 w=120 h=40 fill="#2540dd"/>')
    if match := re.search(r"Reuse component (\d+:\d+) with token (\d+:\d+)", prompt):
        button, color = match.groups()
        assert "Action" in str(tool("inspect-token", "get_node", id=color))
        assert "Payment action" in str(tool("inspect-main", "get_node", id=button))
        tool("reuse", "run_command", command="instance.create",
             args=dict(component=button, parent=parent, x=24, y=128))
    assert snapshot("after", parent) != before, "the rendered draft must include the edit"
    complete("progress", "agentMessage", text="Internal progress.")
    # The refused change outside the selection is asked about once.
    asked = request("asked", "item/tool/call", callId="asked", tool="finish",
                    arguments={"summary": "Checked the proposal."})
    assert not asked["success"] and "no later step makes them" in asked["contentItems"][0]["text"], asked
    send(id="finish", method="item/tool/call",
         params=dict(threadId="thread", turnId="turn", callId="finish", tool="finish",
                     arguments={"summary": "Checked the proposal."}))
    interrupt = json.loads(input())
    assert interrupt["method"] == "turn/interrupt", interrupt
    send(id=interrupt["id"], result={})
    send(method="turn/completed", params={"threadId": "thread", "turn": {"id": "turn", "status": "interrupted"}})


while line := sys.stdin.readline():
    message = json.loads(line)
    method = message["method"]
    if method == "initialized":
        continue
    if method == "initialize":
        result = {"userAgent": "vangogh/0.177.1 (fixture)"}
    elif method == "account/read":
        if Path(sys.argv[0]).name == "signed-out":
            result = {"account": None, "requiresOpenaiAuth": True}
        else:
            result = {"account": {"type": "chatgpt"}}
    elif method == "model/list":
        result = {"data": [{"model": "test", "displayName": "Test", "isDefault": True,
                            "inputModalities": ["text", "image"], "supportedReasoningEfforts": [
                                {"reasoningEffort": "low", "description": "Fast"},
                                {"reasoningEffort": "high", "description": "Deep"},
                            ]}], "nextCursor": None}
    elif method == "account/rateLimits/read":
        result = {"rateLimits": {"primary": {"windowDurationMins": 300, "usedPercent": 12, "resetsAt": 1900000000}}}
    elif method == "config/read":
        assert message["params"] == {"cwd": str(Path.cwd()), "includeLayers": False}
        result = {"config": {"model": None}}
    elif method == "thread/start":
        params = message["params"]
        assert Path(params["cwd"]) == Path.cwd()
        assert Path("AGENTS.md").read_text() == "Disposable Checkout project"
        assert params["model"] == "test"
        assert not params.get("ephemeral")
        assert {"get_snapshot", "markup_apply", "find_project_assets"} <= {t["name"] for t in params["dynamicTools"]}
        result = {"thread": {"id": "thread"}, "model": "test"}
    elif method == "thread/resume":
        params = message["params"]
        assert params["threadId"] == "thread" and params["excludeTurns"] is True
        assert Path(params["cwd"]) == Path.cwd() and "dynamicTools" not in params
        result = {"thread": {"id": "thread"}, "model": "test"}
    elif method == "turn/start":
        if "Ask permission" not in str(message["params"]["input"]):
            complete("early", "webSearch", query="checkout example",
                     action={"type": "search", "query": "checkout example"})
        send(id=message["id"], result={"turn": {"id": "turn"}})
        run(message["params"])
        break
    else:
        raise AssertionError(method)
    send(id=message["id"], result=result)
