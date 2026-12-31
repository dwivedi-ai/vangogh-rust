"""Read-only, exact workspace trust check for Claude Code's non-interactive mode.

The CLI skips its trust dialog with -p. Never infer trust from a parent folder,
a design manifest, a request body, or project-controlled settings.
"""
import asyncio
import base64
import json
import os
import uuid
from pathlib import Path

from .errors import AdapterError, invalid


def project_path(encoded: str) -> Path:
    try:
        path = Path(base64.b64decode(encoded, validate=True).decode())
        if not path.is_absolute() or not path.is_dir():
            raise ValueError()
        return path.resolve(strict=True)
    except (ValueError, OSError, RuntimeError):
        raise invalid("Invalid or disconnected Claude Code project directory")

def has_native_trust(path: Path) -> bool:
    config = os.environ.get("CLAUDE_CONFIG_DIR")
    global_file = (Path(config) if config else Path.home()) / ".claude.json"
    try:
        # A relative setting resolves differently after changing cwd. A
        # project-supplied global file must never establish its own trust.
        if not global_file.is_absolute():
            return False
        resolved = global_file.resolve(strict=True)
        if resolved.is_relative_to(path) or not resolved.is_file():
            return False
        with resolved.open(encoding="utf-8") as f:
            trusted = json.load(f)["projects"][str(path)]["hasTrustDialogAccepted"]
    except (KeyError, OSError, RuntimeError, ValueError, TypeError):
        return False
    return trusted is True


class ProjectAccess:
    """One process, one canonical directory. Never persist user approval into Claude settings."""

    def __init__(self, path: Path):
        self.path = path
        try:
            self._identity = path.stat()
        except OSError:
            raise invalid("Disconnected Claude Code project directory")
        self._token = uuid.uuid4().hex
        self._decision: asyncio.Future[bool] | None = None

    def check(self) -> None:
        try:
            if self.path.resolve(strict=True) == self.path and os.path.samestat(self.path.stat(), self._identity):
                return
        except (OSError, RuntimeError):
            pass
        raise AdapterError(409, "The Claude Code project directory changed or disconnected. Start a new run.")

    async def authorize(self, interactive: bool) -> None:
        if has_native_trust(self.path):
            return
        if not interactive:
            raise AdapterError(409, "Claude Code project trust is unconfirmed. Start a new interactive run in vanGogh.")
        self._decision = asyncio.get_running_loop().create_future()
        try:
            if not await asyncio.wait_for(self._decision, timeout=120):
                raise AdapterError(403, "Claude Code project access was declined.")
        except TimeoutError:
            raise AdapterError(403, "Claude Code project trust request expired. Start a new run.")

    @property
    def pending(self) -> bool:
        return self._decision is not None and not self._decision.done()

    def request(self) -> dict:
        return {"id": self._token, "method": "claude/projectTrust", "params": {
            "path": str(self.path),
            "message": "Opening this folder in Claude Code can run project hooks and MCP servers, "
                       "read files and load project instructions. Only allow a folder you trust. "
                       "This decision applies to this process and leaves Claude Code trust settings unchanged.",
        }}

    def reply(self, token: str, result: dict) -> bool:
        if token != self._token or not self.pending:
            return False
        if result not in ({"decision": "accept"}, {"decision": "decline"}):
            raise invalid("expected a single-use project decision")
        self._decision.set_result(result["decision"] == "accept")
        return True

    def cancel(self) -> None:
        if self.pending:
            self._decision.set_result(False)
