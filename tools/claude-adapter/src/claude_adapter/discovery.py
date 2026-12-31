"""Bounded CLI diagnostics. Never send prompts, session IDs or project context."""

import asyncio
import contextlib
import json
import os
import re
import shutil
import signal
import stat
import subprocess
import time
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

from . import auth
from .catalog import Catalog
from .config import Settings, executable_path, subprocess_env
from .errors import AdapterError
from .finish import initialization, supports_finish
from .usage import UsageGuard

MAX_PROBE_BYTES = 2 * 1024 * 1024
MISSING_CLI = ("Claude Code is unavailable. Install or update Claude Code, or set "
               "CLAUDE_ADAPTER_CLAUDE_BIN to its absolute executable path.")
CHANGED_CLI = "The Claude Code executable changed. Check again in Settings before starting another run."


@dataclass(frozen=True)
class Executable:
    path: str
    identity: tuple[int, int, int]

    @classmethod
    def find(cls, settings: Settings, project: Path | None = None) -> "Executable | None":
        candidate = settings.claude_bin or shutil.which("claude", path=executable_path())
        # A graphical launch can lack the shell's PATH additions. Follow the
        # native installer launcher, never guess which downloaded version to run.
        if not candidate and os.name == "posix" and (home := os.getenv("HOME")) and os.path.isabs(home):
            candidate = os.path.join(home, ".local", "bin", "claude")
        if not candidate or not os.path.isabs(candidate):
            return None
        try:
            path = Path(candidate).resolve(strict=True)
            info = path.stat()
        except (OSError, RuntimeError):
            return None
        if not stat.S_ISREG(info.st_mode) or not os.access(path, os.X_OK):
            return None
        if project and path.is_relative_to(project):
            raise AdapterError(409, "Choose a Claude Code installation outside the project.")
        return cls(str(path), (info.st_dev, info.st_ino, info.st_ctime_ns))


def _response(raw: bytes, request_id: str) -> dict | None:
    line = json.loads(raw)
    if isinstance(line, dict) and line.get("type") == "control_response":
        reply = line.get("response")
        if isinstance(reply, dict) and reply.get("request_id") == request_id:
            if reply.get("subtype") != "success" or not isinstance(reply.get("response"), dict):
                raise ValueError("CLI rejected diagnostic")
            return reply["response"]
    return None


async def _capture(binary: str, *args: str, env: dict[str, str], cwd: Path,
                   request: dict | None = None, follow_up: Callable[[dict], dict] | None = None) -> tuple[int, bytes]:
    """One short-lived probe. Keep private CLI diagnostics off logs and HTTP responses."""
    # Keep the session leader unreaped until the entire private group has
    # stopped. asyncio's subprocess watcher would reap it on exit, allowing
    # the numeric id to be reused before we can clean up a lingering helper.
    with subprocess.Popen(
        [binary, *args], env=env, cwd=cwd, start_new_session=True,
        stdin=subprocess.PIPE if request else subprocess.DEVNULL,
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
    ) as proc:
        transport = None
        try:
            async with asyncio.timeout(6):
                stream = asyncio.StreamReader(limit=MAX_PROBE_BYTES)
                transport, _ = await asyncio.get_running_loop().connect_read_pipe(
                    lambda: asyncio.StreamReaderProtocol(stream), proc.stdout)
                result = bytearray()
                if request:
                    proc.stdin.write((json.dumps(request) + "\n").encode())
                    if follow_up:
                        # Only send the optional control request after the same
                        # process confirms it supports the privacy controls.
                        proc.stdin.flush()
                        received = 0
                        while raw := await stream.readline():
                            received += len(raw)
                            if received > MAX_PROBE_BYTES:
                                raise ValueError("CLI initialization exceeded size limit")
                            if (payload := _response(raw, request["request_id"])) is not None:
                                proc.stdin.write((json.dumps(follow_up(payload)) + "\n").encode())
                                break
                    proc.stdin.close()
                while chunk := await stream.read(65536):
                    if len(result) + len(chunk) > MAX_PROBE_BYTES:
                        raise ValueError("Claude Code diagnostic exceeded size limit")
                    result.extend(chunk)
                await asyncio.to_thread(os.waitid, os.P_PID, proc.pid, os.WEXITED | os.WNOWAIT)
        finally:
            if transport:
                transport.close()
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGKILL)
    return proc.returncode, bytes(result)


async def cli_version(binary: str, cwd: Path) -> str | None:
    try:
        code, out = await _capture(binary, "--version", env=subprocess_env(), cwd=cwd)
        match = re.fullmatch(rb"(\d{1,4}\.\d{1,4}\.\d{1,6})(?: \(Claude Code\))?", out.strip())
        if code == 0 and match:
            return match[1].decode()
    except (OSError, TimeoutError, ValueError):
        pass
    return None


async def check_auth(binary: str, provider: str, cwd: Path, env: dict[str, str], *, diagnostic: bool = False,
                     project: bool = False) -> dict:
    """A public probe may describe a native sign-in. It can never authorize a generation."""
    native = project or diagnostic
    error = auth.configuration_error(provider, env, native_settings=native)
    if error and not diagnostic:
        return auth.unavailable(provider, error)
    try:
        code, out = await _capture(binary, "auth", "status", "--json",
                                   env=subprocess_env() if error else env, cwd=cwd)
        payload = json.loads(out)
    except (TimeoutError, OSError, ValueError):
        return auth.unavailable(provider, error or "Claude Code could not verify the configured credentials.")
    method = auth.native_auth(payload)
    if error:
        if method == "subscription":
            error = "Claude Code is signed in with a subscription. " + error
        return auth.unavailable(provider, error, method)
    if code:
        if provider == "local" and method == "signed_out":
            result = auth.unavailable(provider, "Sign in to the installed Claude Code with your personal account, then check again.", method)
            if (code == 1 and payload.get("apiProvider") == "firstParty" and payload.get("authMethod") == "none"
                    and not payload.get("apiKeySource") and not payload.get("tokenSource")):
                result["canLogin"] = True
            return result
        return auth.unavailable(provider, "Claude Code could not verify the configured credentials.", method)
    return auth.verified(provider, payload, native_settings=native)


async def _catalog(binary: str, provider: str, cwd: Path) -> Catalog:
    # The SDK's initialize request returns supported models. Do not start a
    # model turn, invoke MCP, load projects or use a user's subscription here.
    env = subprocess_env(native_models=True)
    if provider in ("bedrock", "vertex", "foundry"):
        env[auth.PROVIDER_ENV[provider][0]] = "1"
    env.update(CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1", CLAUDE_CODE_MAX_RETRIES="0", API_TIMEOUT_MS="1500")
    request = initialization("mcp__vg_catalog__finish", "catalog")
    try:
        code, out = await _capture(
            binary, "-p", "--bare", "--no-session-persistence", "--strict-mcp-config",
            "--output-format", "stream-json", "--verbose", "--input-format", "stream-json",
            env=env, cwd=cwd, request=request,
        )
        if not code:
            for raw in out.splitlines():
                if (payload := _response(raw, "catalog")) is not None:
                    catalog = Catalog.from_models(payload.get("models"))
                    catalog.finish_receipt = supports_finish(payload)
                    return catalog
    except (TimeoutError, OSError, ValueError):
        pass
    return Catalog()


async def _usage(binary: str, plan: str, cwd: Path) -> dict:
    def request(init: dict) -> dict:
        caps = init.get("capabilities")
        if not isinstance(caps, list) or "get_usage_detached_v1" not in caps:
            raise AdapterError(501, "Update Claude Code to check plan usage without reading conversation history.")
        if auth.personal_plan(init.get("account")) != plan:
            raise AdapterError(403, "Claude Code did not confirm the same plan for the usage check.")
        return {"type": "control_request", "request_id": "quota",
                "request": {"subtype": "get_usage", "skip_behaviors": True}}

    env = subprocess_env()
    if env.get("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "").lower() in ("1", "true", "yes", "on"):
        raise AdapterError(403, "Claude Code's network preferences disable plan usage checks.")
    env.update(CLAUDE_CODE_MAX_RETRIES="0", API_TIMEOUT_MS="5000")
    code, out = await _capture(
        binary, "-p", "--safe-mode", "--no-session-persistence", "--strict-mcp-config",
        "--output-format", "stream-json", "--verbose", "--input-format", "stream-json",
        env=env, cwd=cwd, request=initialization(None, "init"), follow_up=request,
    )
    if not code:
        for raw in out.splitlines():
            reply = _response(raw, "quota")
            if (reply and reply.get("behaviors") is None and reply.get("rate_limits_available") is True
                    and auth.plan_name(reply.get("subscription_type")) == plan and isinstance(reply.get("rate_limits"), dict)):
                return reply["rate_limits"]
    raise ValueError("Plan limits unavailable")


class Discovery:
    """Share probes between status polls. Recheck credentials separately for every new process."""

    def __init__(self, settings: Settings, provider: str):
        self.settings, self.provider = settings, provider
        self.version: str | None = None
        self._binary: Executable | None = None
        self._auth: dict = {}
        self._catalog = Catalog()
        self._lock = asyncio.Lock()
        self._expires = self._catalog_expires = self._version_expires = 0.0
        self._usage_probe: asyncio.Task | None = None
        self._usage_source: tuple[Executable, str] | None = None
        self._usage_info: dict = {"message": None}
        self._usage_expires = 0.0

    def plan_usage(self, guard: UsageGuard, *, refresh: bool = False) -> dict:
        """Schedule one background check. Never delay readiness or a user request."""
        if self.provider != "local":
            return {}
        plan = self._auth.get("subscriptionType")
        source = (self._binary, plan) if self._binary and plan and self._auth["programmatic"] else None
        if source != self._usage_source:
            if self._usage_probe:
                self._usage_probe.cancel()
            if self._usage_source:
                # Distinguish a validated change of CLI/plan or sign-out
                # from an outage. A refresh alone cannot lift a refusal.
                guard.forget_account(changed=bool(source) or self._auth.get("nativeAuth") == "signed_out")
            self._usage_source = source
            self._usage_expires, self._usage_info = 0.0, {"message": None}
        if not source:
            return {"pending": False, "message": None}
        if not self._usage_probe or self._usage_probe.done():
            if refresh or time.monotonic() >= self._usage_expires:
                self._usage_expires = time.monotonic() + 120
                self._usage_probe = asyncio.create_task(self._read_usage(guard, *source))
        return {"pending": not self._usage_probe.done(), **self._usage_info}

    async def _read_usage(self, guard: UsageGuard, binary: Executable, plan: str) -> None:
        try:
            started = time.time()
            self.verify(binary, None)
            limits = await _usage(binary.path, plan, self.settings.work_dir)
            self.verify(binary, None)
            self._usage_info = guard.observe_plan(limits, started)
        except AdapterError as exc:
            self._usage_info = {"message": exc.message}
        except (TimeoutError, OSError, ValueError):
            self._usage_info = {"message": "Claude Code couldn't refresh plan usage. Check again later."}

    async def shutdown(self) -> None:
        if self._usage_probe:
            self._usage_probe.cancel()
            await asyncio.gather(self._usage_probe, return_exceptions=True)

    async def check_version(self, *, refresh: bool = False, project: Path | None = None) -> Executable | None:
        binary = Executable.find(self.settings, project)
        if refresh or binary != self._binary or time.monotonic() >= self._version_expires:
            version = await cli_version(binary.path, self.settings.work_dir) if binary else None
            if binary and binary != Executable.find(self.settings):
                version = None
            if version != self.version or binary != self._binary:
                self._catalog_expires = 0.0
            self.version, self._binary = version, binary
            self._version_expires = time.monotonic() + 10
        return binary if self.version else None

    async def preflight(self, project: Path | None, env: dict) -> tuple[Executable, dict]:
        if not self.version:
            async with self._lock:
                await self.check_version(project=project)
        binary = self._binary
        if not self.version or not binary:
            raise AdapterError(503, MISSING_CLI)
        self.verify(binary, project)
        status = await check_auth(binary.path, self.provider, project or self.settings.work_dir, env,
                                  project=project is not None)
        self.verify(binary, project)
        return binary, status

    def verify(self, binary: Executable, project: Path | None) -> None:
        if binary != self._binary or binary != Executable.find(self.settings, project):
            if binary == self._binary:
                self.version, self._binary = None, None
                self.invalidate()
            raise AdapterError(409, CHANGED_CLI)

    @property
    def auth_unavailable(self) -> bool:
        return self._auth.get("programmatic") is False

    def invalidate(self) -> None:
        self._expires = 0.0

    async def status(self, *, refresh: bool = False) -> tuple[dict, Catalog]:
        async with self._lock:
            if refresh or time.monotonic() >= self._expires:
                binary = await self.check_version(refresh=refresh)
                if not binary:
                    self._auth = auth.unavailable(self.provider, MISSING_CLI)
                    self._catalog = Catalog()
                else:
                    probe = check_auth(binary.path, self.provider, self.settings.work_dir,
                                       subprocess_env(provider=self.provider), diagnostic=True)
                    if refresh or time.monotonic() >= self._catalog_expires:
                        self._auth, self._catalog = await asyncio.gather(
                            probe, _catalog(binary.path, self.provider, self.settings.work_dir))
                        self._catalog_expires = time.monotonic() + (300 if self._catalog.choices else 10)
                    else:
                        self._auth = await probe
                    if binary != Executable.find(self.settings):
                        self.version, self._binary = None, None
                        self._auth = auth.unavailable(self.provider, CHANGED_CLI)
                        self._catalog = Catalog()
                self._expires = time.monotonic() + 10
            return self._auth, self._catalog.configured(os.getenv("CLAUDE_ADAPTER_MODELS"))
