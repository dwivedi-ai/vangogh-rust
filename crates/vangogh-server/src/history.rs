//! Per-file change history (TODO P2.6.2): one JSON line per committed transaction in
//! `<project>/.vangogh/history/<fileId>.jsonl`, written next to the op log. Unlike the op log it is
//! never truncated by snapshots, so "who changed this layer, and when" survives restarts. It keeps
//! the last [`MAX_BYTES`] or so (older half dropped when it grows past that).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use vangogh_doc::{Actor, Op, Origin, Transaction};
use vangogh_schema::NodeId;

pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// One committed change: what it was, who made it and which layers it touched how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    pub tx_id: String,
    /// Unix epoch milliseconds.
    pub at: i64,
    pub version: u64,
    pub label: String,
    pub actor: Actor,
    pub origin: Origin,
    /// Layer → what changed on it: property paths, or "created" / "deleted" / "moved".
    pub changes: BTreeMap<NodeId, Vec<String>>,
}

impl HistoryEntry {
    pub fn of(tx: &Transaction, version: u64) -> HistoryEntry {
        let mut changes: BTreeMap<NodeId, Vec<String>> = BTreeMap::new();
        for op in &tx.ops {
            let (id, what) = match op {
                Op::Create { node } => (node.id, "created".to_string()),
                Op::Delete { id } => (*id, "deleted".to_string()),
                Op::Move { id, .. } => (*id, "moved".to_string()),
                // `size.w` and `size.h` are both "size": the panel groups them that way too.
                Op::Set { id, path, .. } => (*id, path.split('.').next().unwrap_or(path).to_string()),
            };
            let list = changes.entry(id).or_default();
            if !list.contains(&what) {
                list.push(what);
            }
        }
        HistoryEntry {
            project_id: None,
            file_id: None,
            tx_id: tx.id.clone(),
            at: tx.timestamp,
            version,
            label: tx.label.clone(),
            actor: tx.actor.clone(),
            origin: tx.origin,
            changes,
        }
    }
}

/// Append an entry (best effort: history is a convenience, the op log is what's durable).
pub fn append(path: &Path, entry: &HistoryEntry) -> std::io::Result<()> {
    let mut f = crate::jsonl::append_log(path)?;
    let size = f.metadata()?.len();
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    if size > MAX_BYTES {
        // Retain about half by byte count, cutting only at a record boundary.
        // Never decode and re-encode the source: preserve a torn last line,
        // even if its UTF-8 is incomplete, and fail closed on a short read.
        let stamp = crate::jsonl::stamp(&f)?;
        let mut bytes = vec![0; MAX_BYTES as usize];
        f.seek(SeekFrom::End(-(MAX_BYTES as i64)))?;
        f.read_exact(&mut bytes)?;
        if let Some(cut) = bytes[..bytes.len() / 2].iter().rposition(|&c| c == b'\n') {
            if !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
            bytes.extend_from_slice(&line);
            let staged = vangogh_io::stage_existing(path, &bytes[cut + 1..]).map_err(io::Error::other)?;
            if crate::jsonl::stamp(&crate::jsonl::open_log(path)?)? != stamp {
                return Err(io::Error::other("History changed during compaction"));
            }
            return staged.commit(path).map_err(io::Error::other);
        }
    }
    if size > 0 {
        let mut end = [0];
        f.seek(SeekFrom::End(-1))?;
        f.read_exact(&mut end)?;
        if end != *b"\n" {
            line.insert(0, b'\n');
        }
    }
    f.write_all(&line)
}

/// Entries that touched any of `nodes`, newest first, at most `limit`; with `project`, only that
/// project's.
fn matching_entries(path: &Path, nodes: &HashSet<NodeId>, limit: usize, project: Option<&str>) -> Vec<HistoryEntry> {
    crate::jsonl::records::<HistoryEntry>(path)
        .into_iter()
        .rev()
        .filter(|e| e.file_id.as_deref().is_none_or(|id| path.file_stem() == Some(id.as_ref())))
        .filter(|e| project.zip(e.project_id.as_deref()).is_none_or(|(a, b)| a == b))
        .filter(|e| e.changes.keys().any(|id| nodes.contains(id)))
        .take(limit)
        .collect()
}

/// Gather layer changes and their associated run metadata, newest first.
pub(crate) async fn layer_history(
    app: &crate::AppState,
    file_id: &str,
    node: NodeId,
    deep: bool,
    limit: usize,
) -> crate::error::ApiResult<crate::wire::LayerHistory> {
    let project = app.ws.project_of_file(file_id).await?;
    let meta = app.ws.project_meta_dir(&project).await?;
    // Reading one layer needs only its log. Deep history uses the document's
    // existing child index rather than cloning and rebuilding a complete Doc.
    let ids = if deep {
        app.hub
            .inspect_document(file_id, move |doc| {
                let mut ids = HashSet::from([node]);
                ids.extend(doc.subtree(node));
                ids
            })
            .await?
    } else {
        HashSet::from([node])
    };
    let history = vangogh_store::fs::layout::history(&meta, file_id);
    let path = vangogh_store::fs::layout::runs(&meta, file_id);
    crate::workspace::blocking(move || -> crate::error::ApiResult<_> {
        let entries = matching_entries(&history, &ids, limit, Some(&project));
        Ok(layer_entries(node, entries, &ids, &path, &project))
    })
    .await
}

fn layer_entries(
    node: NodeId,
    entries: Vec<HistoryEntry>,
    ids: &HashSet<NodeId>,
    path: &Path,
    project: &str,
) -> crate::wire::LayerHistory {
    use crate::runs::{index, queued_receipt};
    let needed: HashSet<_> = entries
        .iter()
        .filter_map(|e| match &e.actor {
            Actor::Agent { run_id } => Some(run_id.clone()),
            _ => None,
        })
        .collect();
    let mut runs = BTreeMap::new();
    if !needed.is_empty() {
        let offsets = index::latest(path);
        let pending = path.with_extension("pending").symlink_metadata().is_ok_and(|m| m.is_dir());
        for id in needed {
            let logged = offsets.get(&id).and_then(|o| o.info(path, &id)).filter(|r| r.belongs_to(project));
            if pending
                && let Some(r) = queued_receipt(path, &id, project)
                && index::prefer_pending(logged.as_ref(), &r.run)
            {
                runs.insert(id, r.run);
            } else if let Some(info) = logged {
                runs.insert(id, info);
            }
        }
    }
    let items: Vec<crate::wire::LayerHistoryEntry> = entries
        .into_iter()
        .map(|e| {
            let mut changes: Vec<String> = vec![];
            let mut layers: Vec<NodeId> = vec![];
            for (id, what) in &e.changes {
                if ids.contains(id) {
                    layers.push(*id);
                    for w in what {
                        if !changes.contains(w) {
                            changes.push(w.clone());
                        }
                    }
                }
            }
            let run = match &e.actor {
                Actor::Agent { run_id } => Some(match runs.get(run_id) {
                    Some(r) => crate::wire::HistoryRun {
                        run_id: run_id.clone(),
                        prompt: Some(r.prompt.clone()),
                        status: Some(r.status),
                        session_id: Some(r.session_id.clone()),
                    },
                    None => {
                        crate::wire::HistoryRun { run_id: run_id.clone(), prompt: None, status: None, session_id: None }
                    }
                }),
                _ => None,
            };
            crate::wire::LayerHistoryEntry {
                tx_id: e.tx_id,
                at: crate::model::iso_millis(e.at),
                label: e.label,
                actor: e.actor,
                origin: e.origin,
                changes,
                layers,
                run,
            }
        })
        .collect();
    crate::wire::LayerHistory { node, entries: items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::{FractionalIndex, Node, NodeKind};

    fn id(s: &str) -> NodeId {
        s.parse().unwrap()
    }

    #[test]
    fn records_what_each_transaction_did_to_each_layer() {
        let n = Node::new(id("1:2"), NodeKind::Rectangle, Some(id("0:1")), FractionalIndex::first(), "R");
        let tx = Transaction::new(
            vec![
                Op::create(n),
                Op::set(id("1:1"), "size.w", 10.0),
                Op::set(id("1:1"), "size.h", 20.0),
                Op::set(id("1:1"), "fills", Vec::<vangogh_schema::Paint>::new()),
                Op::Delete { id: id("1:3") },
            ],
            Actor::Agent { run_id: "R1".into() },
            "Make it pop",
        );
        let e = HistoryEntry::of(&tx, 7);
        assert_eq!(e.changes[&id("1:1")], vec!["size", "fills"]);
        assert_eq!(e.changes[&id("1:2")], vec!["created"]);
        assert_eq!(e.changes[&id("1:3")], vec!["deleted"]);
        assert_eq!((e.version, e.label.as_str()), (7, "Make it pop"));
    }

    #[test]
    fn filters_newest_first_and_stays_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".vangogh/history/f.jsonl");
        for i in 0..5 {
            let target = if i % 2 == 0 { "1:1" } else { "1:2" };
            let tx = Transaction::new(vec![Op::set(id(target), "opacity", 0.5)], Actor::System, format!("step {i}"));
            append(&path, &HistoryEntry::of(&tx, i)).unwrap();
        }
        let only = |ids: &[&str], limit| {
            matching_entries(&path, &ids.iter().map(|s| id(s)).collect(), limit, None)
                .into_iter()
                .map(|e| e.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(only(&["1:1"], 10), ["step 4", "step 2", "step 0"]);
        assert_eq!(only(&["1:1", "1:2"], 2), ["step 4", "step 3"]);
        assert!(only(&["9:9"], 10).is_empty());
        assert!(matching_entries(&dir.path().join("missing.jsonl"), &HashSet::new(), 5, None).is_empty());
    }

    #[test]
    fn a_torn_tail_survives_compaction_and_never_swallows_the_next_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".vangogh/history/f.jsonl");
        let tx = Transaction::new(vec![Op::set(id("1:1"), "opacity", 0.5)], Actor::System, "step");
        let entry = HistoryEntry::of(&tx, 1);
        append(&path, &entry).unwrap();
        for compact in [false, true] {
            let mut data = if compact { vec![b' '; MAX_BYTES as usize] } else { vec![] };
            for chunk in data.chunks_mut(32 * 1024) {
                chunk[0] = b'\n';
            }
            let torn = b"{\"label\":\"\xe2\x82";
            data.extend_from_slice(torn);
            std::fs::write(&path, data).unwrap();
            append(&path, &entry).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.len() < MAX_BYTES as usize);
            assert!(bytes.windows(torn.len()).any(|w| w == torn));
            assert_eq!(matching_entries(&path, &HashSet::from([id("1:1")]), 1, None), std::slice::from_ref(&entry));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_history_append_cannot_follow_redirected_files_or_restore_a_missing_volume() {
        use std::{fs, os::unix::fs::symlink};
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let path = project.join(".vangogh/history/f.jsonl");
        let tx = Transaction::new(vec![], Actor::System, "test");
        let entry = HistoryEntry::of(&tx, 1);
        assert!(append(&path, &entry).is_err());
        assert!(!project.exists());
        let other = dir.path().join("other");
        fs::write(&other, b"untouched").unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(&other, &path).unwrap();
        assert!(append(&path, &entry).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(append(&path, &entry).is_err());
        assert_eq!(fs::read(&other).unwrap(), b"untouched");
    }
}
