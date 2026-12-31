import pytest

from claude_adapter.errors import AdapterError
from claude_adapter.translate import build_plan


def req(**kw):
    base = {"model": "claude-test", "max_tokens": 100, "messages": [{"role": "user", "content": "hi"}]}
    base.update(kw)
    return base


def flag(plan, name):
    return plan.cli_flags[plan.cli_flags.index(name) + 1]


def test_basic_plan():
    plan = build_plan(req(system="be nice"))
    assert flag(plan, "--model") == "claude-test"
    assert plan.system == "be nice"
    assert plan.env == {"CLAUDE_CODE_MAX_OUTPUT_TOKENS": "100", "MAX_THINKING_TOKENS": "0"}  # API default: no thinking
    assert plan.history == []
    assert plan.new_turn == {"role": "user", "content": [{"type": "text", "text": "hi"}]}
    assert plan.tool_results == {}
    assert not plan.ignored and not plan.emulated and not plan.warnings


def test_consecutive_turns_merge_and_history():
    plan = build_plan(req(messages=[
        {"role": "user", "content": "a"},
        {"role": "user", "content": "b"},
        {"role": "assistant", "content": "c"},
        {"role": "user", "content": "d"},
    ]))
    assert [m["role"] for m in plan.history] == ["user", "assistant"]
    assert [b["text"] for b in plan.history[0]["content"]] == ["a", "b"]
    assert plan.new_turn["content"][0]["text"] == "d"


def test_tool_results_become_mcp_results():
    plan = build_plan(req(tools=[{"name": "get_weather", "input_schema": {"type": "object"}}], messages=[
        {"role": "user", "content": "weather?"},
        {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {}}]},
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_1", "content": "sunny"},
            {"type": "text", "text": "thanks"},
        ]},
    ]))
    assert plan.new_turn is None
    assert plan.tool_results == {"toolu_1": {"content": [{"type": "text", "text": "sunny"}, {"type": "text", "text": "thanks"}], "isError": False}}
    assert "tool_result_extra_blocks_merged" in plan.emulated
    assert plan.client_tools == [{"name": "get_weather", "description": "", "input_schema": {"type": "object"}}]


def test_tool_result_image_and_error():
    plan = build_plan(req(messages=[
        {"role": "user", "content": "x"},
        {"role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": "snap", "input": {}}]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "is_error": True, "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAA"}}]}]},
    ]))
    assert plan.tool_results["t"] == {"content": [{"type": "image", "data": "AAA", "mimeType": "image/png"}], "isError": True}


@pytest.mark.parametrize("messages, match", [
    ([{"role": "assistant", "content": "x"}], "first message"),
    ([{"role": "user", "content": "x"}, {"role": "assistant", "content": "prefill"}], "prefill"),
    ([], "at least one"),
    ([{"role": "user", "content": [{"type": "server_tool_use", "id": "x"}]}], "not supported"),
])
def test_invalid_messages(messages, match):
    with pytest.raises(AdapterError, match=match) as exc:
        build_plan(req(messages=messages))
    assert exc.value.status == 400


def test_server_tools_rejected():
    with pytest.raises(AdapterError, match="web_search"):
        build_plan(req(tools=[{"type": "web_search_20250305", "name": "web_search"}]))


def test_ignored_params_reported_and_strict_mode():
    plan = build_plan(req(temperature=0.3, top_k=5, some_future_param=1))
    assert plan.ignored == ["temperature", "top_k", "some_future_param"]
    with pytest.raises(AdapterError, match="strict"):
        build_plan(req(temperature=0.3), strict=True)


def test_cache_control_is_stripped_and_reported():
    plan = build_plan(req(
        system=[{"type": "text", "text": "sys", "cache_control": {"type": "ephemeral"}}],
        messages=[{"role": "user", "content": [{"type": "text", "text": "hi", "cache_control": {"type": "ephemeral"}}]}],
    ))
    assert "cache_control" in plan.ignored
    assert "cache_control" not in plan.new_turn["content"][0]
    assert plan.system == "sys"


def test_leading_slash_is_escaped_only_in_what_the_cli_gets():
    plan = build_plan(req(messages=[{"role": "user", "content": "/model what?"}]))
    assert plan.new_turn["content"][0]["text"] == " /model what?"
    assert plan.messages[0]["content"][0]["text"] == "/model what?"  # the fingerprinted conversation is untouched
    assert "leading_slash_escaped" in plan.emulated


def test_tool_choice_becomes_instruction():
    plan = build_plan(req(
        tools=[{"name": "t", "input_schema": {"type": "object"}}],
        tool_choice={"type": "tool", "name": "t", "disable_parallel_tool_use": True},
    ))
    assert "'mcp__client__t'" in plan.system and "at most one tool" in plan.system
    assert plan.new_turn["content"][-1]["text"].startswith("<system-reminder>")
    assert "tool_choice" in plan.emulated


def test_tools_are_named_as_the_cli_lists_them():
    # The CLI lists client tools as mcp__client__<name>; the client's prompt names them bare.
    plan = build_plan(req(system="Use get_outline first.", tools=[{"name": "get_outline", "input_schema": {"type": "object"}}]))
    assert plan.system.startswith("Use get_outline first.")
    assert "`mcp__client__get_outline`" in plan.system and "only tools from your list" in plan.system
    assert "tool_names" in plan.emulated
    assert "mcp__client__" not in (build_plan(req()).system or "")


def test_thinking_uses_documented_env_var():
    plan = build_plan(req(thinking={"type": "enabled", "budget_tokens": 2000}, output_config={"effort": "high"}))
    assert plan.env["MAX_THINKING_TOKENS"] == "2000"
    assert flag(plan, "--effort") == "high"
    assert "--thinking-display" not in plan.cli_flags and not plan.warnings

    adaptive = build_plan(req(thinking={"type": "adaptive"}))
    assert "MAX_THINKING_TOKENS" not in adaptive.env


def test_thinking_display_is_undocumented_and_flagged():
    plan = build_plan(req(thinking={"type": "adaptive", "display": "summarized"}))
    assert flag(plan, "--thinking-display") == "summarized"
    assert plan.warnings == ["undocumented-cli-flag:--thinking-display"]
    with pytest.raises(AdapterError, match="undocumented"):
        build_plan(req(thinking={"type": "adaptive", "display": "summarized"}), allow_undocumented=False)


def test_disabling_thinking_on_always_thinking_models_warns():
    plan = build_plan(req(model="claude-opus-5-5", thinking={"type": "disabled"}))
    assert "thinking-may-not-disable-on-this-model" in plan.warnings


def test_structured_output_schema():
    plan = build_plan(req(output_config={"format": {"type": "json_schema", "schema": {"type": "object"}}}))
    assert plan.json_schema == {"type": "object"}


@pytest.mark.parametrize("bad", [
    {"max_tokens": None}, {"max_tokens": 0}, {"model": ""},
    {"thinking": {"type": "sometimes"}}, {"output_config": {"effort": "extreme"}},
    {"stop_sequences": [""]}, {"mcp_servers": [{"url": "x"}]},
])
def test_invalid_params(bad):
    with pytest.raises(AdapterError):
        build_plan(req(**bad))
