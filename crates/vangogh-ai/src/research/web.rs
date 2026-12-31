//! Provider web activity is evidence about sources, never a replayable design
//! command. Only public URLs go into receipts. A digest of the exact URL keeps
//! distinct signed resources apart when grading a note in the current run.

use super::{ASSET_SOURCE, FETCH, SAVE, SAVE_DESIGN_NOTE, SAVE_REFERENCE, Spent, source_url};
use crate::agent::Step;
use crate::messages::Message;
#[cfg(test)]
use crate::messages::StreamEvent;
use serde_json::{Value, json};
use std::collections::BTreeSet;

use vangogh_runtime::web::Action;
pub use vangogh_runtime::web::{WebActivity, key};

impl Spent {
    /// Count observed actions even if the provider only supplied an opaque
    /// reference. Opaque references cannot establish a checked citation.
    pub fn record(&mut self, web: WebActivity) -> String {
        let set = match web.action {
            Action::Search(n) => {
                self.searches = self.searches.saturating_add(n);
                &mut self.found
            }
            Action::Page { confirmed } => {
                self.page_reads = self.page_reads.saturating_add(1);
                if confirmed { &mut self.opened } else { &mut self.requested }
            }
        };
        let mut citations = String::new();
        for (key, url) in web.sources {
            // Ordinary design runs can have unlimited turns. Keep bounded
            // citation verification state even for a very long session.
            if set.len() < 8192 {
                set.insert(key);
            }
            if !citations.is_empty() {
                citations.push('\n');
            }
            citations.push_str(&url);
        }
        citations
    }
}

fn redact_url(value: &mut Value) {
    *value = value.as_str().and_then(source_url).map(Value::String).unwrap_or(Value::Null);
}

fn redact_input(tool: &str, input: &mut Value) {
    match tool {
        SAVE_REFERENCE => {
            // Keep only the public citation. Exact text is already pinned by
            // the returned asset ID; failed submissions may contain secrets.
            *input = serde_json::json!({"url":input["url"].as_str().and_then(super::reference::public)});
        }
        FETCH => {
            if let Some(url) = input.get_mut("url") {
                redact_url(url);
            }
        }
        ASSET_SOURCE => {
            if let Some(origin) = input.get_mut("origin").filter(|v| *v != "generated") {
                redact_url(origin);
            }
            for key in ["attribution", "license"] {
                if let Some(public) = input[key].as_str().and_then(source_url) {
                    input[key] = Value::String(public);
                }
            }
        }
        SAVE | SAVE_DESIGN_NOTE => {
            if let Some(findings) = input.get_mut("findings").and_then(Value::as_array_mut) {
                for finding in findings {
                    if let Some(url) = finding.get_mut("url") {
                        redact_url(url);
                    }
                    if let Some(source) = finding["source"].as_str().and_then(source_url) {
                        finding["source"] = Value::String(source);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The live bridge needs exact server blocks through the last tool response.
/// Omit those blocks, query strings and raw page bodies from durable replay.
pub(crate) fn prepare_history(messages: &mut Vec<Message>, steps: &mut [Step]) {
    let mut pages = BTreeSet::new();
    for step in steps {
        redact_input(&step.tool, &mut step.input);
        if step.tool == FETCH {
            step.result = step.summary.clone();
        }
    }
    for message in messages.iter_mut() {
        message.content.retain_mut(|block| {
            match block["type"].as_str() {
                Some("tool_use") => {
                    if let Some(tool @ (FETCH | ASSET_SOURCE | SAVE | SAVE_DESIGN_NOTE | SAVE_REFERENCE)) =
                        block["name"].as_str()
                    {
                        if tool == FETCH
                            && let Some(id) = block["id"].as_str()
                        {
                            pages.insert(id.to_owned());
                        }
                        let name = tool.to_owned();
                        if let Some(input) = block.get_mut("input") {
                            redact_input(&name, input);
                        }
                    }
                }
                Some("tool_result") if block["tool_use_id"].as_str().is_some_and(|id| pages.remove(id)) => {
                    block["content"] = json!([{"type":"text","text":"[page body omitted from saved history]"}]);
                }
                _ => {}
            }
            true
        });
    }
    messages.retain(|m| !m.content.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::Role;
    use vangogh_adapters::claude::wire::Accumulator;

    #[test]
    fn stream_only_records_completed_successes_and_preserves_exact_resource_identity() {
        let url = "https://user:secret@example.org/article?key=private#mark";
        let blocks = [
            json!({"type":"server_tool_use","id":"unfinished","name":"web_fetch","input":{"url":url}}),
            json!({"type":"web_fetch_tool_result","tool_use_id":"err","content":{"type":"web_fetch_tool_result_error","url":url}}),
            json!({"type":"web_search_tool_result","tool_use_id":"denied","is_error":true,"content":[]}),
            json!({"type":"web_search_tool_result","tool_use_id":"s","content":[
                {"type":"web_search_result","url":url,"title":"private"},
                {"type":"other","url":"https://example.org/other"}
            ]}),
            json!({"type":"web_fetch_tool_result","tool_use_id":"f","content":{"type":"web_fetch_result","url":url}}),
        ];
        let mut acc = Accumulator::default();
        let mut spent = Spent::default();
        let mut failed = 0;
        for (index, block) in blocks.iter().enumerate() {
            let event = acc.push(&json!({"type":"content_block_start","index":index,"content_block":block})).unwrap();
            assert!(!matches!(event, Some(StreamEvent::Native { .. })));
            let event = acc.push(&json!({"type":"content_block_stop","index":index})).unwrap();
            assert!(!format!("{event:?}").contains("private"));
            match event {
                Some(StreamEvent::Native { web: Some(web), ok: true, .. }) => {
                    assert_eq!(spent.record(web), "https://example.org/article");
                }
                Some(StreamEvent::Native { web: None, ok: false, .. }) => failed += 1,
                None if index == 0 => {}
                other => panic!("unexpected event {other:?}"),
            }
        }
        assert_eq!(failed, 2);
        assert_eq!((spent.searches, spent.page_reads), (1, 1));
        assert_eq!(spent.opened, BTreeSet::from([key(url)]));
        assert_eq!(spent.found, spent.opened);
        assert!(!spent.opened.contains(&key("https://example.org/article?key=other")));
    }

    #[test]
    fn saved_asset_credits_keep_generated_and_public_source_identity_only() {
        let url = "https://user:private@example.org/path?key=private#private";
        let mut messages = vec![Message {
            role: Role::Assistant,
            content: vec![
                json!({"type":"tool_use","name":ASSET_SOURCE,"input":{"origin":url,"attribution":url,"license":"Unknown"}}),
                json!({"type":"tool_use","name":ASSET_SOURCE,"input":{"origin":"generated"}}),
            ],
        }];
        prepare_history(&mut messages, &mut []);
        assert!(!format!("{messages:?}").contains("private"));
        assert_eq!(messages[0].content[0]["input"]["origin"], "https://example.org/path");
        assert_eq!(messages[0].content[1]["input"]["origin"], "generated");
    }

    #[test]
    fn replay_omits_raw_web_blocks_and_page_bodies_but_keeps_tool_pairs_and_findings() {
        let url = "https://user:private@example.org/path?key=private#private";
        let mut messages = vec![
            Message {
                role: Role::Assistant,
                content: vec![
                    json!({"type":"server_tool_use","name":"web_search","input":{"query":"private"}}),
                    json!({"type":"web_search_tool_result","content":[{"url":url}]}),
                    json!({"type":"tool_use","id":"read","name":FETCH,"input":{"url":url}}),
                    json!({"type":"tool_use","id":"note","name":SAVE_DESIGN_NOTE,"input":{"findings":[{"url":url,"finding":"Keep this"}]}}),
                ],
            },
            Message {
                role: Role::User,
                content: vec![
                    json!({"type":"tool_result","tool_use_id":"read","content":"private body"}),
                    json!({"type":"tool_result","tool_use_id":"note","content":"Saved R-001"}),
                ],
            },
        ];
        let mut steps = [
            Step {
                effect: Default::default(),
                tool: FETCH.into(),
                input: json!({"url":url}),
                ok: true,
                result: "private body".into(),
                summary: "read https://example.org/path".into(),
            },
            Step {
                effect: Default::default(),
                tool: SAVE.into(),
                input: json!({"findings":[{"url":url}]}),
                ok: true,
                result: "Saved".into(),
                summary: "Saved".into(),
            },
        ];
        vangogh_adapters::claude::web::redact(&mut messages);
        prepare_history(&mut messages, &mut steps);
        assert!(!format!("{steps:?}{messages:?}").contains("private"));
        assert_eq!(messages[0].content.len(), 2);
        for i in 0..2 {
            assert_eq!(messages[0].content[i]["id"], messages[1].content[i]["tool_use_id"]);
        }
        let finding = &messages[0].content[1]["input"]["findings"][0];
        assert_eq!(finding["url"], "https://example.org/path");
        assert_eq!(finding["finding"], "Keep this");
        assert_eq!(messages[1].content[1]["content"], "Saved R-001");
    }
}
