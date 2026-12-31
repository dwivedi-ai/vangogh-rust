//! What a version records about itself, and how that is written into a git commit message.
//!
//! The message is readable with plain `git log` and parses back losslessly:
//!
//! ```text
//! Made the hero section bolder            <- summary, first line
//!
//! vanGogh-Kind: run-accepted                 <- readable trailers
//! vanGogh-Run: r_01HX…
//! vanGogh-Session: s_01HX…
//! vanGogh-Meta: {"kind":{"type":"runAccepted",…},"summary":"…","coAuthors":[…]}
//! Co-authored-by: Ankit <ankit@example.com>
//! ```
//!
//! `vanGogh-Meta` is the source of truth; the other trailers are for people reading the raw repo.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A person (or vanGogh's AI) credited on a version. Rendered as a git signature `name <email>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Person {
    pub name: String,
    pub email: String,
}

impl Person {
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Person {
        Person { name: name.into(), email: email.into() }
    }

    /// The author of an AI run's version: "vanGogh AI · run <id>".
    pub fn vangogh_ai(run_id: &str) -> Person {
        Person::new(format!("vanGogh AI · run {run_id}"), "ai@vangogh.local")
    }

    /// Git signatures can't hold `<`, `>` or line breaks; they are replaced.
    pub(crate) fn sanitized(&self) -> Person {
        let clean = |s: &str| {
            s.chars()
                .map(|c| if matches!(c, '<' | '>' | '\n' | '\r' | '\0') { ' ' } else { c })
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let name = clean(&self.name);
        Person { name: if name.is_empty() { "Unknown".into() } else { name }, email: clean(&self.email) }
    }
}

/// Why an automatic checkpoint was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CheckpointReason {
    /// The person stopped editing for a while (≈ 3 min).
    Idle,
    /// The file was closed or switched away from.
    Close,
}

/// What made this version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum VersionKind {
    /// An AI run whose proposal a person accepted (Review mode).
    RunAccepted { run_id: String, session_id: String, accepted_by: Person },
    /// An AI run applied directly (Apply mode).
    RunApplied { run_id: String, session_id: String },
    /// An automatic checkpoint of the person's own edits.
    Checkpoint { reason: CheckpointReason },
    /// "Save version" by hand (a named version also gets a tag).
    Manual,
    /// The result of restoring an earlier version (restore is a forward change, never a rewind).
    Restore { from: String },
}

impl VersionKind {
    fn label(&self) -> &'static str {
        match self {
            VersionKind::RunAccepted { .. } => "run-accepted",
            VersionKind::RunApplied { .. } => "run-applied",
            VersionKind::Checkpoint { reason: CheckpointReason::Idle } => "checkpoint-idle",
            VersionKind::Checkpoint { reason: CheckpointReason::Close } => "checkpoint-close",
            VersionKind::Manual => "manual",
            VersionKind::Restore { .. } => "restore",
        }
    }
}

/// Everything a caller says about a new version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitMeta {
    pub kind: VersionKind,
    /// One line for the list ("Made the hero bolder", "Checkpoint"). Later lines are kept too.
    pub summary: String,
    /// Who made the change (for a run: [`Person::vangogh_ai`]).
    pub author: Person,
    /// Also credited (for an accepted run: the person who accepted it).
    #[serde(default)]
    pub co_authors: Vec<Person>,
    /// Seconds since the Unix epoch; `None` = now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
}

impl CommitMeta {
    pub fn new(kind: VersionKind, summary: impl Into<String>, author: Person) -> CommitMeta {
        CommitMeta { kind, summary: summary.into(), author, co_authors: Vec::new(), time: None }
    }
}

/// The part of [`CommitMeta`] stored in the `vanGogh-Meta` trailer (author and time live in the
/// commit's own author signature).
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    kind: VersionKind,
    summary: String,
    #[serde(default)]
    co_authors: Vec<Person>,
}

const META: &str = "vanGogh-Meta: ";

pub(crate) fn encode_message(meta: &CommitMeta) -> String {
    let summary = meta.summary.trim();
    let first = summary.lines().next().unwrap_or("").trim();
    let first = if first.is_empty() { "Version" } else { first };
    let co_authors: Vec<Person> = meta.co_authors.iter().map(Person::sanitized).collect();
    let mut msg = format!("{first}\n\nvanGogh-Kind: {}\n", meta.kind.label());
    match &meta.kind {
        VersionKind::RunAccepted { run_id, session_id, .. } | VersionKind::RunApplied { run_id, session_id } => {
            msg += &format!("vanGogh-Run: {}\nvanGogh-Session: {}\n", one_line(run_id), one_line(session_id));
        }
        VersionKind::Restore { from } => msg += &format!("vanGogh-Restored-From: {}\n", one_line(from)),
        _ => {}
    }
    let stored = Stored { kind: meta.kind.clone(), summary: summary.to_owned(), co_authors: co_authors.clone() };
    msg += META;
    msg += &serde_json::to_string(&stored).expect("meta serializes"); // JSON escapes newlines: one line
    msg.push('\n');
    for p in &co_authors {
        msg += &format!("Co-authored-by: {} <{}>\n", p.name, p.email);
    }
    msg
}

/// `(kind, summary, co-authors)` from a message; a message vanGogh didn't write reads as a manual
/// version with its first line as the summary.
pub(crate) fn decode_message(msg: &str) -> (VersionKind, String, Vec<Person>) {
    if let Some(stored) =
        msg.lines().rev().find_map(|l| l.strip_prefix(META)).and_then(|json| serde_json::from_str::<Stored>(json).ok())
    {
        return (stored.kind, stored.summary, stored.co_authors);
    }
    (VersionKind::Manual, msg.lines().next().unwrap_or("").to_owned(), Vec::new())
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_round_trips() {
        let meta = CommitMeta {
            kind: VersionKind::RunAccepted {
                run_id: "r1".into(),
                session_id: "s1".into(),
                accepted_by: Person::new("Ankit", "a@x"),
            },
            summary: "Bolder hero\nand a second line".into(),
            author: Person::vangogh_ai("r1"),
            co_authors: vec![Person::new("An<kit>", "a@x")],
            time: None,
        };
        let msg = encode_message(&meta);
        assert!(msg.starts_with("Bolder hero\n\nvanGogh-Kind: run-accepted\nvanGogh-Run: r1\n"));
        assert!(msg.contains("Co-authored-by: An kit <a@x>\n"));
        let (kind, summary, co) = decode_message(&msg);
        assert_eq!(kind, meta.kind);
        assert_eq!(summary, "Bolder hero\nand a second line");
        assert_eq!(co, vec![Person::new("An kit", "a@x")]);
    }

    #[test]
    fn foreign_messages_read_as_manual() {
        assert_eq!(decode_message("hello\n\nbody"), (VersionKind::Manual, "hello".into(), vec![]));
    }

    #[test]
    fn kind_json_is_camel_case() {
        let k = VersionKind::Checkpoint { reason: CheckpointReason::Idle };
        assert_eq!(serde_json::to_string(&k).unwrap(), r#"{"type":"checkpoint","reason":"idle"}"#);
        let k = VersionKind::RunApplied { run_id: "r".into(), session_id: "s".into() };
        assert_eq!(serde_json::to_string(&k).unwrap(), r#"{"type":"runApplied","runId":"r","sessionId":"s"}"#);
    }
}
