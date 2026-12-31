"""Runtime settings, read from environment variables (all prefixed CLAUDE_ADAPTER_)."""

import os
import re
from dataclasses import dataclass, field
from pathlib import Path

from .auth import PROVIDER_ENV, PROVIDER_KEYS
from .errors import AdapterError


class ConfigurationError(ValueError):
    """Startup diagnostics that never contain secret values."""


def _env_bool(name: str, default: bool = False) -> bool:
    value = os.getenv(name)
    if value is None:
        return default
    return value.strip().lower() in {"1", "true", "yes", "on"}


def _data_dir() -> Path:
    base = os.getenv("XDG_DATA_HOME") or os.path.join(Path.home(), ".local", "share")
    return Path(base) / "claude-adapter"


@dataclass
class Settings:
    # An explicit binary stays pinned. Otherwise discover the CLI on each refresh.
    claude_bin: str | None = field(default_factory=lambda: os.getenv("CLAUDE_ADAPTER_CLAUDE_BIN") or None)
    host: str = field(default_factory=lambda: os.getenv("CLAUDE_ADAPTER_HOST", "127.0.0.1"))
    port: int = field(default_factory=lambda: int(os.getenv("CLAUDE_ADAPTER_PORT", "8787")))
    # Optional shared secret; when set, requests must send it as x-api-key or a Bearer token.
    api_key: str | None = field(default_factory=lambda: os.getenv("CLAUDE_ADAPTER_API_KEY") or None, repr=False)
    # Non-secret launch identity, not an authentication token.
    instance: str | None = field(default_factory=lambda: os.getenv("CLAUDE_ADAPTER_INSTANCE") or None)
    # Strict mode rejects (400) request params the adapter cannot honour instead of ignoring them.
    strict: bool = field(default_factory=lambda: _env_bool("CLAUDE_ADAPTER_STRICT"))
    # Allow features that rely on undocumented CLI behaviour (each use is flagged in a warning header).
    allow_undocumented: bool = field(default_factory=lambda: _env_bool("CLAUDE_ADAPTER_ALLOW_UNDOCUMENTED", True))
    # Max CLI processes talking to the model at once; extra requests queue. Kept low on purpose.
    max_concurrency: int = field(default_factory=lambda: int(os.getenv("CLAUDE_ADAPTER_MAX_CONCURRENCY", "2")))
    # Max CLI processes kept alive waiting for a client's tool_result.
    max_waiting_tool_calls: int = field(default_factory=lambda: int(os.getenv("CLAUDE_ADAPTER_MAX_WAITING_TOOL_CALLS", "8")))
    # How long a tool call waits for the client's tool_result before its CLI process is stopped.
    tool_result_timeout: float = field(default_factory=lambda: float(os.getenv("CLAUDE_ADAPTER_TOOL_RESULT_TIMEOUT", "300")))
    # Wall-clock limit for one model response, in seconds; 0 disables the limit.
    request_timeout: float = field(default_factory=lambda: float(os.getenv("CLAUDE_ADAPTER_REQUEST_TIMEOUT", "0")))
    # Refuse new requests while the CLI reports the account is on paid extra usage (overage).
    allow_overage: bool = field(default_factory=lambda: _env_bool("CLAUDE_ADAPTER_ALLOW_OVERAGE"))
    # Add a warning header once a usage window passes this fraction.
    usage_warning_threshold: float = field(default_factory=lambda: float(os.getenv("CLAUDE_ADAPTER_USAGE_WARNING", "0.8")))
    # Adapter-owned state: the CLI's working directory and the session index.
    data_dir: Path = field(default_factory=lambda: Path(os.getenv("CLAUDE_ADAPTER_DATA_DIR") or _data_dir()))

    def __post_init__(self) -> None:
        if self.api_key and self.api_key.strip().startswith(PROVIDER_KEYS):
            raise ConfigurationError("Set CLAUDE_ADAPTER_API_KEY to a separate bridge secret. Never use a provider key or subscription token.")

    @property
    def private_launch(self) -> bool:
        # Check after the command line has overridden the configured host.
        # The public health nonce can never double as the private key.
        return (self.host in ("127.0.0.1", "::1") and self.instance != self.api_key
                and bool((self.instance or "").strip()) and bool((self.api_key or "").strip()))

    def require_private_launch(self) -> None:
        if not self.private_launch:
            raise ConfigurationError("Personal Claude Code requires a private, supervised loopback connection.")
        self.allow_overage = False

    @property
    def work_dir(self) -> Path:
        """Empty directory the CLI runs in, so no project CLAUDE.md or settings leak in."""
        return self.data_dir / "work"

    @property
    def index_path(self) -> Path:
        if self.private_launch:
            return self.data_dir / "sessions.sqlite3"
        return self.data_dir / "sessions.json"

    @property
    def models_path(self) -> Path:
        """Model limits (context window, max output) as the CLI last reported them."""
        return self.data_dir / "models.json"

    @property
    def usage_path(self) -> Path:
        """Standalone usage windows and named limit warning."""
        return self.data_dir / "usage.json"


# Common CLI environment excludes adapter credentials, OAuth and billing
# settings. Add only the operator-selected provider's variables for a run.
PASSTHROUGH_ENV = (
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "TZ", "TMPDIR", "SHELL",
    "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "CLAUDE_CODE_SCRIPT_CAPS",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_TELEMETRY", "DISABLE_ERROR_REPORTING",
    "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy",
    "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS",
)
MODEL_PINS = {alias: f"ANTHROPIC_DEFAULT_{alias.upper()}_MODEL" for alias in ("opus", "sonnet", "haiku", "fable")}
NATIVE_MODEL_ENV = (*MODEL_PINS.values(), "ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_MODEL",
                    "CLAUDE_CODE_SUBAGENT_MODEL", "CLAUDE_CODE_EFFORT_LEVEL")
PROJECT_ENV = (
    "CLAUDE_CODE_SHELL", "CLAUDE_CODE_SHELL_PREFIX", "CLAUDE_CODE_STRICT_INLINE_SHELL_RM_PROMPT",
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY", "CLAUDE_CODE_DISABLE_WEB_FETCH", "CLAUDE_CODE_DISABLE_FILE_MENTIONS",
    "CLAUDE_CODE_DISABLE_MODEL_ACCESS_FALLBACK", "CLAUDE_CODE_DISABLE_FAST_MODE",
    "MCP_TIMEOUT", "MCP_CONNECT_TIMEOUT_MS", "MAX_MCP_OUTPUT_TOKENS",
)


def project_env() -> dict[str, str]:
    """Only after project trust and preflight. Never let a project choose which secrets it can inherit."""
    names = set(PROJECT_ENV)
    for raw in os.getenv("CLAUDE_ADAPTER_MCP_ENV", "").split(","):
        key = raw.strip()
        if not key:
            continue
        if (not re.fullmatch(r"[A-Z][A-Z0-9_]*", key) or key in (*PASSTHROUGH_ENV, "ENV", "BASH_ENV", "CDPATH")
                or key.startswith(("CLAUDE", "ANTHROPIC", "OPENAI", "CODEX", "VANGOGH", "AWS", "AZURE",
                                   "CLOUD", "GOOGLE", "LD_", "DYLD_", "NODE", "PYTHON", "UV_"))):
            raise AdapterError(400, "CLAUDE_ADAPTER_MCP_ENV expects custom variable names only. "
                               "Provider, bridge and process settings are reserved.")
        if os.getenv(key, "").strip().startswith(PROVIDER_KEYS):
            raise AdapterError(400, "Do not pass provider credentials through CLAUDE_ADAPTER_MCP_ENV.")
        names.add(key)
    return {key: os.environ[key] for key in names if key in os.environ}


def executable_path() -> str:
    # The CLI and any interpreter in a wrapper's shebang must not resolve
    # differently after the adapter changes into a project directory.
    return os.pathsep.join(path for path in os.get_exec_path() if os.path.isabs(path))


def subprocess_env(extra: dict[str, str] | None = None, *, provider: str | None = None,
                   native_models: bool = False) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if k in PASSTHROUGH_ENV or k.startswith("LC_")}
    env["PATH"] = executable_path() or os.defpath
    if native_models:
        env.update({k: os.environ[k] for k in NATIVE_MODEL_ENV if k in os.environ})
    for key in PROVIDER_ENV.get(provider, ()):
        if key in os.environ:
            env[key] = os.environ[key]
    env.setdefault("LANG", "C.UTF-8")
    env["DISABLE_AUTOUPDATER"] = "1"
    if extra:
        env.update({k: v for k, v in extra.items() if k in ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "MAX_THINKING_TOKENS")})
    return env
