"""Run Claude Code CLI processes and turn them into Messages API responses.

Only public CLI mechanisms are used to hold conversations:

* A new conversation is a fresh ``claude -p`` run; the CLI creates the session.
* A continued conversation is ``claude -p --resume <id> --fork-session``: the
  CLI loads its own session and writes the continuation to a new session id,
  so the same point can be branched any number of times.
* A client tool call pauses the CLI inside an MCP ``tools/call`` (see
  mcp_stub.py) until the client sends the ``tool_result``; the same process
  then continues the turn. Nothing is written into ~/.claude by the adapter.

A request in flight can be stopped (``ClaudeRunner.cancel``, or the client
disconnecting): its CLI process is terminated, whether it is generating or
waiting inside a tool call, and nothing is retried.
"""

import asyncio
import contextlib
import json
import os
import re
import shutil
import signal
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import AsyncIterator, Callable

from . import auth, mcp_stub
from .config import Settings, project_env, subprocess_env
from .controls import Controls
from .discovery import Discovery, Executable
from .errors import AdapterError, invalid
from .events import MessageAccumulator, StreamTranslator, error_from_result, native_name
from .finish import FinishReceipt, initialization, supports_finish
from .login import NativeLogin
from .model_limits import ModelLimits
from .project import ProjectAccess
from .session_index import SessionIndex, fingerprint
from .tool_channel import ClientCall, ToolChannel
from .translate import BUILTIN_TOOLS, CLIENT_MCP_SERVER, Plan
from .usage import UsageGuard

BASE_FLAGS = [
    "-p",
    "--output-format", "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--input-format", "stream-json",
]
ISOLATED_FLAGS = [
    # --tools is added per request: "" (no built-in tools: no file access, no shell) unless the
    # request turned on the CLI's read-only web tools (x-claude-adapter-builtin-tools).
    "--setting-sources", "",       # ignore user/project settings, hooks, CLAUDE.md
    "--disable-slash-commands",
    "--strict-mcp-config",         # ignore the user's own MCP servers
]
# How long to let the CLI finish writing its session after the reply is complete.
SETTLE_SECONDS = 30
# The longest a client hears nothing while the CLI works: the model can think for minutes, an agent or
# a person can take longer. Counted from the last event sent, since the CLI also writes lines we drop.
PING_SECONDS = 15
CLI_LINE_LIMIT = 64 * 1024 * 1024


# Cleanup tasks in progress (strong references, so they are never garbage collected mid-way).
_CLOSING: set[asyncio.Future] = set()


def cancelled_error(reason: str) -> AdapterError:
    return AdapterError(499, f"claude-adapter: request cancelled ({reason}); its Claude Code process was stopped")


class CliProcess:
    """One running ``claude -p`` process; may serve several responses (tool round trips)."""

    def __init__(self, plan: Plan, tmpdir: str, on_rate_limit: Callable[[dict | None], None] | None = None,
                 tag: str | None = None, resumed_from: str | None = None,
                 on_result: Callable[[dict], None] | None = None, tool_timeout: float = 300):
        self.plan = plan
        self.tmpdir = tmpdir
        self.proc: asyncio.subprocess.Process | None = None
        self.session_id: str | None = None
        self.lines: asyncio.Queue = asyncio.Queue(maxsize=128)
        self.missing_session = False
        # Rate-limit reports go to the UsageGuard as soon as they are read.
        self.on_rate_limit = on_rate_limit
        # The CLI's final result line (its modelUsage reports each model's limits).
        self.on_result = on_result
        # The client's correlation tag (x-claude-adapter-tag) and the session this process continues.
        self.tag = tag
        self.resumed_from = resumed_from
        self.tools = ToolChannel(plan, self.lines, tool_timeout)
        self.expected_fp: str | None = None
        self.expire_handle: asyncio.TimerHandle | None = None
        self._tasks: list[asyncio.Task] = []
        self._closing: asyncio.Future | None = None
        # Built-in (web) tool uses whose results the CLI hasn't reported yet: a use in the same
        # message as a client tool call gets its result after that response has ended, so the
        # next response of this process reports it (StreamTranslator).
        self.builtin_pending: dict[str | tuple[str, str], dict] = {}
        self.background_agents = False
        self.finish = None
        if plan.interactive and plan.project and any(t["name"] == "finish" for t in plan.client_tools):
            self.finish = FinishReceipt(plan.client_prefix + "finish")
        self.controls = Controls(self.finish)

    @property
    def socket_path(self) -> str:
        return os.path.join(self.tmpdir, "tools.sock")

    async def start(self, args: list[str], env: dict[str, str], cwd: Path) -> None:
        try:
            self.proc = await asyncio.create_subprocess_exec(
                *args,
                stdin=asyncio.subprocess.PIPE,
                stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.PIPE,
                cwd=cwd,
                env=env,
                limit=CLI_LINE_LIMIT,  # base64 images arrive as single long lines
                start_new_session=True,  # own process group, so the MCP stub dies with it
            )
        except OSError as exc:
            raise AdapterError(500, "Could not start Claude Code. Check the executable path and project access.") from exc
        self._tasks = [asyncio.create_task(self._read_stdout()), asyncio.create_task(self._read_stderr())]

    async def _write(self, message: dict) -> None:
        self.proc.stdin.write((json.dumps(message) + "\n").encode())
        await self.proc.stdin.drain()

    async def submit(self, guard: UsageGuard, personal_plan: str | None = None) -> None:
        if self.finish or personal_plan is not None:
            await self._write(initialization(self.finish.name if self.finish else None, "design"))
            async with asyncio.timeout(30):
                while True:
                    line = await self.next_line()
                    if not isinstance(line, dict) or line.get("type") in ("result", "claude_adapter_native"):
                        raise AdapterError(502, "Claude Code did not initialize the design session.")
                    if line.get("type") != "control_response":
                        continue
                    reply = line.get("response") or {}
                    payload = reply.get("response")
                    if (reply.get("request_id") != "design" or reply.get("subtype") != "success"
                            or not isinstance(payload, dict)):
                        raise AdapterError(502, "Claude Code did not confirm initialization. Update the CLI or check policies.")
                    if personal_plan is not None:
                        auth.check_local_session(payload, personal_plan)
                    if self.finish and not supports_finish(payload):
                        raise AdapterError(502, "Claude Code cannot confirm design hooks. Update the CLI or check policies.")
                    break
        if self.plan.new_turn is not None and not self._closing:
            # Another run may have reached a limit while this one was
            # waiting for trust, a slot, authentication or initialization.
            guard.check()
            await self._write({"type": "user", "message": self.plan.new_turn})
        if not self.plan.interactive:
            self.proc.stdin.close()

    async def _read_stdout(self) -> None:
        try:
            async for raw in self.proc.stdout:
                try:
                    line = json.loads(raw)
                except json.JSONDecodeError:
                    continue
                if not isinstance(line, dict):
                    raise ValueError("expected a CLI event object")
                if self.plan.project and line.get("parent_tool_use_id") and line.get("type") in (
                        "system", "assistant", "stream_event", "result"):
                    # Child message indexes, session IDs, output and final status all belong to
                    # that child. Only its calls to our own MCP server cross into the draft.
                    self.tools.observe(line)
                    self._observe_child(line)
                    continue
                if line.get("type") == "system" and line.get("subtype") == "init":
                    self.session_id = line.get("session_id") or self.session_id
                elif line.get("type") == "rate_limit_event" and self.on_rate_limit:
                    self.on_rate_limit(line.get("rate_limit_info"))
                elif line.get("type") == "result" and self.on_result:
                    self.on_result(line)
                if self.plan.interactive and line.get("type") in ("control_request", "control_cancel_request"):
                    failure = await self.controls.receive(line, self.proc.stdin, len(raw))
                    # Wake the stream for pending-request keepalives. Never
                    # enqueue private approval inputs or elicitation content.
                    line = ({"type": "claude_adapter_native", "name": failure, "ok": False}
                            if failure else {"type": "control_update"})
                if self.finish and line.get("type") == "user" and not line.get("parent_tool_use_id"):
                    self.finish.observe(line)
                await self.lines.put(line)
                if self.plan.project:
                    self.tools.observe(line)
        except AdapterError as exc:
            if not self._closing:
                await self.lines.put(exc)
        except Exception:
            if not self._closing:
                await self.lines.put(AdapterError(502, "Claude Code returned an unreadable response. Check the CLI version and payload size."))
        finally:
            if not self._closing:
                await self.lines.put(None)

    async def _read_stderr(self) -> None:
        tail = b""
        while raw := await self.proc.stderr.read(64 * 1024):
            # CLI diagnostics may contain credentials. Keep only the signal
            # needed to retire stale session handles. A line can be arbitrarily long.
            data = tail + raw.lower()
            if b"no conversation found" in data:
                self.missing_session = True
            tail = data[-20:]

    async def next_line(self) -> dict | ClientCall | None:
        event = await self.lines.get()
        if isinstance(event, AdapterError):
            raise event
        return event

    def session_ids(self) -> set[str]:
        """The session this process writes and the one it continues (for cancel matching)."""
        return {s for s in (self.session_id, self.resumed_from) if s}

    def _observe_child(self, line: dict) -> None:
        # A partial stream may precede the assistant message or be absent altogether.
        blocks = (line.get("message") or {}).get("content") or []
        if line.get("type") == "stream_event":
            blocks = [(line.get("event") or {}).get("content_block")]
        for block in blocks:
            if not isinstance(block, dict) or block.get("type") != "tool_use":
                continue
            key, name = block.get("id"), block.get("name")
            if not isinstance(key, str) or not isinstance(name, str):
                continue
            if not name.startswith(self.plan.client_prefix):
                self.builtin_pending[(line["parent_tool_use_id"], key)] = {"native": native_name(name)}

    # -- lifecycle ------------------------------------------------------------
    async def settle(self, translator: StreamTranslator, until: str) -> None:
        """Keep reading (without forwarding) until the CLI's result line or the model's message_stop."""
        try:
            async with asyncio.timeout(SETTLE_SECONDS):
                while not (translator.result or (until == "message_stop" and translator.source_message_stopped)):
                    line = await self.next_line()
                    if line is None:
                        return
                    if not isinstance(line, ClientCall):
                        translator.feed(line)
        except TimeoutError:
            pass

    async def close(self) -> None:
        """Stop the process and clean up after it.

        Idempotent, and it runs to completion even when the caller is cancelled (e.g. the
        server cancels a request whose client disconnected): every caller waits on one
        shielded cleanup task.
        """
        if self._closing is None:
            self._closing = asyncio.ensure_future(self._close())
            _CLOSING.add(self._closing)
            self._closing.add_done_callback(_CLOSING.discard)
        await asyncio.shield(self._closing)

    async def _close(self) -> None:
        if self.expire_handle:
            self.expire_handle.cancel()
        for task in self._tasks:
            task.cancel()
        # A full queue must not block shutdown when the HTTP client stopped reading.
        while not self.lines.empty():
            self.lines.get_nowait()
        self.lines.put_nowait(None)
        try:
            await asyncio.gather(*self._tasks, return_exceptions=True)
            await self.tools.close()
        finally:
            if self.proc is not None:
                await self._stop_group()
            try:
                shutil.rmtree(self.tmpdir)
            except FileNotFoundError:
                pass
            except OSError as exc:
                raise AdapterError(500, "Could not remove temporary Claude Code data. Check storage permissions.") from exc

    async def _stop_group(self) -> None:
        # A CLI leader may exit first while a shell or MCP descendant still
        # holds a pipe. Signal the entire group and drain both pipes to EOF.
        proc = self.proc
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGTERM)
        if proc.stdin:
            proc.stdin.close()
        try:
            await asyncio.wait_for(proc.communicate(), 0.8)
        except TimeoutError:
            pass
        finally:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGKILL)
            if proc.returncode is None:
                await proc.communicate()


@dataclass
class Resolution:
    """How a request maps onto CLI sessions."""
    kind: str                           # "pending" | "new" | "resume" | "live"
    session_id: str | None = None       # session to resume (kind == "resume")
    process: CliProcess | None = None   # waiting process (kind == "live")
    foreign: bool = False               # resuming a session the adapter did not produce
    warnings: list[str] = field(default_factory=list)


class Turn:
    """One HTTP response. ``first_event()`` starts it; iterate ``rest`` for the remainder.

    While it runs (queued for a slot, generating, or settling) the runner tracks it, so
    ``cancel()`` can stop it: its CLI process is terminated and the response ends with a 499.
    """

    def __init__(self, runner: "ClaudeRunner", plan: Plan, resolution: Resolution, tag: str | None = None):
        self.runner, self.plan, self.resolution = runner, plan, resolution
        # A tool-result turn keeps the tag of the request that started the process unless it sends its own.
        self.tag = tag or (resolution.process.tag if resolution.process else None)
        self.proc: CliProcess | None = resolution.process
        self.access = ProjectAccess(plan.project) if plan.project and not resolution.process else None
        self.session_id: str | None = None
        self.finished = False
        self._cancelled = asyncio.Event()
        self._cancel_reason = ""
        self._preflight: asyncio.Task | None = None
        self._gen = self._run()

    async def first_event(self) -> dict:
        try:
            return await anext(self._gen)
        except StopAsyncIteration:
            raise AdapterError(500, "Claude Code CLI produced no events")

    @property
    def rest(self) -> AsyncIterator[dict]:
        return self._gen

    @property
    def cancelled(self) -> bool:
        return self._cancelled.is_set()

    def session_ids(self) -> set[str]:
        """Sessions this turn writes or continues (for cancel matching)."""
        ids = self.proc.session_ids() if self.proc else set()
        return ids | ({self.resolution.session_id} if self.resolution.session_id else set())

    def interactive_process(self) -> CliProcess | None:
        proc = self.proc
        if proc and proc.plan.interactive and not proc._closing and proc.proc and proc.proc.returncode is None:
            return proc
        return None

    async def cancel(self, reason: str) -> bool:
        """Stop this turn: terminate its CLI process (or drop it from the queue). False if already over."""
        if self.finished or self.cancelled:
            return False
        self._cancel_reason = reason
        self._cancelled.set()
        if self.access:
            self.access.cancel()
        if self._preflight:
            self._preflight.cancel()
            await asyncio.gather(self._preflight, return_exceptions=True)
        if self.proc is not None:
            self.runner.unpark(self.proc)  # a tool-result turn still queued for a slot
            await self.proc.close()
        return True

    async def close(self) -> None:
        await self._gen.aclose()

    async def _before_launch(self, work):
        self._preflight = asyncio.create_task(work)
        try:
            result = await self._preflight
        except asyncio.CancelledError:
            if self.cancelled:
                raise cancelled_error(self._cancel_reason)
            raise
        finally:
            self._preflight = None
        if self.cancelled:
            raise cancelled_error(self._cancel_reason)
        return result

    async def _acquire_slot(self) -> None:
        """Wait for a generating slot, unless the turn is cancelled first."""
        slots = self.runner.slots
        acquire = asyncio.ensure_future(slots.acquire())
        cancelled = asyncio.ensure_future(self._cancelled.wait())

        def give_up() -> None:
            cancelled.cancel()
            if acquire.done() and not acquire.cancelled():
                slots.release()
            else:
                acquire.cancel()  # the semaphore passes a permit it was about to hand over to the next waiter

        try:
            await asyncio.wait({acquire, cancelled}, return_when=asyncio.FIRST_COMPLETED)
        except BaseException:  # this task itself was cancelled (e.g. server shutdown)
            give_up()
            raise
        if self.cancelled:
            give_up()
            raise cancelled_error(self._cancel_reason)
        cancelled.cancel()

    async def _run(self) -> AsyncIterator[dict]:
        runner, plan, res = self.runner, self.plan, self.resolution
        if runner.login.pending:
            raise AdapterError(409, "Finish or cancel Claude Code sign-in before starting a task.")
        if res.kind != "live":
            runner.guard.check()
        runner.turns.add(self)
        try:
            if res.kind == "pending":
                self.resolution = await self._before_launch(
                    runner.index_io(runner.resolve, plan, res.session_id, self.tag)
                )
            # Non-interactive Claude skips its usual workspace prompt. No process,
            # even an auth check, can enter a project before a trust decision.
            if self.access:
                try:
                    await self.access.authorize(plan.interactive)
                except AdapterError:
                    if self.cancelled:
                        raise cancelled_error(self._cancel_reason)
                    raise
            await self._acquire_slot()
            try:
                async with contextlib.aclosing(self._generate()) as events:
                    async for event in events:
                        yield event
            finally:
                runner.slots.release()
        finally:
            runner.turns.discard(self)
            self.finished = True

    async def _generate(self) -> AsyncIterator[dict]:
        runner, plan, res = self.runner, self.plan, self.resolution
        if res.kind == "live":
            proc = res.process
            if proc not in runner._live.values():
                raise AdapterError(409, "This Claude Code tool call has expired or already received a result.")
            runner.unpark(proc)
            proc.tag = self.tag
        else:
            # Check the same cwd and environment the CLI will actually use.
            # The public status cache can never authorize a new generation.
            env = subprocess_env(plan.env, provider=runner.provider, native_models=plan.project is not None)
            # Apply the latest reported cap only at launch. A concurrent CLI
            # can update it while this one waits on a tool, but the original
            # request parameters must still compare unchanged on continuation.
            known = runner.models.get(plan.model) or {}
            if cap := known.get("max_output_tokens"):
                env["CLAUDE_CODE_MAX_OUTPUT_TOKENS"] = str(min(cap, plan.max_tokens))
            if "--effort" in plan.cli_flags:
                # This variable outranks the CLI flag. Honor an explicit
                # composer choice, otherwise preserve the operator's default.
                env.pop("CLAUDE_CODE_EFFORT_LEVEL", None)
            if self.access:
                self.access.check()
            binary, status = await self._before_launch(runner.discovery.preflight(plan.project, env))
            if not status["programmatic"]:
                runner.discovery.invalidate()
                raise AdapterError(403, status["message"])
            if self.access:
                if runner.local or (runner.provider == "anthropic" and not env.get("ANTHROPIC_API_KEY")):
                    # An unconfigured user profile must not get its billing
                    # credential solely from a project-controlled setting.
                    baseline, _ = await runner.discovery.status()
                    if (not baseline["programmatic"] or baseline["nativeAuth"] != status["nativeAuth"]
                            or baseline.get("subscriptionType") != status.get("subscriptionType")):
                        raise AdapterError(403, "Claude Code's project authentication differs from your user settings.")
                self.access.check()
                env.update(project_env())
            if self.cancelled:
                raise cancelled_error(self._cancel_reason)
            proc = await runner.spawn(plan, res, env, binary, tag=self.tag)
            del env
            self.proc = proc
        parked = False
        try:
            if self.cancelled:  # cancelled while the process was starting
                raise cancelled_error(self._cancel_reason)
            # The CLI announces the session id before the model starts.
            translator = StreamTranslator(proc.plan.stop_sequences, structured=proc.plan.json_schema is not None,
                                          builtin=proc.plan.builtin_tools, pending=proc.builtin_pending,
                                          native=proc.plan.project is not None, client_prefix=proc.plan.client_prefix)
            translator.background_agents = proc.background_agents
            acc = MessageAccumulator()
            message_stop = None
            loop = asyncio.get_running_loop()
            heard = loop.time()
            try:
                async with asyncio.timeout(runner.settings.request_timeout or None):
                    if res.kind == "live":
                        # Check after unparking so a refusal also closes the CLI.
                        runner.guard.check()
                        for block in proc.tools.awaiting:
                            if plan.tool_results[block["id"]]["isError"]:
                                translator.design_failed(block)
                            elif proc.finish and block["name"] == "finish":
                                proc.finish.accepted = block["id"]
                        proc.tools.deliver(plan.tool_results)
                    else:
                        await proc.submit(runner.guard, status["subscriptionType"] if runner.local else None)
                    while not translator.done:
                        if len(proc.builtin_pending) > 1024:
                            raise AdapterError(502, "Claude Code exceeded the outstanding native tool limit.")
                        closing = proc.finish and proc.finish.accepted
                        if closing:
                            line = await asyncio.wait_for(proc.next_line(), SETTLE_SECONDS)
                        else:
                            try:
                                line = await asyncio.wait_for(proc.next_line(), heard + PING_SECONDS - loop.time())
                            except TimeoutError:
                                heard = loop.time()
                                # The first event sends the headers, which name the session once it is known.
                                if proc.session_id or proc.controls.pending:
                                    self.session_id = proc.session_id
                                    yield {"type": "ping"}
                                continue
                        if line is None:
                            break
                        if closing and (isinstance(line, ClientCall) or line.get("type") == "stream_event"):
                            raise AdapterError(502, "Claude Code attempted another action after finish. The run was stopped.")
                        if closing and line.get("type") == "result":
                            receipt = proc.finish.complete(line, proc.session_id, plan.model)
                            events = translator.close_design(line, receipt)
                        elif isinstance(line, ClientCall):
                            if line.reply.done():
                                continue
                            if proc.finish and line.block["name"] == "finish":
                                proc.finish.check(line.block["id"])
                                if (translator.background_agents or proc.controls.pending
                                        or proc.builtin_pending.keys() - {line.block["id"]}):
                                    line.reply.set_result({"isError": True, "content": [{"type": "text", "text":
                                                           "Wait for pending agents, tools and permissions before finishing."}]})
                                    continue
                            events = translator.client_call(line.block)
                            if not events and not line.reply.done():
                                line.reply.set_result({"isError": True, "content": [{"type": "text", "text":
                                                       "The parent is responding. Retry after its current message."}]})
                        else:
                            events = translator.feed(line)
                        for event in events:
                            self.session_id = proc.session_id
                            acc.feed(event)
                            if event["type"] == "message_stop":
                                # The model finished streaming. Wait for the CLI's
                                # own completion and session receipt before declaring success.
                                message_stop = event
                            else:
                                yield event
                                heard = loop.time()
            except (TimeoutError, ConnectionError, AdapterError) as exc:
                if self.cancelled:
                    raise cancelled_error(self._cancel_reason) from exc
                if isinstance(exc, TimeoutError):
                    raise AdapterError(504, "Claude Code timed out while initializing, responding or saving the session.") from exc
                if isinstance(exc, ConnectionError):
                    raise await runner.explain_error(None, proc, res) from exc
                raise

            if self.cancelled and (translator.error or not translator.done):
                raise cancelled_error(self._cancel_reason)  # a complete reply still counts as delivered
            if translator.error:
                raise await runner.explain_error(translator.error, proc, res)
            if not translator.done:
                raise await runner.explain_error(None, proc, res)

            conversation = plan.messages + [acc.message]

            async def remember(note: str | None = None) -> None:
                if runner.settings.private_launch:
                    # An ended turn must not keep generating during slow storage.
                    await proc.close()
                await runner.index_io(runner.index.record, conversation, proc.session_id, plan.model,
                                      note=note, tag=proc.tag, project=proc.plan.project)

            stop = translator.stop_reason
            waiting = [b for b in acc.message["content"] if b.get("type") == "tool_use"]
            if stop == "tool_use" and waiting and proc.plan.client_tools:
                proc.background_agents = translator.background_agents
                proc.tools.awaiting = waiting
                proc.expected_fp = fingerprint(conversation)
                runner.park(proc)
                parked = True
            elif stop == "max_tokens":
                # The CLI would now auto-continue; stop it. Its session keeps a short
                # "Output token limit hit" note after this reply.
                await remember("previous reply ended at max_tokens; the CLI session also holds its own continuation note")
            elif stop == "stop_sequence":
                await proc.settle(translator, until="message_stop")
                if not self.cancelled:
                    await remember("previous reply was cut by an emulated stop_sequence; the CLI session holds the uncut reply")
            else:
                await proc.settle(translator, until="result")  # let the CLI finish writing its session
                if self.cancelled:
                    raise cancelled_error(self._cancel_reason)
                if not translator.result or not proc.session_id or not message_stop:
                    raise await runner.explain_error(None, proc, res)
                if translator.result.get("is_error") or translator.result.get("subtype") != "success":
                    raise await runner.explain_error(error_from_result(translator.result, None), proc, res)
                await remember()
            if message_stop:
                yield message_stop
        finally:
            if not parked:
                await proc.close()


class ClaudeRunner:
    def __init__(self, settings: Settings, index: SessionIndex | None = None):
        self.settings = settings
        self.provider = auth.selected_provider()
        self.local = self.provider == "local"
        if self.local:
            settings.require_private_launch()
        if index is not None:
            self.index = index
        elif settings.private_launch:
            from .managed_index import ManagedIndex
            self.index = ManagedIndex(settings.index_path, self.provider)
        else:
            self.index = SessionIndex(settings.index_path, provider=self.provider if settings.instance else None)
        self._index_lock = asyncio.Lock()
        # A new managed instance can represent a different billing account
        # even when the provider label did not change.
        self.guard = UsageGuard(settings, None if settings.instance else settings.usage_path, source=self.provider)
        self.models = ModelLimits(settings.models_path)
        self.slots = asyncio.Semaphore(settings.max_concurrency)
        self.discovery = Discovery(settings, self.provider)
        self.login = NativeLogin(self.discovery)
        # Native tool IDs are scoped to a run. Concurrent CLIs may choose identical IDs.
        self._live: dict[tuple[str | None, str], CliProcess] = {}
        self.turns: set[Turn] = set()            # responses in flight (queued, generating or settling)

    async def startup(self) -> None:
        self.settings.work_dir.mkdir(parents=True, exist_ok=True)
        if not self.settings.instance:
            # Standalone clients can call Messages without reading status
            # first. The editor always requests the catalog before a run.
            await self.discovery.check_version()

    async def shutdown(self) -> None:
        await asyncio.gather(self.discovery.shutdown(), self.login.cancel(),
                             *(turn.cancel("adapter shutdown") for turn in list(self.turns)),
                             *(proc.close() for proc in set(self._live.values())))
        self._live.clear()
        await asyncio.gather(*list(_CLOSING))

    @property
    def waiting_tool_calls(self) -> int:
        return len(set(self._live.values()))

    async def index_io(self, action, /, *args, **kwargs):
        if not self.settings.private_launch:
            return action(*args, **kwargs)
        # Serialize managed operations before dispatching to the worker pool.
        # A slow filesystem or first import must not block CLI callbacks.
        async with self._index_lock:
            return await asyncio.to_thread(action, *args, **kwargs)

    # -- resolving a request onto a session --------------------------------------
    def resolve(self, plan: Plan, explicit_session: str | None = None, tag: str | None = None) -> Resolution:
        if self.local and (not plan.project or not re.fullmatch(r"vangogh-run:[A-Za-z0-9_-]+", tag or "")):
            raise invalid("A local Claude Code turn requires a project and vanGogh run ID.")
        if not plan.tool_results:
            self.index.check()
        if explicit_session:
            if len(plan.messages) != 1 or plan.tool_results:
                raise invalid("with x-claude-adapter-session, send only the new user turn in messages "
                              "(the session already holds the earlier turns)")
            owned, matches = self.index.binding(explicit_session, plan.project)
            foreign = not owned
            if not matches:
                if plan.project:
                    raise AdapterError(409, "This project moved or its local Claude session is unavailable. "
                                       "Send again here to continue from project history with the current Claude profile.",
                                       "session_unavailable")
                raise AdapterError(409, "Claude session belongs to another project or trust changed. Start a new thread.")
            warnings = ["foreign-session-system-prompt-replaced"] if foreign and plan.system is not None else []
            return Resolution("resume", session_id=explicit_session, foreign=foreign, warnings=warnings)

        if plan.tool_results:
            ids = set(plan.tool_results)
            procs = {self._live.get((tag if plan.project else None, i)) for i in ids}
            proc = next(iter(procs)) if len(procs) == 1 else None
            if proc is None:
                raise AdapterError(409, "No tool call is waiting for tool_use_id(s) "
                                        f"{', '.join(sorted(ids))}. Tool results must reach this claude-adapter within "
                                        f"{self.settings.tool_result_timeout:.0f}s of the tool_use response.")
            if plan.project != proc.plan.project or (plan.project and tag != proc.tag):
                raise AdapterError(409, "A tool result cannot change the Claude project or run")
            expected = {b["id"] for b in proc.tools.awaiting}
            if ids != expected:
                raise invalid(f"tool_result blocks must answer exactly the pending tool calls: {', '.join(sorted(expected))}")
            if fingerprint(plan.history) != proc.expected_fp:
                raise AdapterError(409, "The earlier turns differ from the conversation the waiting tool call belongs to.")
            warnings = [] if plan.signature() == proc.plan.signature() else ["params-changed-during-tool-call-ignored"]
            return Resolution("live", process=proc, warnings=warnings)

        if len(plan.messages) == 1:
            return Resolution("new")

        entry = self.index.lookup(plan.history, plan.project, tag)
        if entry is None:
            raise invalid(
                "The earlier turns in `messages` were not produced by this claude-adapter, so no Claude Code session "
                "holds them. Continue a conversation the adapter produced (send its reply back unchanged), or continue "
                "any Claude Code session with the `x-claude-adapter-session: <session id>` header and only the new turn."
            )
        warnings = ["previous-turn-diverged"] if entry.note else []
        return Resolution("resume", session_id=entry.session_id, warnings=warnings)

    def turn(self, plan: Plan, resolution: Resolution, tag: str | None = None) -> Turn:
        return Turn(self, plan, resolution, tag)

    async def cancel(self, tag: str | None = None, session_id: str | None = None, reason: str = "cancelled") -> int:
        """Stop every request in flight and every process waiting in a tool call that matches all the
        given filters (``tag``: the request's x-claude-adapter-tag; ``session_id``: the session a
        process writes or continues). Returns how many were stopped."""
        if tag is None and session_id is None:
            raise ValueError("cancel needs a tag or a session_id")

        def matches(item_tag: str | None, sessions: set[str]) -> bool:
            return (tag is None or item_tag == tag) and (session_id is None or session_id in sessions)

        turns = [t for t in list(self.turns) if not t.finished and matches(t.tag, t.session_ids())]
        waiting = {p for p in self._live.values() if matches(p.tag, p.session_ids())}
        waiting -= {t.proc for t in turns}  # a tool-result turn queued for a slot: count its process once
        for proc in waiting:
            self.unpark(proc)
        results = await asyncio.gather(*(t.cancel(reason) for t in turns), *(p.close() for p in waiting))
        return sum(1 for r in results[:len(turns)] if r) + len(waiting)

    # -- processes ------------------------------------------------------------
    def _rate_limit(self, info: dict | None) -> None:
        self.guard.observe(info)
        if self.local:
            # Stop the current stream too. A CLI report can arrive after the
            # first model call, so it cannot prevent charges already incurred.
            self.guard.check()

    async def spawn(self, plan: Plan, res: Resolution, env: dict, binary: Executable, tag: str | None = None) -> CliProcess:
        tmpdir = tempfile.mkdtemp(prefix="claude-adapter-")
        if len(os.fsencode(tmpdir)) > 90:  # AF_UNIX socket paths are limited to ~104 bytes
            os.rmdir(tmpdir)
            tmpdir = tempfile.mkdtemp(prefix="claude-adapter-", dir="/tmp")
        proc = CliProcess(plan, tmpdir, on_rate_limit=self._rate_limit, tag=tag,
                          resumed_from=res.session_id if res.kind == "resume" else None,
                          on_result=self.models.observe_result, tool_timeout=self.settings.tool_result_timeout)

        try:
            args = self._arguments(proc, plan, res, binary.path)
            if plan.client_tools:
                await proc.tools.start(proc.socket_path, CLI_LINE_LIMIT)
            self.discovery.verify(binary, plan.project)
            await proc.start(args, env, plan.project or self.settings.work_dir)
        except BaseException:
            await proc.close()
            raise
        return proc

    def _arguments(self, proc: CliProcess, plan: Plan, res: Resolution, binary: str) -> list[str]:
        args = [binary, *BASE_FLAGS, *plan.cli_flags]
        if not plan.project:
            args += [*ISOLATED_FLAGS, "--tools", ",".join(plan.builtin_tools)]
        if plan.project:
            if plan.interactive:
                args += ["--permission-prompt-tool", "stdio"]
            # Only the exact injected design names can receive client-tool grants.
            # Never extend those grants to built-ins, plugins or native integrations.
            allowed = [plan.client_prefix + t["name"] for t in plan.client_tools
                       if re.fullmatch(r"[A-Za-z0-9_-]+", t["name"])]
            disabled = [name for name in BUILTIN_TOOLS if name not in plan.builtin_tools]
            if disabled:
                args += ["--disallowedTools", ",".join(disabled)]
        else:
            allowed = [f"mcp__{CLIENT_MCP_SERVER}"] if plan.client_tools else []
            allowed += plan.builtin_tools
        # System prompt: the request's own, re-applied on every resume (API semantics),
        # except when resuming someone else's session without a `system`, which keeps its original.
        if not (res.foreign and plan.system is None):
            system = plan.system or ""
            flag = "--append-system-prompt" if plan.project else "--system-prompt"
            # Never expose project context in the CLI's process arguments.
            if plan.project or len(system.encode("utf-8")) > 64 * 1024:
                prompt_path = Path(proc.tmpdir) / "system.txt"
                prompt_path.touch(mode=0o600, exist_ok=False)
                prompt_path.write_text(system, encoding="utf-8")
                args += [flag + "-file", str(prompt_path)]
            else:
                args += [flag, system]
            args += ["--system-prompt-snapshot", "off"]
        if plan.client_tools:
            tools_path = Path(proc.tmpdir) / "tools.json"
            tools_path.touch(mode=0o600, exist_ok=False)
            tools_path.write_text(json.dumps(plan.client_tools), encoding="utf-8")
            mcp_config = {"mcpServers": {plan.client_server: {
                "type": "stdio", "command": sys.executable, "args": ["-I", "-B", mcp_stub.__file__, str(tools_path), proc.socket_path],
            }}}
            args += ["--mcp-config", json.dumps(mcp_config)]
        if allowed:
            args += ["--allowedTools", ",".join(allowed)]
        if plan.json_schema is not None:
            args += ["--json-schema", json.dumps(plan.json_schema)]
        if res.kind == "resume":
            args += ["--resume", res.session_id, "--fork-session"]

        return args

    def park(self, proc: CliProcess) -> None:
        """Keep a process alive while the client runs its tools."""
        waiting = sorted({id(p): p for p in self._live.values()}.values(), key=lambda p: p.expire_handle.when() if p.expire_handle else 0)
        while len(waiting) >= self.settings.max_waiting_tool_calls:
            oldest = waiting.pop(0)
            self.unpark(oldest)
            asyncio.get_running_loop().create_task(oldest.close())
        keys = [(proc.tag if proc.plan.project else None, block["id"]) for block in proc.tools.awaiting]
        if any(key in self._live for key in keys):
            raise AdapterError(409, "A tool call with this ID is already pending for that run.")
        for key in keys:
            self._live[key] = proc
        loop = asyncio.get_running_loop()
        proc.expire_handle = loop.call_later(self.settings.tool_result_timeout, lambda: loop.create_task(self._expire(proc)))

    def unpark(self, proc: CliProcess) -> None:
        if proc.expire_handle:
            proc.expire_handle.cancel()
            proc.expire_handle = None
        for key in [k for k, p in self._live.items() if p is proc]:
            del self._live[key]

    async def _expire(self, proc: CliProcess) -> None:
        self.unpark(proc)
        await proc.close()

    async def explain_error(self, error: AdapterError | None, proc: CliProcess, res: Resolution) -> AdapterError:
        if res.kind == "resume" and proc.missing_session:
            await self.index_io(self.index.forget_session, res.session_id)
            if proc.plan.project:
                return AdapterError(404, "Claude Code could not find its saved session. "
                                    "Send again here to continue from project history.",
                                    "session_unavailable", origin="claude_cli")
            return AdapterError(404, f"Claude Code session {res.session_id} was not found (it may have been cleaned up by the CLI's retention period).")
        return error or AdapterError(500, "Claude Code exited before completing a response. Check the CLI and provider settings.")
