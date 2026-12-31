"""Plan-only SDK usage diagnostics with an isolated synthetic CLI."""
import json
import time

import pytest
from fastapi.testclient import TestClient

from claude_adapter.server import create_app
from claude_adapter.usage import UsageGuard
from test_cancel import gone, wait_until
from test_local import ACCOUNT, AUTH, BODY, INIT, STATUS, TURN, personal

WINDOW = {"utilization": 64, "utilization_precise": 63.7, "resets_at": "2100-01-01T01:00:00+01:00"}
USAGE = {"subscription_type": "max", "rate_limits_available": True, "behaviors": None,
         "rate_limits": {"five_hour": WINDOW, "seven_day": {"utilization": 23},
                         "model_scoped": [{"display_name": "Fable", **WINDOW}, {"display_name": "PRIVATE", **WINDOW}],
                         "extra_usage": {"is_enabled": True, "currency": "PRIVATE", "used_credits": 980765}},
         "session": {"total_cost_usd": 0, "model_usage": {"PRIVATE": {}}}}


def prepare(p, result=USAGE, **init):
    (p.home / "initialize.json").write_text(json.dumps({**INIT, "capabilities": ["get_usage_detached_v1"], **init}))
    (p.home / "meter.json").write_text(json.dumps(result))


def meter(p, refresh=False):
    headers = {**p.headers, **({"cache-control": "no-cache"} if refresh else {})}
    response = p.client.get(STATUS, headers=headers)
    assert "PRIVATE" not in response.text and "980765" not in response.text
    return response.json()["usage"]


def controls(p):
    log = p.home / "meter.jsonl"
    return [json.loads(line)["request"] for line in log.read_text().splitlines()] if log.exists() else []


def settled(p):
    wait_until(lambda: not meter(p)["pending"], what="background plan diagnostic")
    return meter(p)


def test_background_plan_check_does_not_block_submission_or_scan_transcripts(personal):
    p = personal
    prepare(p)
    hold = p.home / "hold-meter"
    hold.touch()
    assert meter(p)["pending"]
    wait_until(lambda: len(controls(p)) == 2, what="plan request")
    assert controls(p) == [{"subtype": "initialize"}, {"subtype": "get_usage", "skip_behaviors": True}]
    assert not p.calls()
    assert p.client.post(TURN, headers=p.headers, json=BODY).is_success
    assert meter(p)["pending"]
    hold.unlink()
    report = settled(p)
    assert report["windows"] == {"five_hour": .637, "seven_day": .23, "seven_day_fable": .637}
    assert report["resets"] == {"five_hour": 4102444800, "seven_day_fable": 4102444800}
    assert report["blocked"] is None and "charges" in report["message"]
    assert report["extra_usage_enabled"] is True
    assert len(controls(p)) == 2
    assert p.client.post(TURN, headers=p.headers, json=BODY).is_success
    prepare(p, {**USAGE, "rate_limits": {"five_hour": {"utilization": 4}}})
    assert meter(p, refresh=True)["pending"]
    updated = settled(p)
    assert updated["windows"] == {"five_hour": .04} and updated["message"] is None
    assert "extra_usage_enabled" not in updated
    assert len(controls(p)) == 4


@pytest.mark.parametrize("enabled", [False, 1, "false", None])
def test_only_an_explicit_boolean_identifies_usage_credits(personal, enabled):
    prepare(personal, {**USAGE, "rate_limits": {"five_hour": WINDOW, "extra_usage": {"is_enabled": enabled}}})
    report = settled(personal)
    assert report["message"] is None
    if enabled is False:
        assert report["extra_usage_enabled"] is False
    else:
        assert "extra_usage_enabled" not in report


def test_sign_out_clears_old_plan_data_even_for_another_login_on_the_same_tier(personal):
    p = personal
    prepare(p)
    assert settled(p)["windows"]
    p.client.app.state.runner.guard.observe({"status": "allowed", "overageInUse": True})
    assert meter(p)["blocked"]
    (p.home / "auth.json").write_text(json.dumps({"loggedIn": False}))
    signed_out = meter(p, refresh=True)
    assert not signed_out["windows"] and "extra_usage_enabled" not in signed_out
    (p.home / "auth.json").write_text(json.dumps(AUTH))
    prepare(p, {**USAGE, "rate_limits": None})
    assert not meter(p, refresh=True)["windows"]
    signed_back_in = settled(p)
    assert not signed_back_in["windows"] and not signed_back_in["blocked"]


@pytest.mark.parametrize("label", ["max", "ultra", "Claude Ultra"])
def test_plan_usage_is_read_under_either_name_of_the_same_plan(personal, label):
    prepare(personal, {**USAGE, "subscription_type": label}, account={**ACCOUNT, "subscriptionType": "Claude Ultra"})
    report = settled(personal)
    assert report["windows"]["five_hour"] == .637 and "charges" in report["message"]


@pytest.mark.parametrize("override", [
    {"capabilities": []},
    {"capabilities": "get_usage_detached_v1"},
    {"account": {**ACCOUNT, "subscriptionType": "Claude Pro"}},
    {"account": {**ACCOUNT, "apiKeySource": "apiKeyHelper"}},
])
def test_cli_must_confirm_transcript_skip_and_same_personal_sign_in(personal, override):
    prepare(personal, **override)
    report = settled(personal)
    assert not report["windows"] and report["message"]
    assert controls(personal) == [{"subtype": "initialize"}]
    assert not personal.calls()


@pytest.mark.parametrize("change", [
    {"rate_limits_available": False}, {"rate_limits": None}, {"subscription_type": "team"},
    {"behaviors": {"day": "PRIVATE"}},
])
def test_unavailable_or_unexpected_telemetry_is_discarded(personal, change):
    prepare(personal, {**USAGE, **change})
    report = settled(personal)
    assert not report["windows"] and report["message"] and report["blocked"] is None
    assert not personal.calls()


def test_network_opt_out_skips_meter(personal, monkeypatch):
    monkeypatch.setenv("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
    prepare(personal)
    assert "network preferences" in settled(personal)["message"]
    assert not controls(personal) and not personal.calls()


def test_shutdown_stops_a_pending_private_probe(personal):
    prepare(personal)
    (personal.home / "hold-meter").touch()
    with TestClient(create_app(personal.settings)) as client:
        assert client.get(STATUS, headers=personal.headers).json()["usage"]["pending"]
        wait_until(lambda: len(controls(personal)) == 2, what="plan request")
        pid = int((personal.home / "meter.pid").read_text())
    assert gone(pid) and not personal.calls()


def test_late_snapshot_never_overwrites_newer_limits_or_clears_a_refusal(personal):
    guard = UsageGuard(personal.settings)
    start = time.time() - 2
    guard.observe({"status": "rejected", "rateLimitType": "five_hour", "utilization": .94})
    guard.observe_plan({"five_hour": WINDOW, "seven_day": {"utilization": 100},
                        "seven_day_opus": {"utilization": 150}, "seven_day_sonnet": {"utilization": True},
                        "seven_day_oauth_apps": {"utilization": 10, "resets_at": "not a date"}}, start)
    report = guard.report(connected=True)
    assert report["windows"] == {"five_hour": .94, "seven_day": 1}
    assert report["blocked"]
    guard.forget_account()
    cleared = guard.report(connected=True)
    assert not cleared["windows"] and cleared["blocked"]


@pytest.mark.parametrize("signal", [
    {"status": "rejected"},
    {"status": "allowed", "isUsingOverage": True},
    {"status": "allowed", "overageInUse": True},
])
def test_parallel_cli_cannot_shorten_a_safety_stop_but_confirmed_reset_recovers(personal, monkeypatch, signal):
    guard = UsageGuard(personal.settings, source="local")
    now = int(time.time())
    guard.observe({**signal, "resetsAt": now + 120})
    first = guard.report(connected=True)["blocked"]
    assert first and "UTC" in first
    guard.observe({"status": "allowed", "overageEnabled": True})
    guard.observe({"status": "rejected", "resetsAt": now + 30})
    guard.forget_account()  # transient connection failure, no verified change
    assert guard.report(connected=True)["blocked"] == first
    monkeypatch.setattr(time, "time", lambda: now + 120)
    guard.check()
    guard.observe({"status": "allowed", "overageEnabled": True, "rateLimitType": "five_hour", "utilization": .02})
    report = guard.report(connected=True)
    assert not report["blocked"] and report["windows"] == {"five_hour": .02}
