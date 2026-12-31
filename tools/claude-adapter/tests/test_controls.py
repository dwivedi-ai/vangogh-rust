"""Exercise the bidirectional Claude Code control protocol without a provider."""

import asyncio
import json

import pytest

from claude_adapter.controls import Controls, MAX_PENDING, MAX_PENDING_BYTES
from claude_adapter.errors import AdapterError


class Stdin:
    def __init__(self):
        self.sent = []

    def write(self, raw):
        self.sent.append(json.loads(raw)["response"])

    async def drain(self):
        pass


def submit(controls, stdin, req, key="call", size=100):
    line = {"type": "control_request", "request_id": key, "request": req}
    return asyncio.run(controls.receive(line, stdin, size))


@pytest.mark.parametrize("mode", ["form", "url"])
@pytest.mark.parametrize("action", ["accept", "decline", "cancel"])
def test_mcp_elicitation_once(mode, action):
    controls, stdin = Controls(), Stdin()
    request = {"subtype": "elicitation", "mode": mode, "mcp_server_name": "research", "message": "Review these options"}
    if mode == "form":
        request["requested_schema"] = {"type": "object", "properties": {"name": {"type": "string"}}}
    else:
        request["url"] = "https://example.com/verify"
    assert not submit(controls, stdin, request)
    row, = controls.requests()
    assert row["method"] == "mcpServer/elicitation/request"
    assert row["params"]["serverName"] == "research"
    assert row["params"]["mode"] == mode
    if mode == "form":
        assert row["params"]["requestedSchema"] == request["requested_schema"]
    else:
        assert row["params"]["url"] == request["url"]
    with pytest.raises(AdapterError):
        asyncio.run(controls.reply(row["id"], {"action": action, "updatedPermissions": []}, stdin))
    expected = {"action": action}
    if mode == "form" and action == "accept":
        expected["content"] = {"name": "Evidence"}
    asyncio.run(controls.reply(row["id"], {"content": None, "_meta": None, **expected}, stdin))
    assert stdin.sent == [{"subtype": "success", "request_id": "call", "response": expected}]
    assert not controls.pending


def test_plan_approval_cannot_mutate_inputs_or_grant_future_operations():
    controls, stdin = Controls(), Stdin()
    req = {"subtype": "can_use_tool", "tool_name": "ExitPlanMode", "tool_use_id": "plan",
           "input": {"plan": "Replace selected heading"}, "permission_suggestions": [{"type": "setMode"}]}
    submit(controls, stdin, req)
    row, = controls.requests()
    assert row["params"] == req
    with pytest.raises(AdapterError):
        asyncio.run(controls.reply(row["id"], {"decision": "accept", "updatedPermissions": []}, stdin))
    asyncio.run(controls.reply(row["id"], {"decision": "accept"}, stdin))
    assert stdin.sent[0]["response"] == {"behavior": "allow", "updatedInput": req["input"]}


def test_multi_select_and_freeform_input_use_original_questions():
    controls, stdin = Controls(), Stdin()
    questions = [{"question": "Choose sections", "multiSelect": True}, {"question": "Name?"}]
    req = {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": questions}}
    submit(controls, stdin, req)
    row, = controls.requests()
    assert row["method"] == "item/tool/requestUserInput" and row["params"]["questions"][0]["multiSelect"]
    answers = {"0": {"answers": ["Cards", "Bank"]}, "1": {"answers": ["Checkout"]}}
    asyncio.run(controls.reply(row["id"], {"answers": answers}, stdin))
    assert stdin.sent[0]["response"] == {"behavior": "allow", "updatedInput": {
        "questions": questions, "answers": {"Choose sections": "Cards, Bank", "Name?": "Checkout"}}}


def test_unsupported_and_oversized_requests_fail_closed_with_explicit_receipts():
    controls, stdin = Controls(), Stdin()
    assert submit(controls, stdin, {"subtype": "future_request"}) == "UnsupportedRequest.future_request"
    assert stdin.sent[-1]["subtype"] == "error"
    assert submit(controls, stdin, {"subtype": "user_dialog"}) == "UnsupportedRequest.user_dialog"
    assert stdin.sent[-1]["response"] == {"behavior": "cancelled"}
    req = {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "PRIVATE"}}
    assert submit(controls, stdin, req, size=MAX_PENDING_BYTES + 1) == "PendingRequestLimit"
    for i in range(MAX_PENDING):
        assert not submit(controls, stdin, req, str(i))
    assert submit(controls, stdin, req, "overflow") == "PendingRequestLimit"
    assert len(controls.pending) == MAX_PENDING
    assert "PRIVATE" not in json.dumps(stdin.sent)
