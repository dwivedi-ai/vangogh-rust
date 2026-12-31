"""HTTP-level tests with a fake ``claude`` binary (no network, no quota)."""

import json
import stat
import sys
import time
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from claude_adapter.config import Settings
from claude_adapter.server import create_app

FAKE = Path(__file__).with_name("fake_claude.py")
WEATHER = {"name": "get_weather", "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}}}


def until(check) -> None:
    """Wait for ``check``; the limit only ends a hang."""
    deadline = time.monotonic() + 60
    while not check():
        assert time.monotonic() < deadline, "timed out"
        time.sleep(0.02)


def make_env(tmp_path, monkeypatch, **overrides):
    monkeypatch.setenv("CLAUDE_ADAPTER_PROVIDER", "anthropic")
    monkeypatch.setenv("ANTHROPIC_API_KEY", "fake-test-key")
    home = tmp_path / "home"
    home.mkdir(exist_ok=True)
    monkeypatch.setenv("HOME", str(home))
    wrapper = tmp_path / "claude"
    wrapper.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{FAKE}" "$@"\n')
    wrapper.chmod(wrapper.stat().st_mode | stat.S_IEXEC)
    settings = Settings(claude_bin=str(wrapper), data_dir=tmp_path / "data", request_timeout=60, **overrides)

    class Env:
        def scenario(self, name):
            (home / "scenario.json").write_text(json.dumps({"name": name}))

        def rate(self, info):
            (home / "rate.json").write_text(json.dumps(info))

        def model_usage(self, usage):
            (home / "model_usage.json").write_text(json.dumps(usage))

        def calls(self):
            path = home / "calls.jsonl"
            return [json.loads(l) for l in path.read_text().splitlines()] if path.exists() else []

    e = Env()
    e.settings = settings
    return e


@pytest.fixture
def env(tmp_path, monkeypatch):
    e = make_env(tmp_path, monkeypatch)
    with TestClient(create_app(e.settings)) as client:
        e.client = client
        yield e


BODY = {"model": "claude-test", "max_tokens": 50, "messages": [{"role": "user", "content": "hi"}]}


def arg(call, name):
    return call["args"][call["args"].index(name) + 1] if name in call["args"] else None


def test_new_conversation(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json=BODY)
    assert r.status_code == 200, r.text
    assert r.json()["content"] == [{"type": "text", "text": "Hello world"}]
    assert r.headers["x-claude-adapter-backend"] == "claude-code/9.9.9"
    assert r.headers["x-claude-adapter-session-id"]
    call = env.calls()[0]
    assert arg(call, "--tools") == "" and arg(call, "--system-prompt-snapshot") == "off"
    assert "--resume" not in call["args"] and "--session-id" not in call["args"]
    assert "--thinking" not in call["args"] and call["env"]["MAX_THINKING_TOKENS"] == "0"
    assert json.loads(call["stdin"]) == {"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "hi"}]}}


def test_streaming_sse(env):
    env.scenario("text")
    with env.client.stream("POST", "/v1/messages", json={**BODY, "stream": True}) as r:
        assert r.headers["content-type"].startswith("text/event-stream")
        assert r.headers["x-claude-adapter-session-id"]
        raw = "".join(r.iter_text())
    names = [line.split(": ", 1)[1] for line in raw.splitlines() if line.startswith("event: ")]
    assert names == ["message_start", "content_block_start", "content_block_delta", "content_block_delta",
                     "content_block_stop", "message_delta", "message_stop"]


def test_continuation_resumes_and_forks_the_cli_session(env):
    env.scenario("text")
    first = env.client.post("/v1/messages", json=BODY)
    session = first.headers["x-claude-adapter-session-id"]
    history = [{"role": "user", "content": "hi"}, {"role": "assistant", "content": first.json()["content"]}]
    second = env.client.post("/v1/messages", json={**BODY, "messages": history + [{"role": "user", "content": "more"}]})
    assert second.status_code == 200, second.text
    call = env.calls()[1]
    assert arg(call, "--resume") == session and "--fork-session" in call["args"]
    assert json.loads(call["stdin"])["message"]["content"] == [{"type": "text", "text": "more"}]  # only the new turn
    assert second.headers["x-claude-adapter-session-id"] != session  # forked


def test_history_not_produced_by_adapter_is_rejected(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json={**BODY, "messages": [
        {"role": "user", "content": "hi"}, {"role": "assistant", "content": "made up"}, {"role": "user", "content": "?"}]})
    assert r.status_code == 400
    assert "not produced by this claude-adapter" in r.json()["error"]["message"]
    assert env.calls() == []  # nothing was sent to the CLI


def test_explicit_session_header(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json={**BODY, "system": "new rules"}, headers={"x-claude-adapter-session": "abc-123"})
    assert r.status_code == 200
    call = env.calls()[0]
    assert arg(call, "--resume") == "abc-123" and "--fork-session" in call["args"]
    assert "foreign-session-system-prompt-replaced" in r.headers["x-claude-adapter-warning"]

    env.client.post("/v1/messages", json=BODY, headers={"x-claude-adapter-session": "abc-123"})
    assert "--system-prompt" not in env.calls()[1]["args"]  # keeps the session's own system prompt

    r = env.client.post("/v1/messages", json={**BODY, "messages": [{"role": "user", "content": "a"}, {"role": "assistant", "content": "b"},
                                                                    {"role": "user", "content": "c"}]},
                        headers={"x-claude-adapter-session": "abc-123"})
    assert r.status_code == 400 and "only the new user turn" in r.json()["error"]["message"]


def test_missing_session_is_404(env):
    r = env.client.post("/v1/messages", json=BODY, headers={"x-claude-adapter-session": "missing-session"})
    assert r.status_code == 404


@pytest.mark.parametrize("scenario", ["tool_round_trip", "tool_round_trip_no_meta", "large_tool_round_trip"])
def test_tool_round_trip_continues_the_same_cli_process(env, scenario):
    env.scenario(scenario)
    body = {**BODY, "tools": [WEATHER]}
    first = env.client.post("/v1/messages", json=body).json()
    assert first["stop_reason"] == "tool_use"
    assert first["content"][1] == {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {"city": "P" * 70000 if scenario == "large_tool_round_trip" else "Paris"}}
    assert env.client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 1

    messages = BODY["messages"] + [
        {"role": "assistant", "content": first["content"]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "14C, light rain"}]},
    ]
    second = env.client.post("/v1/messages", json={**body, "messages": messages})
    assert second.status_code == 200, second.text
    assert second.json()["content"][0]["text"] == "Result was: 14C, light rain error=False"
    assert len(env.calls()) == 1  # no second CLI process
    assert env.client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 0

    # The finished conversation is recorded, so it can be continued.
    env.scenario("text")
    history = messages + [{"role": "assistant", "content": second.json()["content"]}]
    third = env.client.post("/v1/messages", json={**body, "messages": history + [{"role": "user", "content": "thanks"}]})
    assert third.status_code == 200 and "--resume" in env.calls()[1]["args"]


def test_a_picture_is_sent_once(env):
    """The waiting CLI has the pictures of earlier tool results, so the next request may leave them out."""
    env.scenario("two_tools")
    body = {**BODY, "tools": [WEATHER]}
    first = env.client.post("/v1/messages", json=body).json()
    picture = {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "cGl4ZWxz"}}
    text = {"type": "text", "text": "14C"}

    def answer(tool_id, *content):
        return {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": list(content)}]}

    call = {"role": "assistant", "content": first["content"]}
    second = env.client.post("/v1/messages", json={**body, "messages": BODY["messages"] + [call, answer("toolu_1", text, picture)]})
    assert second.status_code == 200, second.text
    earlier = BODY["messages"] + [call, answer("toolu_1", text), {"role": "assistant", "content": second.json()["content"]}]
    third = env.client.post("/v1/messages", json={**body, "messages": earlier + [answer("toolu_2", text)]})
    assert third.status_code == 200, third.text
    assert third.json()["content"][0]["text"] == "Pictures: 1, 0"
    assert len(env.calls()) == 1  # no second CLI process

    # A later turn resumes the saved session from the same shortened conversation.
    env.scenario("text")
    history = earlier + [answer("toolu_2", text), {"role": "assistant", "content": third.json()["content"]}]
    again = env.client.post("/v1/messages", json={**body, "messages": history + [{"role": "user", "content": "thanks"}]})
    assert again.status_code == 200 and "--resume" in env.calls()[1]["args"], again.text


def test_a_silent_cli_is_not_a_broken_connection(env, monkeypatch):
    """Claude Code says nothing while the model thinks. The client hears that it still works."""
    monkeypatch.setattr("claude_adapter.runner.PING_SECONDS", 0.05)
    env.scenario("silent")
    with env.client.stream("POST", "/v1/messages", json={**BODY, "stream": True}) as r:
        names = [line.split(": ", 1)[1] for line in "".join(r.iter_text()).splitlines() if line.startswith("event: ")]
    assert names.count("ping") >= 2
    assert [n for n in names if n != "ping"][0] == "message_start" and names[-1] == "message_stop"
    reply = env.client.post("/v1/messages", json=BODY)
    assert reply.status_code == 200 and reply.json()["content"] == [{"type": "text", "text": "Thought about it."}]


def test_tool_result_without_waiting_call_is_409(env):
    messages = BODY["messages"] + [
        {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_9", "name": "get_weather", "input": {}}]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_9", "content": "x"}]},
    ]
    r = env.client.post("/v1/messages", json={**BODY, "tools": [WEATHER], "messages": messages})
    assert r.status_code == 409 and "within" in r.json()["error"]["message"]


def test_waiting_tool_call_expires(tmp_path, monkeypatch):
    e = make_env(tmp_path, monkeypatch, tool_result_timeout=2)
    with TestClient(create_app(e.settings)) as client:
        e.scenario("tool_round_trip")
        first = client.post("/v1/messages", json={**BODY, "tools": [WEATHER]}).json()
        until(lambda: client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 0)
        messages = BODY["messages"] + [
            {"role": "assistant", "content": first["content"]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "late"}]},
        ]
        assert client.post("/v1/messages", json={**BODY, "tools": [WEATHER], "messages": messages}).status_code == 409


def test_max_tokens_stops_the_cli_and_warns_on_continuation(env):
    env.scenario("max_tokens_autocontinue")
    msg = env.client.post("/v1/messages", json=BODY).json()
    assert msg["content"][0]["text"] == "Rivers are" and msg["stop_reason"] == "max_tokens"
    env.scenario("text")
    history = BODY["messages"] + [{"role": "assistant", "content": msg["content"]}]
    r = env.client.post("/v1/messages", json={**BODY, "messages": history + [{"role": "user", "content": "go on"}]})
    assert r.status_code == 200 and "previous-turn-diverged" in r.headers["x-claude-adapter-warning"]


def test_stop_sequences(env):
    env.scenario("stop_sequence")
    r = env.client.post("/v1/messages", json={**BODY, "stop_sequences": ["END"]})
    msg = r.json()
    assert msg["content"][0]["text"] == "1\n2\n3\n4\n"
    assert msg["stop_sequence"] == "END"
    assert r.headers["x-claude-adapter-emulated"] == "stop_sequences"


def test_structured_output(env):
    env.scenario("structured")
    body = {**BODY, "output_config": {"format": {"type": "json_schema", "schema": {"type": "object"}}}}
    msg = env.client.post("/v1/messages", json=body).json()
    assert json.loads(msg["content"][0]["text"]) == {"name": "Jo", "age": 4}
    assert msg["usage"]["output_tokens"] == 9


def test_error_mapping(env):
    env.scenario("model_not_found")
    r = env.client.post("/v1/messages", json=BODY)
    assert r.status_code == 404 and r.json()["error"]["type"] == "not_found_error"
    r = env.client.post("/v1/messages", json={**BODY, "stream": True})
    assert r.status_code == 404  # errors before the first event are plain HTTP errors


def test_cli_without_model_call_is_an_error(env):
    env.scenario("slash_command")
    assert env.client.post("/v1/messages", json=BODY).status_code == 500


def test_guard_stops_after_rate_limit_rejection(env, monkeypatch):
    env.scenario("text")
    reset = int(time.time()) + 3600
    env.rate({"status": "rejected", "rateLimitType": "five_hour", "resetsAt": reset})
    env.client.post("/v1/messages", json=BODY)
    r = env.client.post("/v1/messages", json=BODY)
    assert r.status_code == 429 and r.json()["error"]["type"] == "rate_limit_error"
    assert int(r.headers["retry-after"]) > 3000
    assert len(env.calls()) == 1  # the second request never reached the CLI
    status = env.client.get("/v1/adapter/status").json()
    blocked = status["usage"]["blocked"]
    assert blocked == r.json()["error"]["message"] and "5-hour" in blocked and "UTC" in blocked
    assert status["auth"]["programmatic"]
    monkeypatch.setattr(time, "time", lambda: reset)
    assert env.client.get("/v1/adapter/status").json()["usage"]["blocked"] is None
    env.rate({"status": "allowed"})
    assert env.client.post("/v1/messages", json=BODY).is_success


def test_rejection_during_preflight_stops_the_next_user_prompt(env, monkeypatch):
    from claude_adapter.runner import CliProcess

    env.scenario("text")
    runner = env.client.app.state.runner
    preflight = runner.discovery.preflight
    written = []

    async def blocked(*args):
        result = await preflight(*args)
        runner.guard.observe({"status": "rejected"})
        return result

    async def observe_write(_, payload):
        written.append(payload)
        pytest.fail("A prompt was sent after a concurrent rejection")

    monkeypatch.setattr(runner.discovery, "preflight", blocked)
    monkeypatch.setattr(CliProcess, "_write", observe_write)
    assert env.client.post("/v1/messages", json=BODY).status_code == 429
    assert not written and not runner.turns


def test_guard_stops_on_overage(env):
    env.scenario("text")
    env.rate({"status": "allowed", "isUsingOverage": True})
    env.client.post("/v1/messages", json=BODY)
    r = env.client.post("/v1/messages", json=BODY)
    assert r.status_code == 429 and "extra usage" in r.json()["error"]["message"]
    assert env.client.get("/v1/adapter/status").json()["usage"]["blocked"] == r.json()["error"]["message"]


def test_rejected_tool_continuation_closes_the_waiting_process(env):
    env.scenario("tool_round_trip")
    env.rate({"status": "rejected", "resetsAt": time.time() + 3600})
    body = {**BODY, "tools": [WEATHER]}
    first = env.client.post("/v1/messages", json=body).json()
    assert env.client.app.state.runner.waiting_tool_calls == 1
    messages = BODY["messages"] + [
        {"role": "assistant", "content": first["content"]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "rain"}]},
    ]
    assert env.client.post("/v1/messages", json={**body, "messages": messages}).status_code == 429
    assert env.client.app.state.runner.waiting_tool_calls == 0
    assert len(env.calls()) == 1


def test_usage_warning_header(env):
    env.scenario("text")
    env.rate({"status": "allowed", "unifiedWindows": {"five_hour": {"utilization": 0.91}}})
    env.client.post("/v1/messages", json=BODY)
    r = env.client.post("/v1/messages", json=BODY)
    assert "usage-five_hour-91pct" in r.headers["x-claude-adapter-warning"]


def test_ignored_and_undocumented_headers(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json={**BODY, "temperature": 0.5, "thinking": {"type": "adaptive", "display": "summarized"}})
    assert r.headers["x-claude-adapter-ignored"] == "temperature"
    assert r.headers["x-claude-adapter-warning"] == "undocumented-cli-flag:--thinking-display"


def test_count_tokens(env):
    env.scenario("text")
    r = env.client.post("/v1/messages/count_tokens", json={"model": "claude-test", "messages": [{"role": "user", "content": "hi"}]})
    assert r.json() == {"input_tokens": 10}


def test_adapter_sessions_listing(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json=BODY)
    data = env.client.get("/v1/adapter/sessions").json()["data"]
    assert data[0]["session_id"] == r.headers["x-claude-adapter-session-id"] and data[0]["produced_by_adapter"]
    assert env.client.get("/v1/adapter/sessions?scope=bogus").status_code == 400


def test_models_and_status(env, monkeypatch):
    models = env.client.get("/v1/models").json()
    assert any(m["id"] == "claude-sonnet-5" for m in models["data"])
    status = env.client.get("/v1/adapter/status").json()
    assert set(status["model_choices"]) == {"sonnet", "opus", "haiku"}
    assert status["installed"] and status["claude_code_version"] == "9.9.9"
    assert status["model_source"] == "claude_code" and status["model_message"] is None
    assert status["model_efforts"] == {"sonnet": ["low", "high"], "opus": ["high", "max"], "haiku": []}
    assert "PRIVATE" not in json.dumps(status)
    assert not env.calls()
    monkeypatch.setenv("CLAUDE_ADAPTER_MODELS", "studio=Studio,fast")
    assert env.client.get("/v1/adapter/status").json()["model_choices"] == {"studio": "Studio", "fast": "fast"}
    assert status["auth"]["programmatic"] and status["auth"]["authMethod"] == "api_key"
    assert "--thinking-display" in status["capabilities"]["undocumented_cli_behaviour_used"]


def test_api_key_required_when_configured(tmp_path):
    settings = Settings(claude_bin="/bin/false", data_dir=tmp_path, api_key="secret")
    with TestClient(create_app(settings)) as client:
        assert client.get("/v1/models").status_code == 401
        assert client.get("/v1/models", headers={"x-api-key": "secret"}).status_code == 200
        assert client.get("/health").status_code == 200


# -- correlation tags (x-claude-adapter-tag) ---------------------------------------------------

def test_tag_is_stored_listed_and_echoed(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json=BODY, headers={"x-claude-adapter-tag": "vangogh-run:01ABC"})
    assert r.status_code == 200 and r.headers["x-claude-adapter-tag"] == "vangogh-run:01ABC"
    session = r.headers["x-claude-adapter-session-id"]
    untagged = env.client.post("/v1/messages", json={**BODY, "messages": [{"role": "user", "content": "other"}]})
    assert "x-claude-adapter-tag" not in untagged.headers
    data = {s["session_id"]: s for s in env.client.get("/v1/adapter/sessions").json()["data"]}
    assert data[session]["tag"] == "vangogh-run:01ABC"
    assert data[untagged.headers["x-claude-adapter-session-id"]]["tag"] is None


def test_tag_follows_a_tool_round_trip(env):
    env.scenario("tool_round_trip")
    body = {**BODY, "tools": [WEATHER]}
    first = env.client.post("/v1/messages", json=body, headers={"x-claude-adapter-tag": "run-7"}).json()
    messages = BODY["messages"] + [
        {"role": "assistant", "content": first["content"]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "sunny"}]},
    ]
    # The tool-result request carries no tag: the session is still recorded under the run's tag.
    second = env.client.post("/v1/messages", json={**body, "messages": messages})
    assert second.status_code == 200, second.text
    data = env.client.get("/v1/adapter/sessions").json()["data"]
    assert data[0]["session_id"] == second.headers["x-claude-adapter-session-id"] and data[0]["tag"] == "run-7"


@pytest.mark.parametrize("tag", ["x" * 201, "café".encode(), "tab\there"])
def test_invalid_tag_is_rejected(env, tag):
    env.scenario("text")
    r = env.client.post("/v1/messages", json=BODY, headers={"x-claude-adapter-tag": tag})
    assert r.status_code == 400 and "x-claude-adapter-tag" in r.json()["error"]["message"]
    assert env.calls() == []  # nothing was sent to the CLI


def test_longest_tag_is_accepted(env):
    env.scenario("text")
    tag = "~ " + "a" * 198
    r = env.client.post("/v1/messages", json=BODY, headers={"x-claude-adapter-tag": tag})
    assert r.status_code == 200 and r.headers["x-claude-adapter-tag"] == tag


# -- usage numbers (x-claude-adapter-usage) ------------------------------------------------------

def test_usage_header_reports_the_latest_windows(env):
    env.scenario("text")
    r = env.client.post("/v1/messages", json=BODY)
    assert "x-claude-adapter-usage" not in r.headers  # the CLI reported no windows yet
    soon = time.time() + 3600
    env.rate({"status": "allowed", "unifiedWindows": {
        "five_hour": {"utilization": 0.4213, "resetsAt": soon}, "seven_day": {"utilization": 0.18, "resetsAt": soon},
        "past_window": {"utilization": 0.99, "resetsAt": time.time() - 10}, "bad window!": {"utilization": 0.5}}})
    r = env.client.post("/v1/messages", json=BODY)  # reported by this very request's CLI process
    assert r.headers["x-claude-adapter-usage"] == "five_hour=0.42;seven_day=0.18"
    with env.client.stream("POST", "/v1/messages", json={**BODY, "stream": True}) as s:
        assert s.headers["x-claude-adapter-usage"] == "five_hour=0.42;seven_day=0.18"
    assert env.client.get("/v1/models").headers["x-claude-adapter-usage"] == "five_hour=0.42;seven_day=0.18"
    windows = env.client.get("/v1/adapter/status").json()["usage"]["windows"]
    assert windows == {"five_hour": 0.4213, "seven_day": 0.18}

    # A later report updates the numbers; windows it leaves out keep their last value.
    env.rate({"status": "allowed", "unifiedWindows": {"five_hour": {"utilization": 0.5}}})
    r = env.client.post("/v1/messages", json=BODY)
    assert r.headers["x-claude-adapter-usage"] == "five_hour=0.50;seven_day=0.18"


# -- usage warnings that name their limit, model limits -------------------------------------------

def test_approaching_a_limit_names_the_limit(env):
    env.scenario("text")
    resets = int(time.time()) + 3 * 86400
    # As Claude Code 2.1.295 reports it: the warning is about the 7-day limit, at 27 %.
    env.rate({"status": "allowed_warning", "resetsAt": resets, "rateLimitType": "seven_day", "utilization": 0.27,
              "isUsingOverage": False, "unifiedWindows": {"five_hour": {"utilization": 0.03, "resetsAt": resets - 86400},
                                                          "seven_day": {"utilization": 0.27, "resetsAt": resets}}})
    env.client.post("/v1/messages", json=BODY)
    r = env.client.post("/v1/messages", json=BODY)
    assert r.headers["x-claude-adapter-warning"] == "usage-limit-approaching-seven_day"
    usage = env.client.get("/v1/adapter/status").json()["usage"]
    assert usage["limit_warning"] == {"rate_limit_type": "seven_day", "utilization": 0.27, "resets_at": resets}
    assert usage["warnings"] == ["usage-limit-approaching-seven_day"]


def test_approaching_a_limit_without_a_type_names_nothing(env):
    env.scenario("text")
    env.rate({"status": "allowed_warning"})
    env.client.post("/v1/messages", json=BODY)
    usage = env.client.get("/v1/adapter/status").json()["usage"]
    assert usage["warnings"] == ["usage-limit-approaching"] and usage["limit_warning"] is None
    # A warning about a limit that has reset since is over.
    env.rate({"status": "allowed_warning", "rateLimitType": "five_hour", "resetsAt": time.time() - 5})
    env.client.post("/v1/messages", json=BODY)
    assert env.client.get("/v1/adapter/status").json()["usage"]["limit_warning"] is None


# modelUsage as Claude Code 2.1.295 reports it in its result line.
MODEL_USAGE = {"claude-haiku-5-5": {
    "inputTokens": 2, "outputTokens": 4, "cacheReadInputTokens": 535, "cacheCreationInputTokens": 4019,
    "webSearchRequests": 0, "costUSD": 0.0008, "contextWindow": 1000000, "maxOutputTokens": 128000,
    "thinkingTokens": 0, "canonicalModel": "claude-haiku-5-5", "provider": "firstParty", "costBasis": "list"}}


def test_request_respects_output_limit_reported_by_cli(env):
    env.scenario("text")
    env.model_usage(MODEL_USAGE)
    assert env.client.post("/v1/messages", json=BODY).status_code == 200
    request = {**BODY, "model": "claude-haiku-5-5", "max_tokens": 150_000}
    assert env.client.post("/v1/messages", json=request).status_code == 200
    assert env.calls()[-1]["env"]["CLAUDE_CODE_MAX_OUTPUT_TOKENS"] == "128000"


def test_models_list_the_limits_the_cli_reports(env):
    env.scenario("text")
    assert env.client.get("/v1/models/claude-haiku-5-5").status_code == 404  # nothing reported yet
    assert "max_input_tokens" not in env.client.get("/v1/models/claude-sonnet-5").json()
    env.model_usage(MODEL_USAGE)
    env.client.post("/v1/messages", json=BODY)
    model = env.client.get("/v1/models/claude-haiku-5-5").json()
    assert (model["id"], model["max_input_tokens"], model["max_tokens"]) == ("claude-haiku-5-5", 1000000, 128000)
    # Kept across restarts, in the adapter's data dir.
    saved = json.loads(env.settings.models_path.read_text())
    assert saved["models"]["claude-haiku-5-5"] == {"context_window": 1000000, "max_output_tokens": 128000}
    with TestClient(create_app(env.settings)) as again:
        assert again.get("/v1/models/claude-haiku-5-5").json()["max_input_tokens"] == 1000000
    # Junk values are never listed.
    env.model_usage({"claude-sonnet-5": {"contextWindow": "big", "maxOutputTokens": -1}})
    env.client.post("/v1/messages", json=BODY)
    assert "max_input_tokens" not in env.client.get("/v1/models/claude-sonnet-5").json()


def test_model_limits_follow_streamed_replies(env):
    env.scenario("text")
    env.model_usage({"claude-sonnet-5[1m]": {"contextWindow": 1000000, "maxOutputTokens": 64000,
                                             "canonicalModel": "claude-sonnet-5"}})
    with env.client.stream("POST", "/v1/messages", json={**BODY, "stream": True}) as s:
        s.read()
    # Under the model key and its canonical model.
    assert env.client.get("/v1/models/claude-sonnet-5").json()["max_input_tokens"] == 1000000
    assert env.client.get("/v1/models/claude-sonnet-5[1m]").json()["max_tokens"] == 64000


NOTE = {"name": "save_note", "input_schema": {"type": "object", "properties": {"title": {"type": "string"}}}}


def test_builtin_web_tools_only_on_request(env):
    # Without the header the CLI has no built-in tools at all.
    env.scenario("text")
    env.client.post("/v1/messages", json=BODY)
    call = env.calls()[0]
    assert arg(call, "--tools") == "" and "--allowedTools" not in call["args"]
    # Only the web tools can be turned on.
    r = env.client.post("/v1/messages", json=BODY, headers={"x-claude-adapter-builtin-tools": "WebSearch,Bash"})
    assert r.status_code == 400 and "only WebSearch, WebFetch" in r.json()["error"]["message"]
    assert len(env.calls()) == 1


def test_a_web_round_stays_inside_one_response(env):
    env.scenario("web_research")
    body = {**BODY, "tools": [NOTE]}
    headers = {"x-claude-adapter-builtin-tools": "WebFetch, WebSearch"}
    first = env.client.post("/v1/messages", json=body, headers=headers)
    assert first.status_code == 200, first.text
    call = env.calls()[0]
    assert arg(call, "--tools") == "WebFetch,WebSearch"
    assert arg(call, "--allowedTools") == "mcp__client,WebFetch,WebSearch"
    msg = first.json()
    assert msg["stop_reason"] == "tool_use"
    assert [b["type"] for b in msg["content"]] == ["text", "server_tool_use", "web_search_tool_result", "text", "tool_use"]
    assert msg["content"][1] == {"type": "server_tool_use", "id": "toolu_ws", "name": "web_search", "input": {"query": "line length"}}
    assert msg["content"][2] == {"type": "web_search_tool_result", "tool_use_id": "toolu_ws", "content": [
        {"type": "web_search_result", "url": "https://practicaltypography.com/line-length.html", "title": "Line length"}]}
    assert msg["content"][4]["name"] == "save_note"
    # Usage covers both of the CLI's model calls.
    assert msg["usage"]["input_tokens"] == 300 and msg["usage"]["output_tokens"] == 50
    # The client answers its tool; the history with the web blocks continues the same process.
    messages = BODY["messages"] + [
        {"role": "assistant", "content": msg["content"]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_n", "content": "R-001"}]},
    ]
    second = env.client.post("/v1/messages", json={**body, "messages": messages}, headers=headers)
    assert second.status_code == 200, second.text
    assert second.json()["content"][0]["text"] == "Saved: R-001"
    assert len(env.calls()) == 1


def test_a_web_round_streams_with_consistent_indexes(env):
    env.scenario("web_research")
    body = {**BODY, "tools": [NOTE], "stream": True}
    with env.client.stream("POST", "/v1/messages", json=body, headers={"x-claude-adapter-builtin-tools": "WebSearch"}) as r:
        raw = "".join(r.iter_text())
    events = [json.loads(line[6:]) for line in raw.splitlines() if line.startswith("data: ")]
    starts = [e["index"] for e in events if e["type"] == "content_block_start"]
    assert starts == [0, 1, 2, 3, 4]
    assert [e["type"] for e in events].count("message_start") == 1
    assert [e["type"] for e in events].count("message_stop") == 1


def test_a_web_use_beside_a_client_tool_reports_its_result_in_the_next_response(env):
    env.scenario("web_beside_tool")
    body = {**BODY, "tools": [NOTE]}
    headers = {"x-claude-adapter-builtin-tools": "WebSearch"}
    first = env.client.post("/v1/messages", json=body, headers=headers).json()
    assert [b["type"] for b in first["content"]] == ["server_tool_use", "tool_use"]
    assert first["stop_reason"] == "tool_use"
    messages = BODY["messages"] + [
        {"role": "assistant", "content": first["content"]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_n", "content": "R-001"}]},
    ]
    second = env.client.post("/v1/messages", json={**body, "messages": messages}, headers=headers)
    assert second.status_code == 200, second.text
    content = second.json()["content"]
    assert [b["type"] for b in content] == ["web_search_tool_result", "text"]
    assert content[0]["tool_use_id"] == "toolu_ws"
    assert content[0]["content"][0]["url"] == "https://practicaltypography.com/line-length.html"


def test_disabled_response_timeout_still_returns_a_reply(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch)
    env.settings.request_timeout = 0
    env.scenario("text")
    with TestClient(create_app(env.settings)) as c:
        response = c.post("/v1/messages", json=BODY)
        assert response.status_code == 200, response.text
        assert response.json()["stop_reason"] == "end_turn"

def test_payload_limit_applies_before_cli_start(env, monkeypatch):
    monkeypatch.setattr("claude_adapter.server.MAX_REQUEST_BYTES", 32)
    response = env.client.post("/v1/messages", content=iter([b" " * 20, b" " * 20]))
    assert response.status_code == 413
    assert env.calls() == []


def test_unreadable_cli_event_ends_the_request(env):
    env.scenario("invalid_event")
    response = env.client.post("/v1/messages", json=BODY)
    assert response.status_code == 502
    assert "unreadable response" in response.json()["error"]["message"]


def test_large_system_prompt_reaches_cli(env):
    env.scenario("text")
    system = "A long design brief. " * 10000
    response = env.client.post("/v1/messages", json={**BODY, "system": system})
    assert response.status_code == 200
    call = env.calls()[0]
    assert call["system_file_bytes"] == len(system.encode())
    assert not Path(arg(call, "--system-prompt-file")).exists()


@pytest.mark.parametrize("patch", [{"tools": [None]}, {"thinking": "high"}, {"output_config": {"effort": []}},
                                   {"messages": [{"role": "user", "content": [{"type": "tool_result"}]}]}])
def test_invalid_payload_is_rejected_before_cli_start(env, patch):
    response = env.client.post("/v1/messages", json={**BODY, **patch})
    assert response.status_code == 400
    assert env.calls() == []


def test_authenticated_native_project_requires_existing_trust(tmp_path, monkeypatch):
    import base64
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    env = make_env(tmp_path, monkeypatch, api_key="secret")
    project = tmp_path / "Été"
    project.mkdir()
    headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(project)).decode()}
    with TestClient(create_app(env.settings)) as client:
        env.scenario("text")
        r = client.post("/v1/messages", json=BODY, headers=headers)
        assert r.status_code == 409 and "trust" in r.json()["error"]["message"]
        assert not env.calls()
        config = tmp_path / "home/.claude.json"
        config.write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
        env.scenario("native")
        r = client.post("/v1/messages", json={**BODY, "stream": True, "tools": [WEATHER]}, headers=headers)
        assert r.status_code == 200, r.text
        assert "claude_adapter_native" in r.text and "Bash" in r.text and "PRIVATE" not in r.text
        assert "Working" in r.text and "Done" in r.text
        call = env.calls()[-1]
        assert call["cwd"] == str(project)
        assert "--append-system-prompt" not in call["args"]
        assert not Path(arg(call, "--append-system-prompt-file")).exists()
        assert not {"--tools", "--strict-mcp-config", "--setting-sources", "--disable-slash-commands",
                    "--dangerously-skip-permissions", "--permission-mode"}.intersection(call["args"])
        private = next(iter(json.loads(arg(call, "--mcp-config"))["mcpServers"]))
        assert private.startswith("vg_")
        assert arg(call, "--allowedTools") == f"mcp__{private}__get_weather"
        assert f"mcp__{private}__get_weather" in call["appended"]
        assert arg(call, "--disallowedTools") == "WebSearch,WebFetch"
        assert "MAX_THINKING_TOKENS" not in call["env"]
        session = r.headers["x-claude-adapter-session-id"]
        headers["x-claude-adapter-session"] = session
        env.scenario("text")
        assert client.post("/v1/messages", json=BODY, headers=headers).status_code == 200
        assert arg(env.calls()[-1], "--resume") == session
        config.write_text("{}")
        assert client.post("/v1/messages", json=BODY, headers=headers).status_code == 409
        headers["x-claude-adapter-project"] = "!"
        assert client.post("/v1/messages", json=BODY, headers=headers).status_code == 400


@pytest.mark.parametrize("cancel", [True, False])
def test_run_scoped_interactive_permissions(tmp_path, monkeypatch, cancel):
    from concurrent.futures import ThreadPoolExecutor
    import base64
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    env = make_env(tmp_path, monkeypatch, api_key="secret")
    project = tmp_path / "interactive"
    project.mkdir()
    (tmp_path / "home/.claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    env.scenario("controls")
    tag = "vangogh-run:A1"
    headers = {"x-api-key": "secret", "x-claude-adapter-tag": tag}
    start = {**headers, "x-claude-adapter-project": base64.b64encode(bytes(project)).decode(),
             "x-claude-adapter-interactive": "1"}
    endpoint = "/v1/adapter/requests"
    other = {**headers, "x-claude-adapter-tag": "vangogh-run:other"}
    with TestClient(create_app(env.settings)) as client, ThreadPoolExecutor() as pool:
        stream = pool.submit(client.post, "/v1/messages", json={**BODY, "stream": True}, headers=start)
        until(lambda: any(r["method"] == "item/tool/requestUserInput" for r in client.get(endpoint, headers=headers).json()))
        rows = client.get(endpoint, headers=headers).json()
        assert [r["method"] for r in rows] == ["claude/canUseTool", "claude/canUseTool", "item/tool/requestUserInput"]
        assert client.get(endpoint, headers=other).json() == []
        assert client.get(endpoint).status_code == 401
        assert rows[1]["params"]["input"]["command"] == "PRIVATE second"
        assert rows[2]["params"]["questions"][0]["id"] == "0"

        def reply(i, result, h=headers):
            return client.post(endpoint, headers=h, json={"id": rows[i]["id"], "result": result}).status_code

        allow = {"decision": "accept"}
        assert reply(1, allow, other) == 409
        assert reply(1, {**allow, "updatedInput": {"command": "changed"}}) == 400
        if cancel:
            assert client.post("/v1/adapter/cancel", headers=headers, json={"tag": tag}).json()["cancelled"] == 1
        else:
            assert reply(1, allow) == 200
            assert reply(1, allow) == 409
            assert reply(0, {"decision": "decline"}) == 200
            assert reply(2, {"answers": {"0": {"answers": ["cyan"]}}}) == 200
        response = stream.result(timeout=60)
        assert "PRIVATE" not in response.text
        assert cancel or "Done" in response.text
        assert client.get(endpoint, headers=headers).json() == []
        assert reply(1, allow) == 409


def test_project_cannot_supply_its_own_trust_file(tmp_path, monkeypatch):
    from claude_adapter.project import has_native_trust
    project = tmp_path / "checkout"
    project.mkdir()
    personal = tmp_path / "profile"
    personal.mkdir()
    config = personal / ".claude.json"
    config.write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", "profile")
    assert not has_native_trust(project)
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(personal))
    assert has_native_trust(project)
    config.rename(project / ".claude.json")
    config.symlink_to(project / ".claude.json")
    assert not has_native_trust(project)
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(project))
    assert not has_native_trust(project)


def test_cli_credentials_exclude_adapter_and_server_keys(tmp_path, monkeypatch):
    import base64
    from claude_adapter.config import subprocess_env
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    private = ("VANGOGH_ADAPTER_KEY", "VANGOGH_ANTHROPIC_API_KEY", "VANGOGH_SECRET",
               "VANGOGH_SECRET_KEYS", "CLAUDE_ADAPTER_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_AUTH_TOKEN")
    for key in private:
        monkeypatch.setenv(key, "fake-secret")
    monkeypatch.setenv("CLAUDE_CODE_OAUTH_TOKEN", "fake-login")
    env = make_env(tmp_path, monkeypatch)
    assert env.settings.api_key == "fake-secret"
    assert "CLAUDE_CODE_OAUTH_TOKEN" not in subprocess_env(provider="anthropic")
    # Check the child process itself during version, auth and both launch modes.
    # Fail on a variable name only. Never echo any inherited credentials.
    wrapper = Path(env.settings.claude_bin)
    wrapper.write_text("#!/bin/sh\n" + "".join(
        f'test -z "${{{key}+set}}" || exit 99\n' for key in private
    ) + 'test "$1" = --version || test "$2" = --bare || test "$ANTHROPIC_API_KEY" = fake-test-key || exit 98\n'
        + f'exec "{sys.executable}" "{FAKE}" "$@"\n')
    project = tmp_path / "Checkout"
    project.mkdir()
    (tmp_path / "home/.claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    headers = {"x-api-key": "fake-secret"}
    env.scenario("text")
    with TestClient(create_app(env.settings)) as client:
        assert client.get("/v1/adapter/status", headers=headers).json()["auth"]["loggedIn"]
        assert client.post("/v1/messages", json=BODY, headers=headers).is_success
        headers["x-claude-adapter-project"] = base64.b64encode(bytes(project)).decode()
        assert client.post("/v1/messages", json=BODY, headers=headers).is_success
        assert [call["cwd"] for call in env.calls()] == [str(env.settings.work_dir), str(project)]


@pytest.mark.parametrize("choice,key", [(None, "fake-test-key"), ("invalid", "fake-test-key"),
                                        ("anthropic", None), ("anthropic", "sk-ant-oat-fixture"),
                                        ("vertex", "fake-test-key")])
def test_no_implicit_billing_or_cloud_fallback(tmp_path, monkeypatch, choice, key):
    env = make_env(tmp_path, monkeypatch)
    monkeypatch.delenv("CLAUDE_CODE_USE_VERTEX", raising=False)
    for name, value in [("CLAUDE_ADAPTER_PROVIDER", choice), ("ANTHROPIC_API_KEY", key)]:
        if value:
            monkeypatch.setenv(name, value)
        else:
            monkeypatch.delenv(name, raising=False)
    with TestClient(create_app(env.settings)) as client:
        auth = client.get("/v1/adapter/status").json()["auth"]
        assert not auth["loggedIn"] and not auth["programmatic"] and auth["message"]
        assert client.post("/v1/messages", json=BODY).status_code == 403
        assert client.post("/v1/messages/count_tokens", json=BODY).status_code == 403
        assert not env.calls()


@pytest.mark.parametrize("method", ["claude.ai", "oauth_token", "none", "third_party", "api_key_helper", "unknown"])
def test_subscription_and_unknown_methods_fail_closed_even_after_ready(tmp_path, monkeypatch, method):
    env = make_env(tmp_path, monkeypatch)
    with TestClient(create_app(env.settings)) as client:
        assert client.get("/v1/adapter/status").json()["auth"]["programmatic"]
        (tmp_path / "home/auth.json").write_text(json.dumps({
            "loggedIn": True, "authMethod": method, "apiProvider": "firstParty", "email": "PRIVATE",
            "apiKeySource": "ANTHROPIC_API_KEY"}))
        response = client.post("/v1/messages", json={**BODY, "stream": True})
        assert response.status_code == 403 and "PRIVATE" not in response.text
        assert not env.calls()
        response = client.get("/v1/adapter/status")
        assert "PRIVATE" not in response.text and not response.json()["auth"]["programmatic"]


@pytest.mark.parametrize("provider", ["bedrock", "vertex", "foundry"])
def test_selected_cloud_only(tmp_path, monkeypatch, provider):
    from claude_adapter.auth import PROVIDER_ENV
    env = make_env(tmp_path, monkeypatch)
    for key in PROVIDER_ENV[provider]:
        monkeypatch.delenv(key, raising=False)
    monkeypatch.setenv("CLAUDE_ADAPTER_PROVIDER", provider)
    monkeypatch.setenv("CLAUDE_CODE_USE_" + provider.upper(), "1")
    env.scenario("text")
    with TestClient(create_app(env.settings)) as client:
        auth = client.get("/v1/adapter/status").json()["auth"]
        assert auth["programmatic"] and auth["apiProvider"] == provider
        assert client.post("/v1/messages", json=BODY).is_success
        assert len(env.calls()) == 1


def test_delegation_keeps_child_stream_private_and_only_dispatches_real_mcp_calls(tmp_path, monkeypatch):
    import base64
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    env = make_env(tmp_path, monkeypatch, api_key="secret")
    project = tmp_path / "checkout"
    project.mkdir()
    (tmp_path / "home/.claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(project)).decode(),
               "x-claude-adapter-tag": "delegated"}
    body = {**BODY, "tools": [WEATHER, {"name": "finish", "input_schema": {"type": "object"}}]}
    app = create_app(env.settings)
    with TestClient(app) as client:
        env.scenario("delegate")
        first = client.post("/v1/messages", headers=headers, json=body)
        assert first.status_code == 200, first.text
        session = first.headers["x-claude-adapter-session-id"]
        assert "private" not in session and "private" not in first.text
        msg = first.json()
        assert msg["stop_reason"] == "tool_use"
        assert msg["content"] == [{"id": "weather", "type": "tool_use", "name": "get_weather", "input": {"city": "Paris"}}]
        body["messages"] = [*BODY["messages"], {"role": "assistant", "content": msg["content"]},
                            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "weather", "content": "sunny"}]}]
        # The call that waits for "sunny" keeps the full limit; the later one nobody asked for ends at once.
        (waiting,) = set(app.state.runner._live.values())
        waiting.tools._timeout = 0.1
        second = client.post("/v1/messages", headers=headers, json={**body, "stream": True})
        assert second.status_code == 200, second.text
        assert second.headers["x-claude-adapter-session-id"] == session
        assert "Parent answer" in second.text and "private" not in second.text
        receipts = [json.loads(line[6:]) for line in second.text.splitlines()
                    if line.startswith("data: ") and "claude_adapter_native" in line]
        assert [(r["name"], r["ok"]) for r in receipts] == [("Bash", False), ("Agent", True)]
        assert len(env.calls()) == 1
