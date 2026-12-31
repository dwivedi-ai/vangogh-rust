"""The private editor transport and the separately configured Messages-compatible service."""

import asyncio
import contextlib
import json
import secrets
import uuid
from typing import AsyncIterator

import anyio
from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse, StreamingResponse

from . import __version__, sessions
from .config import Settings
from .errors import AdapterError, invalid
from .events import MessageAccumulator
from .model_limits import ModelLimits
from .project import project_path
from .runner import ClaudeRunner, Resolution, Turn
from .translate import CLIENT_MCP_SERVER, build_plan, parse_builtin_tools

# Opaque client correlation tag: stored with the sessions a request produces, listed in
# /v1/adapter/sessions, echoed back, and usable to cancel the request (POST /v1/adapter/cancel).
TAG_HEADER = "x-claude-adapter-tag"
TAG_MAX_LENGTH = 200
MAX_REQUEST_BYTES = 64 * 1024 * 1024
# Latest reported usage per window, e.g. "five_hour=0.42;seven_day=0.18".
USAGE_HEADER = "x-claude-adapter-usage"
BUILTIN_TOOLS_HEADER = "x-claude-adapter-builtin-tools"

PLACEHOLDER_CREATED_AT = "1970-01-01T00:00:00Z"

CAPABILITIES = {
    "native": [
        "messages (multi-turn: continued with the CLI's own --resume/--fork-session)", "system", "model", "max_tokens",
        "stream (real token streaming)", "images", "documents (PDF)",
        "client tools (tool_use / tool_result; the CLI waits inside the MCP tool call for your result)",
        "thinking (enabled/adaptive/disabled via MAX_THINKING_TOKENS)", "output_config.effort",
        "usage (as reported by the API, includes CLI overhead)", "count_tokens (includes CLI overhead, metered request)",
        "prompt caching (automatic, across turns)",
        "sessions: continue or branch any Claude Code session with the x-claude-adapter-session header",
        "correlation tags: x-claude-adapter-tag is stored with the sessions a request produces and echoed back",
        "cancel: POST /v1/adapter/cancel stops matching requests and waiting tool calls; a client disconnect stops its request",
        "usage numbers: x-claude-adapter-usage carries the latest utilization per usage window",
        "model limits: /v1/models lists max_input_tokens (context window) and max_tokens once the CLI has reported them",
        "web tools on request: x-claude-adapter-builtin-tools: WebSearch,WebFetch turns on the CLI's own read-only web "
        "tools for that request only (reported as server_tool_use + web_search_tool_result / web_fetch_tool_result blocks); "
        "trusted projects retain their native tools",
    ],
    "emulated": {
        "stop_sequences": "applied by the adapter to streamed text; usage.output_tokens at the cut is approximate",
        "tool_choice": "any / tool / none / disable_parallel_tool_use become an instruction in the system prompt "
                       "and a <system-reminder> text block at the end of the new user turn (best effort, not enforced)",
        "output_config.format": "uses the CLI's --json-schema (validated); returned as one JSON text block, not token-streamed",
        "leading_slash_escaped": "a user turn whose text starts with '/' gets one leading space, "
                                 "otherwise the CLI would run it as a slash command",
        "tool_result_extra_blocks_merged": "text sent alongside tool_result blocks is delivered inside the last tool result",
    },
    "ignored": ["temperature", "top_p", "top_k", "metadata", "service_tier", "container", "context_management", "cache_control"],
    "unsupported": [
        "history not produced by this adapter (use x-claude-adapter-session to continue a CLI session instead)",
        "assistant prefill (final assistant message)",
        "server tools in `tools` (web_search, code_execution, ...; for web access use x-claude-adapter-builtin-tools)",
        "mcp_servers", "Files API / file_id sources", "Batches API",
    ],
    "undocumented_cli_behaviour_used": {
        "--thinking-display": "only when a request sets thinking.display; flagged per response",
        "CLAUDE_CODE_MAX_OUTPUT_TOKENS": "named in the CLI's own error messages, not on the docs pages",
        "MCP _meta claudecode/toolUseId": "matches tool calls to tool_use ids; falls back to name + arguments",
    },
    "always_added_by_cli": [
        "an identity line at the start of the system prompt",
        "context reminders in the first user turn: working directory/OS, model name, date, account email, token budget",
    ],
}


def _with_limits(model: dict, limits: ModelLimits) -> dict:
    """``max_input_tokens`` (context window) and ``max_tokens`` (output cap), named as in the
    Anthropic Models API, once the CLI has reported them for this model."""
    known = limits.get(model["id"]) or {}
    if "context_window" in known:
        model["max_input_tokens"] = known["context_window"]
    if "max_output_tokens" in known:
        model["max_tokens"] = known["max_output_tokens"]
    return model


def _sse(event: dict) -> bytes:
    return f"event: {event['type']}\ndata: {json.dumps(event, ensure_ascii=False)}\n\n".encode()


def _header_list(values: list[str]) -> str:
    return ",".join(dict.fromkeys(values))


def check_tag(value: object, where: str) -> str:
    """A tag is 1-200 printable ASCII characters; anything else is a 400."""
    if not (isinstance(value, str) and 0 < len(value) <= TAG_MAX_LENGTH and all(" " <= c <= "~" for c in value)):
        raise invalid(f"{where}: must be 1-{TAG_MAX_LENGTH} printable ASCII characters")
    return value


class DisconnectWatch:
    """Stops a turn's CLI process if the client goes away before its response is complete.

    It watches from the moment the request is accepted, so a client that disconnects while
    queued, while waiting for the first event, or mid-stream doesn't leave a process generating.
    """

    def __init__(self, request: Request, turn: Turn):
        self.request, self.turn = request, turn
        self.disconnected = False
        self.task = asyncio.create_task(self._watch())

    async def _watch(self) -> None:
        while (await self.request.receive())["type"] != "http.disconnect":
            pass
        self.disconnected = True
        await self.turn.cancel("client disconnected")

    async def stop(self) -> None:
        """The response is over: stop watching, or let a cancel that already started finish."""
        if self.disconnected:
            await self.task
        else:
            self.task.cancel()


def create_app(settings: Settings | None = None) -> FastAPI:
    settings = settings or Settings()
    runner = ClaudeRunner(settings)
    # Do not shadow an existing user MCP server named "client" or grant its
    # tools the permissions of the private design server.
    project_server = "vg_" + uuid.uuid4().hex[:10]

    @contextlib.asynccontextmanager
    async def lifespan(app: FastAPI):
        await runner.startup()
        try:
            yield
        finally:
            await runner.shutdown()

    app = FastAPI(title="claude-adapter", version=__version__, lifespan=lifespan,
                  openapi_url=None if settings.private_launch else "/openapi.json")
    app.state.runner = runner
    app.state.settings = settings

    @app.exception_handler(AdapterError)
    async def adapter_error(_: Request, exc: AdapterError):
        headers = {"retry-after": str(exc.retry_after)} if exc.retry_after else None
        return JSONResponse(exc.body(), status_code=exc.status, headers=headers)

    @app.middleware("http")
    async def auth_and_headers(request: Request, call_next):
        private = request.scope["path"].startswith("/v1/")
        if settings.api_key and private:
            supplied = request.headers.get("x-api-key") or request.headers.get("authorization", "").removeprefix("Bearer ").strip()
            if not secrets.compare_digest(supplied.encode(), settings.api_key.encode()):
                err = AdapterError(401, "invalid x-api-key (set CLAUDE_ADAPTER_API_KEY on the client)")
                return JSONResponse(err.body(), status_code=401)
        tag = request.headers.get(TAG_HEADER)
        if tag is not None and private:
            try:
                check_tag(tag, f"{TAG_HEADER} header")
            except AdapterError as err:
                return JSONResponse(err.body(), status_code=err.status)
        response = await call_next(request)
        response.headers.setdefault("request-id", f"req_adapter_{uuid.uuid4().hex[:24]}")
        response.headers["x-claude-adapter-backend"] = f"claude-code/{runner.discovery.version or 'unknown'}"
        if tag is not None and private:
            response.headers[TAG_HEADER] = tag
        if private and response.status_code not in (401, 403) and not runner.discovery.auth_unavailable:
            if usage := runner.guard.usage_header():
                response.headers[USAGE_HEADER] = usage
        return response

    async def _body(request: Request) -> dict:
        data = bytearray()
        async for chunk in request.stream():
            if len(data) + len(chunk) > MAX_REQUEST_BYTES:
                raise AdapterError(413, "Request exceeds the adapter payload limit. Reduce attachments or conversation history.")
            data.extend(chunk)
        try:
            body = json.loads(data)
        except (json.JSONDecodeError, UnicodeDecodeError):
            raise invalid("request body is not valid JSON")
        if not isinstance(body, dict):
            raise invalid("request body must be a JSON object")
        return body

    def _headers(plan, turn) -> dict[str, str]:
        headers = {}
        if turn.session_id:
            headers["x-claude-adapter-session-id"] = turn.session_id
        if plan.ignored:
            headers["x-claude-adapter-ignored"] = _header_list(plan.ignored)
        if plan.emulated:
            headers["x-claude-adapter-emulated"] = _header_list(plan.emulated)
        warnings = plan.warnings + turn.resolution.warnings + runner.guard.warnings()
        if warnings:
            headers["x-claude-adapter-warning"] = _header_list(warnings)
        return headers

    @app.post("/v1/adapter/turn" if runner.local else "/v1/messages")
    async def messages(request: Request):
        body = await _body(request)
        model = body.get("model")
        encoded = request.headers.get("x-claude-adapter-project")
        efforts = None
        if encoded is not None:
            if not settings.api_key:
                raise invalid("Claude project requests require an authenticated adapter")
            output = body.get("output_config")
            if isinstance(output, dict) and output.get("effort") is not None and isinstance(model, str):
                _, catalog = await runner.discovery.status()
                efforts = catalog.all_efforts().get(model)
        plan = build_plan(body, strict=settings.strict, allow_undocumented=settings.allow_undocumented,
                          builtin_tools=parse_builtin_tools(request.headers.get(BUILTIN_TOOLS_HEADER)),
                          client_server=project_server if encoded is not None else CLIENT_MCP_SERVER,
                          effort_levels=efforts,
                          native_default=bool(settings.instance and encoded and model == "claude-default"))
        if encoded is not None:
            plan.project = project_path(encoded)
            if plan.json_schema:
                raise invalid("Native Claude tools cannot be combined with output_config.format")
            elif "thinking" not in body:
                plan.env.pop("MAX_THINKING_TOKENS", None)
        plan.interactive = bool(plan.project and plan.stream and request.headers.get(TAG_HEADER)
                                and request.headers.get("x-claude-adapter-interactive") == "1")
        session = request.headers.get("x-claude-adapter-session")
        tag = request.headers.get(TAG_HEADER)
        # Register a cancellable turn before private disk I/O. A live tool
        # continuation only reads the event loop's process map.
        resolution = (Resolution("pending", session_id=session) if settings.private_launch and not plan.tool_results
                      else runner.resolve(plan, session, tag))
        turn = runner.turn(plan, resolution, tag=tag)
        watch = DisconnectWatch(request, turn)

        async def finish() -> None:
            # Shielded: when the client is gone the server cancels this task, and the CLI
            # process must still be stopped and cleaned up.
            with anyio.CancelScope(shield=True):
                await watch.stop()
                await turn.close()

        if not plan.stream:
            acc = MessageAccumulator()
            try:
                acc.feed(await turn.first_event())
                async for event in turn.rest:
                    acc.feed(event)
            finally:
                await finish()
            return JSONResponse(acc.message, headers=_headers(plan, turn))

        # Pull the first event before answering, so failures before the model
        # starts (bad model, auth, rate limit) become a normal HTTP error.
        try:
            first = await turn.first_event()
        except BaseException:
            await finish()
            raise

        async def stream() -> AsyncIterator[bytes]:
            try:
                yield _sse(first)
                async for event in turn.rest:
                    yield _sse(event)
            except AdapterError as exc:
                yield f"event: error\ndata: {json.dumps(exc.body())}\n\n".encode()
            finally:
                await finish()

        headers = {**_headers(plan, turn), "cache-control": "no-cache"}
        return StreamingResponse(stream(), media_type="text/event-stream", headers=headers)

    async def count_tokens(request: Request):
        """Measured, not estimated: starts a real request and reads input usage from message_start.

        The number includes the CLI's own overhead (identity line, context reminders,
        tool scaffolding), so it is higher than the official endpoint would report.
        """
        body = await _body(request)
        body.update({"max_tokens": 1, "stream": True})
        for key in ("stop_sequences", "output_config", "output_format"):
            body.pop(key, None)
        plan = build_plan(body, allow_undocumented=settings.allow_undocumented)
        resolution = runner.resolve(plan, request.headers.get("x-claude-adapter-session"))
        if resolution.kind == "live":
            raise invalid("count_tokens cannot be used on a turn that answers a waiting tool call")
        turn = runner.turn(plan, resolution)
        try:
            first = await turn.first_event()
        finally:
            await turn.close()
        usage = first["message"]["usage"]
        total = sum(usage.get(k) or 0 for k in ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"))
        return JSONResponse({"input_tokens": total}, headers={"x-claude-adapter-note": "includes-cli-overhead"})

    async def _models() -> list[dict]:
        _, catalog = await runner.discovery.status()
        choices = dict(catalog.choices)
        for resolved in catalog.resolved.values():
            choices.setdefault(resolved, resolved)
        efforts = catalog.all_efforts()
        data = []
        for key, name in choices.items():
            model = {"type": "model", "id": key, "display_name": name, "created_at": PLACEHOLDER_CREATED_AT}
            if key in efforts:
                model["supported_effort_levels"] = efforts[key]
            data.append(_with_limits(model, runner.models))
        return data

    @app.get("/v1/models")
    async def list_models():
        data = await _models()
        return {"data": data, "has_more": False, "first_id": data[0]["id"] if data else None, "last_id": data[-1]["id"] if data else None}

    @app.get("/v1/models/{model_id}")
    async def get_model(model_id: str):
        for model in await _models():
            if model["id"] == model_id:
                return model
        # A model the CLI has reported on (e.g. the full id behind an alias) is known too.
        if runner.models.get(model_id):
            return _with_limits({"type": "model", "id": model_id, "display_name": model_id,
                                 "created_at": PLACEHOLDER_CREATED_AT}, runner.models)
        raise AdapterError(404, f"model: {model_id} (not in Claude Code's model list)")

    async def list_all_sessions(scope: str = "adapter", limit: int = 50):
        if scope not in ("adapter", "all"):
            raise invalid("scope: must be 'adapter' or 'all'")
        return {"data": await sessions.list_sessions(runner.index, scope, max(1, min(limit, 500)))}

    def active_turns(request: Request):
        tag = request.headers.get(TAG_HEADER)
        if not settings.api_key or not tag:
            raise invalid("Claude callbacks require authentication and a run tag")
        for turn in runner.turns:
            if turn.tag == tag and not turn.cancelled:
                yield turn

    @app.get("/v1/adapter/requests")
    async def requests(request: Request):
        rows = []
        for turn in active_turns(request):
            if turn.access and turn.access.pending:
                rows.append(turn.access.request())
            if proc := turn.interactive_process():
                rows.extend(proc.controls.requests())
        return JSONResponse(rows, headers={"cache-control": "no-store"})

    @app.post("/v1/adapter/requests")
    async def reply(request: Request):
        body = await _body(request)
        token, result = body.get("id"), body.get("result")
        if not isinstance(token, str) or not isinstance(result, dict):
            raise invalid("expected a request id and result object")
        for turn in active_turns(request):
            if turn.access and turn.access.reply(token, result):
                return {"ok": True}
            if (proc := turn.interactive_process()) and token in proc.controls.pending:
                try:
                    await proc.controls.reply(token, result, proc.proc.stdin)
                except ConnectionError:
                    break
                return {"ok": True}
        raise AdapterError(409, "Claude request expired")

    @app.post("/v1/adapter/cancel")
    async def cancel(request: Request):
        """Stop requests in flight and processes waiting in a tool call, by tag and/or session id."""
        body = await _body(request)
        unknown = sorted(set(body) - {"tag", "session_id"})
        if unknown:
            raise invalid(f"unknown field(s): {', '.join(unknown)} (expected tag and/or session_id)")
        tag = body.get("tag")
        session_id = body.get("session_id")
        if tag is None and session_id is None:
            raise invalid("send a tag and/or a session_id to cancel")
        if tag is not None:
            check_tag(tag, "tag")
        if session_id is not None and not (isinstance(session_id, str) and session_id):
            raise invalid("session_id: must be a non-empty string")
        return {"cancelled": await runner.cancel(tag=tag, session_id=session_id, reason="POST /v1/adapter/cancel")}

    async def get_session_messages(session_id: str):
        return {"session_id": session_id, "messages": await sessions.session_messages(session_id)}

    # Transcript browsing and token counting are standalone services.
    if not settings.private_launch:
        app.post("/v1/messages/count_tokens")(count_tokens)
        app.get("/v1/adapter/sessions")(list_all_sessions)
        app.get("/v1/adapter/sessions/{session_id}/messages")(get_session_messages)

    if settings.private_launch:
        @app.get("/v1/adapter/session")
        async def session_binding(request: Request):
            # Only the private index can answer. Never start a CLI or read a
            # transcript here. The turn checks the binding again before use.
            handle = request.headers.get("x-claude-adapter-session", "")
            if not (0 < len(handle) <= 512 and all("!" <= c <= "~" for c in handle)):
                raise invalid("Invalid Claude session reference.")
            project = project_path(request.headers.get("x-claude-adapter-project", ""))
            _, available = await runner.index_io(runner.index.binding, handle, project)
            return JSONResponse({"available": available}, headers={"cache-control": "no-store"})

    if runner.local:
        @app.post("/v1/adapter/login")
        async def login(request: Request):
            body = await _body(request)
            if body == {"cancel": True} and body["cancel"] is True:
                await runner.login.cancel()
            elif body == {}:
                await runner.login.start(runner)
            else:
                raise invalid("Sign-in accepts no account data.")
            return {"pending": runner.login.pending}

    @app.get("/v1/adapter/status")
    async def status(request: Request):
        refresh = request.headers.get("cache-control") == "no-cache"
        auth, catalog = await runner.discovery.status(refresh=refresh)
        meter = runner.discovery.plan_usage(runner.guard, refresh=refresh)
        try:
            count = await runner.index_io(runner.index.count)
        except AdapterError as exc:
            count = None
            auth = {**auth, "programmatic": False, "message": exc.message}
        return {
            "adapter_version": __version__,
            "local_turn": runner.local,
            "native_default": bool(settings.instance),
            "installed": runner.discovery.version is not None,
            "claude_code_version": runner.discovery.version,
            "finish_receipt": catalog.finish_receipt,
            "model_choices": catalog.choices,
            "model_efforts": catalog.efforts,
            "model_resolutions": catalog.resolved,
            "model_source": catalog.source,
            "model_message": catalog.message,
            "auth": auth,
            "login_pending": runner.login.pending,
            "login_error": runner.login.error if not auth["programmatic"] else None,
            "usage": {**runner.guard.report(connected=auth["programmatic"]), **meter},
            "requests_in_flight": len(runner.turns),
            "waiting_tool_calls": runner.waiting_tool_calls,
            "adapter_sessions": count,
            "session_error": runner.index.error,
            "settings": {
                "strict": settings.strict,
                "allow_undocumented": settings.allow_undocumented,
                "allow_overage": settings.allow_overage,
                "max_concurrency": settings.max_concurrency,
                "tool_result_timeout": settings.tool_result_timeout,
                "request_timeout": settings.request_timeout,
                "api_key_required": bool(settings.api_key),
            },
            "capabilities": {"native": ["local project turns"]} if runner.local else CAPABILITIES,
        }

    @app.get("/health")
    async def health():
        # The supervisor verifies this per-launch nonce before sending any
        # credential or request to a newly allocated loopback port.
        headers = {"x-claude-adapter-instance": settings.instance} if settings.instance else None
        return JSONResponse({"ok": True}, headers=headers)

    return app
