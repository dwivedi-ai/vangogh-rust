"""Translate a Messages API request into what the Claude Code CLI needs.

The request's *new* user turn is what gets sent to the CLI; earlier turns are
already held by a CLI session (see session_index.py). This module validates the
request, maps parameters onto documented CLI flags and environment variables,
and records anything ignored, emulated or relying on undocumented behaviour so
the server can report it in response headers.
"""

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .errors import invalid

CLIENT_MCP_SERVER = "client"
CLIENT_TOOL_PREFIX = f"mcp__{CLIENT_MCP_SERVER}__"

HANDLED_PARAMS = {
    "model", "messages", "max_tokens", "system", "stream", "tools", "tool_choice",
    "thinking", "stop_sequences", "output_config", "output_format",
}
# Accepted but with no CLI equivalent; ignored (or rejected in strict mode).
IGNORED_PARAMS = {
    "temperature", "top_p", "top_k", "metadata", "service_tier", "container",
    "context_management", "inference_geo", "speed",
}
UNSUPPORTED_PARAMS = {"mcp_servers": "the MCP connector (mcp_servers) is not supported"}

EFFORT_LEVELS = {"low", "medium", "high", "xhigh", "max"}
THINKING_DISPLAYS = {"summarized", "omitted"}
MESSAGE_BLOCK_TYPES = {
    "user": {"text", "image", "document", "tool_result", "search_result"},
    "assistant": {"text", "thinking", "redacted_thinking", "tool_use",
                  # the CLI's own web tools, as a request with x-claude-adapter-builtin-tools got them
                  "server_tool_use", "web_search_tool_result", "web_fetch_tool_result"},
}
# The CLI's built-in tools a request may turn on (x-claude-adapter-builtin-tools), and the
# Messages API server tool each one is reported as. Read-only web access; nothing else.
BUILTIN_TOOLS = {"WebSearch": "web_search", "WebFetch": "web_fetch"}
# Per the Claude Code docs, MAX_THINKING_TOKENS=0 cannot turn thinking off on these.
ALWAYS_THINKING_MODEL_HINTS = ("opus-5-5", "fable", "opus")


@dataclass
class Plan:
    model: str
    max_tokens: int
    stream: bool
    system: str | None
    messages: list[dict]            # the conversation as the client sent it (for the session index)
    new_turn: dict | None           # final user turn for CLI stdin; None when it only answers tool calls
    tool_results: dict[str, dict]   # tool_use_id -> MCP CallToolResult, when the turn answers tool calls
    cli_flags: list[str]
    env: dict[str, str]
    project: Path | None = None
    interactive: bool = False
    client_server: str = CLIENT_MCP_SERVER
    client_tools: list[dict] = field(default_factory=list)
    builtin_tools: list[str] = field(default_factory=list)  # CLI tools the CLI runs itself (BUILTIN_TOOLS)
    stop_sequences: list[str] = field(default_factory=list)
    json_schema: dict | None = None
    ignored: list[str] = field(default_factory=list)
    emulated: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    @property
    def history(self) -> list[dict]:
        return self.messages[:-1]

    @property
    def client_prefix(self) -> str:
        return f"mcp__{self.client_server}__"

    def signature(self) -> tuple:
        """What cannot change while a CLI process is waiting on a tool call."""
        return (self.model, self.system, self.max_tokens, tuple(self.cli_flags), tuple(sorted(self.env.items())),
                repr(self.client_tools), repr(self.json_schema), tuple(self.builtin_tools))


def _strip_cache_control(value: Any) -> Any:
    if isinstance(value, dict):
        return {k: _strip_cache_control(v) for k, v in value.items() if k != "cache_control"}
    if isinstance(value, list):
        return [_strip_cache_control(v) for v in value]
    return value


def _has_cache_control(value: Any) -> bool:
    if isinstance(value, dict):
        return "cache_control" in value or any(_has_cache_control(v) for v in value.values())
    if isinstance(value, list):
        return any(_has_cache_control(v) for v in value)
    return False


def _blocks(content: Any, where: str) -> list[dict]:
    if isinstance(content, str):
        return [{"type": "text", "text": content}] if content else []
    if isinstance(content, list) and all(isinstance(b, dict) for b in content):
        return [_strip_cache_control(b) for b in content]
    raise invalid(f"{where}: content must be a string or a list of content blocks")


def _system_text(system: Any) -> str | None:
    if system is None:
        return None
    if isinstance(system, str):
        return system
    if isinstance(system, list):
        parts = []
        for i, block in enumerate(system):
            if not isinstance(block, dict) or block.get("type") != "text" or not isinstance(block.get("text"), str):
                raise invalid(f"system.{i}: only text blocks are supported")
            parts.append(block.get("text", ""))
        return "\n\n".join(parts)
    raise invalid("system: must be a string or a list of text blocks")


def _validate_messages(messages: Any) -> list[dict]:
    """Validate and merge consecutive same-role turns (as the API does)."""
    if not isinstance(messages, list) or not messages:
        raise invalid("messages: at least one message is required")
    merged: list[dict] = []
    for i, msg in enumerate(messages):
        if not isinstance(msg, dict):
            raise invalid(f"messages.{i}: must be an object")
        role = msg.get("role")
        if role not in ("user", "assistant"):
            raise invalid(f"messages.{i}.role: must be 'user' or 'assistant'")
        blocks = _blocks(msg.get("content"), f"messages.{i}")
        for j, block in enumerate(blocks):
            if block.get("type") == "text" and not isinstance(block.get("text"), str):
                raise invalid(f"messages.{i}.content.{j}.text: must be a string")
            if not isinstance(block.get("type"), str) or block["type"] not in MESSAGE_BLOCK_TYPES[role]:
                raise invalid(f"messages.{i}.content.{j}: block type {block.get('type')!r} is not supported in {role} messages by claude-adapter")
        if merged and merged[-1]["role"] == role:
            merged[-1]["content"].extend(blocks)
        else:
            merged.append({"role": role, "content": blocks})
    if merged[0]["role"] != "user":
        raise invalid("messages: the first message must use the 'user' role")
    if merged[-1]["role"] != "user":
        raise invalid(
            "messages: the final message must use the 'user' role. Assistant prefill "
            "is not supported by claude-adapter (the CLI always starts a fresh assistant turn)."
        )
    if any(not m["content"] for m in merged):
        raise invalid("messages: content must not be empty")
    return merged


def _tools(req: dict, prefix: str) -> list[dict]:
    tools = req.get("tools") or []
    if not isinstance(tools, list):
        raise invalid("tools: must be a list")
    out = []
    for i, tool in enumerate(tools):
        if not isinstance(tool, dict):
            raise invalid(f"tools.{i}: must be an object")
        ttype = tool.get("type")
        if ttype not in (None, "custom"):
            raise invalid(
                f"tools.{i}: server/built-in tool type {ttype!r} is not supported by claude-adapter; only client (custom) tools are."
            )
        name = tool.get("name")
        if not isinstance(name, str) or not name:
            raise invalid(f"tools.{i}.name: required")
        if len(prefix + name) > 64:
            raise invalid(f"tools.{i}.name: must be at most {64 - len(prefix)} characters with claude-adapter")
        out.append({
            "name": name,
            "description": tool.get("description", ""),
            "input_schema": _strip_cache_control(tool.get("input_schema") or {"type": "object", "properties": {}}),
        })
    return out


def _tool_choice_instruction(choice: Any, tools: list[dict], prefix: str) -> str | None:
    if not choice or not tools:
        return None
    if not isinstance(choice, dict):
        raise invalid("tool_choice: must be an object")
    ctype = choice.get("type")
    lines = []
    if ctype == "any":
        lines.append("You must respond by calling at least one of the available tools.")
    elif ctype == "tool":
        lines.append(f"You must respond by calling the tool named {prefix + str(choice.get('name'))!r}.")
    elif ctype == "none":
        lines.append("Do not call any tools in this response; answer directly.")
    elif ctype != "auto":
        raise invalid(f"tool_choice.type: unsupported value {ctype!r}")
    if choice.get("disable_parallel_tool_use"):
        lines.append("Call at most one tool in this response.")
    return " ".join(lines) or None


def _tool_names_instruction(tools: list[dict], prefix: str) -> str | None:
    """The CLI lists the client's tools as `mcp__client__<name>`, but the client's own prompt names
    them bare: say how the names map, or the model calls names that don't exist (`get_outline`,
    or invented no-op names) and each such call fails before the client sees it."""
    if not tools:
        return None
    example = tools[0]["name"]
    if prefix != CLIENT_TOOL_PREFIX:
        return (
            f"vanGogh design tools are listed as {prefix}<name>. For example, use `{prefix}{example}` "
            f"for `{example}`. Discover deferred tools with ToolSearch. Your other native tools and skills "
            "remain available under their own names and permissions."
        )
    return (
        f"Your tools are listed as {CLIENT_TOOL_PREFIX}<name>. Where these instructions or the user name a tool "
        f"(for example `{example}`), call it by its listed name (`{CLIENT_TOOL_PREFIX}{example}`). "
        "Call only tools from your list; when you need no tool, don't call one."
    )


def _mcp_content(block: dict) -> list[dict]:
    """API tool_result content -> MCP content items."""
    if not isinstance(block, dict):
        raise invalid("tool_result content blocks must be objects")
    btype = block.get("type")
    if btype == "text":
        return [{"type": "text", "text": block.get("text", "")}]
    source = block.get("source")
    if btype == "image" and isinstance(source, dict) and source.get("type") == "base64" and isinstance(source.get("data"), str):
        return [{"type": "image", "data": block["source"]["data"], "mimeType": block["source"].get("media_type", "image/png")}]
    raise invalid(f"tool_result content block type {btype!r} is not supported by claude-adapter (text and base64 images are)")


def _tool_results(turn: dict) -> tuple[dict[str, dict], list[dict]]:
    """Split a user turn into MCP tool results and any other blocks."""
    results: dict[str, dict] = {}
    others: list[dict] = []
    for block in turn["content"]:
        if block.get("type") != "tool_result":
            others.append(block)
            continue
        if not isinstance(block.get("tool_use_id"), str) or not block["tool_use_id"]:
            raise invalid("tool_result.tool_use_id: required")
        content = block.get("content")
        if content is not None and not isinstance(content, (list, str)):
            raise invalid("tool_result.content: must be text or a list of content blocks")
        items = [{"type": "text", "text": content}] if isinstance(content, str) else [
            item for b in (content or []) for item in _mcp_content(b)
        ]
        results[block["tool_use_id"]] = {"content": items, "isError": bool(block.get("is_error"))}
    return results, others


def parse_builtin_tools(value: str | None) -> list[str]:
    """The x-claude-adapter-builtin-tools header: a comma-separated subset of BUILTIN_TOOLS
    (absent or empty: none, the default — the CLI then has no built-in tools at all)."""
    names = [n.strip() for n in (value or "").split(",") if n.strip()]
    unknown = [n for n in names if n not in BUILTIN_TOOLS]
    if unknown:
        raise invalid(f"x-claude-adapter-builtin-tools: only {', '.join(BUILTIN_TOOLS)} can be turned on (got {', '.join(unknown)})")
    return sorted(set(names))


def build_plan(req: dict, strict: bool = False, allow_undocumented: bool = True,
               builtin_tools: list[str] | None = None, client_server: str = CLIENT_MCP_SERVER,
               effort_levels: list[str] | None = None, native_default: bool = False) -> Plan:
    if not isinstance(req, dict):
        raise invalid("request body must be a JSON object")
    for name, reason in UNSUPPORTED_PARAMS.items():
        if req.get(name):
            raise invalid(f"{name}: {reason} by claude-adapter")

    unknown = sorted(k for k in req if k not in HANDLED_PARAMS | IGNORED_PARAMS | set(UNSUPPORTED_PARAMS))
    ignored = sorted(k for k in req if k in IGNORED_PARAMS and req[k] is not None) + unknown
    if strict and ignored:
        raise invalid(f"claude-adapter (strict mode) cannot honour these parameters: {', '.join(ignored)}")

    model = req.get("model")
    if not isinstance(model, str) or not model:
        raise invalid("model: required")
    max_tokens = req.get("max_tokens")
    if not isinstance(max_tokens, int) or isinstance(max_tokens, bool) or max_tokens < 1:
        raise invalid("max_tokens: required, must be a positive integer")

    emulated: list[str] = []
    warnings: list[str] = []
    system = _system_text(req.get("system"))
    messages = _validate_messages(req.get("messages"))
    if _has_cache_control([req.get("system"), req.get("messages"), req.get("tools")]):
        ignored.append("cache_control")

    prefix = f"mcp__{client_server}__"
    tools = _tools(req, prefix)
    names = _tool_names_instruction(tools, prefix)
    if names:
        emulated.append("tool_names")
        system = f"{system}\n\n{names}" if system else names
    instruction = _tool_choice_instruction(req.get("tool_choice"), tools, prefix)
    if instruction:
        emulated.append("tool_choice")
        system = f"{system}\n\n{instruction}" if system else instruction

    stop_sequences = req.get("stop_sequences") or []
    if not isinstance(stop_sequences, list) or not all(isinstance(s, str) and s for s in stop_sequences):
        raise invalid("stop_sequences: must be a list of non-empty strings")
    if stop_sequences:
        emulated.append("stop_sequences")

    flags: list[str] = [] if native_default else ["--model", model]
    env = {"CLAUDE_CODE_MAX_OUTPUT_TOKENS": str(max_tokens)}

    # Thinking, via the documented MAX_THINKING_TOKENS variable. The API default
    # is "off"; the CLI's default is "on", so an absent parameter means 0.
    thinking = req.get("thinking")
    if thinking is not None and not isinstance(thinking, dict):
        raise invalid("thinking: must be an object")
    ttype = (thinking or {}).get("type", "disabled")
    if ttype == "disabled":
        env["MAX_THINKING_TOKENS"] = "0"
        if thinking is not None and any(h in model.lower() for h in ALWAYS_THINKING_MODEL_HINTS):
            warnings.append("thinking-may-not-disable-on-this-model")
    elif ttype in ("enabled", "adaptive"):
        budget = thinking.get("budget_tokens")
        if ttype == "enabled" and budget is not None:
            if not isinstance(budget, int) or budget < 1:
                raise invalid("thinking.budget_tokens: must be a positive integer")
            env["MAX_THINKING_TOKENS"] = str(budget)  # adaptive models use effort instead, per the docs
        display = thinking.get("display")
        if display is not None:
            if not isinstance(display, str) or display not in THINKING_DISPLAYS:
                raise invalid(f"thinking.display: must be one of {sorted(THINKING_DISPLAYS)}")
            if not allow_undocumented:
                raise invalid("thinking.display needs the undocumented --thinking-display CLI flag, which is disabled on this server")
            flags += ["--thinking-display", display]
            warnings.append("undocumented-cli-flag:--thinking-display")
    else:
        raise invalid("thinking.type: must be 'enabled', 'adaptive' or 'disabled'")

    output_config = req.get("output_config") or {}
    if not isinstance(output_config, dict):
        raise invalid("output_config: must be an object")
    effort = output_config.get("effort")
    if effort is not None:
        supported = EFFORT_LEVELS if effort_levels is None else effort_levels
        if not supported:
            raise invalid("The selected model does not support reasoning effort.")
        if not isinstance(effort, str) or effort not in supported:
            raise invalid(f"output_config.effort: must be one of {sorted(supported)}")
        flags += ["--effort", effort]

    fmt = output_config.get("format") or req.get("output_format")
    json_schema = None
    if fmt:
        if not isinstance(fmt, dict) or fmt.get("type") != "json_schema" or not isinstance(fmt.get("schema"), dict):
            raise invalid("output_config.format: only {type: 'json_schema', schema: {...}} is supported")
        json_schema = fmt["schema"]
        emulated.append("output_config.format")
        if builtin_tools:
            raise invalid("output_config.format can't be combined with x-claude-adapter-builtin-tools")

    # The new turn: either tool results for a waiting tool call, or a fresh user turn.
    last = {"role": "user", "content": [dict(b) for b in messages[-1]["content"]]}
    results, others = _tool_results(last)
    new_turn = None
    if results:
        if others:
            # MCP can only return tool results; text sent alongside them rides in the last result.
            last_id = list(results)[-1]
            results[last_id]["content"] += [item for b in others for item in _mcp_content(b)]
            emulated.append("tool_result_extra_blocks_merged")
    else:
        new_turn = last
        first_text = next((b for b in new_turn["content"] if b.get("type") == "text"), None)
        if first_text and first_text["text"].startswith("/") and client_server == CLIENT_MCP_SERVER:
            # The CLI runs a prompt starting with '/' as a slash command (even with
            # --disable-slash-commands). One leading space stops that.
            first_text["text"] = " " + first_text["text"]
            emulated.append("leading_slash_escaped")
        if instruction:
            new_turn["content"].append({"type": "text", "text": f"<system-reminder>{instruction}</system-reminder>"})

    return Plan(
        model=model,
        max_tokens=max_tokens,
        stream=bool(req.get("stream")),
        system=system,
        messages=messages,
        new_turn=new_turn,
        tool_results=results,
        cli_flags=flags,
        env=env,
        client_server=client_server,
        client_tools=tools,
        builtin_tools=list(builtin_tools or []),
        stop_sequences=stop_sequences,
        json_schema=json_schema,
        ignored=ignored,
        emulated=emulated,
        warnings=warnings,
    )
