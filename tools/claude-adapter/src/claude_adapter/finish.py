"""Finish a native design turn without another model call.

Claude Code's PostToolUse hook can stop a turn *after* its tool result is in
the transcript. A process interrupt instead records a refused operation.
Only the invocation-specific design finish participates in this protocol.
"""

import re

from .errors import AdapterError


def initialization(name: str | None, request_id: str) -> dict:
    if name is None:
        return {"type": "control_request", "request_id": request_id, "request": {"subtype": "initialize"}}
    hooks = {
        event: [{"matcher": "^" + re.escape(name) + "$", "hookCallbackIds": [event], "onFailure": "block"}]
        for event in ("PreToolUse", "PostToolUse")
    }
    return {"type": "control_request", "request_id": request_id,
            "request": {"subtype": "initialize", "hooks": hooks}}


def supports_finish(payload: dict) -> bool:
    return payload.get("hooks_applied") is True and payload.get("hook_on_failure_supported") is True


class FinishReceipt:
    def __init__(self, name: str):
        self.name = name
        self._observed: set[str] = set()
        self.accepted: str | None = None
        self._stopped = False
        self._recorded = False

    def callback(self, request: dict) -> dict:
        data = request.get("input")
        event = request.get("callback_id")
        key = request.get("tool_use_id")
        if (not isinstance(data, dict) or not isinstance(key, str) or not key
                or data.get("tool_use_id") != key or data.get("tool_name") != self.name
                or data.get("hook_event_name") != event or event not in ("PreToolUse", "PostToolUse")):
            raise AdapterError(502, "Claude Code returned an unexpected design hook.")
        if event == "PreToolUse":
            if len(self._observed) >= 64:
                raise AdapterError(502, "Too many outstanding finish requests.")
            self._observed.add(key)
            return {}  # observe only, no permission decision or input change
        if key == self.accepted:
            self._stopped = True
            return {"continue": False, "stopReason": "vanGogh design completed."}
        return {}  # the host rejected finish, or the tool belonged to a child

    def check(self, key: str) -> None:
        if key not in self._observed:
            raise AdapterError(502, "Claude Code did not confirm the design hook. Check your CLI version and policies.")
        self._observed.remove(key)

    def observe(self, line: dict) -> None:
        for block in (line.get("message") or {}).get("content") or []:
            if isinstance(block, dict) and block.get("type") == "tool_result":
                key = block.get("tool_use_id")
                self._observed.discard(key)
                if key and key == self.accepted:
                    self._recorded = not block.get("is_error")

    def complete(self, result: dict, session: str, model: str) -> dict:
        if not (session and result.get("session_id") == session and self._recorded and self._stopped
                and result.get("subtype") == "success" and result.get("is_error") is False):
            raise AdapterError(502, "Claude Code did not confirm saving the finished design session.")
        # The result acknowledges the MCP call. No text or generated tokens.
        return {"type": "message", "role": "assistant", "id": result.get("uuid") or self.accepted,
                "model": model, "content": [], "stop_reason": "end_turn", "stop_sequence": None, "usage": {}}
