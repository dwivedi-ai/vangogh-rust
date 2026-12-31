//! An outside agent goes on with its own suggestion that still waits for review: the same run, with
//! everything it staged, so a person gets one suggestion however many sessions the work took.
use super::*;
use crate::docs::DocState;
use crate::policy::READ_CHANGED;
use crate::runs::{Carried, STOPPED_BY_PERSON, Streamed};
use std::sync::Arc;
use vangogh_ai::agent::StopSignal;
use vangogh_commands::CommandError;

impl RunEntry {
    /// Whether the agent known as `model` may go on with this run. A person's decision on it, or
    /// their Stop, is final.
    pub(crate) fn may_carry_on(&self, model: &str) -> Result<(), CommandError> {
        let refuse = |why: &str| Err(CommandError::new("policy", format!("{why}. Start a new run instead.")));
        match &self.info {
            run if run.model != model => refuse("Another agent made this suggestion"),
            run if run.status != RunStatus::AwaitingReview => {
                let status = crate::external::status_name(run.status);
                Err(CommandError::new("invalid_state", format!("this run is {status}, not waiting for review")))
            }
            _ if self.accepted_some || !self.decisions.is_empty() => {
                refuse("Part of this suggestion was already reviewed")
            }
            run if run.stopped_early.as_deref() == Some(STOPPED_BY_PERSON) => refuse("A person stopped this run"),
            run if run.grant.is_none() => Err(CommandError::new("policy", READ_CHANGED)),
            _ => Ok(()),
        }
    }

    /// The suggestion as a draft to stage more on. Only while it still fits the design: then what it
    /// was based on can be recorded again from `live`, and a person's later edit still conflicts.
    pub(crate) fn reopened(&self, live: &Doc) -> Result<Draft, CommandError> {
        let changed = |e: String| {
            let why = format!("The design changed under this suggestion ({e}). A person reviews it first.");
            CommandError::new("conflict", why)
        };
        let review = self.review_draft(live)?;
        review.check_inputs(live, review.input_ops()).map_err(|e| changed(e.message))?;
        let actor = Actor::Agent { run_id: self.info.run_id.clone() };
        let draft = Draft::resumed(live, review.dependencies());
        restore_ops(draft, review.input_ops().to_vec(), Some(review.batch_lengths()), actor).map_err(changed)
    }
}

impl DocState {
    /// Put the run back to work as `info`; `stop` ends its new stint. Its saved copy stays on disk
    /// until the run ends, so a crash in between loses only what was added since.
    pub(crate) fn carry_on(&mut self, info: RunInfo, stop: Arc<StopSignal>) -> Result<Draft, CommandError> {
        self.prepare_review(&info.run_id)?;
        let gone = || CommandError::new("not_found", "no such run");
        let entry = self.runs.get_mut(&info.run_id).ok_or_else(gone)?;
        entry.may_carry_on(&info.model)?;
        if entry.info.step_count != info.step_count {
            return Err(CommandError::new("conflict", "another session just went on with this run; try again"));
        }
        if entry.info.grant.and_then(|grant| grant.current(&self.meta_dir)).is_none() {
            return Err(CommandError::new("policy", READ_CHANGED));
        }
        let draft = entry.reopened(&self.doc)?;
        // Parked, not dropped: the copy is replaced when this stint ends, or removed if its agent
        // cancels it. As `pending` it would stand in for what the run is staging now.
        let saved = entry.pending.take().map(|mut saved| {
            saved.data = None;
            saved
        });
        let refused = entry.info.work.take().map(|work| work.refused).unwrap_or_default();
        entry.carried = Some(Carried { saved, refused });
        entry.streamed = Streamed::resumed(stop, &info.steering);
        (entry.info, entry.draft) = (info, None);
        Ok(draft)
    }
}
