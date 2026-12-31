//! Provider actions are observations, never design commands or replayable tool calls.
//! Do not persist raw commands, arguments, prompts, URLs, diffs or native results.
use crate::messages::{NativeAction, NativeEffect, StreamEvent};
use serde_json::Value;
use vangogh_runtime::web::WebActivity;

fn action(item: &Value) -> Option<&str> {
    let kind = item["type"].as_str()?;
    match kind {
        // Dynamic design tools have their own receipts, including their draft operations.
        "dynamicToolCall" | "functionCallOutput" | "userMessage" | "agentMessage" | "reasoning" | "plan"
        | "hookPrompt" | "enteredReviewMode" | "exitedReviewMode" | "contextCompaction" | "sleep" => None,
        _ if kind.is_empty() || kind.len() > 80 || !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => {
            None
        }
        _ => Some(kind),
    }
}

/// What a Codex item does, for vanGogh's receipt.
fn native_action(kind: &str) -> NativeAction {
    match kind {
        "fileChange" => NativeAction::new(NativeEffect::Files, "Files"),
        "webSearch" => NativeAction::new(NativeEffect::Web, "Web"),
        "commandExecution" => NativeAction::new(NativeEffect::External, "Command"),
        "mcpToolCall" => NativeAction::new(NativeEffect::External, "MCP"),
        "imageGeneration" => NativeAction::new(NativeEffect::External, "Image generation"),
        "collabAgentToolCall" => NativeAction::new(NativeEffect::External, "Delegation"),
        _ => NativeAction::new(NativeEffect::External, kind),
    }
}

pub(super) fn started(item: &Value) -> Option<StreamEvent> {
    let kind = action(item)?;
    let id = item["id"].as_str()?.to_owned();
    Some(StreamEvent::ToolUseStarted { id, name: format!("native.{kind}"), native: Some(native_action(kind)) })
}

pub(super) fn completed(item: &Value) -> Option<StreamEvent> {
    let kind = action(item)?;
    let status = item["status"].as_str();
    let ok = matches!(status, None | Some("completed"))
        && item["error"].is_null()
        && item["failure"].is_null()
        && item["success"] != false
        && item["result"]["isError"] != true
        && item["exitCode"].as_i64().is_none_or(|code| code == 0);
    let web = (kind == "webSearch" && ok).then(|| web_action(item));
    let picture = (kind == "imageGeneration" && ok).then(|| item["savedPath"].as_str().map(Into::into)).flatten();
    let detail = match kind {
        "fileChange" => files(&item["changes"]),
        "commandExecution" => match item["exitCode"].as_i64() {
            Some(code) => format!("Shell command (exit {code})"),
            None => "Shell command".into(),
        },
        "mcpToolCall" => format!("MCP · {} / {}", label(&item["server"]), label(&item["tool"])),
        "collabAgentToolCall" => format!("Agent · {}", label(&item["tool"])),
        "subAgentActivity" => "Agent activity".into(),
        "webSearch" => web.as_ref().map(WebActivity::summary).unwrap_or_else(|| "Web search".into()),
        "imageView" => format!("View image · {}", label(&item["path"])),
        "imageGeneration" if ok && item["savedPath"].is_string() => {
            format!("Generated image · {}", label(&item["savedPath"]))
        }
        "imageGeneration" => "Image generation".into(),
        _ => format!("Native action · {kind}"),
    };
    let summary = match (ok, status) {
        (true, _) => detail,
        (false, Some("declined")) => format!("Declined · {detail}"),
        _ => format!("Unsuccessful · {detail}"),
    };
    Some(StreamEvent::Native { name: format!("native.{kind}"), action: native_action(kind), ok, summary, web, picture })
}

/// Codex can finish a picture and fail to save it.
pub(super) fn lost_picture(event: &StreamEvent) -> Option<String> {
    let lost =
        matches!(event, StreamEvent::Native { name, ok: true, picture: None, .. } if name == "native.imageGeneration");
    lost.then(|| "Codex made a picture but gave no file for it, so it isn't in the project's assets.".into())
}

fn web_action(item: &Value) -> WebActivity {
    let action = &item["action"];
    if matches!(action["type"].as_str(), Some("openPage" | "findInPage")) || action["url"].is_string() {
        // In app-server 0.177.1 both failed and successful web requests
        // become item/completed without a result status.
        return WebActivity::page(action["url"].as_str(), item["success"] == true);
    }
    let count = action["queries"].as_array().map_or(1, Vec::len);
    let sources = item["results"].as_array().into_iter().flatten().filter_map(|result| result["url"].as_str());
    WebActivity::search(count, sources)
}

fn files(changes: &Value) -> String {
    let Some(files) = changes.as_array().filter(|f| !f.is_empty()) else { return "File changes".into() };
    let mut lines = vec![];
    for file in files.iter().take(8) {
        let path = label(&file["path"]);
        let kind = &file["kind"];
        lines.push(match kind["type"].as_str() {
            Some("add") => format!("Add {path}"),
            Some("delete") => format!("Delete {path}"),
            Some("update") if kind["move_path"].is_string() => format!("Move {path} → {}", label(&kind["move_path"])),
            _ => format!("Update {path}"),
        });
    }
    if files.len() > lines.len() {
        lines.push(format!("+{} more", files.len() - lines.len()));
    }
    lines.join(" · ")
}

fn label(value: &Value) -> String {
    let s = value.as_str().unwrap_or("unknown");
    if s.contains("://") {
        return "[URL omitted]".into();
    }
    let mut chars = s.split(['?', '#']).next().unwrap_or("").chars().filter(|c| !c.is_control());
    let mut short = chars.by_ref().take(200).collect::<String>();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_finished_picture_comes_with_its_file() {
        let file = Some("/pictures/a.png");
        for (kind, status, path, picture, lost) in [
            ("imageGeneration", "completed", file, file, false),
            ("imageGeneration", "failed", file, None, false),
            ("imageGeneration", "completed", None, None, true),
            ("imageView", "completed", file, None, false),
        ] {
            let event = completed(&json!({"type":kind,"status":status,"savedPath":path})).unwrap();
            assert_eq!(lost_picture(&event).is_some(), lost, "{kind} {status}");
            let StreamEvent::Native { picture: got, .. } = event else { panic!() };
            assert_eq!(got, picture.map(Into::into), "{kind} {status}");
        }
    }

    #[test]
    fn native_web_queries_and_page_attempts_are_counted_without_inventing_checked_sources() {
        let mut spent = vangogh_ai::research::Spent::default();
        let page = "https://example.org/guide?token=private";
        let events = [
            json!({"type":"webSearch","action":{"type":"search","queries":["private","second"]},
                "results":[{"url":page,"body":"private"},{"text":"https://example.org/uncited"}]}),
            json!({"type":"webSearch","action":{"type":"openPage","url":page}}),
            json!({"type":"webSearch","action":{"type":"findInPage","url":"ref:1","pattern":"private"}}),
            json!({"type":"webSearch","status":"declined","action":{"type":"openPage","url":page}}),
        ];
        for (i, item) in events.iter().enumerate() {
            let event = completed(item).unwrap();
            assert!(!format!("{event:?}").contains("private"));
            let StreamEvent::Native { ok, summary, web, .. } = event else { panic!() };
            if i == 3 {
                assert!(!ok && web.is_none());
                continue;
            }
            assert!(ok);
            if i > 0 {
                assert!(summary.contains("result unconfirmed"));
            }
            let sources = spent.record(web.unwrap());
            assert_eq!(sources, if i < 2 { "https://example.org/guide" } else { "" });
        }
        assert_eq!((spent.searches, spent.page_reads), (2, 2));
        let dir = tempfile::tempdir().unwrap();
        let library = vangogh_ai::research::Library { dir: dir.path().into(), ..Default::default() };
        let note = json!({"title":"Guide","question":"Check?","answer":"Unconfirmed","confidence":"low",
            "findings":[{"finding":"Flow","grade":"C","source":"Guide","url":page,"soWhat":"Review"}]});
        let receipt = vangogh_ai::research::save_design_note(&library, &spent, &note).unwrap();
        assert!(receipt.contains("1 secondary"), "{receipt}");
        let body = vangogh_ai::research::read_note(dir.path(), &json!({"id":"R-001"})).unwrap();
        assert!(body.contains("access unconfirmed") && body.contains("[S]"));
        assert!(!body.contains("private"));
    }

    #[test]
    fn receipts_only_include_safe_fields_and_preserve_failure() {
        use NativeEffect::{External, Files, Web};
        for (item, expected, success, (effect, label)) in [
            (
                json!({"type":"commandExecution","command":"TOKEN=secret","aggregatedOutput":"secret","exitCode":1}),
                "exit 1",
                false,
                (External, "Command"),
            ),
            (
                json!({"type":"fileChange","status":"declined","changes":[{"path":"assets/a","diff":"secret","kind":{"type":"delete"}}]}),
                "Declined · Delete assets/a",
                false,
                (Files, "Files"),
            ),
            (
                json!({"type":"webSearch","query":"secret","action":{"url":"https://me:secret@example.org/a?key=secret"}}),
                "example.org",
                true,
                (Web, "Web"),
            ),
            (
                json!({"type":"mcpToolCall","server":"Calendar","tool":"read","arguments":{"key":"secret"},"result":{"isError":true}}),
                "Calendar / read",
                false,
                (External, "MCP"),
            ),
            (json!({"type":"newNativeTool","result":"secret"}), "newNativeTool", true, (External, "newNativeTool")),
        ] {
            let Some(StreamEvent::Native { action, ok, summary, .. }) = completed(&item) else { panic!() };
            assert_eq!(action, NativeAction::new(effect, label));
            assert_eq!(ok, success);
            assert!(summary.contains(expected), "{summary}");
            assert!(!summary.contains("secret"));
            let mut started_item = item.clone();
            started_item["id"] = "x".into();
            let Some(StreamEvent::ToolUseStarted { native, .. }) = started(&started_item) else { panic!() };
            assert_eq!(native, Some(action), "a start names the same action");
        }
        for kind in ["agentMessage", "reasoning", "dynamicToolCall", "functionCallOutput"] {
            let item = json!({"id":"x","type":kind});
            assert!(started(&item).is_none() && completed(&item).is_none());
        }
    }
}
