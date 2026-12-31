//! A second design brief is saved with the first run. Claiming it and
//! registering B are one session-file replacement. Only the original,
//! live worker can initiate it automatically. Opening a file never does.
use super::*;
use crate::runs::RunMode;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug)]
pub enum Direction {
    Queue(String),
    Continue { after: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QueuedDirection {
    pub after_run_id: String,
    pub file_id: String,
    pub prompt: String,
    /// Only filled in the session view. Binds the recovery dialog to its inputs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub issue: Option<String>,
}

impl SessionFile {
    pub(super) fn register_direction(
        &mut self,
        request: Option<Direction>,
        file: &str,
        run: &RunInfo,
    ) -> Result<(), CommandError> {
        let unavailable =
            || CommandError::new("direction_expired", "This direction has already started or was removed.");
        match request {
            Some(Direction::Continue { after }) => {
                let next = self.queued_direction.as_ref().ok_or_else(unavailable)?;
                let previous = self.runs.last().filter(|r| r.info.run_id == after).ok_or_else(unavailable)?;
                let parent = &previous.info;
                if parent.session_id.as_ref() != Some(&self.id)
                    || next.after_run_id != after
                    || file != next.file_id
                    || file != previous.file_id
                    || next.prompt != run.prompt
                    || parent.project_id != run.project_id
                    || parent.provider != run.provider
                    || parent.scope != run.scope
                    || parent.images != run.images
                    || parent.effort != run.effort
                    || run.requested_model.as_deref() != Some(pinned_model(parent))
                    || parent.mode != RunMode::Suggest
                    || run.mode != RunMode::Suggest
                {
                    return Err(CommandError::new(
                        "direction_changed",
                        "The saved direction changed. Review it again.",
                    ));
                }
                self.queued_direction = None;
            }
            _ if self.queued_direction.is_some() => {
                return Err(CommandError::new("direction_waiting", "Start or discard the queued direction first."));
            }
            Some(Direction::Queue(prompt)) => {
                self.queued_direction = Some(QueuedDirection {
                    after_run_id: run.run_id.clone(),
                    file_id: file.into(),
                    prompt,
                    issue: None,
                    revision: String::new(),
                });
            }
            None => {}
        }
        Ok(())
    }
}

/// The selector a later turn repeats. A run without one pins the model it reported, for a
/// runtime whose default floats.
pub(crate) fn pinned_model(run: &RunInfo) -> &str {
    run.repeat_model.as_deref().unwrap_or(&run.model)
}

pub(crate) struct Watch {
    sessions: Arc<Sessions>,
    id: RunKey,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.sessions.watching.lock().unwrap().remove(&self.id);
    }
}

impl Sessions {
    pub(crate) fn watch_direction(self: &Arc<Self>, project: &str, run: &str) -> Watch {
        let id = (project.to_owned(), run.to_owned());
        self.watching.lock().unwrap().insert(id.clone());
        Watch { sessions: self.clone(), id }
    }

    pub(super) fn direction_info(&self, project: &str, s: &SessionFile) -> Option<QueuedDirection> {
        let mut next = s.queued_direction.clone()?;
        let parent = s.runs.last().filter(|r| r.info.run_id == next.after_run_id);
        let mut digest = Sha256::new();
        digest.update(next.prompt.as_bytes());
        if let Some(r) = parent {
            let p = &r.info;
            // Only the inputs to a new task matter. Accepting A while
            // reviewing the saved brief does not invalidate the dialog.
            digest.update(
                serde_json::to_vec(&(
                    &s.id,
                    &next.file_id,
                    &p.run_id,
                    &p.project_id,
                    &p.provider,
                    pinned_model(p),
                    &p.effort,
                    &p.scope,
                    &p.images,
                ))
                .expect("serializable run inputs"),
            );
        }
        next.revision = format!("{:x}", digest.finalize());
        let running = parent.is_some_and(|r| r.info.status == RunStatus::Running);
        if next.issue.is_none()
            && !running
            && !self.watching.lock().unwrap().contains(&(project.to_owned(), next.after_run_id.clone()))
        {
            next.issue = Some("Direction B hasn’t started. Review the saved request before continuing.".into());
        }
        Some(next)
    }

    pub(crate) async fn update_direction(
        &self,
        project: &str,
        session: &str,
        after: &str,
        problem: Option<String>,
    ) -> ApiResult<()> {
        let _lock = self.locked(project).await?;
        let mut s = self.load(project, session).await?;
        let next = s
            .queued_direction
            .as_mut()
            .filter(|q| q.after_run_id == after)
            .ok_or_else(|| ApiError::not_found("This direction has already started or was removed."))?;
        if let Some(problem) = problem {
            next.issue = Some(problem);
        } else {
            s.queued_direction = None;
        }
        s.updated_at = now();
        self.save(project, s).await
    }
}
