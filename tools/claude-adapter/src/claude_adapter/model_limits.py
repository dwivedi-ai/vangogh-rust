"""Model limits as Claude Code itself reports them.

The CLI's final ``result`` line carries ``modelUsage``: per model, besides token counts,
``contextWindow`` and ``maxOutputTokens`` (Claude Code 2.1.x). The adapter remembers the latest
values per model (and keeps them in ``<data dir>/models.json``, so they survive a restart) and
serves them through the Models API endpoints as ``max_input_tokens`` / ``max_tokens``, the field
names the Anthropic Models API uses. Nothing is guessed: a model the CLI hasn't reported on has
no limits listed.
"""

import json
import logging
import threading
from pathlib import Path

from .storage import save_json


def _positive_int(value) -> int | None:
    return value if isinstance(value, int) and not isinstance(value, bool) and value > 0 else None


class ModelLimits:
    def __init__(self, path: Path):
        self.path = path
        self._lock = threading.Lock()
        self._limits: dict[str, dict[str, int]] = {}
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            for model, limits in (data.get("models") or {}).items():
                clean = {k: v for k, v in (limits or {}).items() if k in ("context_window", "max_output_tokens") and _positive_int(v)}
                if isinstance(model, str) and clean:
                    self._limits[model] = clean
        except (OSError, ValueError, AttributeError):
            pass

    def observe_result(self, result: dict | None) -> None:
        """Record the limits in a CLI ``result`` line's ``modelUsage`` (under the model key and its
        ``canonicalModel``)."""
        changed = False
        model_usage = (result or {}).get("modelUsage")
        if not isinstance(model_usage, dict):
            return
        with self._lock:
            for key, usage in model_usage.items():
                if not isinstance(usage, dict):
                    continue
                limits = {}
                if window := _positive_int(usage.get("contextWindow")):
                    limits["context_window"] = window
                if out := _positive_int(usage.get("maxOutputTokens")):
                    limits["max_output_tokens"] = out
                if not limits:
                    continue
                names = {key, usage.get("canonicalModel")}
                for name in (n for n in names if isinstance(n, str) and n):
                    if self._limits.get(name) != limits:
                        self._limits[name] = limits
                        changed = True
            if changed:
                self._save()

    def get(self, model: str) -> dict[str, int] | None:
        with self._lock:
            limits = self._limits.get(model)
            return dict(limits) if limits else None

    def models(self) -> list[str]:
        with self._lock:
            return sorted(self._limits)

    def _save(self) -> None:
        try:
            save_json(self.path, {"version": 1, "models": self._limits})
        except OSError:
            logging.getLogger(__name__).warning("Could not persist Claude model limits. Keeping them in memory.")
