//! Claude Code's readiness, account, models and usage, as the bridge reports them.
use super::{ClaudeTransport, adapter_diagnostics, adapter_http_client, project_transport};
use std::collections::BTreeMap;
use std::time::Duration;
use vangogh_runtime::controls::{Plan, RuntimeStatus, UsageWarning, camel_window, usage_windows};

/// `usage.limit_warning` from claude-adapter's status.
fn usage_warning(v: &serde_json::Value) -> Option<UsageWarning> {
    let limit = v["rate_limit_type"].as_str().filter(|l| !l.is_empty())?;
    Some(UsageWarning {
        limit: camel_window(limit),
        utilization: v["utilization"].as_f64().filter(|u| u.is_finite()).map(|u| u.clamp(0.0, 1.0)),
        // Unix seconds.
        resets_at: v["resets_at"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.0)
            .and_then(|s| time::OffsetDateTime::from_unix_timestamp_nanos((s * 1000.0) as i128 * 1_000_000).ok())
            .and_then(|at| at.format(&time::format_description::well_known::Rfc3339).ok()),
    })
}

pub(super) fn failed(message: impl Into<String>) -> RuntimeStatus {
    RuntimeStatus { message: message.into(), ..Default::default() }
}

pub(super) async fn probe(
    url: &str,
    key: Option<&str>,
    refresh: bool,
    managed: bool,
    progress: impl FnOnce(RuntimeStatus),
) -> RuntimeStatus {
    let client = match adapter_http_client(url) {
        Ok(client) => client,
        Err(e) => return failed(e.to_string()),
    };
    let mut v = match adapter_diagnostics(&client, url, key, refresh).await {
        Ok(status) => status,
        Err(e) => return failed(e.to_string()),
    };
    // The CLI's optional plan query can need a network round trip. Publish
    // local readiness immediately and share its bounded refresh across tabs.
    if managed && v["local_turn"] == true && v["usage"]["pending"] == true {
        progress(RuntimeStatus { checking: true, ..claude_info(&v, url, key, managed) });
        let deadline = tokio::time::Instant::now() + Duration::from_secs(7);
        for delay in [500, 1000, 2000, 3000] {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let poll = adapter_diagnostics(&client, url, key, false);
            let Ok(Ok(next)) = tokio::time::timeout_at(deadline, poll).await else {
                break;
            };
            v = next;
            if v["usage"]["pending"] != true {
                break;
            }
        }
        if v["usage"]["pending"] == true {
            v["usage"]["message"] = "Claude Code is connected. Usage could not be refreshed.".into();
        }
    }
    claude_info(&v, url, key, managed)
}

fn claude_info(v: &serde_json::Value, url: &str, key: Option<&str>, managed: bool) -> RuntimeStatus {
    let auth = &v["auth"];
    let method = auth["authMethod"].as_str().unwrap_or("unknown");
    let version = v["claude_code_version"].as_str().map(str::to_string);
    let ready = project_transport(v, url, key, managed);
    let usage = usage_windows(
        v["usage"]["windows"].as_object().into_iter().flatten().filter_map(|(w, u)| Some((w.as_str(), u.as_f64()?))),
    );
    let resets: BTreeMap<_, _> = v["usage"]["resets"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let key = camel_window(key);
            let reset = value.as_f64()?;
            (usage.contains_key(&key) && reset.is_finite() && reset > 0.).then_some((key, reset as i64))
        })
        .collect();
    let models: Option<BTreeMap<String, String>> = serde_json::from_value(v["model_choices"].clone()).ok();
    let catalog_missing = models.as_ref().is_some_and(BTreeMap::is_empty);
    let login_pending = managed && v["local_turn"] == true && v["login_pending"] == true;
    let message = match ready.as_ref() {
        _ if login_pending => "Finish or cancel Claude Code sign-in in Settings → AI.".into(),
        Err(_) if managed && v["local_turn"] == true && auth["nativeAuth"] == "signed_out" => {
            "Sign in with Claude Code, then check again in Settings → AI.".into()
        }
        Err(error) => auth["message"]
            .as_str()
            .filter(|_| auth["programmatic"] == false)
            .map_or_else(|| error.to_string(), str::to_owned),
        Ok(_) if catalog_missing => "Claude Code returned no available models.".into(),
        Ok(ClaudeTransport::LocalTurn) => v["usage"]["message"]
            .as_str()
            .unwrap_or("Using this computer’s Claude Code sign-in. Your account limits apply.")
            .into(),
        Ok(ClaudeTransport::Messages) => format!("Claude Code is connected through {method}."),
    };
    let auth = if login_pending { "signed_out" } else { auth["nativeAuth"].as_str().unwrap_or(method) };
    RuntimeStatus {
        available: !login_pending && ready.is_ok() && !catalog_missing,
        // Any sign-in but the personal subscription is billed to an account.
        plan: match auth {
            "subscription" => Some(Plan::Personal),
            "signed_out" => None,
            _ => Some(Plan::Metered),
        },
        model_choices: models,
        model_resolutions: serde_json::from_value(v["model_resolutions"].clone()).ok(),
        usage_resets: (!resets.is_empty()).then_some(resets),
        extra_usage_enabled: v["usage"]["extra_usage_enabled"].as_bool().filter(|_| managed && v["local_turn"] == true),
        model_efforts: serde_json::from_value(v["model_efforts"].clone()).ok(),
        model_message: v["model_message"].as_str().map(str::to_owned),
        auth: Some(auth.into()),
        login_pending,
        login_error: v["login_error"].as_str().filter(|_| managed).map(str::to_owned),
        message,
        version,
        usage_warning: usage_warning(&v["usage"]["limit_warning"]),
        usage,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_cli_readiness_and_usage_belong_only_to_the_supervised_process() {
        let mut response = serde_json::json!({
            "auth":{"programmatic":true,"loggedIn":true,"nativeAuth":"subscription","authMethod":"claude.ai","apiProvider":"firstParty"},
            "local_turn":true,"finish_receipt":true,"model_choices":{"sonnet":"Sonnet"},
            "usage":{"windows":{"five_hour":0.23},"resets":{"five_hour":1931231280},
                     "message":"Your usage credit settings apply."}
        });
        let probe = |response: &serde_json::Value, managed| {
            claude_info(response, "http://127.0.0.1:6789", Some("private"), managed)
        };
        assert!(!probe(&response, false).available);
        let local = probe(&response, true);
        assert!(local.available);
        assert_eq!(local.message, "Your usage credit settings apply.");
        assert_eq!(local.auth.as_deref(), Some("subscription"));
        assert_eq!(local.plan, Some(Plan::Personal));
        assert_eq!(local.usage["fiveHour"], 0.23);
        assert_eq!(local.usage_resets.unwrap()["fiveHour"], 1931231280);
        assert_eq!(local.extra_usage_enabled, None);
        for enabled in [true, false] {
            response["usage"]["extra_usage_enabled"] = enabled.into();
            let info = serde_json::to_value(probe(&response, true)).unwrap();
            assert_eq!(info["extraUsageEnabled"], enabled);
            assert_eq!(probe(&response, false).extra_usage_enabled, None);
        }
        response["usage"]["extra_usage_enabled"] = "false".into();
        assert_eq!(probe(&response, true).extra_usage_enabled, None);
        response["usage"]["blocked"] = "Claude Code reached its usage limit.".into();
        let paused = probe(&response, true);
        assert!(!paused.available);
        assert!(paused.message.contains("usage limit"));
        assert!(!paused.message.contains("rejected the request"));
    }

    #[test]
    fn only_the_personal_subscription_is_unmetered() {
        let probe = |auth: serde_json::Value| {
            let response = serde_json::json!({"auth": auth, "local_turn": true, "model_choices": {"sonnet": "Sonnet"}});
            claude_info(&response, "http://127.0.0.1:6789", Some("private"), true).plan
        };
        assert_eq!(probe(serde_json::json!({"nativeAuth": "subscription"})), Some(Plan::Personal));
        assert_eq!(probe(serde_json::json!({"nativeAuth": "api_key_helper"})), Some(Plan::Metered));
        assert_eq!(probe(serde_json::json!({"authMethod": "third_party"})), Some(Plan::Metered));
        assert_eq!(probe(serde_json::json!({})), Some(Plan::Metered), "an unknown sign-in may be billed");
        assert_eq!(probe(serde_json::json!({"nativeAuth": "signed_out"})), None);
    }

    #[test]
    fn a_usage_warning_needs_the_limit_it_is_about() {
        let w = usage_warning(&serde_json::json!({"rate_limit_type": "seven_day_opus", "utilization": 1.7}));
        assert_eq!(w, Some(UsageWarning { limit: "sevenDayOpus".into(), utilization: Some(1.0), resets_at: None }));
        // claude-adapter sends null when the CLI named no limit (or it has reset).
        assert_eq!(usage_warning(&serde_json::Value::Null), None);
        assert_eq!(usage_warning(&serde_json::json!({"rate_limit_type": "", "utilization": 0.9})), None);
    }
}
