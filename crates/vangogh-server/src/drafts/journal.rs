//! Join an accepted transaction to its exact pre-commit suggestion. The
//! document journal is the commit point, even if the process dies before
//! writing Activity or replacing a partially reviewed draft. Replaying the
//! transaction supplies its inverse, so neither ops nor receipts are copied
//! into the journal. Older readers ignore the extra field.
use super::*;
use std::io;
use vangogh_commands::CommandError;
use vangogh_doc::{Applied, Pick};

#[derive(Serialize, Deserialize)]
pub(crate) enum Review {
    Revert(String),
    Accept { before: String, decision: Option<String>, picks: Option<Vec<Pick>>, prior_intact: bool },
}

pub(crate) fn prepare(
    dir: &Path,
    entry: &mut RunEntry,
    decision: Option<String>,
    picks: Option<Vec<Pick>>,
    prior_intact: bool,
) -> Result<Review, CommandError> {
    if entry.draft.is_some() {
        save(dir, entry);
        if entry.draft.is_some() {
            return Err(CommandError::new("storage_error", "Could not save the suggestion before applying it."));
        }
    }
    let before = entry
        .saved_revision(dir)?
        .ok_or_else(|| CommandError::new("storage_error", "Missing the saved suggestion before acceptance."))?;
    Ok(Review::Accept { before, decision, picks, prior_intact })
}

pub(crate) fn finish(dir: &Path, runs: &Path, unsaved: &mut std::collections::BTreeSet<String>, entry: &mut RunEntry) {
    let durable = crate::runs::append_record(runs, entry);
    let id = &entry.info.run_id;
    if durable {
        unsaved.remove(id);
        if let Some(checked) = entry.pending.as_ref().and_then(|p| p.checked.as_deref()) {
            remove(dir, id, checked);
        }
    } else {
        unsaved.insert(id.clone());
    }
}

/// A failed side write must not allow snapshot compaction to erase the
/// journal marker. The state lock also serializes these retries with edits.
pub(crate) fn before_snapshot(st: &mut crate::docs::DocState) -> io::Result<()> {
    for id in st.unsaved_receipts.clone() {
        let entry = st.runs.get_mut(&id).ok_or_else(|| io::Error::other("Missing run for receipt retry"))?;
        finish(&st.drafts_dir, &st.runs_log, &mut st.unsaved_receipts, entry);
    }
    if !st.unsaved_receipts.is_empty() {
        return Err(io::Error::other("Activity unavailable. Preserving the design journal for receipt recovery."));
    }
    for entry in st.runs.values_mut().filter(|e| e.accepted_some && e.draft.is_some()) {
        save(&st.drafts_dir, entry);
        if entry.draft.is_some() {
            return Err(io::Error::other("Could not save a partial review. Preserving the design journal."));
        }
    }
    Ok(())
}

pub(crate) fn encode(tx: &Transaction, review: Option<(&str, &str, &Review)>) -> Vec<u8> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Tagged<'a> {
        review: &'a Review,
        project_id: &'a str,
        file_id: &'a str,
        #[serde(flatten)]
        tx: &'a Transaction,
    }
    match review {
        Some((project_id, file_id, review)) => serde_json::to_vec(&Tagged { tx, review, project_id, file_id }),
        None => serde_json::to_vec(tx),
    }
    .expect("transactions serialize")
}

pub(crate) fn marker(data: &[u8], project: &str, file: &str) -> io::Result<Option<Review>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Tag {
        review: Review,
        project_id: Option<String>,
        file_id: Option<String>,
    }
    // The marker comes first, so ordinary replay never reparses the transaction.
    if !data.starts_with(br#"{"review":"#) {
        return Ok(None);
    }
    let tag: Tag = serde_json::from_slice(data)?;
    if tag.project_id.is_some_and(|p| p != project) || tag.file_id.is_some_and(|f| f != file) {
        return Err(io::Error::other(
            "The review journal belongs to a different project or file. Restore the original journal from backup.",
        ));
    }
    Ok(Some(tag.review))
}

pub(crate) fn recover(
    dir: &Path,
    runs: &Path,
    project: &str,
    doc: &Doc,
    change: Applied,
    review: Review,
) -> io::Result<()> {
    let (before, decision, picks, prior_intact) = match review {
        Review::Revert(id) => {
            if !matches!(change.tx.actor, Actor::User { .. }) || !crate::model::valid_id(&id) {
                return Ok(());
            }
            let Some(record) = crate::runs::latest_receipt(runs, &id, project) else {
                tracing::warn!(run_id = id, "Undo run recovered without a readable Activity record");
                return Ok(());
            };
            if record.run.status == RunStatus::Applied
                && !record.reverse.is_empty()
                && change.tx.ops.starts_with(&record.reverse)
            {
                let mut entry = RunEntry::from_record(record, project.to_owned());
                if let Some(work) = &mut entry.info.work {
                    work.invalidate();
                }
                entry.info.status = RunStatus::Reverted;
                entry.reverse.clear();
                entry.undo_guard = None;
                if !crate::runs::append_record(runs, &mut entry) {
                    return Err(io::Error::other("Could not save the recovered Undo receipt"));
                }
            }
            return Ok(());
        }
        Review::Accept { before, decision, picks, prior_intact } => (before, decision, picks, prior_intact),
    };
    let Actor::Agent { run_id: id } = &change.tx.actor else { return Ok(()) };
    if !crate::model::valid_id(id) {
        return Ok(());
    }
    let file = path(dir, id);
    let (bytes, source) = match retention::read_stamped(&file) {
        Ok(result) => result,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if before != sha256_hex(&bytes) {
        // Already restaged, or a later decision was saved.
        return Ok(());
    }
    let mut saved: SavedDraft = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if !saved.matches(project, dir, id) {
        return Err(io::Error::other(
            "The review journal and saved suggestion do not match. Restore the original suggestion from backup.",
        ));
    }
    if crate::runs::latest_receipt(runs, id, project).is_some_and(|r| {
        r.run.session_id == saved.run.session_id
            && !matches!(r.run.status, RunStatus::AwaitingReview | RunStatus::Running)
    }) {
        return Ok(());
    }
    let partial = picks.is_some();
    let remainder = if let Some(picks) = picks {
        let mut previous = doc.clone();
        previous.revert(change.clone()).map_err(io::Error::other)?;
        let original = decode(&previous, &mut saved, true).map_err(io::Error::other)?;
        let (_, rest) =
            Draft::split_decision(&original.input, &original.batches, original.staged(), &picks, Some(&change.tx.ops));
        let (draft, unresolved) = Draft::restage(doc, rest, &original.base, &original.dependencies, Some(&previous));
        if unresolved > 0 {
            preserve_original(dir, id)?;
        }
        (!draft.is_empty()).then_some(draft)
    } else {
        None
    };
    let mut entry = from_saved(saved);
    // Replay the same evidence invalidation as live review, even when the
    // process exited between writing the acceptance journal and its receipt.
    entry.check_accepted_evidence(change.version.checked_sub(1), partial);
    entry.decisions.extend(decision);
    entry.accepted_some = true;
    entry.reverse.splice(0..0, change.inverse);
    entry.update_undo_guard(doc, prior_intact);
    if let Some(draft) = remainder {
        entry.info.gate = crate::ai::destructive_gate(doc, &draft, 1);
        entry.info.stopped_early = Some("Interrupted during partial review".into());
        entry.draft = Some(draft);
        save(dir, &mut entry);
        if entry.draft.is_some() {
            return Err(io::Error::other("Could not save the recovered suggestion"));
        }
    } else {
        entry.info.status = RunStatus::Applied;
        entry.info.gate = None;
        entry.info.finished_at.get_or_insert_with(crate::model::now);
        if !crate::runs::append_record(runs, &mut entry) {
            return Err(io::Error::other("Could not save the recovered receipt"));
        }
        remove(dir, id, &source);
    }
    Ok(())
}
