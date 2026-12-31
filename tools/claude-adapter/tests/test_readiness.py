"""Discovery and project authorization may not generate a model call."""

import base64
import json
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from claude_adapter.auth import configuration_error
from claude_adapter.config import Settings
from claude_adapter.server import create_app
from test_server import BODY, make_env


def test_bridge_secret_is_distinct_from_provider_credentials(monkeypatch):
    for key in ("sk-ant-oat01-private", "sk-ant-api03-private", "sk-ant-admin01-private", "sk-proj-private"):
        monkeypatch.setenv("CLAUDE_ADAPTER_API_KEY", key)
        with pytest.raises(ValueError, match="separate bridge secret") as error:
            Settings()
        assert key not in str(error.value)
    assert "private" not in repr(Settings(api_key="local-private-secret"))


@pytest.mark.parametrize("source,setting", [
    ("anthropic", "ANTHROPIC_API_KEY"),
    ("bedrock", "AWS_BEARER_TOKEN_BEDROCK"),
    ("foundry", "ANTHROPIC_FOUNDRY_API_KEY"),
])
def test_oauth_and_admin_keys_never_authorize_generation(source, setting):
    for key in ("sk-ant-oat01-private", "sk-ant-admin01-private", "sk-proj-private"):
        env = {setting: key, f"CLAUDE_CODE_USE_{source.upper()}": "1"}
        error = configuration_error(source, env, native_settings=True)
        assert error and key not in error


def test_subscription_status_is_sanitized_and_never_enables_generation(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch)
    monkeypatch.delenv("CLAUDE_ADAPTER_PROVIDER")
    (tmp_path / "home/auth.json").write_text(json.dumps({
        "loggedIn": True, "apiProvider": "firstParty", "authMethod": "claude.ai",
        "email": "PRIVATE", "subscriptionType": "PRIVATE",
    }))
    with TestClient(create_app(env.settings)) as client:
        reply = client.get("/v1/adapter/status")
        assert "PRIVATE" not in reply.text
        status = reply.json()
        assert status["installed"] and status["claude_code_version"] == "9.9.9"
        assert status["auth"]["nativeAuth"] == "subscription"
        assert not status["auth"]["programmatic"] and not status["auth"]["loggedIn"]
        assert "CLAUDE_ADAPTER_PROVIDER" in status["auth"]["message"]
        assert client.post("/v1/messages", json=BODY).status_code == 403
        assert not env.calls()


@pytest.mark.parametrize("missing", [True, False])
def test_unavailable_or_invalid_executable_is_diagnosable(tmp_path, monkeypatch, missing):
    env = make_env(tmp_path, monkeypatch)
    binary = Path(env.settings.claude_bin)
    if missing:
        binary.unlink()
    else:
        binary.write_text("#!/bin/sh\necho PRIVATE\n")
    with TestClient(create_app(env.settings)) as client:
        reply = client.get("/v1/adapter/status")
        assert "PRIVATE" not in reply.text
        status = reply.json()
        assert not status["installed"] and status["claude_code_version"] is None
        assert not status["auth"]["programmatic"] and not status["auth"]["loggedIn"]
        assert "Install" in status["auth"]["message"]
        assert status["model_source"] == "unavailable" and not status["model_choices"]


@pytest.mark.parametrize("case,expected", [("accept", 200), ("decline", 403), ("cancel", 499), ("moved", 409)])
def test_project_authorization_precedes_even_the_auth_probe(tmp_path, monkeypatch, case, expected):
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    env = make_env(tmp_path, monkeypatch, api_key="secret")
    project = tmp_path / "checkout"
    project.mkdir()
    wrapper = Path(env.settings.claude_bin)
    wrapper.write_text(wrapper.read_text().replace("exec ", 'echo "$PWD" >> "$HOME/cwd"\nexec '))
    env.scenario("text")
    headers = {"x-api-key": "secret", "x-claude-adapter-tag": "run-one"}
    other = {**headers, "x-claude-adapter-tag": "run-two"}
    start = {**headers, "x-claude-adapter-project": base64.b64encode(bytes(project)).decode(),
             "x-claude-adapter-interactive": "1"}
    endpoint = "/v1/adapter/requests"
    with TestClient(create_app(env.settings)) as client, ThreadPoolExecutor() as pool:
        stream = pool.submit(client.post, "/v1/messages", json={**BODY, "stream": True}, headers=start)
        deadline = time.monotonic() + 5
        while not (rows := client.get(endpoint, headers=headers).json()):
            assert time.monotonic() < deadline
            time.sleep(.01)
        assert len(rows) == 1 and rows[0]["method"] == "claude/projectTrust"
        assert rows[0]["params"]["path"] == str(project)
        assert client.get(endpoint, headers=other).json() == []
        assert str(project) not in (tmp_path / "home/cwd").read_text()
        reply = {"id": rows[0]["id"], "result": {"decision": "decline" if case == "decline" else "accept"}}
        assert client.post(endpoint, headers=other, json=reply).status_code == 409
        tampered = {**reply, "result": {"decision": "accept", "updatedInput": {}}}
        assert client.post(endpoint, headers=headers, json=tampered).status_code == 400
        if case == "cancel":
            assert client.post("/v1/adapter/cancel", headers=headers, json={"tag": "run-one"}).json()["cancelled"] == 1
        else:
            if case == "moved":
                project.rename(tmp_path / "old")
                project.mkdir()
            assert client.post(endpoint, headers=headers, json=reply).status_code == 200
        response = stream.result(timeout=10)
        assert response.status_code == expected, response.text
        assert client.post(endpoint, headers=headers, json=reply).status_code == 409
        assert client.get(endpoint, headers=headers).json() == []
        assert not (tmp_path / "home/.claude.json").exists()
        if case == "accept":
            assert "Hello" in response.text and [c["cwd"] for c in env.calls()] == [str(project)]
        else:
            assert str(project) not in (tmp_path / "home/cwd").read_text()

@pytest.mark.parametrize("method,source", [("api_key_helper", "apiKeyHelper"), ("api_key", "ANTHROPIC_API_KEY")])
def test_native_settings_credentials_need_explicit_billing_and_project_trust(tmp_path, monkeypatch, method, source):
    env = make_env(tmp_path, monkeypatch, api_key="secret")
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    monkeypatch.delenv("ANTHROPIC_API_KEY")
    monkeypatch.delenv("CLAUDE_ADAPTER_PROVIDER")
    project = tmp_path / "guide"
    project.mkdir()
    home = tmp_path / "home"
    (home / "auth.json").write_text(json.dumps({
        "loggedIn": True, "apiProvider": "firstParty", "authMethod": method, "apiKeySource": source, "email": "PRIVATE",
    }))
    env.scenario("text")
    shared = {"x-api-key": "secret"}
    headers = {**shared, "x-claude-adapter-project": base64.b64encode(bytes(project)).decode()}
    with TestClient(create_app(env.settings)) as client:
        info = client.get("/v1/adapter/status", headers=shared)
        assert info.json()["auth"]["nativeAuth"] == method and "PRIVATE" not in info.text
        assert not info.json()["auth"]["programmatic"]
    monkeypatch.setenv("CLAUDE_ADAPTER_PROVIDER", "anthropic")
    with TestClient(create_app(env.settings)) as client:
        info = client.get("/v1/adapter/status", headers=shared)
        assert info.json()["auth"]["programmatic"] and "PRIVATE" not in info.text
        assert client.post("/v1/messages", json=BODY, headers=shared).status_code == 403
        assert client.post("/v1/messages", json=BODY, headers=headers).status_code == 409
        assert not env.calls()
        (home / ".claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
        assert client.post("/v1/messages", json=BODY, headers=headers).is_success
        (home / "auth.json").write_text(json.dumps({"loggedIn": True, "authMethod": "claude.ai"}))
        assert client.post("/v1/messages", json=BODY, headers=headers).status_code == 403
        assert len(env.calls()) == 1


def test_manual_refresh_displays_auth_changes_while_background_polls_share_the_cache(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch)
    with TestClient(create_app(env.settings)) as client:
        def read(**kwargs):
            return client.get("/v1/adapter/status", **kwargs).json()["auth"]

        assert read()["programmatic"]
        (tmp_path / "home/auth.json").write_text(json.dumps({"loggedIn": True, "authMethod": "claude.ai"}))
        assert read()["programmatic"]
        assert not read(headers={"Cache-Control": "no-cache"})["programmatic"]
        assert read()["nativeAuth"] == "subscription"
        assert not env.calls()


@pytest.mark.parametrize("instance", [None, "managed-test"])
def test_startup_shares_one_version_probe_and_refresh_notices_removal(tmp_path, monkeypatch, instance):
    env = make_env(tmp_path, monkeypatch, instance=instance)
    cli = Path(env.settings.claude_bin)
    calls = tmp_path / "home/versions"
    cli.write_text(cli.read_text().replace("exec ", 'if [ "$1" = --version ]; then echo version >> "$HOME/versions"; fi\nexec '))
    with TestClient(create_app(env.settings)) as client:
        assert client.get("/health").is_success
        if instance:
            assert not calls.exists()
        for _ in range(2):
            assert client.get("/v1/adapter/status").json()["installed"]
        assert calls.read_text().splitlines() == ["version"]
        cli.unlink()
        refreshed = client.get("/v1/adapter/status", headers={"Cache-Control": "no-cache"}).json()
        assert not refreshed["installed"] and not refreshed["model_choices"]
        assert not env.calls()


def test_native_default_resolution_survives_an_operator_catalog_filter(tmp_path, monkeypatch):
    from claude_adapter.discovery import Catalog
    from test_server import arg

    async def installed(*_):
        return Catalog.from_models([
            {"value": "default", "displayName": "Default", "resolvedModel": "current-model",
             "supportedEffortLevels": ["low", "high"]},
            {"value": "other", "resolvedModel": "other-model"},
        ])

    monkeypatch.setattr("claude_adapter.discovery._catalog", installed)
    monkeypatch.setenv("CLAUDE_ADAPTER_MODELS", "default=Claude Code default,custom=Custom")
    env = make_env(tmp_path, monkeypatch)
    env.scenario("text")
    with TestClient(create_app(env.settings)) as client:
        status = client.get("/v1/adapter/status").json()
        assert status["model_source"] == "configured"
        assert status["model_choices"] == {"default": "Claude Code default", "custom": "Custom"}
        assert status["model_resolutions"] == {"default": "current-model"}
        assert status["model_efforts"] == {"default": ["low", "high"]}
        assert client.post("/v1/messages", json={**BODY, "model": "default"}).is_success
        assert arg(env.calls()[0], "--model") == "default"


def test_configured_ids_and_pins_use_only_confirmed_efforts(monkeypatch):
    from claude_adapter.discovery import Catalog

    monkeypatch.setenv("ANTHROPIC_DEFAULT_SONNET_MODEL", "sonnet-pinned")
    monkeypatch.setenv("ANTHROPIC_DEFAULT_HAIKU_MODEL", "not-installed")
    catalog = Catalog.from_models([
        {"value": "sonnet-pinned", "resolvedModel": "sonnet-pinned", "supportedEffortLevels": ["low", "high"]},
        {"value": "default", "resolvedModel": "opus-id", "supportedEffortLevels": ["high", "max"]},
        {"value": "opus", "resolvedModel": "opus-id", "supportedEffortLevels": ["high", "max"]},
        {"value": "fast", "resolvedModel": "fast-id", "supportsEffort": False},
    ])
    assert "sonnet" not in catalog.choices and catalog.resolved["sonnet"] == "sonnet-pinned"
    assert "haiku" not in catalog.resolved
    chosen = catalog.configured("sonnet,opus-id=Powerful,haiku,not-installed,fast-id")
    assert chosen.efforts == {"sonnet": ["low", "high"], "opus-id": ["high", "max"], "fast-id": []}
    assert chosen.resolved == {"sonnet": "sonnet-pinned", "opus-id": "opus-id", "fast-id": "fast-id"}


def test_ambiguous_efforts_do_not_authorize_an_alias_or_exact_id(monkeypatch):
    from claude_adapter.discovery import Catalog

    monkeypatch.setenv("ANTHROPIC_DEFAULT_SONNET_MODEL", "shared")
    catalog = Catalog.from_models([
        {"value": "default", "resolvedModel": "shared", "supportedEffortLevels": ["low"]},
        {"value": "alias", "resolvedModel": "shared", "supportsEffort": False},
    ])
    assert catalog.all_efforts() == {"default": ["low"], "alias": []}
    chosen = catalog.configured("sonnet,shared")
    assert chosen.efforts == {} and chosen.resolved == {}


def test_project_model_honors_native_effort_levels_without_adding_flags_to_standalone(tmp_path, monkeypatch):
    from claude_adapter.discovery import Catalog
    from test_server import arg
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    catalog = Catalog.from_models([
        {"value": "next", "supportedEffortLevels": ["ultra", "ultra", "-option", "high --flag", {}, "z" * 65]},
        {"value": "quick", "supportsEffort": False},
    ])
    assert catalog.efforts == {"next": ["ultra"], "quick": []}

    async def installed(*_):
        return catalog

    monkeypatch.setattr("claude_adapter.discovery._catalog", installed)
    env = make_env(tmp_path, monkeypatch, api_key="secret")
    env.scenario("text")
    project = tmp_path / "Checkout"
    project.mkdir()
    (tmp_path / "home/.claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(project)).decode()}
    with TestClient(create_app(env.settings)) as client:
        body = {**BODY, "model": "next", "output_config": {"effort": "ultra"}}
        assert client.post("/v1/messages", headers={"x-api-key": "secret"}, json=body).status_code == 400
        for name in ("next", "quick"):
            bad = {**body, "model": name, "output_config": {"effort": "high"}}
            assert client.post("/v1/messages", headers=headers, json=bad).status_code == 400
        assert not env.calls()
        response = client.post("/v1/messages", headers=headers, json=body)
        assert response.is_success, response.text
        assert arg(env.calls()[0], "--effort") == "ultra"
