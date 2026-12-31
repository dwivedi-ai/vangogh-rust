//! A short public reference is a deliberate project asset. The host owns the
//! directory and publication. The model cannot choose a path or start a fetch.
use super::{ToolDef, fetch, slug, source_url};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const SAVE_REFERENCE: &str = "save_reference";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextReference {
    pub title: String,
    pub summary: String,
    pub url: String,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub license: String,
}

impl TextReference {
    pub fn filename(&self) -> String {
        format!("ref-{}.txt", slug(&self.title))
    }

    pub(super) fn parse(input: &Value) -> Result<Self, String> {
        let mut item: Self =
            serde_json::from_value(input.clone()).map_err(|_| "Use a title, short summary and public URL")?;
        item.url = public(&item.url).ok_or("Supply one public HTTP or HTTPS source URL")?;
        item.title = text(&item.title, 140)?;
        item.summary = text(&item.summary, 2_000)?;
        for field in [&mut item.attribution, &mut item.license] {
            if field.trim().is_empty() {
                *field = "unknown".into();
            } else if let Some(url) = public(field) {
                *field = url;
            } else {
                *field = text(field, 1000)?;
            }
        }
        Ok(item)
    }
}

fn text(value: &str, max: usize) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(format!("Use one line of 1–{max} characters"));
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("https:") || lower.contains("http:") {
        return Err("Keep URLs in the source field, separate from the short description".into());
    }
    Ok(value.to_owned())
}

pub(super) fn public(raw: &str) -> Option<String> {
    let url = source_url(raw)?;
    let parsed = reqwest::Url::parse(&url).ok()?;
    let host = parsed.host_str()?.trim_matches(['[', ']']).trim_end_matches('.');
    let invalid = match host.parse() {
        Ok(ip) => fetch::private(ip),
        Err(_) => !host.contains('.') || host.ends_with(".localhost") || host.ends_with(".local"),
    };
    (!invalid && url.len() <= 1000).then_some(url)
}

pub(crate) fn reference_def() -> ToolDef {
    ToolDef {
        name: SAVE_REFERENCE.into(),
        description: "On request save inert text in assets/references. No fetch. One line, no secrets or embedded URLs. Cite returned ID and hash. Canvas undo keeps it.".into(),
        input_schema: json!({
            "type":"object","properties":{
                "title":{"type":"string","maxLength":140},"summary":{"type":"string","maxLength":2000},
                "url":{"type":"string"},"attribution":{"type":"string"},"license":{"type":"string"}
            },"required":["title","summary","url"],"additionalProperties":false
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_never_choose_paths_or_keep_private_url_parts() {
        let mut input = json!({"title":"../A/../../B.sh", "summary":"Label checkout methods", "url":"https://user:private@example.org/pay?secret=private#private"});
        let item = TextReference::parse(&input).unwrap();
        assert_eq!(item.filename(), "ref-a-b-sh.txt");
        assert_eq!(item.url, "https://example.org/pay");
        for (field, value) in [
            ("url", "http://127.0.0.1"),
            ("url", "https://localhost/"),
            ("url", "file:///tmp/design"),
            ("summary", "A link https://example.org?secret=private"),
            ("title", "bad\nfile"),
            ("path", "../../outside"),
        ] {
            let mut bad = input.clone();
            bad[field] = json!(value);
            assert!(TextReference::parse(&bad).is_err());
        }
        input["summary"] = json!("💳".repeat(2001));
        assert!(TextReference::parse(&input).is_err());
    }
}
