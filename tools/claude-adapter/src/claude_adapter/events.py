"""Turn the CLI's stream-json output into Messages API stream events.

With ``--include-partial-messages`` the CLI forwards the model's raw API stream
events (``message_start``, ``content_block_delta`` ...) wrapped in
``{"type": "stream_event", "event": ...}`` lines. A ``StreamTranslator`` covers
one HTTP response: it unwraps those events, strips CLI-only fields, renames
client tools back, applies emulated stop sequences, and marks itself done at
the end of one assistant message. One CLI process can serve several responses
(one per client tool round trip), each with its own translator.
"""

import copy
import json
import logging
import re

from .errors import AdapterError
from .translate import BUILTIN_TOOLS, CLIENT_TOOL_PREFIX

MESSAGE_KEYS = ("id", "type", "role", "model", "content", "stop_reason", "stop_sequence", "usage")
USAGE_KEYS = (
    "input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens",
    "cache_creation", "output_tokens", "server_tool_use", "service_tier",
)
DELTA_KEYS = {
    "text_delta": ("type", "text"),
    "thinking_delta": ("type", "thinking"),
    "signature_delta": ("type", "signature"),
    "input_json_delta": ("type", "partial_json"),
    "citations_delta": ("type", "citation"),
}
STRUCTURED_OUTPUT_TOOL = "StructuredOutput"
SUMMABLE_USAGE = ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens")


def native_name(name: str) -> str:
    return name if re.fullmatch(r"[a-zA-Z0-9_.-]{1,128}", name) else "unknown"


def clean_usage(usage: dict | None) -> dict:
    return {k: usage[k] for k in USAGE_KEYS if usage and k in usage and usage[k] is not None}


def clean_block(block: dict) -> dict:
    block = dict(block)
    if block.get("type") == "tool_use":
        block.pop("caller", None)
        if block.get("name", "").startswith(CLIENT_TOOL_PREFIX):
            block["name"] = block["name"][len(CLIENT_TOOL_PREFIX):]
    return block


def clean_message(message: dict) -> dict:
    out = {k: copy.deepcopy(message.get(k)) for k in MESSAGE_KEYS}
    out["type"], out["role"] = "message", "assistant"
    out["content"] = [clean_block(b) for b in message.get("content") or []]
    out["usage"] = clean_usage(message.get("usage"))
    return out


log = logging.getLogger(__name__)


def parse_tool_input(raw: str) -> dict:
    """A streamed tool call's input. With fine-grained tool streaming the model's JSON can be
    invalid; that must not break the response, so it is kept as ``{"INVALID_JSON": raw}`` (the
    Messages API's documented convention) for the client to refuse and the model to retry."""
    try:
        return json.loads(raw)
    except json.JSONDecodeError as e:
        log.warning("tool input is not valid JSON at position %s", e.pos)
        return {"INVALID_JSON": raw}


class MessageAccumulator:
    """Build a complete Message object from API stream events (like the SDKs do)."""

    def __init__(self) -> None:
        self.message: dict | None = None
        self._partial_json: dict[int, str] = {}

    def feed(self, event: dict) -> None:
        etype = event.get("type")
        if etype == "message_start":
            self.message = copy.deepcopy(event["message"])
            self.message["content"] = []
        elif self.message is None:
            return
        elif etype == "content_block_start":
            block = copy.deepcopy(event["content_block"])
            if block.get("type") in ("tool_use", "server_tool_use"):
                self._partial_json[event["index"]] = ""
            self.message["content"].append(block)
        elif etype == "content_block_delta":
            block = self.message["content"][event["index"]]
            delta = event["delta"]
            dtype = delta.get("type")
            if dtype == "text_delta":
                block["text"] = block.get("text", "") + delta["text"]
            elif dtype == "thinking_delta":
                block["thinking"] = block.get("thinking", "") + delta["thinking"]
            elif dtype == "signature_delta":
                block["signature"] = delta["signature"]
            elif dtype == "input_json_delta":
                self._partial_json[event["index"]] += delta["partial_json"]
            elif dtype == "citations_delta":
                block.setdefault("citations", []).append(delta["citation"])
        elif etype == "content_block_stop":
            raw = self._partial_json.pop(event["index"], None)
            if raw:
                self.message["content"][event["index"]]["input"] = parse_tool_input(raw)
        elif etype == "message_delta":
            self.message.update(event.get("delta") or {})
            self.message.setdefault("usage", {}).update(event.get("usage") or {})


def events_from_message(message: dict) -> list[dict]:
    """Synthesize a stream for an already-complete message."""
    start = {**message, "content": [], "stop_reason": None, "stop_sequence": None}
    events: list[dict] = [{"type": "message_start", "message": start}]
    for i, block in enumerate(message["content"]):
        btype = block.get("type")
        if btype == "text":
            events.append({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}})
            events.append({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": block["text"]}})
        elif btype == "thinking":
            events.append({"type": "content_block_start", "index": i, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})
            if block.get("thinking"):
                events.append({"type": "content_block_delta", "index": i, "delta": {"type": "thinking_delta", "thinking": block["thinking"]}})
            events.append({"type": "content_block_delta", "index": i, "delta": {"type": "signature_delta", "signature": block.get("signature", "")}})
        elif btype == "tool_use":
            events.append({"type": "content_block_start", "index": i, "content_block": {**block, "input": {}}})
            events.append({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": json.dumps(block.get("input", {}))}})
        else:
            events.append({"type": "content_block_start", "index": i, "content_block": block})
        events.append({"type": "content_block_stop", "index": i})
    events.append({
        "type": "message_delta",
        "delta": {"stop_reason": message.get("stop_reason"), "stop_sequence": message.get("stop_sequence")},
        "usage": {"output_tokens": (message.get("usage") or {}).get("output_tokens", 0)},
    })
    events.append({"type": "message_stop"})
    return events


def error_from_result(result: dict, api_error_code: str | None) -> AdapterError:
    status = result.get("api_error_status")
    # A provider exception can include request bodies, paths and credentials.
    # Keep stable diagnostic categories rather than echoing the original error.
    reported = type(status) is int and 400 <= status <= 599
    if not reported:
        status = 429 if api_error_code in ("rate_limit", "usage_limit") else 500
    text = {
        400: "Claude Code rejected the request. Check the model, effort and attachments.",
        401: "Claude Code authentication failed. Check the active sign-in or provider credentials.",
        403: "Claude Code was refused access. Check the provider, model access and permissions.",
        404: "The requested Claude model or session is unavailable.",
        429: "Claude Code reached a provider usage or rate limit.",
        529: "Claude Code reports that its provider is overloaded.",
    }.get(status, "Claude Code did not complete its response. Check the provider and project settings.")
    if api_error_code in ("model_not_found", "authentication_failed", "billing_error", "rate_limit", "usage_limit"):
        text += f" ({api_error_code})"
    return AdapterError(status, text, origin="claude_api" if reported else "claude_cli")


def web_result_block(use: dict, result: dict) -> dict:
    """A built-in web tool's result as the Messages API's server tool result block. Only what
    identifies the source travels (titles and URLs of search results, the fetched URL); the text the
    CLI's tool returned stays in the CLI's session, where the model reads it."""
    if use["name"] == "web_search":
        text = result.get("content")
        if isinstance(text, list):
            text = "".join(c.get("text", "") for c in text if isinstance(c, dict))
        links = []
        for line in (text or "").splitlines():
            if line.startswith("Links: "):
                try:
                    links += [x for x in json.loads(line[len("Links: "):]) if isinstance(x, dict)]
                except json.JSONDecodeError:
                    pass
        content = [{"type": "web_search_result", "url": x.get("url", ""), "title": x.get("title", "")} for x in links]
        return {"type": "web_search_tool_result", "tool_use_id": use["id"], "content": content}
    return {"type": "web_fetch_tool_result", "tool_use_id": use["id"],
            "content": {"type": "web_fetch_result", "url": (use.get("input") or {}).get("url", "")}}


class StreamTranslator:
    def __init__(self, stop_sequences: list[str] | None = None, structured: bool = False,
                 builtin: list[str] | None = None, pending: dict[str | tuple[str, str], dict] | None = None,
                 native: bool = False, client_prefix: str = CLIENT_TOOL_PREFIX):
        self.native = native
        self.background_agents = False
        self._client_prefix = client_prefix
        self.stop_sequences = stop_sequences or []
        self.structured = structured
        # Built-in web tools the CLI runs itself (x-claude-adapter-builtin-tools): their rounds
        # stay inside one client response, reported as server_tool_use + *_tool_result blocks.
        self.builtin = set(builtin or [])
        self._offset = 0                     # index of the current CLI message's first block
        self._count = 0                      # blocks sent so far in this response
        self._uses: dict[int, dict] = {}     # this CLI message's built-in tool uses, by its index
        self._client_tool = False            # this CLI message calls a client tool
        # Built-in tool uses waiting for the CLI's result, shared by the process's responses.
        self._pending: dict[str | tuple[str, str], dict] = pending if pending is not None else {}
        self._early: list[dict] = []         # results that arrived before this response started
        self._continuing = False             # a built-in round ended; the CLI's next message continues the response
        self._rounds = 0
        self._usage_sum = {k: 0 for k in SUMMABLE_USAGE}
        self.done = False
        self.error: AdapterError | None = None
        self.rate_limit: dict | None = None
        self.stop_reason: str | None = None     # as sent to the client
        self.source_message_stopped = False     # the model's own message_stop was seen
        self.result: dict | None = None         # the CLI's final "result" line, if seen
        self._started = False
        self._api_error_code: str | None = None
        self._holdback: dict[int, str] = {}
        self._last_usage: dict = {}
        # structured-output mode state
        self._acc = MessageAccumulator()
        self._usage_total: dict = {}
        self._candidate: dict | None = None

    # -- public -------------------------------------------------------------
    def close_design(self, result: dict, receipt: dict) -> list[dict]:
        self.result = result
        self.done = True
        self.stop_reason = receipt["stop_reason"]
        return events_from_message(receipt)

    def design_failed(self, block: dict) -> None:
        """The host already recorded this MCP error. Keep the pending call
        until the CLI acknowledges it so finish cannot skip that boundary."""
        use = self._pending.get(block["id"])
        if use and use.get("design") and use["native"] == self._client_prefix + block["name"]:
            use["host_error"] = True

    def client_call(self, block: dict) -> list[dict]:
        """Forward one confirmed MCP invocation between parent messages."""
        if self._started and not self._continuing:
            return []
        events = []
        if not self._started:
            events.append({"type": "message_start", "message": {
                "id": block["id"], "type": "message", "role": "assistant", "content": [], "usage": {}}})
        self.done = True
        self.stop_reason = "tool_use"
        return events + [
            {"type": "content_block_start", "index": self._count, "content_block": block},
            {"type": "content_block_stop", "index": self._count},
            {"type": "message_delta", "delta": {"stop_reason": "tool_use", "stop_sequence": None},
             "usage": self._usage_sum},
            {"type": "message_stop"},
        ]

    def feed(self, line: dict) -> list[dict]:
        ltype = line.get("type")
        if self.native and ltype == "system":
            if line.get("subtype") == "background_tasks_changed":
                self.background_agents = any(isinstance(t, dict) and t.get("task_type") == "local_agent"
                                             for t in line.get("tasks") or [])
            if line.get("subtype") in ("task_started", "task_progress", "task_notification"):
                return [{"type": "ping"}]
        if ltype == "result":
            # An async Agent can still be working when its parent yields. The
            # CLI itself starts a follow-up turn on that child's notification.
            if self.background_agents and not line.get("is_error") and line.get("subtype") == "success":
                return []
            self.result = line
        elif ltype == "stream_event" and (line.get("event") or {}).get("type") == "message_stop":
            self.source_message_stopped = True
        if self.done:
            return []
        if self.native and ltype == "claude_adapter_native":
            return [line]
        if self.native and ltype == "tool_progress":
            # Keep the response live during long native calls without forwarding output.
            return [{"type": "ping"}]
        if ltype == "rate_limit_event":
            self.rate_limit = line.get("rate_limit_info")
            return []
        if ltype == "assistant" and line.get("is_api_error_message"):
            self._api_error_code = line.get("error")
            return []
        if ltype == "result":
            return self._on_result(line)
        if ltype == "user" and self._pending:
            return self._builtin_results(line)
        if ltype != "stream_event":
            return []
        event = line.get("event") or {}
        if self.structured:
            return self._structured_event(event)
        return self._passthrough_event(event)

    # -- normal mode ----------------------------------------------------------
    def _passthrough_event(self, event: dict) -> list[dict]:
        etype = event.get("type")
        if etype == "message_start":
            usage = clean_usage((event.get("message") or {}).get("usage"))
            if self._started and not self._continuing:  # a second API call inside one CLI run; never forwarded
                self.done = True
                return []
            for k in ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"):
                self._usage_sum[k] += usage.get(k) or 0
            self._uses, self._client_tool = {}, False
            if self._continuing:  # the CLI's next call after a built-in round: same response
                self._continuing = False
                self._offset = self._count
                return []
            self._started = True
            message = clean_message(event["message"])
            self._last_usage = message["usage"]
            early, self._early = self._early, []
            return [{"type": "message_start", "message": message}, *self._result_events(early)]
        if not self._started:
            return []
        if etype == "content_block_start":
            original = event["content_block"]
            # Keep native tool inputs private. For client tools wait for an
            # actual MCP invocation in client_call before exposing the operation.
            if self.native and original.get("type") == "tool_use":
                name = native_name(original.get("name", ""))
                if name in self.builtin:
                    # A refused search or fetch must never be cited as evidence.
                    self._uses[event["index"]] = {"pending_web": name, "type": "server_tool_use",
                                                  "id": original["id"], "name": BUILTIN_TOOLS[name],
                                                  "input": original.get("input") or {}}
                else:
                    self._uses[event["index"]] = {"native": name, "id": original["id"],
                                                 "design": name.startswith(self._client_prefix)}
                self._offset -= 1
                return []
            block = clean_block(original)
            index = event["index"] + self._offset
            self._count = max(self._count, index + 1)
            if block.get("type") == "tool_use":
                if block.get("name") in self.builtin:
                    block = {"type": "server_tool_use", "id": block["id"], "name": BUILTIN_TOOLS[block["name"]],
                             "input": block.get("input") or {}}
                    self._uses[event["index"]] = block
                else:
                    self._client_tool = True
            return [{"type": etype, "index": index, "content_block": block}]
        if etype == "content_block_delta":
            index = event["index"] + self._offset
            if self._uses.get(event["index"], {}).get("native"):
                return []
            delta = event["delta"]
            keys = DELTA_KEYS.get(delta.get("type"))
            delta = {k: delta[k] for k in keys if k in delta} if keys else delta
            if event["index"] in self._uses and delta.get("type") == "input_json_delta":
                use = self._uses[event["index"]]
                use["_json"] = use.get("_json", "") + delta.get("partial_json", "")
            if self._uses.get(event["index"], {}).get("pending_web"):
                return []
            if delta.get("type") == "text_delta" and self.stop_sequences:
                return self._apply_stop_sequences(index, delta["text"])
            return [{"type": etype, "index": index, "delta": delta}]
        if etype == "content_block_stop":
            index = event["index"] + self._offset
            if event["index"] in self._uses:
                use = self._uses[event["index"]]
                raw = use.pop("_json", "")
                if raw:
                    use["input"] = parse_tool_input(raw)
                self._pending[use["id"]] = use
                if "native" in use or "pending_web" in use:
                    return []
            out = self._flush_holdback(index)
            return out + [{"type": etype, "index": index}]
        if etype == "message_delta":
            usage = clean_usage(event.get("usage"))
            self._usage_sum["output_tokens"] += usage.get("output_tokens") or 0
            delta = event.get("delta") or {}
            if ((delta.get("stop_reason") == "tool_use" and self._uses and not self._client_tool)
                    or (self.background_agents and delta.get("stop_reason") == "end_turn")):
                # Only built-in tools: the CLI runs them and calls the model again.
                self._rounds += 1
                self._continuing = True
                return []
            if self._rounds:  # the response spans several CLI calls: report their sum
                usage = {**usage, **self._usage_sum}
            self._last_usage = {**self._last_usage, **usage}
            self.stop_reason = delta.get("stop_reason")
            return [{
                "type": etype,
                "delta": {"stop_reason": delta.get("stop_reason"), "stop_sequence": delta.get("stop_sequence")},
                "usage": usage,
            }]
        if etype == "message_stop":
            if self._continuing:
                return []
            self.done = True
            return [{"type": "message_stop"}]
        return []

    def _builtin_results(self, line: dict) -> list[dict]:
        """The CLI's results of built-in tool uses, as result blocks after them: in this response,
        or — when they arrive before it has started (a web use next to a client tool call in the
        previous one) — at its start."""
        blocks, actions = [], []
        for item in (line.get("message") or {}).get("content") or []:
            if not isinstance(item, dict):
                continue
            key = item.get("tool_use_id")
            if line.get("parent_tool_use_id"):
                key = (line["parent_tool_use_id"], key)
            use = self._pending.pop(key, None)
            if use and "native" in use:
                if use.get("design"):
                    if item.get("is_error") and not use.get("host_error"):
                        actions.append({"type": "claude_adapter_native", "name": use["native"][len(self._client_prefix):], "ok": False})
                else:
                    actions.append({"type": "claude_adapter_native", "name": use["native"], "ok": not item.get("is_error")})
            elif use is not None:
                if web := use.pop("pending_web", None):
                    if item.get("is_error"):
                        actions.append({"type": "claude_adapter_native", "name": web, "ok": False})
                        continue
                    blocks.append(use)
                blocks.append(web_result_block(use, item))
        if not self._started:
            self._early += blocks
            return actions
        return actions + self._result_events(blocks)

    def _result_events(self, blocks: list[dict]) -> list[dict]:
        out = []
        for block in blocks:
            out += [{"type": "content_block_start", "index": self._count, "content_block": block},
                    {"type": "content_block_stop", "index": self._count}]
            self._count += 1
        return out

    def _flush_holdback(self, index: int) -> list[dict]:
        text = self._holdback.pop(index, "")
        if not text:
            return []
        return [{"type": "content_block_delta", "index": index, "delta": {"type": "text_delta", "text": text}}]

    def _apply_stop_sequences(self, index: int, text: str) -> list[dict]:
        """Emulate stop_sequences: cut the text at the first match and end the message.

        A tail of up to (longest sequence - 1) characters is held back between
        deltas so a sequence split across two deltas is still caught.
        """
        buf = self._holdback.pop(index, "") + text
        hits = [(buf.find(s), s) for s in self.stop_sequences if s in buf]
        if hits:
            pos, seq = min(hits)
            out = []
            if pos > 0:
                out.append({"type": "content_block_delta", "index": index, "delta": {"type": "text_delta", "text": buf[:pos]}})
            self.done = True
            self.stop_reason = "stop_sequence"
            return out + [
                {"type": "content_block_stop", "index": index},
                {
                    "type": "message_delta",
                    "delta": {"stop_reason": "stop_sequence", "stop_sequence": seq},
                    # Exact output tokens at the cut are unknown; this is the last count the API reported.
                    "usage": {"output_tokens": self._last_usage.get("output_tokens", 0)},
                },
                {"type": "message_stop"},
            ]
        hold = max(len(s) for s in self.stop_sequences) - 1
        if hold == 0:
            emit, keep = buf, ""
        elif len(buf) > hold:
            emit, keep = buf[:-hold], buf[-hold:]
        else:
            emit, keep = "", buf
        if keep:
            self._holdback[index] = keep
        if not emit:
            return []
        return [{"type": "content_block_delta", "index": index, "delta": {"type": "text_delta", "text": emit}}]

    # -- structured-output mode ------------------------------------------------
    def _structured_event(self, event: dict) -> list[dict]:
        """Buffer each CLI message; answer with the validated JSON (or a client tool call)."""
        self._acc.feed(event)
        if event.get("type") == "message_start":
            self._started = True
        if event.get("type") != "message_stop" or self._acc.message is None:
            return []
        message = self._acc.message
        self._acc = MessageAccumulator()
        for k in SUMMABLE_USAGE:
            self._usage_total[k] = self._usage_total.get(k, 0) + ((message.get("usage") or {}).get(k) or 0)
        blocks = message.get("content") or []
        if any(b.get("type") == "tool_use" and b.get("name", "").startswith(CLIENT_TOOL_PREFIX) for b in blocks):
            self.done = True
            self.stop_reason = "tool_use"
            return events_from_message(clean_message(message))
        if any(b.get("type") == "tool_use" and b.get("name") == STRUCTURED_OUTPUT_TOOL for b in blocks):
            self._candidate = message
        return []  # wait for the CLI's validated result

    def _on_result(self, result: dict) -> list[dict]:
        if self.structured and not self.done and result.get("structured_output") is not None and self._candidate:
            base = clean_message(self._candidate)
            thinking = [b for b in base["content"] if b.get("type") in ("thinking", "redacted_thinking")]
            base["content"] = thinking + [{"type": "text", "text": json.dumps(result["structured_output"], ensure_ascii=False)}]
            base["stop_reason"], base["stop_sequence"] = "end_turn", None
            base["usage"] = {**base["usage"], **self._usage_total}
            self.done = True
            self.stop_reason = "end_turn"
            return events_from_message(base)
        if not self.done:
            if result.get("is_error") or not self._started:
                self.error = error_from_result(result, self._api_error_code)
                if not self._started and not result.get("is_error"):
                    self.error = AdapterError(500, "Claude Code CLI finished without producing a model response")
            self.done = True
        return []
