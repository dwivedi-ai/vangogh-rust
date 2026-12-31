//! Run design suggestions in order. The live task owns permission to start
//! the second brief. Nothing scans a workspace for work to run on startup.
use super::*;
use crate::sessions::{Direction, pinned_model};

impl AiService {
    /// Returns immediately after starting the worker. All open views receive
    /// progress through the original document, even after the sender leaves.
    pub async fn start_run(
        self: &Arc<Self>,
        doc: Arc<OpenDoc>,
        project_id: &str,
        requested_by: u32,
        req: RunRequest,
    ) -> Result<(String, String), CommandError> {
        let worker = self.worker(doc, req.provider.as_deref())?;
        let queued = match &req.direction {
            // Reserve the same slot for B. Reconfiguration cannot slip a
            // different billing source into an already requested pair.
            Some(Direction::Queue(prompt)) => Some((prompt.clone(), worker.clone(), req.personal.clone())),
            _ => None,
        };
        let started = self.start_design(worker, project_id, requested_by, req).await?;
        if let (Some((prompt, worker, personal)), Some(task)) = (queued, started.task) {
            let (id, session) = started.ids.clone();
            let project = project_id.to_owned();
            let watch = self.sessions.watch_direction(&project, &id);
            let ai = self.clone();
            tokio::spawn(async move {
                let _watch = watch;
                let parent = match task.await {
                    Ok(Some(parent))
                        if parent.error.is_none()
                            && parent.stopped_early.is_none()
                            && matches!(parent.status, RunStatus::AwaitingReview | RunStatus::Completed) =>
                    {
                        parent
                    }
                    Ok(_) => return,
                    Err(e) => {
                        tracing::warn!(run = %id, "first direction interrupted: {e}");
                        return;
                    }
                };
                let request = RunRequest { personal, ..RunRequest::next_direction(&parent, prompt) };
                if let Err(e) = ai.start_design(worker, &project, requested_by, request).await
                    && let Err(update) = ai.sessions.update_direction(&project, &session, &id, Some(e.message)).await
                    && update.status != axum::http::StatusCode::NOT_FOUND
                {
                    tracing::warn!(run = %id, "could not save direction status: {update}");
                }
            });
        }
        Ok(started.ids)
    }
}

impl RunRequest {
    pub(crate) fn next_direction(parent: &RunInfo, prompt: String) -> Self {
        Self {
            prompt,
            session_id: parent.session_id.clone(),
            scope: parent.scope.clone(),
            images: parent.images.clone(),
            model: Some(pinned_model(parent).to_owned()),
            provider: parent.provider.clone(),
            effort: parent.effort.clone(),
            mode: Some(RunMode::Suggest),
            direction: Some(Direction::Continue { after: parent.run_id.clone() }),
            ..Self::default()
        }
    }
}
