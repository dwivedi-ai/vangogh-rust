//! Finalize design, code and external runs, including auto-apply and the destructive-change gate.
use super::review::{check_images, clear_draft, new_images, verify_in_background};
use super::*;

/// End a run with what its worker (the model loop or an external agent) produced: record the
/// outcome and hold the draft for review — in Apply mode commit it instead, unless the gate holds
/// it or the run stopped early — then tell the clients, the run log, the session and (for `@ai`
/// threads) the comment thread.
/// Returns the run as it ended; None if it was no longer running (cancelled meanwhile).
pub(crate) async fn conclude(
    sessions: &Sessions,
    comments: &Comments,
    doc: &OpenDoc,
    cfg: &RunConfig,
    mut out: vangogh_ai::RunOutcome,
    mut draft: Draft,
) -> Option<RunInfo> {
    let run_id = cfg.run_id.as_str();
    draft.finish_staging();
    // A restored or removed font can change metrics inside a suggestion
    // without moving a single layer on the live canvas.
    let generation = vangogh_render::fonts::generation();
    let mut refreshed = vec![];
    let current = if generation != cfg.font_generation && !draft.is_empty() {
        match draft.remeasure_text() {
            Ok(ops) => {
                refreshed = ops;
                true
            }
            Err(error) => {
                out.warnings.push(format!("Could not refresh text after fonts changed: {error}"));
                false
            }
        }
    } else {
        true
    };
    let verification = if draft.is_empty() || !current { None } else { verify_in_background(doc, &draft).await };
    // Keep the run busy until its replayable conversation is durable. A
    // client can close the server or fork as soon as it sees the result.
    // Do slow payload IO outside the document lock, then recheck Stop,
    // ownership and the document revision before committing anything.
    let mut history_pending = false;
    if !out.messages.is_empty() {
        let project = {
            let st = doc.state.lock().await;
            let entry = st.runs.get(run_id)?;
            if entry.info.status != RunStatus::Running {
                return None;
            }
            sessions.note_conversation(&doc.file_id, entry, out.messages);
            entry.project_id.clone()
        };
        if let Err(e) = sessions.retry_pending_for(&project).await {
            tracing::error!(run_id, "Could not save conversation. {}", e.message);
            out.warnings
                .push("Conversation history is waiting for storage. Reconnect the project before closing.".into());
            history_pending = true;
        }
    }
    // A checked tool call can outlive its source image. Recheck before automatic
    // application too, leaving the proposal reviewable if the source disappeared.
    let image_gate = if draft.is_empty() {
        None
    } else {
        let st = doc.state.lock().await;
        if st.runs.get(run_id)?.info.mode == RunMode::Apply {
            let mut pins = new_images(&st.doc, &draft);
            let blobs = st.meta_dir.join("blobs");
            drop(st);
            for view in vangogh_ai::completion::inspections(&out.steps) {
                pins.extend(view.active_images(draft.view()).map(str::to_owned));
            }
            check_images(blobs, pins).await.err().map(|err| err.message)
        } else {
            None
        }
    };
    // Bind evidence to the immutable draft before taking the commit lock.
    // Re-reading project rules may involve a slow project drive.
    let verification = if let Some(report) = verification {
        let meta = doc.state.lock().await.meta_dir.clone();
        tokio::task::spawn_blocking(move || {
            let lint = crate::lint::load(&meta).ok()?;
            report.uses(&lint, &crate::design_sense::load(&meta)).then_some(report)
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    // Measuring the deliverables renders the draft and may read its images.
    let (steps, draft, verification, mut decision) = {
        let (stop, steps, run) = (out.stop.clone(), std::mem::take(&mut out.steps), cfg.clone());
        tokio::task::spawn_blocking(move || {
            let decision = vangogh_ai::completion::decide_scoped(
                &stop,
                &steps,
                Some(&draft),
                verification.as_ref(),
                Some(draft.base_version()),
                run.read_roots.as_deref(),
                &run.images(),
            );
            (steps, draft, verification, decision)
        })
        .await
        .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()))
    };
    out.steps = steps;
    doc.check_disk_revision().await;
    let writable = doc.check_write().await.is_ok();
    let mut st = doc.state.lock().await;
    let runs_log = st.runs_log.clone();
    let drafts_dir = st.drafts_dir.clone();
    let meta_dir = st.meta_dir.clone();
    // The run may have been started before another tab tightened the policy.
    let run = &st.runs.get(run_id)?.info;
    let policy = run.grant.and_then(|g| g.current(&meta_dir));
    let revoked = policy.is_none();
    let gate = if draft.is_empty() {
        None
    } else {
        match policy {
            None => Some(crate::policy::READ_CHANGED.into()),
            Some(p)
                if p.max_scope == crate::policy::MaxScope::Selection
                    && run.grant.is_some_and(|g| !g.selection_only) =>
            {
                Some("Project policy now limits changes to the selection.".into())
            }
            Some(p) if run.mode == RunMode::Apply && !p.allow_apply => {
                Some("Project policy now requires review.".into())
            }
            Some(p) => destructive_gate(&st.doc, &draft, p.confirm_deletes_from),
        }
    };
    let current_revision = st.doc.version();
    let verification = verification.filter(|v| v.fonts_match(generation));
    let entry = st.runs.get_mut(run_id)?;
    if entry.info.status != RunStatus::Running {
        return None; // cancelled meanwhile
    }
    if cfg.project_context.as_ref().is_some_and(|reader| reader.changed()) {
        entry.info.context_revision = None;
    }
    entry.abort = None;
    // Linearize Stop with auto-apply even if the last request finished before
    // the signal arrived, e.g. while verifying a completed draft.
    let stop = if revoked {
        // No further agent access to the proposal, including after restart.
        // The designer retains the complete run and the original draft.
        entry.info.revoke_access();
        Stop::Failed(crate::policy::READ_CHANGED.into())
    } else if entry.streamed.stop.requested() {
        Stop::Interrupted
    } else {
        out.stop
    };
    // A receipt counts every step of the run, also those from before its agent went on with it.
    if let Some(carried) = &entry.carried {
        let before = entry.steps.len() - out.steps.len();
        decision.carry(&carried.refused, before, &out.steps, draft.view(), verification.as_ref());
    }
    // The outcome below contains all steps, including native effects.
    let code_run = entry.streamed.code;
    entry.finish_stream();
    entry.info.finished_at = Some(now());
    // Text streamed before interruption frequently describes intentions in the
    // future tense. Keep it in the transcript, never turn it into the receipt.
    let same_base = entry.info.input_revision == Some(current_revision) && draft.base_version() == current_revision;
    if (!draft.is_empty() && (!same_base || verification.is_none() || !refreshed.is_empty()))
        || (!same_base && decision.commitments.iter().any(|c| c.measured()))
    {
        decision.invalidate();
    }
    if let Some(reason) = &image_gate {
        decision.invalidate();
        decision.remaining.push(reason.clone());
    }
    if revoked || matches!(stop, Stop::Interrupted) {
        decision.state = vangogh_ai::completion::WorkState::Partial;
        decision.execution = stop.label();
        decision.invalidate();
    }
    if draft.is_empty()
        && code_run
        && out.first_change_ms.is_some()
        && decision.state == vangogh_ai::completion::WorkState::Answered
    {
        // A comment reply acknowledges the conversation, not a successful code test.
        decision.state = vangogh_ai::completion::WorkState::Unverified;
        decision.resolved.clear();
    }
    if matches!(stop, Stop::Interrupted) && entry.info.is_external() {
        decision.execution = "interrupted".into();
    }
    entry.info.summary = out.summary.or_else(|| {
        if stop.early().is_some() || !draft.is_empty() {
            let c = draft.changes();
            return Some(if draft.is_empty() {
                "No canvas edits were made.".into()
            } else {
                format!(
                    "Staged {} additions, {} updates, {} moves and {} deletions.",
                    c.created.len(),
                    c.updated.len(),
                    c.moved.len(),
                    c.deleted.len()
                )
            });
        }
        let t = out.text.trim();
        (!t.is_empty()).then(|| t.to_owned())
    });
    entry.info.work = Some(decision);
    if let Some(model) = out.reported_model {
        entry.info.model = model;
    }
    if entry.info.repeat_model.is_none() {
        entry.info.repeat_model = Some(entry.info.model.clone());
    }
    entry.info.warnings.extend(out.warnings);
    entry.info.session = if matches!(stop, Stop::Finished | Stop::EndTurn) { out.session_id } else { None };
    entry.text = out.text;
    entry.context = out.context;
    entry.info.usage = RunUsage {
        input_tokens: out.usage.input_tokens,
        output_tokens: out.usage.output_tokens,
        cache_read_tokens: out.usage.cache_read_input_tokens,
        cache_write_tokens: out.usage.cache_creation_input_tokens,
        requests: out.requests.len(),
        windows: vangogh_ai::controls::usage_windows(out.usage_windows.iter().map(|(w, u)| (w.as_str(), *u))),
        snapshots: out.snapshots,
        snapshot_pixels: out.snapshot_pixels,
        context: out.context_use,
    };
    entry.requests = out.requests;
    // An outside run recorded its steps as it went, after those of the stint it carried on.
    if !entry.info.is_external() {
        entry.steps = out.steps.into_iter().map(StepRecord::from).collect();
    }
    entry.info.step_count = entry.steps.len();
    match &stop {
        Stop::Interrupted => {
            entry.info.error = Some(if draft.is_empty() {
                "Stopped. Check the activity for any completed operations.".into()
            } else {
                "Stopped. Completed design changes are ready for review.".into()
            });
            let left = entry.info.is_external() && !cfg.stop.requested();
            entry.info.stopped_early =
                Some(if left { "external agent disconnected" } else { crate::runs::STOPPED_BY_PERSON }.into());
        }
        Stop::Budget(why) => {
            entry.info.error = Some(format!("Stopped early: {why}."));
            entry.info.stopped_early = Some(why.to_string());
        }
        // The provider failed: what the run staged so far waits for a person (never
        // applied on its own); with nothing staged, the run failed.
        Stop::Failed(why) => {
            entry.info.error = Some(if draft.is_empty() {
                why.clone()
            } else {
                format!("The AI stopped partway ({why}). What it changed so far is kept for review.")
            });
            entry.info.stopped_early = Some(why.to_string());
        }
        Stop::Finished | Stop::EndTurn => {}
    }
    if draft.is_empty() && matches!(stop, Stop::Interrupted) {
        entry.info.status = RunStatus::Cancelled;
    } else if draft.is_empty() && matches!(stop, Stop::Failed(_) | Stop::Budget(_)) {
        entry.info.status = RunStatus::Failed;
    } else if draft.is_empty() {
        entry.info.status = RunStatus::Completed;
    } else {
        entry.info.status = RunStatus::AwaitingReview;
        entry.info.gate = gate.or(image_gate).or_else(|| {
            if stop.early().is_some() || entry.info.work.as_ref().is_some_and(|w| w.may_apply()) {
                return None;
            }
            Some(
                if !same_base {
                    "The canvas changed during this run. Review the proposal against the current design."
                } else if !refreshed.is_empty() {
                    "Fonts changed during this run. Review the updated layout."
                } else if matches!(stop, Stop::EndTurn) {
                    "The agent ended without confirming the changes."
                } else if entry.info.mode == RunMode::Suggest {
                    // A suggestion always needs a person. The receipt shows
                    // outstanding work separately from policy and delete gates.
                    return None;
                } else {
                    "The proposal has unfinished work, unresolved checks or notes for a person."
                }
                .into(),
            )
        });
        entry.info.verification = verification.filter(|_| same_base);
        entry.draft = Some(draft);
    }
    // Apply mode: commit right away (one undoable step on the requester's history) unless gated,
    // or the run stopped early: half-done work waits for a person.
    if writable
        && !history_pending
        && entry.info.status == RunStatus::AwaitingReview
        && entry.info.mode == RunMode::Apply
        && entry.info.work.as_ref().is_some_and(|w| w.may_apply())
        && entry.info.gate.is_none()
        && entry.info.stopped_early.is_none()
    {
        let draft = entry.draft.clone().expect("awaiting review has a draft");
        let label = entry.info.summary.clone().unwrap_or_else(|| format!("AI: {}", entry.info.prompt));
        let requester = entry.info.requested_by;
        let result = match crate::drafts::journal::prepare(&drafts_dir, entry, None, None, true) {
            Ok(review) => {
                accept_draft(
                    doc,
                    &mut st,
                    requester,
                    &draft,
                    Actor::Agent { run_id: run_id.to_string() },
                    label,
                    review,
                )
                .await
            }
            Err(e) => Err(e),
        };
        match result {
            Ok((_, inverse)) => {
                let st = &mut *st;
                let entry = st.runs.get_mut(run_id).unwrap();
                entry.info.status = RunStatus::Applied;
                entry.reverse = inverse;
                entry.undo_guard = Some(crate::runs::undo::fingerprint(&st.doc, &entry.reverse));
                let made = Made::run(&entry.info, false);
                let _ = doc.versions.record(doc, &st.doc, made);
            }
            Err(e) => {
                let entry = st.runs.get_mut(run_id).unwrap();
                entry.info.error = Some(format!("Couldn't apply automatically ({}); review it instead.", e.message));
            }
        }
    }
    let state = &mut *st;
    let entry = state.runs.get_mut(run_id)?;
    if entry.info.status == RunStatus::AwaitingReview {
        if writable {
            crate::drafts::save(&drafts_dir, entry);
        } else {
            crate::drafts::mark_unsaved(entry);
        }
    } else if writable {
        crate::drafts::journal::finish(&drafts_dir, &runs_log, &mut state.unsaved_receipts, entry);
        entry.pending = None;
    } else {
        crate::runs::receipts::defer(entry, &mut state.unsaved_receipts);
    }
    if let Some((ops, base)) = entry.preview() {
        // The final check may have remeasured text since the last streamed edit.
        doc.publish(
            crate::wire::ServerMessage::AiDraft {
                run_id: run_id.to_string(),
                from: Some(ops.len() - refreshed.len()),
                ops: refreshed,
                base: Some(base.clone()),
            }
            .json(),
        );
    }
    announce(sessions, doc, entry);
    if entry.info.status != RunStatus::AwaitingReview {
        clear_draft(doc, run_id);
    }
    let info = entry.info.clone();
    let reply = entry.thread_id.clone().map(|thread| {
        let body = match entry.info.status {
            RunStatus::Failed | RunStatus::Cancelled => {
                format!("I couldn't finish: {}", entry.info.error.as_deref().unwrap_or("the run failed"))
            }
            _ => entry.info.summary.clone().unwrap_or_else(|| "Done.".into()),
        };
        (thread, body)
    });
    entry.release_proposal();
    st.trim_receipts(run_id);
    drop(st);
    sessions.flush_project(&doc.project_id).await;
    if writable && let Some((thread, body)) = reply {
        // The reply links the run, so the thread can show its suggestion (or outcome).
        match comments.ai_reply(&doc.file_id, &thread, &body, Some(run_id)).await {
            Ok(_) => doc.publish(crate::wire::ServerMessage::CommentsChanged { thread_id: thread.to_string() }.json()),
            Err(e) => tracing::error!("could not post the AI reply to thread {thread}: {}", e.message),
        }
    }
    Some(info)
}
