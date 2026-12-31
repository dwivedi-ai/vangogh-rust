//! Session writes are acknowledged individually. The queue survives a dropped
//! HTTP request, a disconnected disk or a write error. Later states of the same
//! run supersede earlier ones even during a flush.
use super::*;

type Guard = Arc<tokio::sync::OwnedMutexGuard<()>>;

pub(super) struct PendingConversation {
    project: String,
    session: String,
    file: String,
    run: String,
    // A blocking append can outlive the request. A later flush resumes it.
    append: std::sync::Mutex<replay::Append>,
}

impl Sessions {
    /// Queue a run's latest state for its session. Call under the run's document lock, then
    /// [`Sessions::flush_project`] once it is released.
    pub(crate) fn note_run(&self, file_id: &str, entry: &RunEntry) {
        if entry.info.session_id.is_none() {
            return;
        }
        #[cfg(test)]
        std::thread::sleep(*self.note_delay.lock().unwrap());
        let run = SessionRun {
            info: entry.info.clone(),
            file_id: file_id.to_owned(),
            text: response_preview(&entry.text),
            steps: step_summaries(&entry.steps),
        };
        let id = (entry.project_id.clone(), entry.info.run_id.clone());
        self.queued.lock().unwrap().insert(id, Arc::new(run));
    }

    pub(crate) fn note_conversation(&self, file: &str, entry: &RunEntry, messages: Vec<vangogh_ai::messages::Message>) {
        let Some(session) = &entry.info.session_id else { return };
        if messages.is_empty() {
            return;
        }
        let lines = messages
            .into_iter()
            .map(|message| ConversationLine {
                run_id: entry.info.run_id.clone(),
                message,
                count: None,
                images: vec![],
                results: vec![],
            })
            .collect();
        self.conversations.lock().unwrap().push(Arc::new(PendingConversation {
            project: entry.project_id.clone(),
            session: session.clone(),
            file: file.to_owned(),
            run: entry.info.run_id.clone(),
            append: std::sync::Mutex::new(replay::Append::new(lines)),
        }));
    }

    async fn save_conversation(&self, pending: Arc<PendingConversation>, guard: Guard) -> ApiResult<()> {
        self.ws.ensure_project_writable(&pending.project).await?;
        let path = self.conversation_path(&pending.project, &pending.session).await?;
        crate::workspace::blocking(move || -> ApiResult<()> {
            // Cancellation must not allow another writer in until the
            // append records its result for the next pending-write retry.
            let _guard = guard;
            // The metadata file could have been restored or replaced while
            // the provider was working. Only this session's own rows matter.
            let (session, _) = storage::read(path.parent().expect("session directory"), &pending.session)?;
            session.check_project(&pending.project)?;
            session.owned_run_index(&pending.file, &pending.run)?;
            pending.append.lock().unwrap_or_else(|e| e.into_inner()).flush(&path)?;
            Ok(())
        })
        .await
    }

    /// Reads and new runs must not use stale on-disk state after a failed
    /// write. Other projects can continue while a disk is unavailable.
    pub(super) async fn locked(&self, project: &str) -> ApiResult<Guard> {
        let guard = Arc::new(self.locks.get(project).lock_owned().await);
        let mut failure = None;
        let queued: Vec<_> = self
            .queued
            .lock()
            .unwrap()
            .iter()
            .filter(|((owner, _), _)| owner == project)
            .map(|(id, pending)| (id.clone(), pending.clone()))
            .collect();
        for (id, pending) in queued {
            match self.write_run(project, (*pending).clone()).await {
                Ok(()) => {
                    let mut queue = self.queued.lock().unwrap();
                    if queue.get(&id).is_some_and(|p| Arc::ptr_eq(p, &pending)) {
                        queue.remove(&id);
                        if !matches!(pending.info.status, RunStatus::Running | RunStatus::AwaitingReview) {
                            self.live.lock().unwrap().remove(&id);
                        }
                    }
                }
                Err(e) => {
                    failure.get_or_insert(e);
                }
            }
        }
        let conversations: Vec<_> =
            self.conversations.lock().unwrap().iter().filter(|pending| pending.project == project).cloned().collect();
        for pending in conversations {
            match self.save_conversation(pending.clone(), guard.clone()).await {
                Ok(()) => self.conversations.lock().unwrap().retain(|c| !Arc::ptr_eq(c, &pending)),
                Err(e) => {
                    failure.get_or_insert(e);
                }
            }
        }
        match failure {
            Some(e) => Err(ApiError::internal(format!(
                "Session data is still waiting to be saved. Check project storage and retry. {}",
                e.message
            ))),
            None => Ok(guard),
        }
    }

    pub(crate) async fn retry_pending_for(&self, project: &str) -> ApiResult<()> {
        self.locked(project).await.map(drop)
    }

    pub(crate) async fn retry_pending(&self) -> ApiResult<()> {
        let mut projects: HashSet<_> = self.queued.lock().unwrap().keys().map(|(p, _)| p.clone()).collect();
        projects.extend(self.conversations.lock().unwrap().iter().map(|p| p.project.clone()));
        let mut result = Ok(());
        for project in projects {
            result = result.and(self.retry_pending_for(&project).await);
        }
        result
    }

    pub(crate) async fn flush_project(&self, project: &str) {
        if let Err(e) = self.retry_pending_for(project).await {
            tracing::error!("{}", e.message);
        }
    }

    pub async fn flush(&self) {
        if let Err(e) = self.retry_pending().await {
            tracing::error!("{}", e.message);
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn cancelling_the_wait_for_an_append_keeps_the_lock_until_retry_is_idempotent() {
    use vangogh_ai::messages::Message;
    let (_dir, sessions, project) = storage_checks::project().await;
    let info = sessions.begin_run(&project, None, "file", "Task", tests::run).await.unwrap();
    let log = sessions.conversation_path(&project, info.session_id.as_deref().unwrap()).await.unwrap();
    sessions.note_conversation("file", &tests::entry(&info, &project), vec![Message::user_text("once")]);
    let pending = sessions.conversations.lock().unwrap()[0].clone();
    let (started, blocked) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let pin = std::thread::spawn(move || {
        let _held = pending.append.lock().unwrap();
        started.send(()).unwrap();
        let _ = wait.recv();
    });
    blocked.await.unwrap();
    // Poll the writer until its blocking task is pending, then drop the
    // original request before the append can finish.
    tokio::select! {
        biased;
        outcome = sessions.retry_pending_for(&project) => panic!("append should be held: {outcome:?}"),
        () = tokio::task::yield_now() => (),
    }
    assert!(sessions.locks.get(&project).try_lock().is_err());
    release.send(()).unwrap();
    pin.join().unwrap();
    sessions.retry_pending_for(&project).await.unwrap();
    assert!(sessions.conversations.lock().unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(log).unwrap().lines().count(), 1);
}
