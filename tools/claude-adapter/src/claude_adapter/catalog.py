"""Explicit model choices and effort settings reported during Claude Code initialization."""

import os
import re
from dataclasses import dataclass, field

from .config import MODEL_PINS

MODEL_ID = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9._:/\[\]-]{0,255}")


@dataclass
class Catalog:
    choices: dict[str, str] = field(default_factory=dict)
    efforts: dict[str, list[str]] = field(default_factory=dict)
    resolved: dict[str, str] = field(default_factory=dict)
    source: str = "unavailable"
    message: str | None = "Claude Code did not return models. Update Claude Code or configure CLAUDE_ADAPTER_MODELS."
    finish_receipt: bool = False

    def exact_models(self) -> dict[str, list[str] | None]:
        """For a full ID behind aliases, only report capabilities they agree on."""
        exact = {}
        ambiguous = set()
        for key, target in self.resolved.items():
            levels = self.efforts.get(key)
            if target in exact and exact[target] != levels:
                ambiguous.add(target)
            exact[target] = levels
        return {k: v for k, v in exact.items() if k not in ambiguous}

    def all_efforts(self) -> dict[str, list[str]]:
        # A model's own row takes precedence over any alias resolving to it.
        exact = {k: v for k, v in self.exact_models().items() if k not in self.choices and v is not None}
        return {**exact, **self.efforts}

    def configured(self, override: str | None) -> "Catalog":
        if not override:
            return self
        choices = {}
        for item in override.split(","):
            key, _, label = item.strip().partition("=")
            key = key.strip()
            if MODEL_ID.fullmatch(key):
                choices[key] = label.strip() or key
        if not choices:
            return Catalog(message="Invalid CLAUDE_ADAPTER_MODELS. Use comma-separated model IDs.",
                           finish_receipt=self.finish_receipt)
        efforts = {k: v for k, v in self.all_efforts().items() if k in choices}
        resolved = {key: self.resolved[key] for key in choices if key in self.resolved}
        for key in self.exact_models():
            if key in choices and key not in self.choices:
                resolved.setdefault(key, key)
        return Catalog(choices, efforts, resolved, source="configured", message=None, finish_receipt=self.finish_receipt)

    @classmethod
    def from_models(cls, models: object) -> "Catalog":
        result = cls()
        if isinstance(models, list):
            for model in models:
                if not isinstance(model, dict):
                    continue
                key = model.get("value")
                if not isinstance(key, str) or not MODEL_ID.fullmatch(key):
                    continue
                label = model.get("displayName")
                resolved = model.get("resolvedModel")
                if isinstance(resolved, str) and MODEL_ID.fullmatch(resolved):
                    result.resolved[key] = resolved
                result.choices[key] = label if isinstance(label, str) and label.isprintable() and len(label) <= 160 else key
                levels = model.get("supportedEffortLevels")
                if model.get("supportsEffort") is False:
                    result.efforts[key] = []
                elif isinstance(levels, list):
                    # The installed CLI owns its model-specific effort vocabulary.
                    result.efforts[key] = list(dict.fromkeys(
                        v for v in levels if isinstance(v, str) and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}", v)
                    ))
        if result.choices:
            result.source, result.message = "claude_code", None
            # A native pin can replace the alias row with the full IDs.
            # Preserve the CLI's list and annotate only a confirmed target.
            exact = result.exact_models()
            for alias, variable in MODEL_PINS.items():
                pin = os.getenv(variable)
                if alias not in result.choices and pin and pin in exact:
                    result.resolved[alias] = pin
                    if exact[pin] is not None:
                        result.efforts[alias] = exact[pin]
        return result
