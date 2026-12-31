//! Review decisions, partial restaging and undo. Keep session announcements ordered with document changes.
use super::*;
use crate::docs::DocState;
use std::collections::HashSet;
use tokio::sync::MutexGuard;

/// Who accepts a suggestion. A person may accept any; an agent only what Apply mode would have
/// committed by itself (H1 S14): a finished Apply-mode run the gate doesn't hold, in a project
/// whose policy allows Apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reviewer {
    Person,
    Agent,
}

/// How [`AiService::resolve`] left a run.
struct Resolved {
    /// The status it had.
    was: RunStatus,
    external: bool,
    provider: Option<String>,
    /// Still running: its worker was asked to end it and keep what it staged.
    stopping: bool,
}

impl Reviewer {
    /// Read the policy under the same lock as the review decision, including
    /// after any asynchronous image or layout check.
    fn policy(
        self,
        entry: &mut RunEntry,
        dir: &std::path::Path,
    ) -> Result<Option<crate::policy::AiPolicy>, CommandError> {
        if self == Self::Person {
            return Ok(None);
        }
        if !entry.info.is_external() {
            return Err(CommandError::new("not_found", "no such external run"));
        }
        let policy =
            entry.current_policy(dir).ok_or_else(|| CommandError::new("policy", crate::policy::READ_CHANGED))?;
        // What an unfinished run staged was kept for a person. Its agent may still be at work, unaware.
        if let Some(why) = &entry.info.stopped_early {
            let why = format!("this run stopped before it finished ({why}): a person reviews it in vanGogh");
            return Err(CommandError::new("policy", why));
        }
        Ok(Some(policy))
    }

    fn may_accept(run: &RunInfo, policy: &crate::policy::AiPolicy) -> Result<(), CommandError> {
        let refuse = |why: String| Err(CommandError::new("policy", why));
        if run.mode != RunMode::Apply {
            return refuse("this run is a suggestion: a person reviews and accepts it in vanGogh".into());
        }
        if let Some(gate) = &run.gate {
            return refuse(format!("this suggestion needs a person's explicit accept in vanGogh ({gate})"));
        }
        if !run.work.as_ref().is_some_and(|work| work.may_apply()) {
            return refuse("The proposal needs a current check before automatic application.".into());
        }
        if !policy.allow_apply {
            return refuse(
                "this project's AI policy doesn't let the AI apply changes; a person accepts them in vanGogh".into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionKind {
    Accept,
    Reject,
}

enum Restage<'a> {
    Accepted(&'a vangogh_doc::Doc),
    Rejected(String),
}

// Unlike an acceptance, rejecting does not produce a document transaction
// that the journal can recover. Keep the old draft until the replacement
// or final receipt is durable. The checked disk proposal stays on the entry.
struct BeforeReject {
    info: RunInfo,
    draft: Option<Draft>,
    decision_count: usize,
}

impl BeforeReject {
    fn take(entry: &mut RunEntry, decision: Option<String>) -> Self {
        let decision_count = entry.decisions.len();
        entry.decisions.extend(decision);
        Self { info: entry.info.clone(), draft: entry.draft.take(), decision_count }
    }

    fn rollback(self, entry: &mut RunEntry) -> CommandError {
        entry.info = self.info;
        entry.draft = self.draft;
        entry.decisions.truncate(self.decision_count);
        CommandError::new("storage_error", "Could not save the review decision. Check write access and try again.")
    }
}

// A review only shrinks. A particular set of picks can be resolved once, so
// socket and beacon retries can share a key without changing either protocol.
fn decision_key(session: u32, kind: DecisionKind, only: Option<&[vangogh_doc::Pick]>) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(&(session, kind, only)).expect("review picks serialize");
    format!("{:x}", Sha256::digest(bytes))
}

/// Check only revisions introduced by this decision that are still present in its final
/// draft. An unrelated missing asset or a superseded paint does not prevent acceptance.
pub(super) fn new_images(live: &vangogh_doc::Doc, draft: &Draft) -> HashSet<String> {
    let mut pins = vangogh_doc::image_refs_in_ops(draft.input_ops(), Some(live));
    pins.retain(|hash| draft.view().users_of(&vangogh_doc::Ref::Image(hash.clone())).next().is_some());
    pins
}

pub(super) async fn check_images(blobs: PathBuf, images: HashSet<String>) -> Result<(), CommandError> {
    if images.is_empty() {
        return Ok(());
    }
    let missing = crate::workspace::blocking(move || crate::blobs::missing_images(&blobs, images))
        .await
        .map_err(|e| CommandError::new(&e.code, e.message))?;
    if !missing.is_empty() {
        return Err(CommandError::new(
            "missing_revision",
            "An image revision needed for this change is missing. Restore it before trying again.",
        ));
    }
    Ok(())
}

fn undo_candidate<'a>(st: &'a DocState, run_id: &str) -> Result<&'a RunEntry, CommandError> {
    let entry = st
        .runs
        .get(run_id)
        .filter(|e| e.info.status == RunStatus::Applied && !e.reverse.is_empty())
        .ok_or_else(|| CommandError::new("invalid_state", "only applied AI runs can be undone"))?;
    if !entry.undo_intact(&st.doc) {
        return Err(CommandError::new(
            "conflict",
            if entry.undo_guard.is_none() {
                "This older run has no safe undo record. Review its changes in version history."
            } else {
                "Undo would overwrite a newer edit. Review the current design and version history."
            },
        ));
    }
    Ok(entry)
}

/// Never hold the canvas lock while reading pixels. Re-evaluate the chosen changes,
/// authorization and conflicts on the current document before recording the decision.
async fn prepare_accept<'a>(
    doc: &'a OpenDoc,
    run_id: &str,
    by: Reviewer,
    only: Option<&[vangogh_doc::Pick]>,
) -> Result<(MutexGuard<'a, DocState>, Draft, Vec<Vec<Op>>), CommandError> {
    let mut verified = HashSet::new();
    let mut checked: Option<(u64, Draft, u64)> = None;
    loop {
        let mut guard = doc.state.lock().await;
        let st = &mut *guard;
        st.prepare_review(run_id)?;
        let entry = st.runs.get_mut(run_id).ok_or_else(|| CommandError::new("not_found", "no such AI run"))?;
        let policy = by.policy(entry, &st.meta_dir)?;
        if entry.info.status != RunStatus::AwaitingReview {
            return Err(CommandError::new(
                "invalid_state",
                format!("this run is {:?}, not awaiting review", entry.info.status),
            ));
        }
        if let Some(policy) = &policy {
            Reviewer::may_accept(&entry.info, policy)?;
            if entry.info.work.as_ref().and_then(|w| w.base) != Some(st.doc.version()) {
                return Err(CommandError::new("conflict", "The canvas changed since verification. Review in vanGogh."));
            }
        }
        let (part, rest) = if let Some(only) = only {
            let (picked, rest) = entry.split_inputs(only);
            entry.check_split(&st.doc, &picked)?;

            let (base, dependencies) = entry.evidence();
            let mut part = Draft::reviewing(&st.doc, dependencies);
            for batch in picked {
                part.apply(vangogh_doc::Transaction::new(batch, Actor::System, "pick")).map_err(|e| {
                    CommandError::new(
                        "conflict",
                        format!("those changes no longer fit the design ({}). Ask the AI again.", e.message),
                    )
                })?;
            }
            // accept_draft checks the selected inputs with their original evidence.
            part.restore_evidence(base, dependencies.clone());
            (part, rest)
        } else {
            (entry.review_draft(&st.doc)?, vec![])
        };
        let pins = new_images(&st.doc, &part);
        // A subset can introduce a defect the full patch would have fixed.
        // Evaluate exactly those operations before letting an external client
        // accept. Human decisions may keep unverified changes.
        if let Some(policy) = policy {
            if let Some(reason) = destructive_gate(&st.doc, &part, policy.confirm_deletes_from) {
                return Err(CommandError::new("policy", format!("A person must review this change ({reason}).")));
            }
            if let Some((version, prior, fonts)) = &checked {
                if st.doc.version() != *version
                    || *fonts != vangogh_render::fonts::generation()
                    || prior.input_ops() != part.input_ops()
                    || prior.batch_lengths() != part.batch_lengths()
                    || prior.staged_ops() != part.staged_ops()
                    || !pins.is_subset(&verified)
                {
                    return Err(CommandError::new("conflict", "This proposal changed during verification."));
                }
                return Ok((guard, part, rest));
            }
            let version = st.doc.version();
            let fonts = vangogh_render::fonts::generation();
            let blobs = st.meta_dir.join("blobs");
            let items = entry.info.work.as_ref().map(|w| w.commitments.clone()).unwrap_or_default();
            drop((guard, rest));
            // Measuring renders the selected edits and may read their images.
            let selected = part.clone();
            let dir = blobs.clone();
            let satisfied = tokio::task::spawn_blocking(move || {
                let images = vangogh_render::BlobDir::with_reader(dir, crate::blobs::read_image);
                items.iter().all(|item| item.satisfied_by(selected.view(), &images))
            })
            .await
            .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()));
            if !satisfied {
                return Err(CommandError::new("policy", "The selected changes leave a deliverable unchecked."));
            }
            check_images(blobs, pins.clone()).await?;
            let report = verify_in_background(doc, &part).await;
            if !report.is_some_and(|v| v.stamp.is_some() && !v.lint.new.iter().any(vangogh_ai::verify::blocking)) {
                return Err(CommandError::new("policy", "The selected changes need a person's review."));
            }
            verified = pins;
            checked = Some((version, part, fonts));
            continue;
        }
        if pins.is_subset(&verified) {
            return Ok((guard, part, rest));
        }
        if !verified.is_empty() {
            return Err(CommandError::new(
                "conflict",
                "The suggestion changed while checking its images. Review it again.",
            ));
        }
        let blobs = st.meta_dir.join("blobs");
        drop((guard, part, rest));
        check_images(blobs, pins.clone()).await?;
        verified = pins;
    }
}

impl AiService {
    /// Apply a person's decision, whether it arrived on the socket or in a page-close beacon.
    /// Only accepts produce a document commit for the acknowledgement.
    pub async fn decide(
        &self,
        doc: &OpenDoc,
        session: u32,
        run_id: &str,
        kind: DecisionKind,
        only: Option<Vec<vangogh_doc::Pick>>,
    ) -> Result<Option<Committed>, CommandError> {
        let key = decision_key(session, kind, only.as_deref());
        let result = match kind {
            DecisionKind::Accept => self.accept_some(doc, session, run_id, only, Reviewer::Person).await.map(Some),
            DecisionKind::Reject => self.reject_for(doc, run_id, only, session, Reviewer::Person).await.map(|()| None),
        };
        if let Err(e) = &result {
            let st = doc.state.lock().await;
            let confirmed = match st.runs.get(run_id) {
                Some(entry) => entry.decisions.contains(&key),
                None => crate::runs::latest_receipt(&st.runs_log, run_id, &doc.project_id)
                    .is_some_and(|r| r.decisions.contains(&key)),
            };
            if confirmed {
                return Ok(None);
            }
            log_decision_error(run_id, e);
        }
        result
    }

    /// Accept a suggestion, or only some of its changes (`only`): those are committed as one
    /// undoable step; the rest is re-staged on the updated document and stays reviewable.
    pub async fn accept_some(
        &self,
        doc: &OpenDoc,
        session: u32,
        run_id: &str,
        only: Option<Vec<vangogh_doc::Pick>>,
        by: Reviewer,
    ) -> Result<Committed, CommandError> {
        doc.check_write().await.map_err(|e| CommandError::new(&e.code, e.message))?;
        let (mut guard, part, rest) = prepare_accept(doc, run_id, by, only.as_deref()).await?;
        let decision = (by == Reviewer::Person).then(|| decision_key(session, DecisionKind::Accept, only.as_deref()));
        // A one-property review has no bulk action. Preserve its original
        // retry key, but only carry forward evidence for the exact proposal.
        let whole = || rest.is_empty() && guard.runs[run_id].preview().is_some_and(|(ops, _)| ops == part.staged_ops());
        let Some(only) = only.filter(|_| !whole()) else {
            return self.accept_all(doc, session, run_id, decision, guard, part).await;
        };
        let st = &mut *guard;
        let entry = st.runs.get_mut(run_id).expect("prepared for review");
        let prior_intact = entry.undo_intact(&st.doc);
        let label = entry
            .info
            .summary
            .clone()
            .map(|s| format!("{s} (part)"))
            .unwrap_or_else(|| format!("AI: {} (part)", entry.info.prompt));
        let review =
            crate::drafts::journal::prepare(&st.drafts_dir, entry, decision.clone(), Some(only), prior_intact)?;
        let before = st.doc.clone();
        let (committed, inverse) =
            accept_draft(doc, st, session, &part, Actor::Agent { run_id: run_id.to_string() }, label, review).await?;
        let entry = st.runs.get_mut(run_id).expect("run exists");
        entry.accepted_some = true;
        entry.decisions.extend(decision);
        entry.reverse.splice(0..0, inverse);
        entry.update_undo_guard(&st.doc, prior_intact);
        let _ = doc.versions.record(doc, &st.doc, Made::run(&entry.info, by == Reviewer::Person));
        let remaining = self.restage(doc, st, run_id, rest, Restage::Accepted(&before))?;
        drop(guard);
        self.sessions.flush_project(&doc.project_id).await;
        if let Some(draft) = remaining {
            self.reverify(doc, run_id, draft).await;
        }
        Ok(committed)
    }

    /// Re-stage unresolved inputs on the live document. A prior acceptance
    /// determines the outcome when the last remaining change is rejected.
    fn restage(
        &self,
        doc: &OpenDoc,
        st: &mut crate::docs::DocState,
        run_id: &str,
        rest: Vec<Vec<Op>>,
        action: Restage<'_>,
    ) -> Result<Option<Draft>, CommandError> {
        let (base, dependencies) = st.runs[run_id].evidence();
        let before = match &action {
            Restage::Accepted(doc) => Some(*doc),
            Restage::Rejected(_) => None,
        };
        let (draft, unresolved) = Draft::restage(&st.doc, rest, base, dependencies, before);
        // No cancellation point between committing and saving the remainder.
        let gate_from = crate::policy::AiPolicy::load(&st.meta_dir).map_or(1, |p| p.confirm_deletes_from);
        let gate = if draft.is_empty() { None } else { destructive_gate(&st.doc, &draft, gate_from) };
        let entry = st.runs.get_mut(run_id).expect("run exists");
        let checkpoint = match action {
            Restage::Rejected(key) => Some(BeforeReject::take(entry, Some(key))),
            Restage::Accepted(_) => None,
        };
        entry.invalidate_proposal();
        if unresolved > 0 {
            crate::drafts::preserve_conflicts(&st.drafts_dir, entry);
        }
        if draft.is_empty() {
            entry.draft = None;
            entry.info.status = if entry.accepted_some { RunStatus::Applied } else { RunStatus::Rejected };
            entry.info.finished_at.get_or_insert_with(now);
            crate::drafts::journal::finish(&st.drafts_dir, &st.runs_log, &mut st.unsaved_receipts, entry);
            if let Some(old) = checkpoint
                && st.unsaved_receipts.remove(run_id)
            {
                return Err(old.rollback(entry));
            }
            entry.pending = None;
            announce(&self.sessions, doc, entry);
            clear_draft(doc, run_id);
            st.trim_receipts(run_id);
            Ok(None)
        } else {
            entry.info.gate = gate;
            // A new check runs after releasing the lock.
            entry.draft = Some(draft.clone());
            crate::drafts::save(&st.drafts_dir, entry);
            if let Some(old) = checkpoint
                && entry.draft.is_some()
            {
                return Err(old.rollback(entry));
            }
            doc.publish(
                crate::wire::ServerMessage::AiDraft {
                    run_id: run_id.to_string(),
                    from: None,
                    ops: draft.staged_ops().to_vec(),
                    base: Some(draft.base_values().clone()),
                }
                .json(),
            );
            announce(&self.sessions, doc, entry);
            Ok(Some(draft))
        }
    }

    /// Verify a re-staged draft without holding the document (lint takes a while on a large file;
    /// edits, sync and other runs shouldn't wait for it), then announce it — if the run still has
    /// that draft (a later accept or reject re-staged another, which verifies itself).
    async fn reverify(&self, doc: &OpenDoc, run_id: &str, mut draft: Draft) {
        // If the canvas moved during the check, replay the same input batches on
        // the new snapshot off-lock. Do not chase continuous edits or change the
        // proposal's original conflict evidence.
        let mut refreshed = false;
        loop {
            let verification = verify_in_background(doc, &draft).await;
            let mut st = doc.state.lock().await;
            let drafts_dir = st.drafts_dir.clone();
            if let Err(error) = st.prepare_review(run_id) {
                tracing::warn!(run_id, reason = error.message, "suggestion unavailable for verification");
                return;
            }
            let version = st.doc.version();
            let Some(entry) = st.runs.get_mut(run_id) else { return };
            let same = entry.preview().is_some_and(|(ops, _)| ops == draft.staged_ops());
            if entry.info.status != RunStatus::AwaitingReview || !same {
                return;
            }
            if draft.base_version() != version {
                entry.release_proposal();
                if refreshed {
                    return;
                }
                let live = st.doc.clone();
                drop(st);
                let actor = Actor::Agent { run_id: run_id.to_owned() };
                let Ok(Ok(current)) = tokio::task::spawn_blocking(move || {
                    crate::drafts::restore_ops(
                        Draft::reviewing(&live, draft.dependencies()),
                        draft.input_ops().to_vec(),
                        Some(draft.batch_lengths()),
                        actor,
                    )
                })
                .await
                else {
                    return;
                };
                refreshed = true;
                draft = current;
                continue;
            }
            if let Some(verification) = verification.filter(|v| v.fonts_current()) {
                entry.info.verification = Some(verification);
                crate::drafts::save(&drafts_dir, entry);
                announce(&self.sessions, doc, entry);
            }
            entry.release_proposal();
            drop(st);
            self.sessions.flush_project(&doc.project_id).await;
            return;
        }
    }

    /// "Undo run": undo everything that was applied from a run as one step on `session`'s
    /// history. Works after restarts (the inverse ops are in the run log).
    pub async fn revert(
        &self,
        _hub: &crate::docs::DocHub,
        doc: &OpenDoc,
        session: u32,
        run_id: &str,
    ) -> Result<Committed, CommandError> {
        // Validate and apply under the same lock. Two tabs must never both
        // observe an applied run and commit the same inverse.
        doc.check_write().await.map_err(|e| CommandError::new(&e.code, e.message))?;
        let mut st = doc.state.lock().await;
        if !st.runs.contains_key(run_id) {
            let r = crate::runs::latest_receipt(&st.runs_log, run_id, &doc.project_id)
                .ok_or_else(|| CommandError::new("not_found", "no such AI run in this file"))?;
            if r.run.status != RunStatus::Applied {
                return Err(CommandError::new("invalid_state", "only applied AI runs can be undone"));
            }
            st.runs.insert(run_id.to_owned(), RunEntry::from_record(r, doc.project_id.clone()));
        }
        let entry = undo_candidate(&st, run_id)?;
        let label = format!("Undo AI run: {}", entry.info.summary.as_ref().unwrap_or(&entry.info.prompt));
        let reverse = entry.reverse.clone();
        let mut pins = vangogh_doc::image_refs_in_ops(&reverse, Some(&st.doc));
        if !pins.is_empty() {
            let blobs = st.meta_dir.join("blobs");
            let mut target = st.doc.clone();
            drop(st);
            // A multi-step inverse can pass through paints no longer needed
            // in its final state. Check only images left on affected layers.
            let changes = target
                .apply(vangogh_doc::Transaction::new(reverse.clone(), Actor::System, "Check undo images"))
                .map_err(|e| CommandError::new("conflict", e.message))?
                .changes;
            let layers = changes.created.iter().chain(changes.updated.keys()).filter_map(|id| target.get(*id));
            let final_pins = crate::blobs::node_images(layers);
            pins.retain(|hash| final_pins.contains(hash));
            drop(target);
            check_images(blobs, pins).await?;
            doc.check_write().await.map_err(|e| CommandError::new(&e.code, e.message))?;
            st = doc.state.lock().await;
            // Another tab may have edited the file or undone this run while
            // the immutable bytes were being verified outside the canvas lock.
            if undo_candidate(&st, run_id)?.reverse != reverse {
                return Err(CommandError::new("conflict", "The undo record changed. Refresh before trying again."));
            }
        }
        let marker = crate::drafts::journal::Review::Revert(run_id.to_owned());
        let committed = crate::docs::apply_review_ops(doc, &mut st, session, reverse, &label, Some(&marker)).await?;
        let state = &mut *st;
        let entry = state.runs.get_mut(run_id).unwrap();
        if let Some(work) = &mut entry.info.work {
            work.invalidate();
        }
        entry.info.status = RunStatus::Reverted;
        entry.reverse.clear();
        entry.undo_guard = None;
        crate::drafts::journal::finish(&state.drafts_dir, &state.runs_log, &mut state.unsaved_receipts, entry);
        announce(&self.sessions, doc, entry);
        st.trim_receipts(run_id);
        drop(st);
        self.sessions.flush_project(&doc.project_id).await;
        Ok(committed)
    }

    pub(crate) async fn reject_for(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        only: Option<Vec<vangogh_doc::Pick>>,
        session: u32,
        by: Reviewer,
    ) -> Result<(), CommandError> {
        let Some(only) = only else {
            return self
                .resolve(doc, run_id, RunStatus::Rejected, &[RunStatus::AwaitingReview], session, by)
                .await
                .map(|_| ());
        };
        doc.check_write().await.map_err(|e| CommandError::new(&e.code, e.message))?;
        let mut guard = doc.state.lock().await;
        let st = &mut *guard;
        st.prepare_review(run_id)?;
        let entry = st.runs.get_mut(run_id).ok_or_else(|| CommandError::new("not_found", "no such AI run"))?;
        by.policy(entry, &st.meta_dir)?;
        if entry.info.status != RunStatus::AwaitingReview {
            return Err(CommandError::new("invalid_state", format!("this run is already {:?}", entry.info.status)));
        }
        let (picked, rest) = entry.split_inputs(&only);
        entry.check_split(&st.doc, &picked)?;

        entry.saved_revision(&st.drafts_dir)?;
        let key = decision_key(session, DecisionKind::Reject, Some(&only));
        let remaining = self.restage(doc, st, run_id, rest, Restage::Rejected(key))?;
        drop(guard);
        self.sessions.flush_project(&doc.project_id).await;
        if let Some(draft) = remaining {
            self.reverify(doc, run_id, draft).await;
        }
        Ok(())
    }

    async fn accept_all(
        &self,
        doc: &OpenDoc,
        session: u32,
        run_id: &str,
        decision: Option<String>,
        mut guard: MutexGuard<'_, DocState>,
        draft: Draft,
    ) -> Result<Committed, CommandError> {
        let st = &mut *guard;
        let entry = st.runs.get_mut(run_id).expect("prepared for review");
        let prior_intact = entry.undo_intact(&st.doc);
        let label = entry.info.summary.clone().unwrap_or_else(|| format!("AI: {}", entry.info.prompt));
        let actor = Actor::Agent { run_id: run_id.to_string() };
        let reviewed = decision.is_some();
        let review = crate::drafts::journal::prepare(&st.drafts_dir, entry, decision.clone(), None, prior_intact)?;
        let prior_revision = st.doc.version();
        let (committed, inverse) = accept_draft(doc, st, session, &draft, actor, label, review).await?;
        let entry = st.runs.get_mut(run_id).unwrap();
        entry.check_accepted_evidence(Some(prior_revision), false);
        entry.draft = None;
        entry.decisions.extend(decision);
        entry.info.status = RunStatus::Applied;
        entry.reverse.splice(0..0, inverse);
        entry.update_undo_guard(&st.doc, prior_intact);
        let _ = doc.versions.record(doc, &st.doc, Made::run(&entry.info, reviewed));
        crate::drafts::journal::finish(&st.drafts_dir, &st.runs_log, &mut st.unsaved_receipts, entry);
        entry.pending = None;
        announce(&self.sessions, doc, entry);
        clear_draft(doc, run_id);
        st.trim_receipts(run_id);
        drop(guard);
        self.sessions.flush_project(&doc.project_id).await;
        Ok(committed)
    }

    /// Stop a run or discard a finished suggestion. A running design with completed
    /// edits returns its draft through normal verification. Other tasks abort immediately.
    /// Also stop provider work waiting between turns, such as a pending native tool call.
    pub async fn cancel(&self, doc: &OpenDoc, run_id: &str) -> Result<(), CommandError> {
        self.cancel_if(doc, run_id, &[RunStatus::Running, RunStatus::AwaitingReview]).await
    }

    pub(crate) async fn cancel_if(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        states: &[RunStatus],
    ) -> Result<(), CommandError> {
        self.cancel_for(doc, run_id, states, Reviewer::Person).await
    }

    pub(crate) async fn cancel_for(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        states: &[RunStatus],
        by: Reviewer,
    ) -> Result<(), CommandError> {
        let run = self.resolve(doc, run_id, RunStatus::Cancelled, states, 0, by).await?;
        if run.external && !run.stopping {
            self.external.lock().unwrap().remove(run_id);
        }
        if run.was == RunStatus::Running && !run.external {
            self.stop_provider(run_id, run.provider.as_deref()).await;
        }
        if run.was == RunStatus::Running {
            doc.check_disk_revision().await;
        }
        Ok(())
    }

    /// Preserve staged operations. Cancellation would discard an external
    /// draft. A revoked run stays revoked even if the old scope is restored.
    pub(crate) async fn enforce_read_scope(
        &self,
        hub: &crate::docs::DocHub,
        project: &str,
        grant: crate::policy::ReadScope,
    ) {
        let mut providers = Vec::new();
        for doc in hub.all_loaded().await.into_iter().filter(|d| d.project_id == project) {
            let mut st = doc.state.lock().await;
            for entry in st.runs.values_mut() {
                if entry.info.grant.is_some_and(|g| g.read_scope != grant)
                    && entry.revoke_active_access()
                    && !entry.info.is_external()
                {
                    providers.push((entry.info.run_id.clone(), entry.info.provider.clone()));
                }
            }
        }
        // Interrupt a blocked native turn outside all document locks.
        for (run_id, provider) in providers {
            self.stop_provider(&run_id, provider.as_deref()).await;
        }
    }

    async fn stop_provider(&self, run_id: &str, choice: Option<&str>) {
        if let Ok(runtime) = self.runtimes.get(choice)
            && let Some(provider) = &runtime.connection.provider
        {
            match provider.cancel(&vangogh_ai::run_tag(run_id)).await {
                Ok(n) => tracing::debug!("run {run_id}: the provider stopped {n} request(s)"),
                Err(e) => tracing::warn!("run {run_id}: could not tell the provider to stop: {e}"),
            }
        }
    }

    /// Move a run from one of `from` to `to`, or ask its worker to end it with what it staged.
    async fn resolve(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        to: RunStatus,
        from: &[RunStatus],
        session: u32,
        by: Reviewer,
    ) -> Result<Resolved, CommandError> {
        let writable = doc.check_write().await;
        let mut guard = doc.state.lock().await;
        let st = &mut *guard;
        st.prepare_review(run_id)?;
        let entry = st.runs.get_mut(run_id).ok_or_else(|| CommandError::new("not_found", "no such AI run"))?;
        by.policy(entry, &st.meta_dir)?;
        if let Err(e) = &writable
            && (entry.info.status != RunStatus::Running || to != RunStatus::Cancelled)
        {
            return Err(CommandError::new(&e.code, e.message.clone()));
        }
        let (was, external) = (entry.info.status, entry.info.is_external());
        let provider = entry.info.provider.clone();
        if !from.contains(&was) {
            return Err(CommandError::new("invalid_state", format!("this run is already {was:?}")));
        }
        // Let the worker keep its staged draft or finish saving code undo history. An external run's
        // first changes show only after their batch, so its watcher decides what there is to keep. An
        // agent that cancels its own run gives its draft up, unless a person stopped it first.
        let keeps = if external {
            (by == Reviewer::Person || entry.streamed.stop.requested()) && self.external.lock().unwrap().holds(run_id)
        } else {
            entry.streamed.code
                || entry.streamed.len() > 0
                || entry.streamed.tracking.load(std::sync::atomic::Ordering::Acquire)
        };
        if to == RunStatus::Cancelled && was == RunStatus::Running && keeps {
            if entry.streamed.stop.requested() {
                return Err(CommandError::new("invalid_state", "this run is already stopping"));
            }
            entry.streamed.stop.request();
            return Ok(Resolved { was, external, provider, stopping: true });
        }
        let checkpoint = if was == RunStatus::AwaitingReview {
            entry.saved_revision(&st.drafts_dir)?;
            let key = (to == RunStatus::Rejected).then(|| decision_key(session, DecisionKind::Reject, None));
            Some(BeforeReject::take(entry, key))
        } else {
            None
        };
        if was == RunStatus::AwaitingReview {
            if entry.accepted_some {
                entry.invalidate_proposal();
            } else if let Some(work) = &mut entry.info.work {
                // A rejected proposal keeps its own historical lint report.
                work.invalidate();
            }
        }
        if to == RunStatus::Cancelled && was == RunStatus::Running {
            entry.streamed.stop.request();
            entry.info.work =
                Some(vangogh_ai::completion::decide(&Stop::Interrupted, &[], None, None, entry.info.input_revision));
            entry.info.session = None;
        }
        if let Some(a) = entry.abort.take() {
            a.abort();
            // A cancelled worker never returns its outcome. Its completed native
            // effects still belong in the receipt, independently of the draft.
            entry.steps.extend(entry.streamed.take_native());
            entry.info.step_count = entry.steps.len();
        }
        entry.draft = None;
        entry.finish_stream();
        // A run its agent carried on leaves its earlier copy to remove.
        if was == RunStatus::Running
            && let Err(e) = entry.saved_revision(&st.drafts_dir)
        {
            tracing::warn!(run_id, "leaving the saved suggestion on disk: {}", e.message);
        }
        // Rejecting the remainder must not make prior commits impossible to undo.
        entry.info.status = if entry.accepted_some { RunStatus::Applied } else { to };
        entry.info.finished_at.get_or_insert_with(now);
        if writable.is_ok() {
            crate::drafts::journal::finish(&st.drafts_dir, &st.runs_log, &mut st.unsaved_receipts, entry);
            if let Some(old) = checkpoint
                && st.unsaved_receipts.remove(run_id)
            {
                return Err(old.rollback(entry));
            }
        } else {
            crate::runs::receipts::defer(entry, &mut st.unsaved_receipts);
        }
        entry.pending = None;
        announce(&self.sessions, doc, entry);
        clear_draft(doc, run_id);
        st.trim_receipts(run_id);
        drop(guard);
        self.sessions.flush_project(&doc.project_id).await;
        Ok(Resolved { was, external, provider, stopping: false })
    }
}

pub(super) fn clear_draft(doc: &OpenDoc, run_id: &str) {
    doc.publish(
        crate::wire::ServerMessage::AiDraft { run_id: run_id.to_owned(), from: None, ops: vec![], base: None }.json(),
    );
}

/// Verify a draft before anyone sees it (`vangogh_ai::verify`): its lint delta against `live`, with
/// the project's lint rules and design-sense settings (hints of rules it turned off are silent).
fn verify_draft(
    meta_dir: &std::path::Path,
    live: &vangogh_doc::Doc,
    draft: &Draft,
) -> vangogh_ai::verify::Verification {
    let config = crate::lint::load_or_default(meta_dir);
    let rules = crate::design_sense::load(meta_dir);
    vangogh_ai::verify::verify(live, draft.view(), draft.staged_ops(), &config, &rules)
}

/// [`verify_draft`] on a blocking thread, against the document as it is now, without holding the
/// document (lint takes milliseconds per screen; edits shouldn't wait for it). Return
/// no evidence for a different base revision or a failed check.
pub(super) async fn verify_in_background(doc: &OpenDoc, draft: &Draft) -> Option<vangogh_ai::verify::Verification> {
    let (live, meta_dir) = {
        let st = doc.state.lock().await;
        (st.doc.clone(), st.meta_dir.clone())
    };
    if live.version() != draft.base_version() {
        return None;
    }
    let draft = draft.clone(); // copy-on-write: shares the layers it didn't change
    match tokio::task::spawn_blocking(move || verify_draft(&meta_dir, &live, &draft)).await {
        Ok(mut v) => {
            if let Some(system) = &mut v.system {
                for item in &mut system.evidence {
                    if let Some((file, revision)) = &item.library
                        && !crate::libraries::source_present(&doc.workspace, file, *revision).await
                    {
                        item.text.push_str(" · Source unavailable. Using the saved copy.");
                    }
                }
            }
            v.fonts_current().then_some(v)
        }
        Err(e) => {
            tracing::error!("verifying an AI suggestion failed: {e}");
            None
        }
    }
}

fn log_decision_error(run_id: &str, e: &CommandError) {
    tracing::warn!(run_id, code = %e.code, reason = %e.message, "AI review decision refused");
}

/// Why a suggestion must be accepted explicitly, if it deletes a lot (or any screen) of `live`.
pub fn destructive_gate(live: &vangogh_doc::Doc, draft: &Draft, confirm_from: usize) -> Option<String> {
    let base = live;
    let deleted: Vec<NodeId> = draft.changes().deleted.iter().copied().filter(|id| base.get(*id).is_some()).collect();
    let screens: Vec<&str> = deleted
        .iter()
        .filter(|id| base.is_screen(**id))
        .filter_map(|id| base.get(*id).map(|n| n.name.as_str()))
        .collect();
    match screens.as_slice() {
        [one] => Some(format!("Deletes the screen “{one}”")),
        [_, ..] => Some(format!("Deletes {} screens", screens.len())),
        [] if deleted.len() >= confirm_from => Some(format!("Deletes {} layers", deleted.len())),
        [] => None,
    }
}
