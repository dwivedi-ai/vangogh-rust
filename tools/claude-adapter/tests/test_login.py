"""Synthetic shell only. Never invoke the installed CLI or a browser."""

import os
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from claude_adapter.server import create_app
from test_cancel import wait_until
from test_local import STATUS, TURN, personal
from test_server import BODY, make_env

LOGIN = "/v1/adapter/login"


def signed_out(personal, monkeypatch, mode):
    monkeypatch.setenv("DISPLAY", ":77")
    monkeypatch.setenv("BROWSER", "private")
    wrapper = Path(personal.settings.claude_bin)
    assert wrapper.parent == personal.home.parent and "fake_claude.py" in wrapper.read_text()
    fake = """
if [ "$1 $2" = "auth login" ]; then
  echo "$$|$*|$DISPLAY|$BROWSER|$CLAUDE_ADAPTER_API_KEY|$ANTHROPIC_API_KEY|$CLAUDE_CODE_OAUTH_TOKEN" >> "$HOME/login"
  echo PRIVATE
  echo PRIVATE >&2
  case "$(cat "$HOME/mode")" in
    success) mv "$HOME/prior" "$HOME/auth.json"; exit 0 ;;
    failure) exit 1 ;;
    *) exec /bin/sleep 30 ;;
  esac
fi
"""
    wrapper.write_text(wrapper.read_text().replace("exec ", fake + "exec "))
    (personal.home / "mode").write_text(mode)
    (personal.home / "auth.json").rename(personal.home / "prior")
    return personal.home / "login"


@pytest.mark.parametrize("mode", ["success", "failure", "cancel", "expiry", "shutdown"])
def test_private_login_is_explicit_bounded_and_never_reads_outputs(personal, monkeypatch, mode):
    if mode == "expiry":
        monkeypatch.setattr("claude_adapter.login.TIMEOUT", .4)
    record = signed_out(personal, monkeypatch, mode)
    client, headers = personal.client, {"x-api-key": "secret"}
    def status():
        return client.get(STATUS, headers=headers).json()
    assert status()["auth"]["canLogin"] is True
    assert client.post(LOGIN, json={}).status_code == 401
    assert client.post(LOGIN, headers=headers, json={"token": "PRIVATE"}).status_code == 400
    assert not record.exists()
    response = client.post(LOGIN, headers=headers, json={})
    assert response.json() == {"pending": True}
    wait_until(record.exists)
    pid, request = record.read_text().strip().split("|", 1)
    assert request == "auth login --claudeai|:77||||"
    if mode in ("cancel", "shutdown"):
        assert status()["login_pending"]
        assert client.post(LOGIN, headers=headers, json={}).status_code == 409
        assert client.post(TURN, headers=personal.headers, json=BODY).status_code == 409
        if mode == "shutdown":
            client.portal.call(client.app.state.runner.shutdown)
        else:
            assert client.post(LOGIN, headers=headers, json={"cancel": True}).json() == {"pending": False}
    wait_until(lambda: not status()["login_pending"])
    latest = status()
    assert "PRIVATE" not in str(latest) and bool(latest["login_error"]) == (mode in ("expiry", "failure"))
    assert latest["auth"]["programmatic"] == (mode == "success")
    assert len(record.read_text().splitlines()) == 1 and not personal.calls()
    with pytest.raises(ProcessLookupError):
        os.kill(int(pid), 0)


def test_no_signin_on_metered_or_configured_client(personal, monkeypatch):
    monkeypatch.setenv("DISPLAY", ":77")
    assert personal.client.post(LOGIN, headers=personal.headers, json={}).status_code == 409
    monkeypatch.setenv("CLAUDE_ADAPTER_PROVIDER", "anthropic")
    with TestClient(create_app(personal.settings)) as client:
        assert client.post(LOGIN, headers=personal.headers, json={}).status_code == 404
