"""Billing is selected by the operator. Never use a Claude subscription as a fallback."""

import os

from .errors import AdapterError

# Distinguish developer credentials from OAuth, administration and other
# providers. A CLI helper still owns its credentials and their verification.
WRONG_DEVELOPER_KEY = ("sk-ant-oat", "sk-ant-ort", "sk-ant-admin", "sk-proj-", "sk-svcacct-")
PROVIDER_KEYS = ("sk-ant-api", *WRONG_DEVELOPER_KEY)

# Never send one provider's credentials to another. Cloud auth discovery
# (profiles, CLI login, managed identity) remains the native CLI's job.
PROVIDER_ENV = {
    "anthropic": ("ANTHROPIC_API_KEY",),
    "bedrock": (
        "CLAUDE_CODE_USE_BEDROCK", "AWS_PROFILE", "AWS_REGION", "AWS_DEFAULT_REGION",
        "AWS_CONFIG_FILE", "AWS_SHARED_CREDENTIALS_FILE", "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN", "AWS_BEARER_TOKEN_BEDROCK",
        "AWS_ROLE_ARN", "AWS_WEB_IDENTITY_TOKEN_FILE",
    ),
    "vertex": (
        "CLAUDE_CODE_USE_VERTEX", "ANTHROPIC_VERTEX_PROJECT_ID", "CLOUD_ML_REGION",
        "GOOGLE_APPLICATION_CREDENTIALS", "GOOGLE_CLOUD_PROJECT", "CLOUDSDK_CONFIG",
    ),
    "foundry": (
        "CLAUDE_CODE_USE_FOUNDRY", "ANTHROPIC_FOUNDRY_RESOURCE", "ANTHROPIC_FOUNDRY_API_KEY",
        "AZURE_CLIENT_ID", "AZURE_TENANT_ID", "AZURE_CLIENT_SECRET", "AZURE_FEDERATED_TOKEN_FILE",
        "AZURE_CONFIG_DIR",
    ),
}


def selected_provider() -> str:
    provider = os.environ.get("CLAUDE_ADAPTER_PROVIDER", "").strip().lower()
    return provider if provider == "local" or provider in PROVIDER_ENV else "unconfigured"


def native_auth(auth: object) -> str:
    if not isinstance(auth, dict):
        return "unknown"
    if auth.get("loggedIn") is False:
        return "signed_out"
    if auth.get("loggedIn") is not True:
        return "unknown"
    method = auth.get("authMethod")
    if auth.get("subscriptionType") or method in ("claude.ai", "oauth_token", "oauth"):
        return "subscription"
    return method if method in ("api_key", "api_key_helper", "third_party") else "unknown"


def unavailable(provider: str, message: str, native: str = "unknown") -> dict:
    return {"loggedIn": False, "programmatic": False, "authMethod": "unsupported",
            "apiProvider": provider, "nativeAuth": native, "message": message}


def configuration_error(provider: str, env: dict, *, native_settings: bool = False) -> str | None:
    if provider == "local":
        if not native_settings or any(env.get(k) for k in (
            "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_PROFILE", "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY",
        )):
            return "A private Claude Code turn requires the installed CLI's own sign-in."
        return None
    if provider == "unconfigured":
        return ("Choose CLAUDE_ADAPTER_PROVIDER=anthropic, bedrock, vertex or foundry for metered use. "
                "The standalone Messages service cannot use a Claude subscription.")
    if provider == "anthropic":
        key = env.get("ANTHROPIC_API_KEY", "").strip()
        if (not key and not native_settings) or key.startswith(WRONG_DEVELOPER_KEY):
            return "Set your own Claude Console API key in ANTHROPIC_API_KEY for metered API access."
    else:
        switch = PROVIDER_ENV[provider][0]
        if env.get(switch) != "1":
            return f"Configure {provider} credentials in Claude Code and set {switch}=1."
        key = {"foundry": "ANTHROPIC_FOUNDRY_API_KEY", "bedrock": "AWS_BEARER_TOKEN_BEDROCK"}.get(provider)
        if key and env.get(key, "").strip().startswith(PROVIDER_KEYS):
            return f"Configure {key} with a credential issued by {provider}."
    return None


# Claude Code names the largest Max plan differently in different answers: "max" in
# `auth status`, "Claude Ultra" when a session starts. Compare the plan, not its label.
PERSONAL_PLANS = {"pro": "pro", "max": "max", "ultra": "max"}


def plan_name(label: object) -> str | None:
    return PERSONAL_PLANS.get(label.lower().removeprefix("claude ")) if isinstance(label, str) else None


def personal_plan(account: object) -> str | None:
    """Only the CLI identifies the account. Never retain identifiers or inspect its credential store."""
    if not isinstance(account, dict) or account.get("apiProvider") != "firstParty":
        return None
    if any(account.get(k) not in (None, "none") for k in ("apiKeySource", "tokenSource")):
        return None
    return plan_name(account.get("subscriptionType"))


def check_local_session(payload: dict, plan: str) -> None:
    """The actual CLI process must confirm the same personal billing mode before any user input."""
    if not plan or personal_plan(payload.get("account")) != plan:
        raise AdapterError(403, "Claude Code did not confirm the same personal sign-in. Check its account and project settings.")
    if payload.get("fast_mode_state") != "off":
        raise AdapterError(403, "Claude Code must confirm Fast mode is off before this request. Check its settings.")


def verified(provider: str, auth: object, *, native_settings: bool = False) -> dict:
    # Build the public status from a closed set of fields. CLI auth output can
    # include private account metadata. Never echo it, even on failure.
    method = "api_key" if provider == "anthropic" else "third_party"
    expected = "firstParty" if provider == "anthropic" else provider
    native = native_auth(auth)
    if provider == "local":
        plan = personal_plan(auth)
        if native_settings and plan and native == "subscription" and auth.get("authMethod") == "claude.ai":
            return {"loggedIn": True, "programmatic": True, "authMethod": "claude.ai", "apiProvider": "firstParty",
                    "nativeAuth": native, "subscriptionType": plan,
                    "message": "Claude Code confirmed a personal sign-in. Your plan limits and usage credit settings apply."}
        return unavailable(provider, "Sign in to Claude Code with your personal Claude account. "
                           "Check for API, cloud or token overrides. No paid fallback was selected.", native)
    if provider == "anthropic":
        # Project runs load the user's CLI settings. Claude Code owns the
        # helper and its result. Never run a helper or read its key here.
        matches = isinstance(auth, dict) and (
            (native == "api_key" and auth.get("apiKeySource") == "ANTHROPIC_API_KEY") or
            (native_settings and native == "api_key_helper" and auth.get("apiKeySource") == "apiKeyHelper")
        )
    else:
        matches = native == "third_party"
    if (provider not in PROVIDER_ENV or not matches or not isinstance(auth, dict)
            or auth.get("apiProvider") != expected):
        return unavailable(provider, "Claude Code did not confirm the selected API or cloud configuration. "
                           "Check your metered provider settings. Subscription login is unsupported here.", native_auth(auth))
    return {"loggedIn": True, "programmatic": True, "authMethod": method, "apiProvider": provider,
            "nativeAuth": native, "message": f"Claude Code is configured for metered {provider} use. "
                                           "Access is checked when you send a prompt."}
