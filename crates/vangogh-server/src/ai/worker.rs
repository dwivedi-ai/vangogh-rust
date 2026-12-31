//! One lifecycle for in-process design and code runs. Each worker owns its prepared draft.
use super::*;

enum Job {
    Design,
    Code(CodeJob),
}

struct CodeJob {
    root: PathBuf,
    threads: Vec<String>,
    log_dir: PathBuf,
}

pub(super) struct Started {
    pub(super) ids: (String, String),
    pub(super) task: Option<tokio::task::JoinHandle<Option<RunInfo>>>,
}

#[derive(Clone)]
pub(super) struct Worker {
    _slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    runtime: &'static str,
    provider: Arc<Provider>,
    registry: Arc<Registry>,
    tools: Arc<Toolset>,
    sessions: Arc<Sessions>,
    comments: Arc<Comments>,
    usage: SharedUsage,
    doc: Arc<OpenDoc>,
}

impl AiService {
    pub(super) fn worker(&self, doc: Arc<OpenDoc>, choice: Option<&str>) -> Result<Worker, CommandError> {
        let runtime = self.runtimes.get(choice)?;
        let provider = runtime
            .connection
            .provider
            .clone()
            .ok_or_else(|| CommandError::new("ai_unavailable", "AI is not connected. Check Settings → AI."))?;
        let slot = runtime.workers.clone().try_acquire_owned().map_err(|_| {
            CommandError::new("too_many_runs", "This agent is busy. Wait for a run to finish, or stop one first.")
        })?;
        Ok(Worker {
            _slot: Arc::new(slot),
            runtime: runtime.name,
            provider,
            doc,
            registry: self.registry.clone(),
            tools: self.tools.clone(),
            sessions: self.sessions.clone(),
            comments: self.comments.clone(),
            usage: runtime.usage.clone(),
        })
    }

    pub(super) async fn start_design(
        &self,
        worker: Worker,
        project_id: &str,
        requested_by: u32,
        req: RunRequest,
    ) -> Result<Started, CommandError> {
        let model = req.model.clone().unwrap_or(self.runtimes.get(req.provider.as_deref())?.model.clone());

        let mut run = self.prepare(&worker.doc, project_id, Some(requested_by), model, req).await?;
        self.load_history(&worker, project_id, &mut run, false).await?;
        Ok(self.launch(worker, run, Job::Design).await)
    }

    /// Start a code run (Interact, "Run AI on all comments" or `@ai` on a live comment): the code
    /// agent addresses `threads` by editing the codebase at `root` in place, answering each thread
    /// as it goes. It is an ordinary run of a vanGogh session (transcript, cancel), changes no design,
    /// and keeps its file changes per thread in `code-runs/<runId>.json` for undo.
    pub async fn start_code_run(
        &self,
        doc: Arc<OpenDoc>,
        project_id: &str,
        root: PathBuf,
        threads: Vec<(crate::comments::Thread, Option<String>)>,
        session_id: Option<String>,
        runtime: RuntimeChoice,
    ) -> Result<(String, String), CommandError> {
        let worker = self.worker(doc.clone(), runtime.provider.as_deref())?;
        let log_dir = self
            .ws
            .project_meta_dir(project_id)
            .await
            .map_err(|e| CommandError::new("storage", e.message))?
            .join("code-runs");
        if threads.is_empty() {
            return Err(CommandError::invalid("there are no open comments to work on"));
        }
        let quoted: Vec<(&crate::comments::Thread, Option<String>)> =
            threads.iter().map(|(t, s)| (t, s.clone())).collect();
        let prompt = crate::comments::code_prompt(&quoted);
        let n = threads.len();
        let label = if n == 1 {
            threads[0]
                .0
                .comments
                .first()
                .map(|c| c.body.replace("@ai", "").replace("@AI", "").trim().to_string())
                .unwrap_or_default()
        } else {
            format!("{n} comments")
        };
        let req = RunRequest {
            prompt,
            session_id,
            session_name: Some(format!("Code: {label}")),
            display_prompt: Some(if n == 1 {
                format!("Work on the comment “{label}” in the code")
            } else {
                format!("Work on {n} comments in the code")
            }),
            ..runtime.into()
        };
        let model = req.model.clone().unwrap_or(self.runtimes.get(req.provider.as_deref())?.model.clone());
        let mut run = self.prepare(&doc, project_id, Some(0), model, req).await?;
        run.cfg.project_dir = Some(root.clone());
        // Its pictures belong to the code, not to the design's assets.
        run.cfg.pictures = false;
        self.load_history(&worker, project_id, &mut run, true).await?;
        for (t, _) in &threads {
            if let Err(e) = self.comments.set_session(&doc.file_id, &t.id, &run.session_id).await {
                tracing::warn!("could not link thread {} to session {}: {}", t.id, run.session_id, e.message);
            }
            doc.publish(ServerMessage::CommentsChanged { thread_id: t.id.clone() }.json());
        }
        let ids: Vec<String> = threads.iter().map(|(t, _)| t.id.clone()).collect();

        Ok(self.launch(worker, run, Job::Code(CodeJob { root, threads: ids, log_dir })).await.ids)
    }

    async fn launch(&self, worker: Worker, run: Prepared, job: Job) -> Started {
        let mut task = None;
        let doc = worker.doc.clone();
        let ids = (run.run_id.clone(), run.session_id.clone());
        // Preparation announces the run before history loading. Check for a concurrent stop
        // and register the abort handle under the same lock used by cancel and conclude.
        let mut state = doc.state.lock().await;
        if let Some(entry) = state.runs.get_mut(&run.run_id)
            && entry.info.status == RunStatus::Running
        {
            if self.is_paused() {
                drop(state);
                let _ = self.cancel(&doc, &run.run_id).await;
            } else {
                entry.streamed.code = matches!(&job, Job::Code(_));
                let stream = entry.streamed.clone();
                let handle = tokio::spawn(worker.execute(run, job, stream));
                entry.abort = Some(handle.abort_handle());
                task = Some(handle);
            }
        }
        Started { ids, task }
    }

    async fn load_history(
        &self,
        worker: &Worker,
        project_id: &str,
        run: &mut Prepared,
        code: bool,
    ) -> Result<(), CommandError> {
        // Dedicated research has a self-contained, user-edited plan. Replaying
        // the planning conversation would reintroduce discarded questions.
        if run.cfg.research.is_some() {
            run.cfg.session = None;
            return Ok(());
        }
        if run.cfg.session.is_some() {
            let warning = match run.cfg.can_resume(&worker.provider, &self.tools, code).await {
                Ok(true) => None,
                Ok(false) => Some("The runtime could not resume this local session. Continued from project history."),
                Err(e) => {
                    self.cancel_if(&worker.doc, &run.run_id, &[RunStatus::Running]).await?;
                    return Err(CommandError::new("history", e.to_string()));
                }
            };
            if let Some(warning) = warning {
                run.cfg.session = None;
                let mut state = worker.doc.state.lock().await;
                if let Some(entry) = state.runs.get_mut(&run.run_id)
                    && entry.info.status == RunStatus::Running
                {
                    entry.info.session = None;
                    entry.info.warnings.push(warning.into());
                    announce(&self.sessions, &worker.doc, entry);
                }
            }
        }
        if !worker.provider.keeps_conversations() || run.cfg.session.is_none() {
            match self
                .sessions
                .history_with_outcomes(project_id, &run.session_id, worker.runtime, &run.outcome_contexts)
                .await
            {
                Ok(history) => run.cfg.history = history,
                Err(e) => {
                    // Preparation registered a run. Retire it before reporting
                    // the read error and never send a partial prompt.
                    self.cancel_if(&worker.doc, &run.run_id, &[RunStatus::Running]).await?;
                    return Err(CommandError::new("history", format!("Could not read session history. {}", e.message)));
                }
            }
        }
        Ok(())
    }
}

impl Worker {
    async fn execute(self, run: Prepared, job: Job, stream: crate::runs::Streamed) -> Option<RunInfo> {
        let Self { provider, registry, tools, sessions, comments, usage, doc, .. } = &self;
        let Prepared { run_id, prompt, cfg, mut draft, mut ids, .. } = run;

        let streamed = matches!(job, Job::Design).then_some(&stream);
        let publisher = doc.clone();
        let rid = run_id.clone();
        let mut on_event = |e: RunEvent| {
            let event = match e {
                RunEvent::Steered(text) => AiEvent::Steered { index: stream.steer(&text), text },
                RunEvent::Text(text) => AiEvent::Text { text },
                RunEvent::Thinking => AiEvent::Thinking,
                RunEvent::ToolStarted { name, native } => AiEvent::ToolStarted { name, native },
                RunEvent::ToolFinished { name, native, ok, summary, changed, ops } => {
                    stream.count_step();
                    if name == "track_work" && ok {
                        stream.tracking.store(true, std::sync::atomic::Ordering::Release);
                    }
                    if let Some(action) = &native {
                        stream.note_native(&name, action.clone(), ok, &summary);
                    }
                    if let Some(streamed) = streamed
                        && !ops.is_empty()
                    {
                        publisher.publish(streamed.push(&rid, &ops));
                    }
                    AiEvent::Tool { name, native, ok, summary, changed }
                }
            };
            publisher.publish(ServerMessage::AiEvent { run_id: rid.clone(), event }.json());
        };

        let mut out = match job {
            Job::Code(job) => job.run(&self, &run_id, &prompt, &cfg, &mut on_event).await,
            Job::Design => {
                Agent { provider, registry, tools }.run(&mut draft, &mut ids, &prompt, &cfg, &mut on_event).await
            }
        };
        // Commit the native receipt before releasing the session, while
        // callbacks, cancellation and streamed draft previews are still live.
        if !stream.stop.requested() {
            out.acknowledge(provider).await;
        }
        if !out.usage_windows.is_empty() {
            let windows = out.usage_windows.iter().map(|(w, u)| (w.as_str(), *u));
            *usage.lock().unwrap() = vangogh_ai::controls::usage_windows(windows);
        }
        conclude(sessions, comments, doc, &cfg, out, draft).await
    }
}

impl CodeJob {
    async fn run(
        self,
        worker: &Worker,
        run_id: &str,
        prompt: &str,
        cfg: &RunConfig,
        on_event: &mut (impl FnMut(RunEvent) + Send),
    ) -> vangogh_ai::RunOutcome {
        let Self { root, threads, log_dir } = self;
        let Worker { provider, comments, doc, .. } = worker;
        // Replies go to their threads as the model writes them (the reply links the run).
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, String)>();
        let poster = {
            let (comments, doc, rid) = (comments.clone(), doc.clone(), run_id.to_owned());
            tokio::spawn(async move {
                while let Some((thread, body)) = rx.recv().await {
                    match comments.ai_reply(&doc.file_id, &thread, &body, Some(&rid)).await {
                        Ok(_) => doc.publish(ServerMessage::CommentsChanged { thread_id: thread }.json()),
                        Err(e) => tracing::error!("could not post the code run's reply to {thread}: {}", e.message),
                    }
                }
            })
        };
        let reply_tx = tx.clone();
        let mut on_reply = move |thread: &str, text: &str, files: &[String]| {
            let body = if files.is_empty() {
                text.to_string()
            } else {
                format!("{text}\n\nChanged: {}", files.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", "))
            };
            let _ = reply_tx.send((thread.to_string(), body));
        };
        let mut bench = vangogh_ai::code::Workbench::new(root.clone(), threads.iter().cloned(), &mut on_reply);

        let mut result = vangogh_ai::code::run(provider, &mut bench, prompt, cfg, on_event).await;
        let (edits, replied) = (std::mem::take(&mut bench.edits), std::mem::take(&mut bench.replied));
        drop(bench);
        // Its sender goes with it, so the poster ends once the last reply is posted.
        drop(on_reply);
        // Whatever changed is kept for undo, however the run ended.
        if !edits.is_empty() {
            let log = crate::code_runs::CodeLog {
                file_id: doc.file_id.clone(),
                root: root.to_string_lossy().into_owned(),
                edits,
                undone: vec![],
            };
            let saved = match doc.check_write().await {
                Ok(()) => log.save(&log_dir, run_id),
                Err(_) => Err(std::io::Error::other("the original project is disconnected")),
            };
            if let Err(e) = saved {
                tracing::error!("run {run_id}: could not keep its code changes for undo: {e}");
                result.warnings.push(format!("Code changed on disk, but saving its undo history failed. {e}"));
            }
        }
        // Threads it didn't answer hear why.
        let why = match &result.stop {
            Stop::Budget(w) => format!("I stopped before getting to this one ({w})."),
            Stop::Failed(e) => format!("I couldn't finish: {e}"),
            Stop::Interrupted => "Stopped before replying to this comment.".into(),
            _ => "I didn't get to this one.".to_string(),
        };
        for t in threads.iter().filter(|t| !replied.contains(*t)) {
            result.steps.push(vangogh_ai::Step {
                effect: Default::default(),
                tool: "pending_update".into(),
                ok: false,
                input: serde_json::Value::Null,
                result: String::new(),
                summary: why.clone(),
            });
            let _ = tx.send((t.clone(), why.clone()));
        }
        drop(tx);
        if let Err(e) = poster.await {
            result.warnings.push(format!("Some comment replies may be missing. {e}"));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_editor_closed_during_discovery_cannot_reserve_a_thread() {
        let dir = tempfile::tempdir().unwrap();
        let provider = Arc::new(Provider::new(vangogh_adapters::FakeProvider::default()));
        let app = crate::AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into())
            .await
            .unwrap();
        let project = app.ws.create_project("P", "").await.unwrap();
        let file = app.ws.create_file(&project.id, Some("F")).await.unwrap();
        let doc = app.hub.open(&file.id).await.unwrap();
        let session = app.hub.join(&doc).await.session;
        app.hub.close(&file.id).await.unwrap();
        let req = RunRequest { prompt: "Add a frame".into(), ..Default::default() };
        let error = app.ai.prepare(&doc, &project.id, Some(session), "sonnet".into(), req).await.err().unwrap();
        assert_eq!(error.code, "file_closed");
        assert!(app.sessions.list(&project.id).await.unwrap().is_empty());
        let fake = provider.as_ref().implementation::<vangogh_adapters::FakeProvider>().unwrap();
        assert!(fake.requests.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stop_between_preparation_and_launch_never_sends_a_request() {
        let dir = tempfile::tempdir().unwrap();
        let provider = Arc::new(Provider::new(vangogh_adapters::FakeProvider::default()));
        let app = crate::AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into())
            .await
            .unwrap();
        let project = app.ws.create_project("P", "").await.unwrap();
        let file = app.ws.create_file(&project.id, Some("F")).await.unwrap();
        let doc = app.hub.open(&file.id).await.unwrap();
        let session = app.hub.join(&doc).await.session;
        for pause in [false, true] {
            let request = RunRequest { prompt: "Add a frame".into(), ..Default::default() };
            let run = app.ai.prepare(&doc, &project.id, Some(session), "sonnet".into(), request).await.unwrap();
            if pause {
                app.ai.set_paused(true);
            } else {
                app.ai.cancel(&doc, &run.run_id).await.unwrap();
            }
            let worker = app.ai.worker(doc.clone(), None).unwrap();
            let (id, _) = app.ai.launch(worker, run, Job::Design).await.ids;
            assert_eq!(doc.state.lock().await.runs[&id].info.status, RunStatus::Cancelled);
        }
        let fake = provider.as_ref().implementation::<vangogh_adapters::FakeProvider>().unwrap();
        assert!(fake.requests.lock().unwrap().is_empty());
    }
}
