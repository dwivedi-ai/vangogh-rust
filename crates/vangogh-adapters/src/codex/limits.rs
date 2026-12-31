//! Only record usage reported by Codex. A full percentage or elapsed
//! reset time never proves that included usage is available or exhausted.
use super::*;

const MAX_WINDOWS: usize = 128;

impl Codex {
    pub(super) fn observe_limits(&self, turn: &mut Turn, limits: &Value) {
        let mut observed = Catalog::default();
        observed.observe_snapshot(limits, None);
        if let Ok(mut cached) = self.catalog.try_lock()
            && let Some(entry) = cached.as_mut()
        {
            entry.catalog.observe_snapshot(limits, None);
        }
        if !observed.usage.is_empty() {
            turn.usage_windows = observed.usage.into_iter().collect();
        }
    }
}

impl Catalog {
    pub(super) fn observe_account(&mut self, data: &Value) {
        self.observe_snapshot(&data["rateLimits"], None);
        if let Some(buckets) = data["rateLimitsByLimitId"].as_object() {
            for (id, snapshot) in buckets {
                self.observe_snapshot(snapshot, Some(id));
            }
        }
        if data["ordinaryUsageAllowed"] == false && self.usage_message.is_none() {
            self.usage_message = Some(
                "Codex reports that included usage is unavailable. Check your account limits and credit settings.",
            );
        }
    }

    fn observe_snapshot(&mut self, limits: &Value, bucket: Option<&str>) {
        // A sparse update has no authority to clear a previous spend warning.
        if limits["spendControlReached"] == true {
            self.usage_message = Some("Codex reports a spending limit. Check the account in Codex.");
        } else if limits["rateLimitReachedType"].is_string() && self.usage_message.is_none() {
            self.usage_message = Some("Codex reports a usage limit. Check the account in Codex.");
        }
        let id = limits["limitId"].as_str().or(bucket).unwrap_or("codex");
        if id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
            self.usage_message.get_or_insert("Codex reported an unrecognized usage window.");
            return;
        }
        for kind in ["primary", "secondary"] {
            let window = &limits[kind];
            let Some(used) = window["usedPercent"].as_f64().filter(|v| *v >= 0.) else { continue };
            let mut key = match window["windowDurationMins"].as_u64() {
                Some(300) => "five_hour".to_string(),
                Some(10080) => "seven_day".to_string(),
                Some(minutes) => format!("{minutes}_minutes"),
                None => kind.to_owned(),
            };
            if id != "codex" && !id.is_empty() {
                key = format!("{key}_{id}");
            }
            if self.usage.len() >= MAX_WINDOWS && !self.usage.contains_key(&key) {
                self.usage_message.get_or_insert("Only the first 128 Codex usage windows are shown.");
                return;
            }
            self.usage.insert(key.clone(), used / 100.);
            if let Some(reset) = window["resetsAt"].as_i64().filter(|t| *t > 0) {
                self.resets.insert(key, reset);
            } else {
                self.resets.remove(&key);
            }
        }
    }
}

impl Rpc {
    pub(super) async fn limits(&mut self) -> Option<Value> {
        let read = self.call("account/rateLimits/read", json!({"excludeResetCreditDetails":true}));
        match tokio::time::timeout(Duration::from_secs(3), read).await {
            Ok(Ok(data)) => return Some(data),
            Ok(Err(_)) => tracing::debug!("Codex usage windows unavailable"),
            Err(_) => tracing::debug!("Codex usage lookup timed out"),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_buckets_stay_distinct_and_never_imply_recovery() {
        let mut catalog = Catalog::default();
        catalog.observe_account(&json!({
            "ordinaryUsageAllowed":null,
            "rateLimits":{"primary":{"windowDurationMins":300,"usedPercent":100,"resetsAt":12}},
            "rateLimitsByLimitId":{"other":{"primary":{"windowDurationMins":300,"usedPercent":32}}}
        }));
        assert_eq!(catalog.usage["five_hour"], 1.);
        assert_eq!(catalog.usage["five_hour_other"], 0.32);
        assert_eq!(catalog.resets["five_hour"], 12);
        assert!(catalog.usage_message.is_none());
        catalog.observe_account(&json!({"ordinaryUsageAllowed":false}));
        assert!(catalog.usage_message.unwrap().contains("included usage"));
        catalog.observe_snapshot(&json!({"spendControlReached":true}), None);
        catalog.observe_snapshot(
            &json!({
                "spendControlReached": null, "primary":{"windowDurationMins":300,"usedPercent":1}
            }),
            None,
        );
        assert!(catalog.usage_message.unwrap().contains("spending limit"));
        assert!(catalog.resets.is_empty());
    }
}
