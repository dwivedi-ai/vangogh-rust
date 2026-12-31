"""A reinstalled CLI is rediscovered. A request never follows a changed executable."""

import base64
import json
import os
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from claude_adapter.config import Settings, subprocess_env
from claude_adapter.discovery import Executable
from claude_adapter.errors import AdapterError
from claude_adapter.server import create_app
from test_server import BODY, make_env


def refresh(client):
    return client.get("/v1/adapter/status", headers={"Cache-Control": "no-cache"}).json()


def test_native_installer_launcher_when_desktop_path_omits_user_bin(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch)
    wrapper = Path(env.settings.claude_bin)
    binary = tmp_path / "home/.local/share/claude/versions/9.9.9"
    binary.parent.mkdir(parents=True)
    binary.write_text(wrapper.read_text())
    binary.chmod(0o700)
    launcher = tmp_path / "home/.local/bin/claude"
    launcher.parent.mkdir(parents=True)
    launcher.symlink_to(binary)
    monkeypatch.setenv("PATH", str(tmp_path))
    env.settings.claude_bin = None
    assert Executable.find(env.settings).path == str(wrapper)

    monkeypatch.setenv("PATH", ":.:relative")
    with TestClient(create_app(env.settings)) as client:
        assert refresh(client)["claude_code_version"] == "9.9.9"
        assert Executable.find(env.settings).path == str(binary)
        binary.chmod(0o600)
        assert not refresh(client)["installed"]
        binary.chmod(0o700)
        assert refresh(client)["installed"]
        launcher.unlink()
        assert not refresh(client)["installed"]
    assert not env.calls()


def test_native_launcher_cannot_bypass_an_override_or_project_guard(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch)
    project = tmp_path / "checkout"
    project.mkdir()
    binary = Path(env.settings.claude_bin).rename(project / "claude")
    launcher = tmp_path / "home/.local/bin/claude"
    launcher.parent.mkdir(parents=True)
    launcher.symlink_to(binary)
    monkeypatch.setenv("PATH", str(tmp_path))
    # The explicitly configured binary is missing. The launcher cannot replace it.
    assert Executable.find(env.settings) is None
    env.settings.claude_bin = None
    with pytest.raises(AdapterError, match="outside the project"):
        Executable.find(env.settings, project)
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("HOME", "home")
    assert Executable.find(env.settings) is None


@pytest.mark.parametrize("pinned", [False, True])
def test_discovery_follows_installation_changes_only_on_auto_path(tmp_path, monkeypatch, pinned):
    env = make_env(tmp_path, monkeypatch)
    executable = Path(env.settings.claude_bin)
    second = tmp_path / "next"
    second.mkdir()
    monkeypatch.setenv("PATH", os.pathsep.join((str(tmp_path), str(second))))
    monkeypatch.delenv("CLAUDE_ADAPTER_CLAUDE_BIN", raising=False)
    if pinned:
        monkeypatch.setenv("CLAUDE_ADAPTER_CLAUDE_BIN", str(executable))
    settings = Settings(data_dir=env.settings.data_dir, instance="test")
    with TestClient(create_app(settings)) as client:
        assert refresh(client)["claude_code_version"] == "9.9.9"
        executable.rename(second / "claude")
        result = refresh(client)
        assert result["installed"] is not pinned
        assert result["auth"]["programmatic"] is not pinned
        assert result["claude_code_version"] == (None if pinned else "9.9.9")
        assert not env.calls()


@pytest.mark.parametrize("override", [None, "./claude"])
def test_discovery_and_interpreters_ignore_relative_search_paths(tmp_path, monkeypatch, override):
    env = make_env(tmp_path, monkeypatch)
    monkeypatch.chdir(tmp_path)
    (tmp_path / "empty").mkdir()
    monkeypatch.setenv("PATH", f":.:relative:{tmp_path}/empty:")
    assert subprocess_env()["PATH"] == str(tmp_path / "empty")
    env.settings.claude_bin = override
    with TestClient(create_app(env.settings)) as client:
        result = refresh(client)
        assert not result["installed"] and "absolute" in result["auth"]["message"]
        assert client.post("/v1/messages", json=BODY).status_code == 503
        assert not env.calls()


def test_project_local_executable_is_not_launched_for_a_new_project_run(tmp_path, monkeypatch):
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    env = make_env(tmp_path, monkeypatch, instance="managed", api_key="secret")
    project = tmp_path / "checkout"
    project.mkdir()
    (tmp_path / "home/.claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    Path(env.settings.claude_bin).unlink()
    binary = project / "claude"
    binary.write_text('#!/bin/sh\necho launched >> "$HOME/attempts"\n')
    binary.chmod(0o700)
    Path(env.settings.claude_bin).symlink_to(binary)
    headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(project)).decode()}
    with TestClient(create_app(env.settings)) as client:
        response = client.post("/v1/messages", headers=headers, json=BODY)
        assert response.status_code == 409 and "outside the project" in response.text
        assert not (tmp_path / "home/attempts").exists()


@pytest.mark.parametrize("stage", ["before_auth", "during_auth"])
def test_generation_rejects_binary_replacement_before_or_during_preflight(tmp_path, monkeypatch, stage):
    env = make_env(tmp_path, monkeypatch)
    env.scenario("text")
    original = Path(env.settings.claude_bin)
    replacement = tmp_path / "home/replacement"
    replacement.write_text(original.read_text())
    replacement.chmod(0o700)
    if stage == "during_auth":
        original.write_text(original.read_text().replace(
            "exec ", 'if [ "$1" = auth ]; then /bin/mv "$HOME/replacement" "$0"; fi\nexec '))
    with TestClient(create_app(env.settings)) as client:
        if stage == "before_auth":
            replacement.replace(original)
        response = client.post("/v1/messages", json=BODY)
        assert response.status_code == 409 and "executable changed" in response.text
        assert not env.calls()
        assert refresh(client)["installed"]
        assert client.post("/v1/messages", json=BODY).is_success
