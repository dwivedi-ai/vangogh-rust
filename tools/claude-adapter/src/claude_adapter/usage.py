"""Claude Code's native limit reports and local overage guard."""

import json
import logging
import math
import re
import time
from datetime import datetime
from pathlib import Path

from .config import Settings
from .errors import AdapterError
from .storage import save_json

WINDOW_NAME = re.compile(r"[A-Za-z0-9_-]{1,64}")
# A usage window the CLI reported without a reset time is trusted this long after the report.
UNDATED_USAGE_SECONDS = 5 * 3600
LIMIT_LABELS = {
    "five_hour": "5-hour", "seven_day": "7-day", "seven_day_opus": "7-day Opus",
    "seven_day_sonnet": "7-day Sonnet", "overage": "extra usage",
}


def _number(value) -> float | None:
    # Only fractions and Unix seconds are expected. Avoid nonfinite values
    # and out-of-range calendar dates in headers and persisted diagnostics.
    if isinstance(value, (int, float)) and not isinstance(value, bool) and 0 <= value < 253402300800:
        return float(value)
    return None


def _fraction(value) -> float | None:
    n = _number(value)
    return n if n is not None and n <= 1 else None


def _plan_window(data: object) -> tuple[float, float | None] | None:
    """SDK get_usage reports percentages and ISO dates. Stream events use fractions and Unix seconds."""
    if not isinstance(data, dict):
        return None
    percent = _number(data.get("utilization_precise"))
    if percent is None:
        percent = _number(data.get("utilization"))
    if percent is None or percent > 100:
        return None
    reset = data.get("resets_at")
    if reset is None:
        return percent / 100, None
    try:
        date = datetime.fromisoformat(reset)
        if date.tzinfo is not None:
            return percent / 100, date.timestamp()
    except (TypeError, ValueError, OverflowError, OSError):
        pass
    return None


def _current(resets: float | None, observed_at: float | None, now: float) -> bool:
    """A report still holds: its reset time hasn't passed, or (without one) it is recent."""
    if resets is not None:
        return resets > now
    return observed_at is not None and 0 <= now - observed_at < UNDATED_USAGE_SECONDS


class UsageGuard:
    """Account-safety checks driven by the rate-limit reports the CLI itself emits.

    The adapter never retries and never works around a limit: once the CLI says
    the account is rate limited, or has moved onto paid extra usage, new
    requests are refused locally until the reported reset time.

    Standalone adapters keep the last reported windows for their provider. A managed
    bridge never infers account continuity across restarts or billing changes.
    Refusals (``check``) always follow live reports.
    """

    def __init__(self, settings: Settings, path: Path | None = None, *, source: str | None = None):
        self.settings = settings
        self.path = path
        self.source = source
        self.info: dict | None = None
        self.observed_at: float | None = None
        # window -> (utilization 0..1, resetsAt or None, observed at), merged across reports.
        self._windows: dict[str, tuple[float, float | None, float]] = {}
        self._plan_stamp: float | None = None
        # The named limit warning a previous run of the adapter last saw (until a live report).
        self._saved_warning: dict | None = None
        if path:
            self._load()

    def observe(self, info: dict | None) -> None:
        if not info or not isinstance(info, dict):
            return
        now = time.time()
        # Retain only fields needed to enforce limits and display them.
        report = {}
        for key in ("status", "rateLimitType"):
            if isinstance(value := info.get(key), str) and WINDOW_NAME.fullmatch(value):
                report[key] = value
        if (reset := _number(info.get("resetsAt"))) is not None:
            report["resetsAt"] = reset
        if (fraction := _fraction(info.get("utilization"))) is not None:
            report["utilization"] = fraction
        if "isUsingOverage" in info or "overageInUse" in info:
            report["isUsingOverage"] = bool(info.get("isUsingOverage") or info.get("overageInUse"))
        if self.source == "local":
            # A second CLI can deliver an older allowed event after the first
            # has hit a limit. Never let it shorten an active safety stop.
            until = self._pause_until(self.info, self.observed_at)
            if until > now and self._pause_until(report, now) < until:
                return
        self.observed_at = now
        windows = info.get("unifiedWindows")
        live = {}
        for window, data in (windows.items() if isinstance(windows, dict) else ()):
            if not isinstance(window, str) or not WINDOW_NAME.fullmatch(window) or not isinstance(data, dict):
                continue
            util, reset = _fraction(data.get("utilization")), _number(data.get("resetsAt"))
            if util is None:
                continue
            self._windows[window] = (util, reset, now)
            live[window] = {"utilization": util, "resetsAt": reset}
        # The SDK defines a single named limit. Some CLIs also include a
        # unified set, which can report a more specific reset for that limit.
        name = report.get("rateLimitType")
        if name and name not in live and fraction is not None:
            self._windows[name] = (fraction, report.get("resetsAt"), now)
        if live:
            report["unifiedWindows"] = live
        self.info = report
        self._windows = {k: v for k, v in self._windows.items() if _current(v[1], v[2], now)}
        self._save()

    def forget_account(self, *, changed: bool = False) -> None:
        """A temporary connection failure cannot lift an account safety stop."""
        self._windows.clear()
        self._plan_stamp = None
        if changed or not self._blocked():
            self.info = self.observed_at = None

    def observe_plan(self, limits: dict, started: float) -> dict:
        """A meter refresh cannot clear a real refusal or overwrite a newer stream event."""
        fields = ("five_hour", "seven_day", "seven_day_oauth_apps", "seven_day_opus", "seven_day_sonnet")
        rows = {name: limits.get(name) for name in fields}
        scoped = limits.get("model_scoped")
        for row in scoped if isinstance(scoped, list) else ():
            if isinstance(row, dict) and row.get("display_name") in ("Opus", "Sonnet", "Haiku", "Fable"):
                rows["seven_day_" + row["display_name"].lower()] = row
        now = time.time()
        found = False
        # A fresh snapshot replaces the previous one. Keep reports from
        # actual turns, including windows this version of get_usage omits.
        self._windows = {k: v for k, v in self._windows.items() if v[2] != self._plan_stamp}
        self._plan_stamp = started
        for name, row in rows.items():
            window = _plan_window(row)
            if not window or not _current(window[1], started, now):
                continue
            found = True
            prior = self._windows.get(name)
            if not prior or prior[2] <= started:
                self._windows[name] = (*window, started)
        result: dict = {"message": None if found else "Claude Code reported no current plan windows."}
        extra = limits.get("extra_usage")
        if isinstance(extra, dict) and isinstance(extra.get("is_enabled"), bool):
            result["extra_usage_enabled"] = extra["is_enabled"]
            if extra["is_enabled"]:
                result["message"] = "Claude usage credits are on. Going beyond your plan limits may incur charges."
        return result

    def usage(self) -> dict[str, float]:
        """Latest utilization (0..1) per usage window, leaving out windows that have reset since
        (and undated ones not reported for UNDATED_USAGE_SECONDS)."""
        now = time.time()
        return {w: util for w, (util, resets, seen) in self._windows.items() if _current(resets, seen, now)}

    def report(self, *, connected: bool) -> dict:
        windows = self.usage() if connected else {}
        resets = {w: int(reset) for w in windows if (reset := self._windows[w][1])}
        rejected = self._blocked() if connected else None
        return {"windows": windows, "resets": resets, "last_rate_limit": self.info if connected else None,
                "blocked": rejected.message if rejected else None,
                "limit_warning": self.limit_warning() if connected else None,
                "warnings": self.warnings() if connected else []}

    def _load(self) -> None:
        try:
            data = json.loads(self.path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return
        if not isinstance(data, dict) or data.get("provider") != self.source:
            return
        now = time.time()
        windows = data.get("windows")
        for window, w in (windows.items() if isinstance(windows, dict) else ()):
            if not (isinstance(w, dict) and WINDOW_NAME.fullmatch(str(window))):
                continue
            util, resets, seen = _fraction(w.get("utilization")), _number(w.get("resets_at")), _number(w.get("observed_at"))
            if util is not None and seen is not None and _current(resets, seen, now):
                self._windows[window] = (util, resets, seen)
        warning = data.get("limit_warning")
        if isinstance(warning, dict):
            limit, seen, resets = warning.get("rate_limit_type"), _number(warning.get("observed_at")), _number(warning.get("resets_at"))
            if isinstance(limit, str) and WINDOW_NAME.fullmatch(limit) and seen is not None and _current(resets, seen, now):
                self._saved_warning = {"rate_limit_type": limit, "utilization": _fraction(warning.get("utilization")),
                                       "resets_at": resets, "observed_at": seen}

    def _save(self) -> None:
        if not self.path:
            return
        warning = self.limit_warning()
        doc = {"version": 1, "provider": self.source,
               "windows": {w: {"utilization": u, "resets_at": r, "observed_at": seen} for w, (u, r, seen) in self._windows.items()},
               "limit_warning": {**warning, "observed_at": self._warning_observed_at()} if warning else None}
        try:
            save_json(self.path, doc)
        except OSError:
            logging.getLogger(__name__).warning("Could not persist Claude usage limits. Keeping them in memory.")

    def _warning_observed_at(self) -> float | None:
        return self.observed_at if self.info else (self._saved_warning or {}).get("observed_at")

    def usage_header(self) -> str | None:
        """``five_hour=0.42;seven_day=0.18``, or None while the CLI has not reported any window."""
        usage = self.usage()
        return ";".join(f"{w}={u:.2f}" for w, u in usage.items()) or None

    def _pause_until(self, report: dict | None, seen: float | None) -> float:
        if not report or seen is None:
            return 0
        reset = report.get("resetsAt")
        if report.get("isUsingOverage") and not self.settings.allow_overage:
            # Only the CLI can tell us when the included allowance resets.
            if self.source == "local" and reset is not None and reset > seen:
                return reset
            return math.inf
        if report.get("status") == "rejected":
            return reset if reset is not None else seen + 60
        return 0

    def _blocked(self) -> AdapterError | None:
        """Only an actual CLI refusal blocks a run. A full meter can still have credits."""
        info = self.info or {}
        now = time.time()
        until = self._pause_until(info, self.observed_at)
        if until <= now:
            return None
        resets = info.get("resetsAt")
        if info.get("isUsingOverage") and not self.settings.allow_overage:
            message = "Claude Code reported paid extra usage. New requests are paused to avoid charges."
        else:
            label = LIMIT_LABELS.get(info.get("rateLimitType"), "usage")
            message = f"Claude Code reached its {label} limit."
        if resets is not None and math.isfinite(until):
            message += time.strftime(" Try again after %Y-%m-%d %H:%M:%S UTC.", time.gmtime(resets))
        err = AdapterError(429, message)
        if math.isfinite(until):
            err.retry_after = math.ceil(until - now)
        return err

    def check(self) -> None:
        if blocked := self._blocked():
            raise blocked

    def limit_warning(self) -> dict | None:
        """The CLI's "approaching a limit" report (status ``allowed_warning``), naming the limit:
        ``{"rate_limit_type": "seven_day", "utilization": 0.27 | None, "resets_at": 1792105200 | None}``.
        None when there is no such report, it names no limit, or the limit has reset since. Before
        this adapter has seen a report, the one a previous run saved (until it resets)."""
        if self.info is None:
            saved = self._saved_warning
            if not saved or not _current(saved["resets_at"], saved["observed_at"], time.time()):
                return None
            return {k: saved[k] for k in ("rate_limit_type", "utilization", "resets_at")}
        info = self.info
        limit = info.get("rateLimitType")
        if info.get("status") != "allowed_warning" or not (isinstance(limit, str) and WINDOW_NAME.fullmatch(limit)):
            return None
        resets = info.get("resetsAt")
        if not _current(resets, self.observed_at, time.time()):
            return None
        return {"rate_limit_type": limit, "utilization": info.get("utilization"), "resets_at": resets}

    def warnings(self) -> list[str]:
        info = self.info or {}
        out = []
        now = time.time()
        if info.get("status") == "allowed_warning" and _current(info.get("resetsAt"), self.observed_at, now):
            # Which limit it is, when the CLI says (e.g. usage-limit-approaching-seven_day).
            warning = self.limit_warning()
            out.append(f"usage-limit-approaching-{warning['rate_limit_type']}" if warning else "usage-limit-approaching")
        for window, (util, reset, seen) in self._windows.items():
            if seen == self.observed_at and _current(reset, seen, now) and util >= self.settings.usage_warning_threshold:
                out.append(f"usage-{window}-{round(util * 100)}pct")
        return out
