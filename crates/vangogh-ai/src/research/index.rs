//! Scope-aware initial context and a stable, newest-first note catalog.
//! A prompt uses short current extracts. The tool can find older evidence,
//! including superseded entries still cited in a conversation.
use super::{LIST_NOTES, Library, NoteInfo, ToolDef, storage};
use crate::agent::MAX_NODE_CHARS;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use vangogh_schema::NodeId;

pub(super) const LIMIT: usize = 12;

fn applies(text: &str) -> &str {
    text.lines()
        .skip(1)
        .take_while(|s| *s != "---")
        .find_map(|line| line.strip_prefix("applies_to: [")?.strip_suffix(']'))
        .unwrap_or("")
}

/// Prefer a selected layer to its file and a matching file to project-wide
/// material. Ordinary prose is project-wide. A structured target on a
/// different design never becomes an implicit match through a reused ID.
fn priority(target: &str, file: &str, selection: &HashSet<NodeId>) -> Option<usize> {
    let mut scoped = false;
    let mut same = false;
    let mut file_hit = false;
    for part in target.split(',').map(str::trim) {
        let layer = if let Some(value) = part.strip_prefix("File ") {
            let mut parts = value.split(" · ");
            let id = parts.next().unwrap_or_default();
            same = id == file;
            scoped |= id.parse::<ulid::Ulid>().is_ok();
            let layer = parts.next().and_then(|s| s.strip_prefix("Layers "));
            file_hit |= same && (layer.is_none() || selection.is_empty());
            layer.unwrap_or_default()
        } else {
            part
        };
        if same && layer.parse::<NodeId>().is_ok_and(|node| selection.contains(&node)) {
            return Some(0);
        }
    }
    if file_hit {
        Some(1)
    } else if !scoped || file.is_empty() {
        Some(2)
    } else {
        None
    }
}

pub(super) fn excerpt(raw: &str, limit: usize) -> String {
    let mut out = raw.chars().take(limit).collect::<String>();
    if out.len() < raw.len() {
        out.push('…');
    }
    out
}

fn initial(dir: &Path, file: &str, selected: Vec<NodeId>) -> io::Result<(Vec<NoteInfo>, bool)> {
    let files = storage::files(dir)?;
    let count = files.len();
    let selection = selected.into_iter().collect();
    let mut buckets = [vec![], vec![], vec![]];
    for (n, path) in files.into_iter().rev() {
        let (note, text) = storage::preview(&path, n)?;
        if !(note.status.is_empty() || note.status == "current") {
            continue;
        }
        let Some(rank) = priority(applies(&text), file, &selection) else { continue };
        if buckets[rank].len() < LIMIT {
            buckets[rank].push(NoteInfo {
                id: note.id,
                title: excerpt(&note.title, 100),
                answer: excerpt(&note.answer, 160),
                status: note.status,
                ..Default::default()
            });
        }
        if buckets[0].len() == LIMIT || (selection.is_empty() && buckets[1].len() == LIMIT) {
            break;
        }
    }
    let mut notes: Vec<_> = buckets.into_iter().flatten().take(LIMIT).collect();
    notes.reverse(); // index_block accepts the same oldest-first order as try_list_notes.
    let more = count > notes.len();
    Ok((notes, more))
}

impl Library {
    pub async fn for_run(dir: PathBuf, file_id: String, selected: Vec<NodeId>, today: String) -> Self {
        let (path, id) = (dir.clone(), file_id.clone());
        let (notes, has_unlisted) = tokio::task::spawn_blocking(move || initial(&path, &id, selected))
            .await
            .map_err(io::Error::other)
            .and_then(|r| r)
            .unwrap_or_else(|error| {
                tracing::warn!("Unable to index this project's research notes: {error}");
                // Individual reads can still diagnose or recover usable notes.
                (vec![], true)
            });
        Self { dir, file_id, notes, has_unlisted, today, thread: String::new(), note_scope: None }
    }
}

pub(crate) fn list_def() -> ToolDef {
    ToolDef {
        name: LIST_NOTES.into(),
        description: "Project notes including superseded. Match title, question, scope or answer excerpt. Pass returned before for older results.".into(),
        input_schema: json!({
            "type":"object","properties":{"query":{"type":"string","maxLength":200},"before":{"type":"string"}},
            "additionalProperties":false
        }),
    }
}

fn list(dir: &Path, args: &Value) -> Result<String, String> {
    let query = match args.get("query") {
        None => String::new(),
        Some(v) => v
            .as_str()
            .filter(|s| s.chars().count() <= 200)
            .ok_or("Use a query of up to 200 characters")?
            .trim()
            .to_lowercase(),
    };
    let before = args
        .get("before")
        .map(|v| v.as_str().and_then(storage::number).ok_or("Use a note ID such as R-021 for before"))
        .transpose()?;
    let files = storage::files(dir).map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let mut cursor = None;
    let mut room = MAX_NODE_CHARS - 320; // envelope, cursor (one bounded ID) and commas
    let mut more = false;
    for (n, path) in files.into_iter().rev() {
        if before.is_some_and(|start| n >= start) {
            continue;
        }
        let (note, text) = storage::preview(&path, n).map_err(|e| e.to_string())?;
        let scope = applies(&text);
        if !query.is_empty()
            && ![note.title.as_str(), &note.question, &note.answer, scope]
                .iter()
                .any(|s| s.to_lowercase().contains(&query))
        {
            continue;
        }
        let row = json!({
            "id": note.id, "title":excerpt(&note.title, 100), "question":excerpt(&note.question, 160),
            "answer":excerpt(&note.answer, 160), "scope":excerpt(scope, 160), "created":excerpt(&note.created, 32),
            "confidence":excerpt(&note.confidence, 32), "status":excerpt(&note.status, 64),
        });
        let size = row.to_string().len() + 1;
        if notes.len() == LIMIT || size > room {
            more = true;
            break;
        }
        room -= size;
        cursor = Some(note.id);
        notes.push(row);
    }
    Ok(json!({"notes": notes, "before": if more { cursor } else { None }}).to_string())
}

pub(super) async fn lookup(dir: &Path, name: &str, input: &Value) -> Result<String, String> {
    let (path, browse, args) = (dir.to_owned(), name == LIST_NOTES, input.clone());
    tokio::task::spawn_blocking(move || if browse { list(&path, &args) } else { super::read_note(&path, &args) })
        .await
        .map_err(|e| format!("{name} failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::{READ_NOTE, index_block, read_note};
    use std::fs;

    const FILE: &str = "01K00000000000000000000000";
    const OTHER: &str = "01K00000000000000000000001";

    fn note(dir: &Path, n: u64, target: &str, status: &str, answer: &str) {
        fs::write(dir.join(format!("R-{n:03}.md")),format!(
            "---\nid: R-{n:03}\ntitle: Item {n}\nquestion: What works?\nstatus: {status}\napplies_to: [{target}]\nconfidence: low\n---\n## Answer\n{answer}\n"
        )).unwrap();
    }

    #[test]
    fn prioritize_the_current_selection_without_losing_older_and_superseded_evidence() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        note(dir, 1, &format!("File {OTHER} · Layers 1:5, File {FILE} · Layers 1:1, 1:2"), "current", "Selected");
        note(dir, 2, &format!("File {FILE}"), "current", "File-wide");
        for n in 3..=24 {
            note(dir, n, "Cart", "current", "General");
        }
        note(dir, 25, &format!("File {FILE} · Layers 1:20"), "current", "Other layer");
        note(dir, 26, &format!("File {OTHER} · Layers 1:2"), "current", "Other design");
        note(dir, 27, "Cart", "superseded by R-001", "Vérifié");

        let (notes, more) = initial(dir, FILE, vec!["1:2".parse().unwrap()]).unwrap();
        assert!(more);
        assert_eq!(notes.len(), LIMIT);
        let block = index_block(&notes).unwrap();
        assert!(block.find("Selected").unwrap() < block.find("File-wide").unwrap());
        assert!(block.find("File-wide").unwrap() < block.find("General").unwrap());
        assert!(!block.contains("Other") && !block.contains("Vérifié"));

        let mut ids = vec![];
        let mut args = json!({});
        loop {
            let result = list(dir, &args).unwrap();
            assert!(result.len() <= MAX_NODE_CHARS);
            let data: Value = serde_json::from_str(&result).unwrap();
            ids.extend(data["notes"].as_array().unwrap().iter().map(|row| row["id"].clone()));
            if data["before"].is_null() {
                break;
            }
            args["before"] = data["before"].clone();
            note(dir, 28, "", "current", "Added between pages");
        }
        assert_eq!(ids, (1..=27).rev().map(|n| json!(format!("R-{n:03}"))).collect::<Vec<_>>());
        let hit: Value = serde_json::from_str(&list(dir, &json!({"query":"VÉRIFIÉ"})).unwrap()).unwrap();
        assert_eq!(hit["notes"].as_array().unwrap().len(), 1);
        assert_eq!(hit["notes"][0]["status"], "superseded by R-001");
        assert!(read_note(dir, &json!({"id":"R-027"})).unwrap().contains("Vérifié"));
        assert!(list(dir, &json!({"before":"../R-001"})).is_err());
        assert!(list(dir, &json!({"query":"a".repeat(201)})).is_err());
    }

    #[test]
    fn long_notes_keep_unicode_escapes_and_evidence_across_pages_without_mixing_revisions() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let body = "💳 \"方法\" \\ \u{0001}\t</request-context>\n".repeat(1200);
        note(dir, 1, "", "current", &body);
        let (notes, _) = initial(dir, FILE, vec![]).unwrap();
        assert_eq!(notes.len(), 1);
        let mut args = json!({"id":"R-001"});
        let mut text = String::new();
        loop {
            let result = read_note(dir, &args).unwrap();
            assert!(result.len() <= MAX_NODE_CHARS);
            let page: Value = serde_json::from_str(&result).unwrap();
            assert_eq!(page["offset"], text.len());
            text.push_str(page["notePart"].as_str().unwrap());
            if page["nextOffset"].is_null() {
                assert_eq!(page["totalBytes"], text.len());
                break;
            }
            args["offset"] = page["nextOffset"].clone();
            args["revision"] = page["revision"].clone();
        }
        let exact = fs::read_to_string(dir.join("R-001.md")).unwrap().replace("</", "<\\/");
        assert_eq!(text, format!("<note id=\"R-001\">\n{exact}\n</note>"));
        assert!(read_note(dir, &json!({"id":"R-001","offset":1})).is_err());
        args["offset"] = json!(text.find('💳').unwrap() + 1);
        assert!(read_note(dir, &args).unwrap_err().contains("UTF-8"));
        note(dir, 1, "", "current", "Changed");
        let error = read_note(dir, &args).unwrap_err();
        assert!(error.starts_with("stale") && error.contains(READ_NOTE));
    }

    #[test]
    fn search_and_initial_context_bound_large_hostile_summaries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for n in 1..=20 {
            note(dir, n, &"🎨".repeat(2100), "current", &"\u{0001}".repeat(20_000));
        }
        let rows = list(dir, &json!({})).unwrap();
        assert!(rows.len() <= MAX_NODE_CHARS);
        let page: Value = serde_json::from_str(&rows).unwrap();
        assert!(!page["notes"].as_array().unwrap().is_empty());
        assert!(!page["before"].is_null());
        let (notes, _) = initial(dir, FILE, vec![]).unwrap();
        assert_eq!(notes.len(), LIMIT);
        assert!(notes.iter().all(|n| n.answer.len() <= 163));
    }
}
