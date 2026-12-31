"""Per-process Claude Code stdio requests. Only original inputs can be approved.
No browser reply can supply an updated permission grant or change the operation.
"""
import json
import re
import uuid
from dataclasses import dataclass

from .errors import AdapterError, invalid
from .finish import FinishReceipt

MAX_PENDING = 64
MAX_PENDING_BYTES = 16 * 1024 * 1024


def _elicitation(req: dict) -> dict | None:
    server = req.get("mcp_server_name")
    mode = req.get("mode", "form")
    if not isinstance(server, str) or not server or not isinstance(req.get("message"), str):
        return None
    params = {"mode": mode, "serverName": server, "message": req["message"]}
    if mode == "form" and isinstance(req.get("requested_schema"), dict):
        params["requestedSchema"] = req["requested_schema"]
    elif mode == "url" and isinstance(req.get("url"), str) and req["url"]:
        params["url"] = req["url"]
    else:
        return None
    for key, public in (("title", "title"), ("display_name", "displayName"),
                        ("description", "description"), ("elicitation_id", "elicitationId")):
        if isinstance(req.get(key), str):
            params[public] = req[key]
    return params


def _elicitation_reply(req: dict, result: dict) -> dict:
    action = result.get("action")
    content = result.get("content")
    if (action not in ("accept", "decline", "cancel")
            or set(result) - {"action", "content", "_meta"} or result.get("_meta") is not None):
        raise invalid("expected an MCP elicitation decision")
    if action == "accept" and req.get("mode", "form") == "form":
        if not isinstance(content, dict):
            raise invalid("expected MCP form values")
        return {"action": action, "content": content}
    if content is not None:
        raise invalid("unexpected MCP form values")
    return {"action": action}


@dataclass
class Pending:
    key: str
    request: dict
    size: int


class Controls:
    def __init__(self, finish: FinishReceipt | None = None):
        self.pending: dict[str, Pending] = {}
        self.finish = finish

    async def receive(self, line: dict, stdin, size: int) -> str | None:
        """Return a public failure label when a control cannot be delegated to the host."""
        key = line.get("request_id")
        if not isinstance(key, str) or not key:
            raise ValueError("missing control request id")
        if line["type"] == "control_cancel_request":
            self.pending = {i: p for i, p in self.pending.items() if p.key != key}
            return
        req = line.get("request")
        if any(p.key == key for p in self.pending.values()):
            raise ValueError("duplicate control request id")
        kind = req.get("subtype") if isinstance(req, dict) else None
        if kind == "request_user_dialog":
            # We declare no supportedDialogKinds. On this wire protocol even
            # "cancelled" would settle the dialog on the user's behalf.
            raise AdapterError(409, "Claude Code requested a dialog vanGogh cannot display. "
                               "This run stopped without answering the dialog.")
        if self.finish and kind == "hook_callback":
            await self._write(stdin, {"subtype": "success", "request_id": key, "response": self.finish.callback(req)})
            return
        if self.finish and self.finish.accepted:
            await self._write(stdin, {"subtype": "error", "request_id": key, "error": "The design run has ended."})
            return "RequestAfterFinish"
        if (len(self.pending) >= MAX_PENDING
                or size + sum(p.size for p in self.pending.values()) > MAX_PENDING_BYTES):
            await self._write(stdin, {"subtype": "error", "request_id": key,
                                      "error": "Too many pending requests. Wait for decisions and retry."})
            return "PendingRequestLimit"
        if ((kind == "can_use_tool" and isinstance(req.get("tool_name"), str) and req["tool_name"].strip()
             and isinstance(req.get("input"), dict))
                or (kind == "elicitation" and _elicitation(req))):
            self.pending[uuid.uuid4().hex] = Pending(key, req, size)
            return
        if kind == "user_dialog":
            # Legacy user_dialog has a different response contract.
            await self._write(stdin, {"subtype": "success", "request_id": key, "response": {"behavior": "cancelled"}})
        else:
            await self._write(stdin, {"subtype": "error", "request_id": key,
                                      "error": "Unsupported Claude control request"})
        label = kind if isinstance(kind, str) and re.fullmatch(r"[a-z_]{1,48}", kind) else "unknown"
        return "UnsupportedRequest." + label

    def requests(self):
        for token, pending in self.pending.items():
            req = pending.request
            if req["subtype"] == "elicitation":
                yield {"id": token, "method": "mcpServer/elicitation/request", "params": _elicitation(req)}
                continue
            if req["tool_name"] == "AskUserQuestion":
                questions = req["input"].get("questions", [])
                if isinstance(questions, list) and questions and all(
                    isinstance(q, dict) and isinstance(q.get("question"), str) for q in questions
                ):
                    yield {"id": token, "method": "item/tool/requestUserInput",
                           "params": {"questions": [{**q, "id": str(i)} for i, q in enumerate(questions)]}}
                    continue
            yield {"id": token, "method": "claude/canUseTool", "params": req}

    async def reply(self, token, result, stdin):
        pending = self.pending[token]
        req = pending.request
        if req["subtype"] == "elicitation":
            data = _elicitation_reply(req, result)
        else:
            data = self._permission_reply(req, result)
        del self.pending[token]
        await self._write(stdin, {"subtype": "success", "request_id": pending.key, "response": data})

    @staticmethod
    def _permission_reply(req, result):
        original = req["input"]
        data = {"behavior": "deny", "message": "Declined by user"}
        if req["tool_name"] == "AskUserQuestion":
            answers = result.get("answers")
            if answers:
                questions = original.get("questions")
                if not isinstance(answers, dict) or not isinstance(questions, list) or not questions:
                    raise invalid("expected answers to Claude's questions")
                mapped = {}
                for i, q in enumerate(questions):
                    entry = answers.get(str(i))
                    values = entry.get("answers") if isinstance(entry, dict) else None
                    if (not isinstance(q, dict) or not isinstance(q.get("question"), str)
                            or not isinstance(values, list) or not values
                            or not all(isinstance(v, str) and v.strip() for v in values)):
                        raise invalid("missing answer to Claude's question")
                    mapped[q["question"]] = ", ".join(values)
                data = {"behavior": "allow", "updatedInput": {**original, "answers": mapped}}
        elif result == {"decision": "accept"}:
            data = {"behavior": "allow", "updatedInput": original}
        elif result != {"decision": "decline"}:
            raise invalid("expected a single-use decision")
        return data

    @staticmethod
    async def _write(stdin, response):
        stdin.write((json.dumps({"type": "control_response", "response": response}) + "\n").encode())
        await stdin.drain()
