//! AI suggestions awaiting review survive server restarts: each one is saved as
//! `<project>/.vangogh/drafts/<fileId>/<runId>.json` and restored when the file is opened again.
//! The file is removed once the suggestion is accepted, rejected or cancelled.

use crate::runs::{RunEntry, RunInfo, RunStatus, StepRecord};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vangogh_doc::{Actor, Doc, Draft, Op, Transaction};
use vangogh_store::sha256_hex;

mod carry_on;
pub(crate) mod conflicts;
pub(crate) mod journal;
mod preview;
mod retention;
pub(crate) use retention::Replay;

pub const DRAFT_FILE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedDraft {
    pub version: u32,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    pub run: RunInfo,
    pub ops: Vec<Op>,
    /// The wire preview includes derived layout and instance changes. Empty means
    /// it equals the input, absent means a legacy file needs a one-time replay.
    #[serde(default)]
    pub preview: Option<Vec<Op>>,
    #[serde(default)]
    pub base: vangogh_doc::BaseValues,
    #[serde(default)]
    pub dependencies: vangogh_doc::Dependencies,
    #[serde(default)]
    pub batch_lengths: Option<Vec<usize>>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub steps: Vec<StepRecord>,
    /// What the model was shown first.
    #[serde(default)]
    pub context: String,
    /// Part of the suggestion was accepted already (rejecting the rest then ends it as applied).
    #[serde(default)]
    pub accepted_some: bool,
    #[serde(default)]
    pub decisions: Vec<String>,
    /// Ops that undo the accepted part (latest first), for "Undo run" (H1 S6: lost on restart).
    #[serde(default)]
    pub reverse: Vec<Op>,
    #[serde(default)]
    pub undo_guard: Option<String>,
    /// The run's model requests (time, tokens), for its run log record.
    #[serde(default)]
    pub requests: Vec<vangogh_ai::RequestStat>,
}

impl SavedDraft {
    /// The manifest, not a folder name or absolute path, owns the draft.
    /// Legacy proposals carry the project only on the envelope.
    fn matches(&self, project: &str, dir: &Path, id: &str) -> bool {
        self.version <= DRAFT_FILE_VERSION
            && self.project_id == project
            && self.run.belongs_to(project)
            && self.file_id.as_deref().is_none_or(|file| dir.file_name() == Some(file.as_ref()))
            && self.run.run_id == id
            && self.run.status == RunStatus::AwaitingReview
    }
}

fn path(dir: &Path, run_id: &str) -> PathBuf {
    dir.join(format!("{run_id}.json"))
}

/// The ordered proposal and its evidence. Only a working review needs these.
struct Inputs {
    input: Vec<Op>,
    batches: Vec<usize>,
    preview: Vec<Op>,
    base: vangogh_doc::BaseValues,
    dependencies: vangogh_doc::Dependencies,
}

impl Inputs {
    fn from_draft(draft: &Draft) -> Self {
        Self {
            input: draft.input_ops().to_vec(),
            batches: draft.batch_lengths().to_vec(),
            preview: if draft.staged_ops() == draft.input_ops() { vec![] } else { draft.staged_ops().to_vec() },
            base: draft.base_values().clone(),
            dependencies: draft.dependencies().clone(),
        }
    }

    fn staged(&self) -> &[Op] {
        if self.preview.is_empty() { &self.input } else { &self.preview }
    }
}

impl RunEntry {
    fn loaded(&self) -> Option<&Inputs> {
        self.pending.as_ref()?.data.as_deref()
    }

    pub(crate) fn inputs(&self) -> &[Op] {
        if let Some(d) = &self.draft {
            return d.input_ops();
        }
        self.loaded().map_or(&[], |p| &p.input)
    }

    pub(crate) fn preview(&self) -> Option<(&[Op], &vangogh_doc::BaseValues)> {
        if let Some(d) = &self.draft {
            return Some((d.staged_ops(), d.base_values()));
        }
        self.loaded().map(|p| (p.staged(), &p.base))
    }

    /// A missing layer outside the selection must not block a partial decision.
    pub(crate) fn split_inputs(&self, picks: &[vangogh_doc::Pick]) -> (Vec<Vec<Op>>, Vec<Vec<Op>>) {
        if let Some(draft) = &self.draft {
            return draft.split(picks);
        }
        let Some(p) = self.loaded() else { return Default::default() };
        Draft::split_staged(&p.input, &p.batches, p.staged(), picks)
    }

    pub(crate) fn evidence(&self) -> (&vangogh_doc::BaseValues, &vangogh_doc::Dependencies) {
        if let Some(draft) = &self.draft {
            return (draft.base_values(), draft.dependencies());
        }
        let p = self.loaded().expect("a selected proposal has inputs");
        (&p.base, &p.dependencies)
    }

    pub(crate) fn review_draft(&self, live: &Doc) -> Result<Draft, vangogh_commands::CommandError> {
        use vangogh_commands::CommandError;
        if let Some(draft) = &self.draft {
            return Ok(draft.clone());
        }
        let p = self.loaded().ok_or_else(|| CommandError::new("invalid_state", "No pending suggestion"))?;
        let actor = Actor::Agent { run_id: self.info.run_id.clone() };
        let mut draft = restore_ops(Draft::reviewing(live, &p.dependencies), p.input.clone(), Some(&p.batches), actor)
            .map_err(|e| CommandError::new("conflict", format!("The suggestion no longer fits the design ({e}).")))?;
        draft.restore_evidence(&p.base, p.dependencies.clone());
        Ok(draft)
    }
}

const UNSAVED: &str = "The suggestion is only in memory. Restore write access before closing the server.";

pub(crate) fn mark_unsaved(entry: &mut RunEntry) {
    let old = entry.info.error.take();
    entry.info.error = Some(old.map_or_else(|| UNSAVED.to_owned(), |e| format!("{UNSAVED} {e}")));
}

pub(crate) fn retry_unsaved(st: &mut crate::docs::DocState) {
    for entry in st.runs.values_mut().filter(|e| e.draft.is_some()) {
        save(&st.drafts_dir, entry);
    }
}

/// Release only after a successful atomic save. Keep a failed write in memory,
/// even if an older version of the same suggestion exists on disk.
pub(crate) fn save(dir: &Path, entry: &mut RunEntry) {
    if !entry.info.belongs_to(&entry.project_id) {
        entry.info.error = Some("The suggestion belongs to another project. Restore the original session.".into());
        return;
    }
    if entry.pending.as_ref().is_some_and(|p| p.checked.is_none())
        && let Err(e) = entry.saved_revision(dir)
    {
        tracing::warn!("leaving draft {} untouched: {}", entry.info.run_id, e.message);
        entry.info.error = Some(e.message);
        return;
    }
    if let Some(error) = entry.info.error.as_deref().and_then(|s| s.strip_prefix(UNSAVED)) {
        entry.info.error = (!error.is_empty()).then(|| error.trim_start().to_owned());
    }
    let fresh = entry.draft.as_ref().map(Inputs::from_draft);
    let Some(p) = fresh.as_ref().or_else(|| entry.loaded()) else { return };
    let saved = SavedDraft {
        version: DRAFT_FILE_VERSION,
        project_id: entry.project_id.clone(),
        file_id: dir.file_name().and_then(|s| s.to_str()).map(str::to_owned),
        run: entry.info.clone(),
        base: p.base.clone(),
        dependencies: p.dependencies.clone(),
        ops: p.input.clone(),
        preview: Some(p.preview.clone()),
        batch_lengths: Some(p.batches.clone()),
        text: entry.text.clone(),
        steps: entry.steps.clone(),
        context: entry.context.clone(),
        accepted_some: entry.accepted_some,
        decisions: entry.decisions.clone(),
        reverse: entry.reverse.clone(),
        undo_guard: entry.undo_guard.clone(),
        requests: entry.requests.clone(),
    };
    let file = path(dir, &entry.info.run_id);
    let result = crate::workspace::prepare_records(&file).map_err(std::io::Error::other).and_then(|_| {
        let json = serde_json::to_vec_pretty(&saved).map_err(std::io::Error::other)?;
        retention::publish(&file, &json, entry)?;
        if crate::jsonl::bytes(&file)? != json {
            return Err(std::io::Error::other("saved draft verification failed"));
        }
        Ok(sha256_hex(&json))
    });
    match result {
        Err(e) => {
            if let Some(prior) = entry.pending.as_mut() {
                prior.checked = None;
            }
            tracing::error!("could not save the AI draft {} in {}: {e}", entry.info.run_id, dir.display());
            if fresh.is_some() {
                mark_unsaved(entry);
            } else {
                entry.info.error = Some(format!("Could not save the latest verification ({e})."));
            }
        }
        Ok(revision) => {
            if let Some(fresh) = fresh {
                entry.pending = Some(Replay::new(fresh, revision, false));
                entry.draft = None;
            } else {
                let pending = entry.pending.as_mut().expect("saved a proposal");
                pending.revision = revision;
                pending.checked = None;
            }
        }
    }
}

/// A missing layer can survive many partial decisions. Keep a single
/// pre-conflict copy for recovery, without replacing a previous backup.
fn preserve_original(dir: &Path, id: &str) -> std::io::Result<()> {
    let dest = dir.join("recovery").join(format!("{id}-partial.json"));
    crate::jsonl::check_directory(&dest)?;
    if dest.try_exists()? {
        return crate::jsonl::open_log(&dest).map(drop);
    }
    let bytes = crate::jsonl::bytes(&path(dir, id))?;
    crate::workspace::ensure_child(&dir.join("recovery")).map_err(std::io::Error::other)?;
    vangogh_io::stage_existing(&dest, &bytes).and_then(|s| s.commit_new(&dest)).map_err(std::io::Error::other)
}

pub(crate) fn preserve_conflicts(dir: &Path, entry: &mut RunEntry) {
    if let Err(error) = preserve_original(dir, &entry.info.run_id) {
        tracing::warn!(run_id = entry.info.run_id, %error, "could not preserve original suggestion");
        entry.info.error =
            Some(format!("Conflicts remain in Review. Could not save an additional recovery copy ({error})."));
    }
}

/// A receipt may be durable after another program replaced the proposal.
/// The generation check reuses the decision's read without rereading its payload.
fn remove(dir: &Path, run_id: &str, checked: &crate::jsonl::Stamp) {
    let file = path(dir, run_id);
    match retention::unchanged(&file, checked).and_then(|()| std::fs::remove_file(&file)) {
        // Its listing header (sessions/recovery.rs) goes with it.
        Ok(()) => _ = std::fs::remove_file(crate::jsonl::sidecar(&file)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::error!("could not remove the AI draft {run_id}: {e}"),
    }
}

/// Whether a run still has a saved draft (sessions use this to tell restored from lost runs).
pub fn exists(dir: &Path, run_id: &str) -> bool {
    crate::model::valid_id(run_id) && crate::jsonl::open_log(&path(dir, run_id)).is_ok()
}

fn validate_batches(lengths: &[usize], count: usize) -> Result<(), String> {
    if lengths.contains(&0) || lengths.iter().try_fold(0usize, |sum, n| sum.checked_add(*n)) != Some(count) {
        return Err("invalid saved batch lengths".into());
    }
    Ok(())
}

/// Each batch starts with the inputs and can add generated layout and
/// instance operations. Only the inputs can be decided independently.
fn input_indices<'a>(inputs: &'a [Op], preview: &'a [Op]) -> impl Iterator<Item = usize> + 'a {
    let mut next = 0;
    preview.iter().enumerate().filter_map(move |(index, op)| {
        if inputs.get(next) != Some(op) {
            return None;
        }
        next += 1;
        Some(index)
    })
}

#[cfg(test)]
thread_local!(static REPLAYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

pub(crate) fn restore_ops(
    mut draft: Draft,
    ops: Vec<Op>,
    lengths: Option<&[usize]>,
    actor: Actor,
) -> Result<Draft, String> {
    #[cfg(test)]
    REPLAYS.set(REPLAYS.get() + 1);
    let mut apply = |batch| draft.apply(Transaction::new(batch, actor.clone(), "restore suggestion")).map(|_| ());
    if let Some(lengths) = lengths {
        validate_batches(lengths, ops.len())?;
        let mut ops = ops.into_iter();
        for &len in lengths {
            apply(ops.by_ref().take(len).collect()).map_err(|e| e.to_string())?;
        }
    } else {
        // Older files stored a flat list. If a later edit needs a materialized instance
        // child, commit the preceding inputs to the private draft and retry the suffix.
        let mut rest = ops.as_slice();
        while !rest.is_empty() {
            match apply(rest.to_vec()) {
                Ok(()) => break,
                Err(e) if e.code == "not_found" && (1..rest.len()).contains(&e.op_index) => {
                    let (prefix, suffix) = rest.split_at(e.op_index);
                    apply(prefix.to_vec()).map_err(|e| e.to_string())?;
                    rest = suffix;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    Ok(draft)
}

fn decode(doc: &Doc, saved: &mut SavedDraft, checked: bool) -> Result<Inputs, String> {
    if saved.ops.is_empty() {
        return Err("empty saved suggestion".into());
    }
    saved.dependencies.record_new_components(&saved.ops);
    if let Some(preview) = saved.preview.take()
        && let Some(batches) = saved.batch_lengths.take()
    {
        validate_batches(&batches, saved.ops.len())?;
        if !checked && !preview.is_empty() && input_indices(&saved.ops, &preview).count() != saved.ops.len() {
            return Err("saved preview and suggestion disagree".into());
        }
        // An ambiguous ID collision at first open needs a strict replay.
        // Once the input has been verified, new collisions and missing
        // layers must be reviewable without retiring other edits.
        let mut created = std::collections::BTreeSet::new();
        if checked
            || !saved
                .ops
                .iter()
                .any(|op| matches!(op, Op::Create { node } if doc.get(node.id).is_some() || !created.insert(node.id)))
        {
            return Ok(Inputs {
                input: std::mem::take(&mut saved.ops),
                batches,
                preview,
                base: std::mem::take(&mut saved.base),
                dependencies: std::mem::take(&mut saved.dependencies),
            });
        }
        saved.batch_lengths = Some(batches);
    }
    let actor = Actor::Agent { run_id: saved.run.run_id.clone() };
    let mut draft = restore_ops(
        Draft::reviewing(doc, &saved.dependencies),
        std::mem::take(&mut saved.ops),
        saved.batch_lengths.as_deref(),
        actor,
    )?;
    draft.restore_evidence(&saved.base, std::mem::take(&mut saved.dependencies));
    Ok(Inputs::from_draft(&draft))
}

fn from_saved(saved: SavedDraft) -> RunEntry {
    RunEntry {
        info: saved.run,
        draft: None,
        pending: None,
        carried: None,
        streamed: Default::default(),
        steps: saved.steps,
        text: saved.text,
        project_id: saved.project_id,
        thread_id: None,
        abort: None,
        accepted_some: saved.accepted_some,
        decisions: saved.decisions,
        context: saved.context,
        reverse: saved.reverse,
        undo_guard: saved.undo_guard,
        requests: saved.requests,
    }
}

/// Index the drafts saved for a file. A draft that no longer
/// applies is reported as failed. Move its original bytes out of the active queue:
/// sessions use the presence of an active draft to decide whether it can be reviewed.
pub(crate) fn restore_with_history(
    dir: &Path,
    doc: &Doc,
    runs: &Path,
    project: &str,
    writable: bool,
) -> (Vec<RunEntry>, Vec<RunEntry>) {
    if writable {
        crate::runs::retry_receipts(runs, project);
    }
    let (mut ok, mut lost) = (vec![], vec![]);
    if let Err(error) = crate::jsonl::check_records_directory(dir) {
        tracing::warn!(?dir, %error, "skipping unsafe draft directory");
        return (ok, lost);
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return (ok, lost) };
    let mut files: Vec<PathBuf> =
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort(); // run ids are ULIDs: oldest first
    let mut history = None;
    for file in files {
        let (mut saved, revision, source): (SavedDraft, _, _) =
            match retention::read_stamped(&file).map_err(|e| e.to_string()).and_then(|(b, source)| {
                serde_json::from_slice(&b).map(|s| (s, sha256_hex(&b), source)).map_err(|e| e.to_string())
            }) {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("skipping unreadable AI draft {}: {e}", file.display());
                    continue;
                }
            };
        if !crate::model::valid_id(&saved.run.run_id)
            || !saved.matches(project, dir, file.file_stem().and_then(|s| s.to_str()).unwrap_or_default())
        {
            tracing::warn!(?file, "unsupported or mismatched draft identity, leaving it in place");
            continue;
        }
        let index_by_id = history.get_or_insert_with(|| crate::runs::index::load(runs, writable));
        let settled = crate::runs::index::terminal(index_by_id, runs, &saved.run.run_id, project)
            .or_else(|| crate::runs::queued_receipt(runs, &saved.run.run_id, project).map(|r| r.run));
        if settled.as_ref().is_some_and(|run| run.session_conflicts(&saved.run)) {
            tracing::warn!(?file, "receipt and proposal name different sessions, preserving both without replay");
            continue;
        }
        if settled.is_some_and(|run| run.session_id == saved.run.session_id) {
            // The durable receipt wins even if removal failed or the server
            // stopped between appending the receipt and clearing the draft.
            if writable {
                remove(dir, &saved.run.run_id, &source);
            }
            continue;
        }
        let indexed = decode(doc, &mut saved, false);
        let mut entry = from_saved(saved);
        match indexed {
            Ok(pending) => {
                entry.info.status = RunStatus::AwaitingReview;
                entry.pending = Some(Replay::new(pending, revision, true));
                entry.release_proposal();
                ok.push(entry);
            }
            Err(e) => {
                entry.info.status = RunStatus::Failed;
                entry.info.error = Some(format!("Interrupted: the suggestion no longer fits the design ({e})."));
                if !writable {
                    lost.push(entry);
                    continue;
                }
                match retention::recover_original(&file, &revision) {
                    Ok(dest) => {
                        entry.info.error =
                            Some(format!("Interrupted: {e}. Original suggestion saved in recovery/{dest}."));
                        lost.push(entry);
                    }
                    Err(err) => {
                        // A terminal receipt would make the next open remove
                        // the only copy. Retry from the active file instead.
                        tracing::warn!(?file, %err, "leaving original suggestion for recovery");
                    }
                }
            }
        }
    }
    (ok, lost)
}

#[cfg(test)]
mod tests;
