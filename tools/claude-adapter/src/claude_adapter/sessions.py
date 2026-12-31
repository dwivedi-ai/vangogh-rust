"""Read-only access to Claude Code sessions for listing and inspection.

The CLI has no non-interactive "list sessions" command, so this uses the
official Claude Agent SDK's session functions (``list_sessions``,
``get_session_messages``), which read the CLI's session store. The adapter
itself never parses or writes those files. The SDK is an optional extra:
``uv sync --extra sessions``.
"""

import asyncio
from dataclasses import asdict, is_dataclass
from typing import Any

from .errors import AdapterError
from .session_index import SessionIndex
from .translate import CLIENT_TOOL_PREFIX


def _sdk():
    try:
        import claude_agent_sdk
    except ImportError:
        raise AdapterError(501, "Listing Claude Code sessions needs the official Claude Agent SDK: run `uv sync --extra sessions`.")
    return claude_agent_sdk


def _plain(obj: Any) -> dict:
    if is_dataclass(obj):
        return asdict(obj)
    if hasattr(obj, "model_dump"):
        return obj.model_dump()
    return dict(vars(obj))


def _as_int(value: Any) -> int | None:
    try:
        return int(value)
    except (TypeError, ValueError):
        return None


async def list_sessions(index: SessionIndex, scope: str, limit: int) -> list[dict]:
    own = {}
    for entry in index.entries():  # newest first; keep the latest record per session
        own.setdefault(entry.session_id, entry)
    if scope == "adapter":
        return [
            {"session_id": sid, "produced_by_adapter": True, "model": e.model, "turns": e.turns,
             "preview": e.preview, "updated_at": int(e.created_at * 1000), "note": e.note, "tag": e.tag}
            for sid, e in list(own.items())[:limit]
        ]
    sdk = _sdk()
    infos = await asyncio.to_thread(sdk.list_sessions, None, limit)
    out = []
    for info in infos:
        data = _plain(info)
        out.append({
            "session_id": data.get("session_id"),
            "produced_by_adapter": data.get("session_id") in own,
            "tag": own[data["session_id"]].tag if data.get("session_id") in own else None,
            "title": data.get("custom_title") or data.get("summary"),
            "preview": data.get("first_prompt"),
            "cwd": data.get("cwd"),
            "created_at": _as_int(data.get("created_at")),
            "updated_at": _as_int(data.get("last_modified")),
        })
    return out


def _clean_block(block: Any) -> Any:
    if isinstance(block, dict) and block.get("type") == "tool_use" and str(block.get("name", "")).startswith(CLIENT_TOOL_PREFIX):
        return {**block, "name": block["name"][len(CLIENT_TOOL_PREFIX):]}
    return block


async def session_messages(session_id: str) -> list[dict]:
    """A session's user/assistant turns in Messages API shape."""
    sdk = _sdk()
    raw = await asyncio.to_thread(sdk.get_session_messages, session_id)
    if not raw:
        raise AdapterError(404, f"Claude Code session {session_id} was not found")
    messages: list[dict] = []
    last_id = None
    for item in raw:
        data = _plain(item)
        message = data.get("message") or {}
        role = message.get("role")
        if role not in ("user", "assistant"):
            continue
        content = message.get("content")
        blocks = [{"type": "text", "text": content}] if isinstance(content, str) else [_clean_block(b) for b in content or []]
        # The CLI stores one entry per content block of an assistant message; merge them back.
        if messages and messages[-1]["role"] == role and (role == "user" or message.get("id") == last_id):
            messages[-1]["content"].extend(blocks)
        else:
            messages.append({"role": role, "content": blocks})
        last_id = message.get("id")
    return messages
