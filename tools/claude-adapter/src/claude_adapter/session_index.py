"""The adapter's own record of the conversations it produced.

The Messages API is stateless: every request carries the whole conversation.
The CLI is stateful: a conversation lives in a CLI session. To bridge the two
without writing anything into ~/.claude, the adapter remembers, for every
reply it produced, "this exact conversation is held by CLI session X".

A later request whose earlier turns match a recorded conversation continues it
with ``claude --resume X --fork-session`` (forking, so the same point can be
branched any number of times). Anything else is reported as "not produced by
claude-adapter" instead of being silently reconstructed.

Matching uses a fingerprint over a normalised form of the messages, so the
harmless differences SDKs introduce when echoing a response back (``None``
fields, key order, string vs text-block content) do not matter. Nor do the
pictures inside tool results: the call's id and text identify the exchange.
"""

import contextlib
import hashlib
import json
import os
import threading
import time
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

from .errors import AdapterError
from .storage import save_json

# Only the fields that define a block's meaning take part in the fingerprint.
FINGERPRINT_FIELDS = {
    "text": ("text",),
    "tool_use": ("id", "name", "input"),
    "thinking": ("signature",),  # the text may be omitted or summarised; the signature is stable
    "redacted_thinking": ("data",),
    "image": ("source",),
    "document": ("source",),
    "search_result": ("source", "title", "content"),
}


def _blocks(content: Any) -> list[dict]:
    if isinstance(content, str):
        return [{"type": "text", "text": content}] if content else []
    return [b for b in content or [] if isinstance(b, dict)]


def _norm_block(block: dict) -> dict:
    btype = block.get("type")
    if btype == "tool_result":
        return {
            "type": "tool_result",
            "tool_use_id": block.get("tool_use_id"),
            "is_error": bool(block.get("is_error")),
            # The CLI keeps the pictures it was given, so a client need not send them again.
            "content": [_norm_block(b) for b in _blocks(block.get("content")) if b.get("type") != "image"],
        }
    fields = FINGERPRINT_FIELDS.get(btype)
    if fields is None:
        return {k: v for k, v in block.items() if k != "cache_control" and v is not None}
    return {"type": btype, **{f: block.get(f) for f in fields}}


def normalize(messages: list[dict]) -> list[dict]:
    out: list[dict] = []
    for msg in messages:
        blocks = [_norm_block(b) for b in _blocks(msg.get("content"))]
        if out and out[-1]["role"] == msg.get("role"):
            out[-1]["content"].extend(blocks)
        else:
            out.append({"role": msg.get("role"), "content": blocks})
    return out


def fingerprint(messages: list[dict]) -> str:
    canonical = json.dumps(normalize(messages), sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(canonical.encode()).hexdigest()


def preview(messages: list[dict], limit: int = 80) -> str:
    for msg in messages:
        for block in _blocks(msg.get("content")):
            if block.get("type") == "text" and block.get("text", "").strip():
                return block["text"].strip()[:limit]
    return ""


@dataclass
class Entry:
    session_id: str
    model: str
    turns: int  # number of messages in the conversation, including the reply
    preview: str
    created_at: float
    # Set when the CLI's copy of the last reply differs from what the client received.
    note: str | None = None
    # The client's opaque correlation tag (x-claude-adapter-tag) of the request that produced it.
    tag: str | None = None
    project: str | None = None


def profile_digest(provider: str) -> bytes:
    # No account identifiers, credentials or CLI files are consulted.
    profile = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")
    if not profile.is_absolute():
        raise ValueError("Use an absolute CLAUDE_CONFIG_DIR for managed project sessions.")
    return hashlib.sha256(json.dumps([provider, str(profile.resolve())]).encode()).digest()


@contextlib.contextmanager
def index_lock(directory: Path):
    """Serialize a v1 import with v1 updates by standalone processes."""
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    with contextlib.ExitStack() as stack:
        if os.name == "posix":
            import fcntl
            descriptor = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
            stack.callback(os.close, descriptor)
            fcntl.flock(descriptor, fcntl.LOCK_EX)
        yield


class SessionIndex:
    """fingerprint -> Entry, persisted as JSON in the adapter's own data directory."""

    def __init__(self, path: Path, *, provider: str | None = None):
        self.path = path
        self._scope = profile_digest(provider).hex() + ":" if provider else ""
        self._lock = threading.Lock()
        self._entries: dict[str, Entry] = {}
        self._stamp = None
        self.error: str | None = None
        self._refresh()

    def _refresh(self) -> None:
        try:
            stat = self.path.stat()
            stamp = stat.st_dev, stat.st_ino, stat.st_mtime_ns, stat.st_size
            if self._stamp == stamp and not self.error:
                return
            raw = json.loads(self.path.read_text(encoding="utf-8"))
            if not isinstance(raw, dict) or raw.get("version") != 1 or not isinstance(raw.get("conversations"), dict):
                raise ValueError()
            entries = {fp: Entry(**e) for fp, e in raw["conversations"].items()}
            if any(not isinstance(e.session_id, str) or not e.session_id or type(e.created_at) not in (int, float)
                   or (e.project is not None and not isinstance(e.project, str)) for e in entries.values()):
                raise ValueError()
            self._entries, self._stamp, self.error = entries, stamp, None
        except FileNotFoundError:
            self._entries, self._stamp, self.error = {}, None, None
        except (OSError, TypeError, ValueError):
            self.error = ("Claude session index sessions.json is unreadable. Check the adapter data directory "
                          "or choose a new CLAUDE_ADAPTER_DATA_DIR. Existing session data was preserved.")

    def check(self) -> None:
        self._refresh()
        if self.error:
            raise AdapterError(503, self.error)

    @contextlib.contextmanager
    def _update(self):
        # Two local adapters may share one data directory. Re-read under
        # the same directory lock before replacing the index file.
        try:
            with self._lock, index_lock(self.path.parent):
                self.check()
                entries = dict(self._entries)
                yield entries
                save_json(self.path, {"version": 1, "conversations": {k: asdict(e) for k, e in entries.items()}})
                self._entries = entries
                self._stamp = None
        except OSError as exc:
            raise AdapterError(503, "Claude session index could not be saved. Check free space and permissions.") from exc

    def _key(self, messages: list[dict], project: Path | None, tag: str | None) -> str:
        # Two design threads can open with identical exchanges. Within a native
        # project only the same run can implicitly resume (e.g. after max_tokens).
        key = fingerprint(messages)
        return self._scope + json.dumps([str(project), tag, key]) if project else key

    def lookup(self, messages: list[dict], project: Path | None = None, tag: str | None = None) -> Entry | None:
        self.check()
        return self._entries.get(self._key(messages, project, tag))

    def record(self, messages: list[dict], session_id: str, model: str, note: str | None = None,
               tag: str | None = None, project: Path | None = None) -> Entry:
        entry = Entry(session_id, model, len(normalize(messages)), "" if project else preview(messages),
                      time.time(), note, tag, str(project) if project else None)
        with self._update() as entries:
            entries[self._key(messages, project, tag)] = entry
        return entry

    def forget_session(self, session_id: str) -> None:
        with self._update() as entries:
            for key in [k for k, e in entries.items() if e.session_id == session_id]:
                del entries[key]

    def sessions(self) -> dict[str, str | None]:
        self.check()
        return {e.session_id: e.project for key, e in self._entries.items()
                if not e.project or key.startswith(self._scope + "[")}

    def count(self) -> int:
        return len(self.sessions())

    def binding(self, handle: str, project: Path | None) -> tuple[bool, bool]:
        # Standalone Messages clients can explicitly resume foreign sessions
        # when no project was requested.
        own = self.sessions()
        return handle in own, own.get(handle) == (str(project) if project else None)

    def entries(self) -> list[Entry]:
        self.check()
        return sorted(self._entries.values(), key=lambda e: e.created_at, reverse=True)
