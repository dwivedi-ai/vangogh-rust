"""A streamed tool announcement cannot authorize a design operation."""

import base64
import json
import os
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from claude_adapter.events import MessageAccumulator
from claude_adapter.server import create_app
from test_server import BODY, WEATHER, make_env


@pytest.fixture
def native(tmp_path, monkeypatch):
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    env = make_env(tmp_path, monkeypatch, api_key="secret", tool_result_timeout=10)
    project = tmp_path / "checkout"
    project.mkdir()
    (tmp_path / "home/.claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    env.headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(project)).decode(),
                   "x-claude-adapter-tag": "one"}
    with TestClient(create_app(env.settings)) as client:
        env.client = client
        yield env


def test_undeclared_native_dialog_stops_the_process_without_fabricating_a_decision(native, tmp_path):
    native.scenario("unhandled_dialog")
    response = native.client.post("/v1/messages", headers={**native.headers, "x-claude-adapter-interactive": "1"},
                                  json={**BODY, "stream": True})
    assert response.status_code == 409 and "without answering" in response.text
    assert "PRIVATE" not in response.text and "claude_adapter_native" not in response.text
    assert not (tmp_path / "home/dialog.answered").exists()
    with pytest.raises(ProcessLookupError):
        os.kill(int((tmp_path / "home/dialog.pid").read_text()), 0)


def test_cli_denial_never_dispatches_a_client_operation(native):
    native.scenario("denied_design")
    response = native.client.post("/v1/messages", headers=native.headers, json={**BODY, "tools": [WEATHER], "stream": True})
    assert response.status_code == 200, response.text
    assert "PRIVATE" not in response.text and "Blocked by native policy" in response.text
    events = [json.loads(line[6:]) for line in response.text.splitlines() if line.startswith("data: ")]
    assert {"type": "claude_adapter_native", "name": "get_weather", "ok": False} in events
    assert not any(e.get("content_block", {}).get("type") == "tool_use" for e in events)
    assert native.client.get("/v1/adapter/status", headers=native.headers).json()["waiting_tool_calls"] == 0


@pytest.mark.parametrize("host_failed", [True, False])
def test_echoed_design_failure_is_counted_once_but_native_post_call_failure_is_visible(native, host_failed):
    native.scenario("design_error")
    body = {**BODY, "tools": [{"name": "run_command", "input_schema": {"type": "object"}}], "stream": True}
    first = streamed(native.client.post("/v1/messages", headers=native.headers, json=body))
    assert first["content"] == [
        {"type": "tool_use", "name": "run_command", "id": "edit", "input": {"command": "node_ungroup"}}]
    answer = {"type": "tool_result", "tool_use_id": "edit", "content": "PRIVATE", "is_error": host_failed}
    messages = [*BODY["messages"], first, {"role": "user", "content": [answer]}]
    response = native.client.post("/v1/messages", headers=native.headers, json={**body, "messages": messages})
    assert streamed(response)["content"] == [{"type": "text", "text": "Revising"}]
    assert "PRIVATE" not in response.text
    events = [json.loads(line[6:]) for line in response.text.splitlines() if line.startswith("data: ")]
    effects = [e for e in events if e["type"] == "claude_adapter_native"]
    assert effects == ([] if host_failed else [{"type": "claude_adapter_native", "name": "run_command", "ok": False}])


def test_catalog_and_project_share_model_defaults_but_an_explicit_effort_wins(native, tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_DEFAULT_SONNET_MODEL", "sonnet-pinned")
    monkeypatch.setenv("CLAUDE_CODE_SUBAGENT_MODEL", "haiku")
    monkeypatch.setenv("CLAUDE_CODE_EFFORT_LEVEL", "high")
    monkeypatch.setenv("ANTHROPIC_BASE_URL", "http://127.0.0.1:9")
    wrapper = Path(native.settings.claude_bin)
    trace = """
if [ "$1" = -p ]; then
  echo "$ANTHROPIC_DEFAULT_SONNET_MODEL|$CLAUDE_CODE_SUBAGENT_MODEL|$CLAUDE_CODE_EFFORT_LEVEL|$ANTHROPIC_BASE_URL" >> "$HOME/models"
fi
"""
    wrapper.write_text(wrapper.read_text().replace("exec ", trace + "exec "))
    native.scenario("text")
    body = {**BODY, "model": "sonnet"}
    assert native.client.get("/v1/adapter/status", headers=native.headers).is_success
    assert native.client.post("/v1/messages", headers=native.headers, json=body).is_success
    explicit = {**body, "output_config": {"effort": "low"}}
    assert native.client.post("/v1/messages", headers=native.headers, json=explicit).is_success
    assert native.client.post("/v1/messages", headers={"x-api-key": "secret"}, json=body).is_success
    assert (tmp_path / "home/models").read_text().splitlines() == [
        "sonnet-pinned|haiku|high|",  # SDK catalog
        "sonnet-pinned|haiku|high|",  # project default
        "sonnet-pinned|haiku||",      # explicit --effort low
        "|||",                        # standalone
    ]


def test_only_trusted_turns_get_native_shell_and_explicit_mcp_env(native, tmp_path, monkeypatch):
    for key, value in {
        "ANTHROPIC_MODEL": "opus", "ANTHROPIC_DEFAULT_MODEL": "sonnet",
        "CLAUDE_CODE_SHELL": "/bin/bash", "CLAUDE_CODE_SHELL_PREFIX": "/opt/audit",
        "CLAUDE_CODE_SUBPROCESS_ENV_SCRUB": "1", "MCP_TIMEOUT": "9100",
        "CLAUDE_ADAPTER_MCP_ENV": "DESIGN_MCP_URL", "DESIGN_MCP_URL": "fixture", "OTHER": "private",
    }.items():
        monkeypatch.setenv(key, value)
    wrapper = Path(native.settings.claude_bin)
    trace = """
echo "$1|$ANTHROPIC_MODEL|$ANTHROPIC_DEFAULT_MODEL|$CLAUDE_CODE_SUBPROCESS_ENV_SCRUB|$CLAUDE_CODE_SHELL|$CLAUDE_CODE_SHELL_PREFIX|$MCP_TIMEOUT|$DESIGN_MCP_URL|$OTHER" >> "$HOME/check-env"
"""
    wrapper.write_text(wrapper.read_text().replace("exec ", trace + "exec "))
    native.scenario("text")
    assert native.client.get("/v1/adapter/status", headers=native.headers).is_success
    assert native.client.post("/v1/messages", headers=native.headers, json=BODY).is_success
    assert native.client.post("/v1/messages", headers={"x-api-key": "secret"}, json=BODY).is_success
    lines = (tmp_path / "home/check-env").read_text().splitlines()
    project = "-p|opus|sonnet|1|/bin/bash|/opt/audit|9100|fixture|"
    assert lines.count(project) == 1 and "-p|opus|sonnet|1|||||" in lines
    assert all(line == project or line.endswith("|1|||||") for line in lines)


@pytest.mark.parametrize("key", ["CLAUDE_ADAPTER_API_KEY", "ANTHROPIC_BASE_URL", "LD_PRELOAD", "NODE_OPTIONS",
                                 "PATH", "VANGOGH_SECRET", "CODEX_API_KEY", "OPAQUE_KEY", "BAD=VALUE"])
def test_mcp_env_cannot_override_process_or_provider_settings(native, monkeypatch, key):
    monkeypatch.setenv("CLAUDE_ADAPTER_MCP_ENV", key)
    monkeypatch.setenv("OPAQUE_KEY", "sk-ant-oat01-private")
    result = native.client.post("/v1/messages", headers=native.headers, json=BODY)
    assert result.status_code == 400 and "CLAUDE_ADAPTER_MCP_ENV" in result.text
    assert "private" not in result.text and not native.calls()


def test_concurrent_clis_can_reuse_a_tool_id_without_mixing_results(native):
    native.scenario("tool_round_trip")
    headers = [native.headers, {**native.headers, "x-claude-adapter-tag": "two"}]
    body = {**BODY, "tools": [WEATHER]}
    pending = []
    for h in headers:
        first = native.client.post("/v1/messages", headers=h, json=body)
        assert first.status_code == 200, first.text
        msg = first.json()
        assert msg["stop_reason"] == "tool_use"
        assert msg["content"] == [{"type": "text", "text": "Checking."},
                                  {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {"city": "Paris"}}]
        pending.append(first)

    for h, first in zip(headers[::-1], pending[::-1]):
        value = h["x-claude-adapter-tag"]
        messages = [*BODY["messages"], {"role": "assistant", "content": first.json()["content"]},
                    {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": value}]}]
        second = native.client.post("/v1/messages", headers=h, json={**body, "messages": messages})
        assert second.status_code == 200, second.text
        assert second.headers["x-claude-adapter-session-id"] == first.headers["x-claude-adapter-session-id"]
        assert second.json()["content"] == [{"type": "text", "text": f"Result was: {value} error=False"}]
        assert native.client.post("/v1/messages", headers=h, json={**body, "messages": messages}).status_code == 409


def streamed(response):
    assert response.status_code == 200, response.text
    acc = MessageAccumulator()
    for line in response.text.splitlines():
        if line.startswith("data: "):
            acc.feed(json.loads(line[6:]))
    return acc.message


DESIGN = {**BODY, "stream": True, "tools": [{"name": "finish", "input_schema": {"type": "object"}}]}


@pytest.mark.parametrize("scenario", ["ok", "refused", "no_pre", "no_post", "no_receipt", "failed", "extra"])
def test_only_verified_finish_ends_an_interactive_design_turn(native, scenario):
    native.scenario("finish_" + scenario)
    headers = {**native.headers, "x-claude-adapter-interactive": "1"}
    assert native.client.get("/v1/adapter/status", headers=headers).json()["finish_receipt"]
    first = native.client.post("/v1/messages", headers=headers, json=DESIGN)
    if scenario == "no_pre":
        assert first.status_code == 502 or "event: error" in first.text
        assert "design hook" in first.text
        return
    tool = streamed(first)
    assert tool["content"] == [{"type": "tool_use", "name": "finish", "id": "done", "input": {}}]
    answer = {"type": "tool_result", "tool_use_id": "done", "content": "Host decision", "is_error": scenario == "refused"}
    messages = [*BODY["messages"], tool, {"role": "user", "content": [answer]}]
    second = native.client.post("/v1/messages", headers=native.headers, json={**DESIGN, "messages": messages})
    status = native.client.get("/v1/adapter/status", headers=headers).json()
    assert status["waiting_tool_calls"] == 0
    assert len(native.calls()) == 1
    if scenario in ("ok", "refused"):
        receipt = streamed(second)
        assert receipt["stop_reason"] == "end_turn" and status["adapter_sessions"] == 1
        assert second.headers["x-claude-adapter-session-id"] == first.headers["x-claude-adapter-session-id"]
        if scenario == "ok":
            assert receipt["content"] == [] and receipt["usage"]["output_tokens"] == 0
        else:
            assert receipt["content"] == [{"type": "text", "text": "Revising"}]
            assert "claude_adapter_native" not in second.text
    else:
        assert second.status_code == 502 and status["adapter_sessions"] == 0
        assert "Unexpected reply" not in second.text and "finish" in second.text


def test_old_cli_cannot_start_a_native_design_without_hooks(native):
    (Path.home() / "old-cli").touch()
    native.scenario("finish_ok")
    headers = {**native.headers, "x-claude-adapter-interactive": "1"}
    assert not native.client.get("/v1/adapter/status", headers=headers).json()["finish_receipt"]
    first = native.client.post("/v1/messages", headers=headers, json=DESIGN)
    assert first.status_code == 502 and "Update" in first.text
    assert not native.calls()


def test_background_delegation_waits_for_child_and_parent_resume(native):
    native.scenario("background")
    headers = {**native.headers, "x-claude-adapter-interactive": "1"}
    body = {**BODY, "stream": True, "tools": [WEATHER]}
    tool = streamed(native.client.post("/v1/messages", headers=headers, json=body))
    assert tool["stop_reason"] == "tool_use"
    assert tool["content"] == [{"type": "text", "text": "Working"},
                               {"type": "tool_use", "name": "get_weather", "id": "child", "input": {"city": "Paris"}}]
    answer = {"type": "tool_result", "tool_use_id": "child", "content": "sunny"}
    messages = [*BODY["messages"], tool, {"role": "user", "content": [answer]}]
    second = native.client.post("/v1/messages", headers=headers, json={**body, "messages": messages})
    assert "PRIVATE" not in second.text
    assert streamed(second)["content"] == [{"type": "text", "text": "Finished"}]


def test_denied_research_is_never_evidence(native):
    native.scenario("denied_web")
    headers = {**native.headers, "x-claude-adapter-builtin-tools": "WebSearch,WebFetch"}
    reply = native.client.post("/v1/messages", headers=headers, json={**BODY, "stream": True})
    assert streamed(reply)["content"] == [{"type": "text", "text": "Declined"}]
    assert "PRIVATE" not in reply.text
    events = [json.loads(line[6:]) for line in reply.text.splitlines() if line.startswith("data: ")]
    for name in ("WebSearch", "WebFetch"):
        assert {"type": "claude_adapter_native", "name": name, "ok": False} in events


@pytest.mark.parametrize("scenario", ["no_result", "failed_result"])
def test_failure_after_last_token_never_persists_a_success(native, scenario):
    native.scenario(scenario)
    r = native.client.post("/v1/messages", headers=native.headers, json={**BODY, "stream": True})
    assert "Tentative" in r.text and "PRIVATE" not in r.text
    assert "event: error" in r.text and "event: message_stop" not in r.text
    assert native.client.get("/v1/adapter/status", headers=native.headers).json()["adapter_sessions"] == 0
