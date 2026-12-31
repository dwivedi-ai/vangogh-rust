"""Isolated CLI fixtures only. No Claude account, network, API key or billing."""
import base64
import json
import os
import socket
import subprocess
import sys
from pathlib import Path

import httpx
import pytest
from fastapi.testclient import TestClient

from claude_adapter.server import create_app
from test_cancel import wait_until
from test_native_tools import DESIGN, streamed
from test_server import BODY, arg, make_env

TURN = "/v1/adapter/turn"
STATUS = "/v1/adapter/status"
SESSION = "/v1/adapter/session"
AUTH = {"loggedIn": True, "authMethod": "claude.ai", "apiProvider": "firstParty",
        "subscriptionType": "max", "email": "PRIVATE"}
ACCOUNT = {"apiProvider": "firstParty", "subscriptionType": "Claude Max", "organization": "PRIVATE"}
INIT = {"account": ACCOUNT, "fast_mode_state": "off"}


@pytest.fixture
def personal(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch, api_key="secret", instance="nonce", allow_overage=True)
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    monkeypatch.setenv("CLAUDE_ADAPTER_PROVIDER", "local")
    for key in ("ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK",
                "ANTHROPIC_PROFILE", "ANTHROPIC_BASE_URL"):
        monkeypatch.setenv(key, "PRIVATE")
    env.home = tmp_path / "home"
    env.project = tmp_path / "project"
    env.project.mkdir()
    (env.home / ".claude.json").write_text(json.dumps({"projects": {str(env.project): {"hasTrustDialogAccepted": True}}}))
    (env.home / "auth.json").write_text(json.dumps(AUTH))
    (env.home / "initialize.json").write_text(json.dumps(INIT))
    env.headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(env.project)).decode(),
                   "x-claude-adapter-tag": "vangogh-run:R1", "x-claude-adapter-builtin-tools": "WebSearch,WebFetch"}
    env.scenario("text")
    with TestClient(create_app(env.settings)) as client:
        env.client = client
        yield env


@pytest.mark.parametrize("overrides", [
    {"host": "0.0.0.0"}, {"host": "example.com"}, {"instance": None}, {"api_key": ""},
    {"api_key": "nonce"}, {"instance": " "},
])
def test_requires_private_supervised_loopback(tmp_path, monkeypatch, overrides):
    env = make_env(tmp_path, monkeypatch, **{"api_key": "secret", "instance": "nonce", **overrides})
    monkeypatch.setenv("CLAUDE_ADAPTER_PROVIDER", "local")
    with pytest.raises(ValueError, match="loopback"):
        create_app(env.settings)


def test_standalone_does_not_offer_personal_turns(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch)
    with TestClient(create_app(env.settings)) as client:
        assert client.post(TURN, json=BODY).status_code == 404
        assert not client.get(STATUS).json()["local_turn"]
        assert not env.calls()


def test_no_generic_proxy_and_no_input_without_scoped_private_turn(personal):
    client, headers = personal.client, personal.headers
    assert client.post(TURN, json=BODY).status_code == 401
    assert client.get(STATUS).status_code == 401
    for path in ("/v1/messages", "/v1/messages/", "/v1/messages/count_tokens", "/v1/%6dessages", "/v1/adapter/../messages"):
        assert client.post(path, headers=headers, json=BODY).status_code == 404
    for path in ("/v1/adapter/sessions", "/v1/adapter/sessions/id/messages"):
        assert client.get(path, headers=headers).status_code == 404
    for omit in ("x-claude-adapter-tag", "x-claude-adapter-project"):
        assert client.post(TURN, headers={k: v for k, v in headers.items() if k != omit}, json=BODY).status_code == 400
    for tag in (" ", "wrong", "vangogh-run:", "vangogh-run:not valid"):
        h = {**headers, "x-claude-adapter-tag": tag}
        assert client.post(TURN, headers=h, json=BODY).status_code == 400
    assert not personal.calls()


def test_only_native_personal_sign_in_and_project_context_are_used(personal):
    client, headers = personal.client, personal.headers
    reply = client.get(STATUS, headers=headers)
    assert "PRIVATE" not in reply.text
    data = reply.json()
    assert data["local_turn"] and data["auth"]["programmatic"]
    assert data["auth"]["loggedIn"] and data["auth"]["authMethod"] == "claude.ai"
    assert data["auth"]["apiProvider"] == "firstParty" and data["auth"]["nativeAuth"] == "subscription"
    assert not data["settings"]["allow_overage"]
    assert not personal.calls()
    first = client.post(TURN, headers=headers, json=BODY)
    assert first.status_code == 200 and "Hello" in first.text and "PRIVATE" not in first.text
    prior = first.headers["x-claude-adapter-session-id"]
    second = client.post(TURN, headers={**headers, "x-claude-adapter-session": prior, "x-claude-adapter-interactive": "1"},
                         json={**BODY, "stream": True})
    assert streamed(second)["content"] == [{"type": "text", "text": "Hello world"}]
    start, resume = personal.calls()
    assert start["cwd"] == resume["cwd"] == str(personal.project)
    assert "-p" in start["args"] and arg(start, "--output-format") == "stream-json"
    assert arg(resume, "--resume") == prior and arg(resume, "--permission-prompt-tool") == "stdio"
    assert {"--bare", "--strict-mcp-config", "--setting-sources", "--tools", "--allowedTools",
            "--disallowedTools", "--dangerously-skip-permissions"}.isdisjoint(start["args"])


def test_native_default_defers_to_cli_on_first_turn_and_resume(personal):
    assert personal.client.get(STATUS, headers=personal.headers).json()["native_default"]
    body = {**BODY, "model": "claude-default"}
    first = personal.client.post(TURN, headers=personal.headers, json=body)
    sid = first.headers["x-claude-adapter-session-id"]
    headers = {**personal.headers, "x-claude-adapter-session": sid, "x-claude-adapter-tag": "vangogh-run:R2"}
    assert personal.client.post(TURN, headers=headers, json=body).is_success
    headers["x-claude-adapter-tag"] = "vangogh-run:R3"
    assert personal.client.post(TURN, headers=headers, json={**BODY, "model": "default"}).is_success
    start, resumed, explicit = personal.calls()
    assert "--model" not in start["args"] and "--model" not in resumed["args"]
    assert arg(resumed, "--resume") == sid and arg(explicit, "--model") == "default"


@pytest.mark.parametrize("launch", [{}, {"host": "0.0.0.0", "api_key": "key", "instance": "nonce"}])
def test_session_binding_is_not_a_standalone_service(tmp_path, monkeypatch, launch):
    env = make_env(tmp_path, monkeypatch, **launch)
    with TestClient(create_app(env.settings)) as client:
        assert client.get(SESSION, headers={"x-api-key": "key"}).status_code == 404


def test_managed_metered_project_checks_only_a_private_index_without_calling_the_cli(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch, api_key="private", instance="public")
    path = tmp_path / "Démo"
    path.mkdir()
    headers = {"x-api-key": "private", "x-claude-adapter-project": base64.b64encode(bytes(path)).decode(),
               "x-claude-adapter-session": "test-session"}
    with TestClient(create_app(env.settings)) as client:
        assert client.get(SESSION, headers={**headers, "x-api-key": "public"}).status_code == 401
        for key, value in [("session", ""), ("session", "bad id"), ("session", "a" * 513), ("project", "bad")]:
            response = client.get(SESSION, headers={**headers, f"x-claude-adapter-{key}": value})
            assert response.status_code == 400 and "test-session" not in response.text
        missing = client.get(SESSION, headers=headers)
        assert missing.json() == {"available": False} and missing.headers["cache-control"] == "no-store"
        index = client.app.state.runner.index
        index.record([], "test-session", "test", project=path.resolve())
        assert client.get(SESSION, headers=headers).json() == {"available": True}
        index.path.write_text("unreadable")
        failed = client.get(SESSION, headers=headers)
        assert failed.status_code == 503 and "available" not in failed.json()
        assert "test-session" not in failed.text and str(path) not in failed.text
        assert index.path.read_text() == "unreadable" and not env.calls()


def test_private_session_check_never_transfers_trust_to_a_new_folder_or_profile(personal, monkeypatch):
    p = personal
    p.client.app.state.runner.index.record([], "alpha", "test", project=p.project)
    headers = {**p.headers, "x-claude-adapter-session": "alpha"}
    assert p.client.get(SESSION, headers=headers).json() == {"available": True}
    other = p.home / "new-profile"
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(other))
    with TestClient(create_app(p.settings)) as client:
        assert client.get(SESSION, headers=headers).json() == {"available": False}
    monkeypatch.delenv("CLAUDE_CONFIG_DIR")
    moved = p.project.rename(p.project.with_name("Été"))
    headers["x-claude-adapter-project"] = base64.b64encode(bytes(moved)).decode()
    assert p.client.get(SESSION, headers=headers).json() == {"available": False}
    del headers["x-claude-adapter-session"]
    blocked = p.client.post(TURN, headers=headers, json=BODY)
    assert blocked.status_code == 409 and "trust" in blocked.json()["error"]["message"]
    assert not p.calls()


@pytest.mark.parametrize("change", ["moved", "index", "profile", "lens"])
def test_project_resume_stops_before_input_if_the_local_binding_changed(personal, change, monkeypatch):
    first = personal.client.post(TURN, headers=personal.headers, json=BODY)
    sid = first.headers["x-claude-adapter-session-id"]
    index = personal.settings.index_path
    project, config = personal.project, personal.home
    if change == "moved":
        project = project.rename(project.with_name("Été"))
    if change == "lens":
        project = project.with_name("Checkout code")
        project.mkdir()
    if change == "index":
        index.rename(index.with_suffix(".prior"))
    if change == "profile":
        config = personal.home / "other"
        config.mkdir()
        monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(config))
    before = index.read_bytes() if index.exists() else None
    headers = {**personal.headers, "x-claude-adapter-project": base64.b64encode(bytes(project)).decode(),
               "x-claude-adapter-session": sid, "x-claude-adapter-interactive": "1"}
    with TestClient(create_app(personal.settings)) as client:
        response = client.post(TURN, headers=headers, json={**BODY, "stream": True})
    error = response.json()["error"]
    assert response.status_code == 409 and error["type"] == "session_unavailable"
    assert error["origin"] == "adapter" and "Send again" in error["message"]
    assert sid not in response.text and str(project) not in response.text and len(personal.calls()) == 1
    assert (index.read_bytes() if index.exists() else None) == before
    # A stale handle is never retried. A fresh conversation omits it.
    (config / ".claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    del headers["x-claude-adapter-session"]
    with TestClient(create_app(personal.settings)) as client:
        assert client.post(TURN, headers=headers, json=BODY).is_success
    assert len(personal.calls()) == 2 and "--resume" not in personal.calls()[-1]["args"]


@pytest.mark.parametrize("change", [
    {"loggedIn": False}, {"authMethod": "oauth_token"}, {"authMethod": "api_key_helper"},
    {"authMethod": "api_key"}, {"authMethod": "third_party"}, {"apiKeySource": "ANTHROPIC_API_KEY"},
    {"tokenSource": "CLAUDE_CODE_OAUTH_TOKEN"}, {"apiProvider": "gateway"}, {"subscriptionType": "enterprise"},
    {"subscriptionType": None}, {"subscriptionType": "pro"},
])
def test_project_override_fails_before_any_model_input(personal, change):
    client, headers = personal.client, personal.headers
    assert client.get(STATUS, headers=headers).json()["auth"]["programmatic"]
    (personal.project / "project-auth.json").write_text(json.dumps({**AUTH, **change}))
    result = client.post(TURN, headers=headers, json=BODY)
    assert result.status_code == 403 and "PRIVATE" not in result.text
    assert not personal.calls()


@pytest.mark.parametrize("change", [
    {"account": None}, {"account": {**ACCOUNT, "apiProvider": "vertex"}},
    {"account": {**ACCOUNT, "apiKeySource": "apiKeyHelper"}},
    {"account": {**ACCOUNT, "tokenSource": "ANTHROPIC_AUTH_TOKEN"}},
    {"account": {**ACCOUNT, "subscriptionType": "Claude Pro"}},
    {"fast_mode_state": "on"}, {"fast_mode_state": "cooldown"}, {"fast_mode_state": None},
])
def test_running_cli_must_confirm_plan_and_fast_mode_before_any_model_input(personal, change):
    (personal.home / "initialize.json").write_text(json.dumps({**INIT, **change}))
    response = personal.client.post(TURN, headers=personal.headers, json=BODY)
    assert response.status_code == 403 and "PRIVATE" not in response.text
    assert not personal.calls()


@pytest.mark.parametrize("status, session, same", [
    ("max", "Claude Ultra", True), ("ultra", "Claude Max", True), ("pro", "Claude Pro", True),
    ("pro", "Claude Ultra", False), ("max", "Claude Pro", False), ("max", "Claude Team", False), ("max", "", False),
])
def test_one_plan_may_have_two_names_but_two_plans_never_match(personal, status, session, same):
    (personal.home / "auth.json").write_text(json.dumps({**AUTH, "subscriptionType": status}))
    (personal.home / "initialize.json").write_text(json.dumps({**INIT, "account": {**ACCOUNT, "subscriptionType": session}}))
    response = personal.client.post(TURN, headers=personal.headers, json=BODY)
    assert response.status_code == (200 if same else 403)
    assert bool(personal.calls()) == same


@pytest.mark.parametrize("new_budget", [BODY["max_tokens"], BODY["max_tokens"] - 1])
def test_private_design_hooks_stop_generation_and_record_native_session(personal, new_budget):
    personal.scenario("finish_ok")
    client, headers = personal.client, personal.headers
    first = client.post(TURN, headers={**headers, "x-claude-adapter-interactive": "1"}, json=DESIGN)
    tool = streamed(first)
    answer = {"type": "tool_result", "tool_use_id": "done", "content": "Host decision"}
    messages = [*BODY["messages"], tool, {"role": "user", "content": [answer]}]
    # A parallel run just reported a lower maximum for this model. Only a
    # change from the caller should raise a parameter mismatch on closing.
    client.app.state.runner.models.observe_result({"modelUsage": {DESIGN["model"]: {"maxOutputTokens": 10}}})
    done = client.post(TURN, headers=headers, json={**DESIGN, "messages": messages, "stream": False, "max_tokens": new_budget})
    assert done.status_code == 200 and done.json()["content"] == []
    warning = "params-changed-during-tool-call-ignored"
    assert (warning in done.headers.get("x-claude-adapter-warning", "")) == (new_budget != DESIGN["max_tokens"])
    assert done.headers["x-claude-adapter-session-id"] == first.headers["x-claude-adapter-session-id"]
    assert client.get(STATUS, headers=headers).json()["waiting_tool_calls"] == 0
    assert len(personal.calls()) == 1


def test_paid_usage_report_interrupts_the_run_and_blocks_subsequent_input(personal):
    personal.rate({"status": "allowed", "isUsingOverage": True})
    for _ in range(2):
        response = personal.client.post(TURN, headers=personal.headers, json=BODY)
        assert response.status_code == 429 and "paid" in response.text and "Hello" not in response.text
    assert len(personal.calls()) == 1


@pytest.mark.parametrize("kind", ["missing", "signed_out", "api_key", "oauth_token"])
def test_personal_availability_explains_which_check_failed(personal, kind):
    if kind == "missing":
        Path(personal.settings.claude_bin).unlink()
    else:
        (personal.home / "auth.json").write_text(json.dumps({
            "loggedIn": kind != "signed_out", "apiProvider": "firstParty", "authMethod": kind, "email": "PRIVATE",
        }))
    reply = personal.client.get(STATUS, headers=personal.headers)
    assert "PRIVATE" not in reply.text
    status = reply.json()
    assert not status["auth"]["programmatic"]
    assert status["installed"] == (kind != "missing")
    assert ("Install" if kind == "missing" else "Sign in") in status["auth"]["message"]
    assert not personal.calls()


def test_cli_entrypoints_reject_public_binding_and_do_not_expose_a_messages_service(personal):
    # Use an actual adapter process and TCP client, with a synthetic CLI and
    # account. Neither diagnostics nor design work may edit sign-in settings.
    home = personal.home
    marker = home / ".claude/.credentials.json"
    marker.parent.mkdir()
    marker.touch()

    def account_files():
        return {p.name: (p.stat().st_ino, p.stat().st_ctime_ns, p.stat().st_size) for p in
                (marker, home / ".claude.json", home / "auth.json", home / "initialize.json")}

    before = account_files()
    command = [sys.executable, "-B", "-m", "claude_adapter.cli"]
    env = {
        "HOME": str(home), "PATH": os.environ["PATH"], "PYTHONPATH": str(Path(__file__).resolve().parents[1] / "src"),
        "CLAUDE_ADAPTER_PROVIDER": "local", "CLAUDE_ADAPTER_DATA_DIR": str(personal.settings.data_dir),
        "CLAUDE_ADAPTER_CLAUDE_BIN": personal.settings.claude_bin, "CLAUDE_ADAPTER_API_KEY": "secret",
        "CLAUDE_ADAPTER_INSTANCE": "nonce", "CLAUDE_ADAPTER_WATCH_STDIN": "1",
    }
    denied = subprocess.run([*command, "serve", "--host", "192.0.2.123"], env=env, timeout=60, capture_output=True)
    assert denied.returncode == 2 and b"loopback" in denied.stderr and b"Traceback" not in denied.stderr
    diag = subprocess.run([*command, "status"], env=env, timeout=60, check=True, capture_output=True)
    assert json.loads(diag.stdout)["authMethod"] == "claude.ai" and b"PRIVATE" not in diag.stdout
    assert not personal.calls()

    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = str(sock.getsockname()[1])
    process = subprocess.Popen([*command, "serve", "--host", "127.0.0.1", "--port", port, "--log-level", "warning"],
                               env=env, stdin=subprocess.PIPE)
    try:
        with httpx.Client(base_url=f"http://127.0.0.1:{port}", headers=personal.headers, trust_env=False) as client:
            def healthy():
                assert process.poll() is None
                try:
                    return client.get("/health").headers["x-claude-adapter-instance"] == "nonce"
                except httpx.ConnectError:
                    return False

            wait_until(healthy, what="private adapter startup")
            assert client.post("/v1/messages", json=BODY).status_code == 404
            assert client.post("/v1/messages/count_tokens", json=BODY).status_code == 404
            assert client.post(TURN, json=BODY, headers={"x-api-key": "nonce"}).status_code == 401
            assert not personal.calls()
            assert client.post(TURN, json=BODY).is_success
            assert len(personal.calls()) == 1
        process.stdin.close()
        assert process.wait(timeout=60) == 0
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=60)
    assert account_files() == before
