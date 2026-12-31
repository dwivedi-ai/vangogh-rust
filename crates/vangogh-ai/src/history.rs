//! Replaying everything verbatim grows every request of
//! every later run: each snapshot an earlier run took is re-read as an image, and a long session
//! eventually fills the context window (`docs/research/16-harness-plan.md` § 4).
//!
//! So the replay keeps what a follow-up needs and drops what it doesn't:
//! - snapshots inside earlier tool results become a short note (the model can take a new one;
//!   images the person attached stay, since they are part of what was asked);
//! - past [`REPLAY_BUDGET`], whole earlier runs are dropped, oldest first. A cut is only made where
//!   a run starts (a user message with no tool results), so no tool result loses its call;

use crate::messages::{Message, Role};
use serde_json::{Value, json};

/// Most characters of earlier conversation a run replays (≈100k tokens).
pub const REPLAY_BUDGET: usize = 400_000;

/// What an image counts toward the budget (a snapshot of up to 1024 px is ≈1.5k tokens).
const IMAGE_CHARS: usize = 6_000;

/// The note left where an earlier snapshot was.
pub const SNAPSHOT_NOTE: &str = "[snapshot from an earlier run, not replayed; take a new one to see the layer now]";

/// The note at the start of a trimmed replay.
pub const TRIMMED_NOTE: &str = "[earlier runs of this session were left out to keep the conversation short]";

/// `history` as a run sends it (see the module docs).
pub fn for_replay(history: &[Message]) -> Vec<Message> {
    let mut messages = history.to_vec();
    for message in &mut messages {
        strip_snapshots(message);
    }
    trim(&mut messages, REPLAY_BUDGET);
    messages
}

/// Replace tool screenshots in a replay copy. The server does this while
/// decoding old inline logs so no later history clone carries the bytes.
pub fn strip_snapshots(m: &mut Message) {
    for block in &mut m.content {
        if block["type"] == "tool_result"
            && let Some(items) = block["content"].as_array_mut()
        {
            for item in items {
                if item["type"] == "image" {
                    *item = snapshot_note();
                }
            }
        }
    }
}

/// A copy of `block`, less the pictures when it is a tool result (which are never cloned).
pub(crate) fn without_tool_pictures(block: &Value) -> Value {
    let Some(fields) = block.as_object().filter(|_| block["type"] == "tool_result") else { return block.clone() };
    let keep = |(name, value): (&String, &Value)| {
        let value = match value {
            Value::Array(items) if name == "content" => {
                items.iter().filter(|item| item["type"] != "image").cloned().collect()
            }
            _ => value.clone(),
        };
        (name.clone(), value)
    };
    Value::Object(fields.iter().map(keep).collect())
}

fn snapshot_note() -> Value {
    json!({ "type": "text", "text": SNAPSHOT_NOTE })
}

/// Replay cost for the server's run offset index, using the same snapshot
/// replacement and budget rules as the final provider request.
pub fn replay_size(message: &Message) -> usize {
    message.content.iter().map(block_size).sum()
}

fn block_size(b: &Value) -> usize {
    if b["type"] == "image" {
        return IMAGE_CHARS;
    }
    match b["content"].as_array() {
        Some(items) => {
            items
                .iter()
                .map(|item| {
                    if b["type"] == "tool_result" && item["type"] == "image" {
                        block_size(&snapshot_note())
                    } else {
                        block_size(item)
                    }
                })
                .sum::<usize>()
                + 64
        }
        None => b.to_string().len(),
    }
}

/// Where a run may start: a user message without tool results.
fn starts_a_run(m: &Message) -> bool {
    m.role == Role::User && !m.content.iter().any(|b| b["type"] == "tool_result")
}

/// Drop whole earlier runs, oldest first, until `messages` fit `budget` (the newest run always
/// stays, even when it alone is larger).
fn trim(messages: &mut Vec<Message>, budget: usize) {
    let mut total: usize = messages.iter().map(replay_size).sum();
    if total <= budget {
        return;
    }
    let mut cut = 0;
    for (i, m) in messages.iter().enumerate().skip(1) {
        if total <= budget {
            break;
        }
        if starts_a_run(m) {
            total -= messages[cut..i].iter().map(replay_size).sum::<usize>();
            cut = i;
        }
    }
    if cut > 0 {
        messages.drain(..cut);
        messages[0].content.insert(0, json!({ "type": "text", "text": TRIMMED_NOTE }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> Message {
        Message::user_text(text.to_string())
    }

    fn call(id: &str) -> Message {
        Message {
            role: Role::Assistant,
            content: vec![json!({"type":"tool_use","id":id,"name":"get_snapshot","input":{"node":"1:2"}})],
        }
    }

    fn snapshot_result(id: &str) -> Message {
        Message {
            role: Role::User,
            content: vec![json!({"type":"tool_result","tool_use_id":id,"content":[
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"A".repeat(50_000)}},
                {"type":"text","text":"snapshot of 1:2"}
            ]})],
        }
    }

    #[test]
    fn earlier_snapshots_are_replaced_and_attachments_kept() {
        let attached = Message {
            role: Role::User,
            content: vec![
                json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"QQ=="}}),
                json!({"type":"text","text":"Make it like this"}),
            ],
        };
        let out = for_replay(&[attached.clone(), call("t1"), snapshot_result("t1")]);
        assert_eq!(out[0].content[0], attached.content[0], "the person's image stays");
        let result = &out[2].content[0];
        assert_eq!(result["tool_use_id"], "t1");
        assert_eq!(result["content"][0], json!({"type":"text","text":SNAPSHOT_NOTE}));
        assert_eq!(result["content"][1]["text"], "snapshot of 1:2");
        assert!(result.get("cache_control").is_none());
    }

    #[test]
    fn old_runs_are_dropped_whole_at_run_boundaries() {
        let run = |n: usize| {
            vec![
                user(&format!("run {n}: {}", "x".repeat(300))),
                call(&format!("c{n}")),
                Message {
                    role: Role::User,
                    content: vec![json!({"type":"tool_result","tool_use_id":format!("c{n}"),"content":"ok"})],
                },
                Message { role: Role::Assistant, content: vec![json!({"type":"text","text":"done"})] },
            ]
        };
        let mut messages: Vec<Message> = (1..=4).flat_map(run).collect();
        let one_run: usize = run(1).iter().map(replay_size).sum();
        trim(&mut messages, one_run * 2 + 10);
        assert_eq!(messages.len(), 8, "the two newest runs fit");
        assert_eq!(messages[0].content[0]["text"], TRIMMED_NOTE);
        assert!(messages[0].content[1]["text"].as_str().unwrap().starts_with("run 3"));
        // Every tool result still follows its call.
        assert!(starts_a_run(&messages[0]));

        // The newest run alone over the budget: it stays.
        let mut messages: Vec<Message> = (1..=2).flat_map(run).collect();
        trim(&mut messages, 10);
        assert_eq!(messages.len(), 4);
        assert!(messages[0].content[1]["text"].as_str().unwrap().starts_with("run 2"));

        // Under the budget: untouched.
        let mut messages: Vec<Message> = run(1);
        trim(&mut messages, usize::MAX);
        assert_eq!(messages, run(1));
    }
}
