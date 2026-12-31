"""Managed usage is local to the bridge process. Standalone reports expire by provider."""

import json
import time

from fastapi.testclient import TestClient

from claude_adapter.config import Settings
from claude_adapter.server import create_app
from claude_adapter.usage import UNDATED_USAGE_SECONDS, UsageGuard
from test_server import BODY, make_env


def guard(tmp_path) -> UsageGuard:
    settings = Settings(claude_bin="/bin/false", data_dir=tmp_path)
    return UsageGuard(settings, settings.usage_path)


def test_windows_and_the_named_warning_are_saved_and_loaded(tmp_path):
    soon = time.time() + 3600
    g = guard(tmp_path)
    g.observe({"status": "allowed_warning", "rateLimitType": "seven_day", "utilization": 0.27, "resetsAt": soon,
               "unifiedWindows": {"five_hour": {"utilization": 0.03, "resetsAt": soon},
                                  "seven_day": {"utilization": 0.27, "resetsAt": soon}}})
    saved = json.loads((tmp_path / "usage.json").read_text())
    assert saved["version"] == 1 and set(saved["windows"]) == {"five_hour", "seven_day"}
    assert not list(tmp_path.glob(".usage-*"))  # written atomically, no temp file left behind

    again = guard(tmp_path)
    assert again.info is None
    assert again.usage() == {"five_hour": 0.03, "seven_day": 0.27}
    assert again.limit_warning() == {"rate_limit_type": "seven_day", "utilization": 0.27, "resets_at": soon}
    # Refusals and warning headers follow live reports only.
    again.check()
    assert again.warnings() == []


def test_a_live_report_replaces_the_saved_warning(tmp_path):
    soon = time.time() + 3600
    guard(tmp_path).observe({"status": "allowed_warning", "rateLimitType": "five_hour", "resetsAt": soon})
    g = guard(tmp_path)
    assert g.limit_warning()["rate_limit_type"] == "five_hour"
    g.observe({"status": "allowed", "unifiedWindows": {"five_hour": {"utilization": 0.1, "resetsAt": soon}}})
    assert g.limit_warning() is None
    assert guard(tmp_path).limit_warning() is None


def test_numbers_that_have_reset_are_dropped(tmp_path):
    now = time.time()
    (tmp_path / "usage.json").write_text(json.dumps({"version": 1, "windows": {
        "five_hour": {"utilization": 0.9, "resets_at": now - 10, "observed_at": now - 7200},
        "seven_day": {"utilization": 0.4, "resets_at": now + 86400, "observed_at": now - 7200},
        "undated_recent": {"utilization": 0.2, "resets_at": None, "observed_at": now - 3600},
        "undated_stale": {"utilization": 0.5, "resets_at": None, "observed_at": now - UNDATED_USAGE_SECONDS - 60},
        "no_time": {"utilization": 0.5},
        "bad window!": {"utilization": 0.5, "resets_at": now + 60, "observed_at": now},
    }, "limit_warning": {"rate_limit_type": "five_hour", "utilization": 0.9, "resets_at": now - 10, "observed_at": now - 7200}}))
    g = guard(tmp_path)
    assert g.usage() == {"seven_day": 0.4, "undated_recent": 0.2}
    assert g.limit_warning() is None


def test_an_undated_warning_is_kept_for_five_hours(tmp_path):
    now = time.time()
    path = tmp_path / "usage.json"
    warning = {"rate_limit_type": "seven_day", "utilization": None, "resets_at": None}
    path.write_text(json.dumps({"windows": {}, "limit_warning": {**warning, "observed_at": now - 60}}))
    assert guard(tmp_path).limit_warning() == warning
    path.write_text(json.dumps({"windows": {}, "limit_warning": {**warning, "observed_at": now - UNDATED_USAGE_SECONDS - 60}}))
    assert guard(tmp_path).limit_warning() is None


def test_a_missing_or_broken_file_means_nothing_is_known(tmp_path):
    assert guard(tmp_path).usage() == {}
    for junk in ("not json", "[]", '{"windows": [1], "limit_warning": "x"}', '{"windows": {"five_hour": "x"}}'):
        (tmp_path / "usage.json").write_text(junk)
        g = guard(tmp_path)
        assert g.usage() == {} and g.limit_warning() is None


def test_status_after_a_restart_shows_the_last_report(tmp_path, monkeypatch):
    e = make_env(tmp_path, monkeypatch)
    resets = int(time.time()) + 3 * 86400
    with TestClient(create_app(e.settings)) as client:
        e.scenario("text")
        e.rate({"status": "allowed_warning", "resetsAt": resets, "rateLimitType": "seven_day", "utilization": 0.27,
                "unifiedWindows": {"five_hour": {"utilization": 0.03, "resetsAt": resets - 86400},
                                   "seven_day": {"utilization": 0.27, "resetsAt": resets}}})
        client.post("/v1/messages", json=BODY)
    with TestClient(create_app(e.settings)) as client:
        usage = client.get("/v1/adapter/status").json()["usage"]
        assert usage["windows"] == {"five_hour": 0.03, "seven_day": 0.27}
        assert usage["resets"] == {"five_hour": resets - 86400, "seven_day": resets}
        assert usage["limit_warning"] == {"rate_limit_type": "seven_day", "utilization": 0.27, "resets_at": resets}
        assert usage["last_rate_limit"] is None and usage["warnings"] == []
        assert client.get("/v1/models").headers["x-claude-adapter-usage"] == "five_hour=0.03;seven_day=0.27"


def test_managed_windows_are_local_to_one_billing_instance(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch, instance="first")
    env.settings.data_dir.mkdir()
    old = json.dumps({"provider": "anthropic", "windows": {
        "old": {"utilization": 0.95, "resets_at": time.time() + 500, "observed_at": time.time()}}})
    env.settings.usage_path.write_text(old)
    with TestClient(create_app(env.settings)) as client:
        assert client.get("/v1/adapter/status").json()["usage"]["windows"] == {}
        env.scenario("text")
        resets = int(time.time()) + 120
        env.rate({"status": "allowed", "unifiedWindows": {"live": {"utilization": 0.7, "resetsAt": resets}}})
        assert client.post("/v1/messages", json=BODY).is_success
        current = client.get("/v1/adapter/status").json()["usage"]
        assert current["windows"] == {"live": 0.7} and current["resets"] == {"live": resets}
        (tmp_path / "home/auth.json").write_text(json.dumps({"loggedIn": False}))
        failed = client.post("/v1/messages", json=BODY)
        assert failed.status_code == 403 and "x-claude-adapter-usage" not in failed.headers
        status = client.get("/v1/adapter/status", headers={"Cache-Control": "no-cache"})
        assert "x-claude-adapter-usage" not in status.headers
        assert status.json()["usage"]["windows"] == {}
    env.settings.instance = "second"
    (tmp_path / "home/auth.json").unlink()
    with TestClient(create_app(env.settings)) as client:
        assert client.get("/v1/adapter/status").json()["usage"]["windows"] == {}
    assert env.settings.usage_path.read_text() == old


def test_standalone_rejects_other_and_unknown_billing_sources(tmp_path):
    settings = Settings(claude_bin="/bin/false", data_dir=tmp_path)
    report = {"unifiedWindows": {"five_hour": {"utilization": 0.7}}}
    for previous in (None, "bedrock"):
        UsageGuard(settings, settings.usage_path, source=previous).observe(report)
        assert UsageGuard(settings, settings.usage_path, source="anthropic").usage() == {}


def test_expired_or_malformed_windows_do_not_leak_into_active_headers(tmp_path):
    g = guard(tmp_path)
    past = time.time() - 30
    g.observe({"status": "allowed_warning", "rateLimitType": "five_hour", "resetsAt": past,
               "account": "private", "unifiedWindows": {
                   "five_hour": {"utilization": 0.9, "resetsAt": past}, "bad": "private",
                   "malformed": {"utilization": float("nan")}, "percent": {"utilization": 85},
                   "epoch": {"utilization": 0.9, "resetsAt": 0},
                   "valid": {"utilization": 0.1}}})
    assert g.warnings() == []
    assert g.usage_header() == "valid=0.10"
    status = g.report(connected=True)
    assert status["resets"] == {} and status["limit_warning"] is None
    assert "private" not in json.dumps(status)


def test_sdk_single_window_report_needs_no_unified_windows(tmp_path, monkeypatch):
    now = int(time.time())
    g = guard(tmp_path)
    g.observe({"status": "allowed", "rateLimitType": "five_hour", "utilization": 0.87, "resetsAt": now + 15})
    report = g.report(connected=True)
    assert report["windows"] == {"five_hour": 0.87}
    assert report["resets"] == {"five_hour": now + 15}
    assert report["warnings"] == ["usage-five_hour-87pct"]
    assert g.usage_header() == "five_hour=0.87"
    monkeypatch.setattr(time, "time", lambda: now + 15)
    report = g.report(connected=True)
    assert report["warnings"] == [] and report["windows"] == {} and report["resets"] == {}
    assert g.usage_header() is None
    g.observe({"status": "allowed_warning", "rateLimitType": "seven_day", "resetsAt": now + 45})
    report = g.report(connected=True)
    assert report["windows"] == {}
    assert report["limit_warning"] == {"rate_limit_type": "seven_day", "utilization": None, "resets_at": now + 45}


def test_only_explicit_rejections_block_and_undated_rejections_have_no_reset_claim(tmp_path, monkeypatch):
    g = guard(tmp_path)
    g.observe({"status": "allowed", "rateLimitType": "five_hour", "utilization": 1})
    assert g.report(connected=True)["blocked"] is None
    g.check()
    now = time.time()
    g.observe({"status": "rejected", "rateLimitType": "UNKNOWN_PRIVATE_LABEL"})
    assert g.report(connected=False)["blocked"] is None
    assert g.report(connected=True)["blocked"] == "Claude Code reached its usage limit."
    monkeypatch.setattr(time, "time", lambda: now + 61)
    assert g.report(connected=True)["blocked"] is None
    g.check()
