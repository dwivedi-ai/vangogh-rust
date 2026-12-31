//! AI in the server: runtime setup and run lifecycle on open documents.

use crate::comments::Comments;
use crate::docs::{Committed, OpenDoc, accept_draft};
use crate::model::now;
use crate::runs::{RunEntry, RunInfo, RunMode, RunStatus, RunUsage, StepRecord};
use crate::sessions::Sessions;
use crate::versions::Made;
use crate::wire::{AiEvent, ServerMessage};
use serde::Serialize;
use ts_rs::TS;
use vangogh_ai::{Agent, Provider, RunConfig, RunEvent, Stop, Toolset};
use vangogh_commands::{CommandError, Registry};
use vangogh_doc::{Actor, Draft, IdGen, Op};
use vangogh_schema::NodeId;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

mod billing;
mod completion;
mod directions;
mod installed;
mod provider;
mod review;
mod status;
mod worker;

pub(crate) use completion::conclude;
pub use installed::AdapterConfig;
pub use review::{DecisionKind, Reviewer, destructive_gate};
pub use status::{AiStatus, RuntimeInfo};

/// The same explicit runtime choice follows requests from the composer,
/// project research, comments and Lens. A missing field uses the server default.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeChoice {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl From<RuntimeChoice> for RunRequest {
    fn from(choice: RuntimeChoice) -> Self {
        let RuntimeChoice { provider, model, effort } = choice;
        Self { provider, model, effort, ..Default::default() }
    }
}

/// What a client asks the AI to do (WS `ai.run`).
#[derive(Debug, Clone, Default)]
pub struct RunRequest {
    pub provider: Option<String>,
    pub prompt: String,
    pub personal: Option<vangogh_ai::personal::PersonalDefaults>,
    pub direction: Option<crate::sessions::Direction>,
    /// Layers the run may change; empty = the whole file.
    pub scope: Vec<NodeId>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// vanGogh session to continue; None starts a new session named after the prompt.
    pub session_id: Option<String>,
    /// Comment thread that asked (`@ai`): the AI replies there when the run ends.
    pub thread_id: Option<String>,
    /// Name for a new session (default: derived from the prompt).
    pub session_name: Option<String>,
    /// Skill to follow (`/name`): its instructions and tools apply, and its max scope decides
    /// what the run may change (derived from `scope`, the selection).
    pub skill: Option<String>,
    /// Web clients pin their displayed maximum. Retry sends the previous effective roots
    /// as a selection. Without it, the skill's own default applies.
    pub skill_scope: Option<vangogh_ai::SkillScope>,
    /// Suggest (default) or apply. Apply needs the project's policy to allow it.
    pub mode: Option<RunMode>,
    /// What people see as the request (e.g. the comment that asked) when `prompt` is an
    /// instruction built for the model.
    pub display_prompt: Option<String>,
    /// Images attached to the request (blob hashes from `POST …/blobs`): the model sees them
    /// with its task (P2.2.2). At most [`MAX_IMAGES`].
    pub images: Vec<String>,
    /// A research session's run (plan or research): read-only, notes only ([`crate::research`]).
    /// `session_id` names the session; the skill and mode are the research ones.
    pub research: Option<crate::research::ResearchRun>,
    /// An outside agent's own suggestion it goes on with. [`Prepared`] then leaves the file's run as
    /// it is: the caller puts it back to work together with its worker ([`crate::external`]).
    pub continues: Option<Box<RunInfo>>,
}

/// Most images one request may attach.
pub const MAX_IMAGES: usize = 4;

/// The images a request attaches, read from the blob store and checked.
fn attachments(blobs: &std::path::Path, hashes: &[String]) -> Result<Vec<vangogh_ai::Attachment>, CommandError> {
    if hashes.len() > MAX_IMAGES {
        return Err(CommandError::invalid(format!("attach at most {MAX_IMAGES} images to one request")));
    }
    hashes
        .iter()
        .map(|hash| {
            let data = crate::blobs::read_image(blobs, hash).map_err(|_| {
                CommandError::new(
                    "not_found",
                    "This attachment is missing, damaged or unreadable. Attach the original image again.",
                )
            })?;
            if data.len() > vangogh_ai::Attachment::MAX_BYTES {
                return Err(CommandError::invalid(format!("image {hash} is over 5 MB; attach a smaller one")));
            }
            vangogh_ai::Attachment::from_bytes(data)
                .ok_or_else(|| CommandError::invalid(format!("{hash} isn't a PNG, JPEG, GIF or WebP image")))
        })
        .collect()
}

/// A run created and announced as running ([`AiService::prepare`]), waiting for its worker.
pub(crate) struct Prepared {
    pub run_id: String,
    pub session_id: String,
    /// The task as the model gets it (a skill run without words gets one).
    pub prompt: String,
    pub cfg: RunConfig,
    outcome_contexts: Vec<String>,
    pub draft: Draft,
    pub ids: IdGen,
    pub info: RunInfo,
}

/// The latest usage windows, from the run or a status probe.
type SharedUsage = Arc<std::sync::Mutex<vangogh_ai::controls::UsageWindows>>;

pub struct AiService {
    runtimes: provider::Runtimes,
    pub(crate) tools: Arc<Toolset>,
    pub(crate) registry: Arc<Registry>,
    pub(crate) sessions: Arc<Sessions>,
    pub(crate) comments: Arc<Comments>,
    skills: Arc<crate::skills::SkillsStore>,
    pub(crate) ws: Arc<crate::workspace::Workspace>,
    paused: std::sync::atomic::AtomicBool,

    /// Runs whose work an external agent does (`external.rs`).
    pub(crate) external: crate::external::ExternalRuns,
    /// The server is shutting down: let go of the connections agents hold open.
    pub(crate) stopping: tokio::sync::watch::Sender<bool>,
    /// Effort and output limit of AI runs (`--ai-effort`, `--ai-max-tokens`).
    tuning: std::sync::Mutex<RunTuning>,
}

/// How hard AI runs work. Unset fields keep the defaults: the provider's own effort and
/// [`RunConfig::new`]'s output limit.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunTuning {
    /// `low`, `medium`, `high`, `xhigh` or `max`.
    pub effort: Option<String>,
    /// Output tokens per model turn, thinking included.
    pub max_tokens: Option<u32>,
}

impl AiService {
    pub async fn start(
        config: AdapterConfig,
        registry: Arc<Registry>,
        sessions: Arc<Sessions>,
        comments: Arc<Comments>,
        skills: Arc<crate::skills::SkillsStore>,
        ws: Arc<crate::workspace::Workspace>,
        default_model: String,
    ) -> AiService {
        let tools = Arc::new(Toolset::new(&registry));

        let runtimes = provider::Runtimes::connect(config, default_model);
        let _ = sessions.runtime_policies.set(runtimes.policies());
        AiService {
            runtimes,
            tools,
            registry,
            sessions,
            comments,
            skills,
            ws,
            paused: Default::default(),
            external: Default::default(),
            stopping: Default::default(),
            tuning: Default::default(),
        }
    }

    /// Effort and output limit of the AI runs started from now on.
    pub fn tuning(&self) -> RunTuning {
        self.tuning.lock().unwrap().clone()
    }

    /// Change the effort and output limit of AI runs (`--ai-effort`, `--ai-max-tokens`).
    pub fn set_tuning(&self, tuning: RunTuning) {
        *self.tuning.lock().unwrap() = tuning;
    }

    /// The server is stopping: end the external runs and close the connections their agents hold open,
    /// which would keep it from doing so. They end as when an agent leaves, which is no person's Stop:
    /// the agent may go on later. [`AiService::stop_runs`] ends every other run.
    pub async fn release_agents(&self) {
        self.set_paused(true);
        self.stopping.send_replace(true);
        let left = async {
            while !self.external.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        if tokio::time::timeout(Duration::from_secs(5), left).await.is_err() {
            tracing::warn!("an external run is still busy; stopping it");
        }
    }

    /// "Pause AI" (kill switch): while paused, new runs are refused. Callers cancel running ones.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, std::sync::atomic::Ordering::SeqCst);
    }

    /// Refuse new runs before cancelling the active ones so a concurrent launch is covered.
    pub(crate) async fn pause_workspace(&self, hub: &crate::docs::DocHub, paused: bool) {
        self.set_paused(paused);
        if paused {
            for (doc, run_id) in hub.running_run_ids().await {
                if let Err(e) = self.cancel_if(&doc, &run_id, &[RunStatus::Running]).await {
                    tracing::warn!("could not stop run {run_id}: {}", e.message);
                }
            }
        }
    }

    /// Drain active workers before snapshotting. Pausing prevents late dispatch,
    /// including the race between preparing a run and registering its worker.
    pub async fn stop_runs(&self, hub: &crate::docs::DocHub) -> crate::error::ApiResult<()> {
        self.pause_workspace(hub, true).await;
        let drain = async {
            while !hub.running_run_ids().await.is_empty() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };
        let drained = tokio::time::timeout(Duration::from_secs(10), drain).await.is_ok();
        self.sessions.retry_pending().await?;
        if !drained {
            return Err(crate::error::ApiError::internal(
                "Workers did not drain before shutdown. Interrupted runs will recover on reopen.",
            ));
        }
        Ok(())
    }

    /// Whether research runs can reach the web through the current provider.
    pub fn has_web(&self) -> bool {
        self.has_web_for(None)
    }

    pub(crate) fn has_web_for(&self, provider: Option<&str>) -> bool {
        self.runtimes.get(provider).is_ok_and(|rt| rt.connection.provider.as_ref().is_some_and(|p| p.has_web_tools()))
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Check a run request against the AI pause, the project's AI policy and the skill, then
    /// create the run: it joins its vanGogh session, is announced as running, and gets a draft of
    /// the live document. Shared by the in-app AI and external agents; the caller does the work.
    /// `requested_by: None` (an external agent) gets a session number of its own.
    pub(crate) async fn prepare(
        &self,
        doc: &Arc<OpenDoc>,
        project_id: &str,
        requested_by: Option<u32>,
        model: String,
        req: RunRequest,
    ) -> Result<Prepared, CommandError> {
        if project_id != doc.project_id {
            return Err(CommandError::new("invalid_args", "This file belongs to another project."));
        }
        doc.check_write().await.map_err(|e| CommandError::new(&e.code, e.message))?;
        let runtime = self.runtimes.get(req.provider.as_deref())?;
        if requested_by.is_some() {
            runtime
                .connection
                .supervise_adapter()
                .await
                .map_err(|message| CommandError::new("ai_unavailable", message))?;
        }
        let has_web = runtime.connection.provider.as_ref().is_some_and(|p| p.has_web_tools());
        let pictures = runtime.connection.provider.as_ref().is_some_and(|p| p.capabilities().pictures);
        let RunRequest {
            prompt,
            personal,
            direction,
            mut scope,
            model: _,
            effort,
            provider: _,
            session_id,
            thread_id,
            session_name,
            skill,
            skill_scope,
            mode,
            display_prompt,
            images,
            research,
            continues,
        } = req;
        if self.is_paused() {
            return Err(CommandError::new("ai_paused", "AI is paused. Resume it from the AI menu in the top bar."));
        }
        let policy = self
            .ws
            .project_meta_dir(project_id)
            .await
            .and_then(|dir| crate::policy::AiPolicy::load(&dir))
            .map_err(|e| CommandError::new("policy", e.message))?;
        let skill = match (research, skill.as_deref().map(str::trim).filter(|s| !s.is_empty())) {
            (Some(_), _) => Some(
                self.skills
                    .research_skill(project_id)
                    .await
                    .map_err(|e| CommandError::new("invalid_args", e.message))?,
            ),
            (None, skill) => match skill {
                Some(name) => {
                    Some(self.skills.resolve(project_id, name.trim_start_matches('/')).await.map_err(|e| {
                        CommandError::new(
                            if e.status == axum::http::StatusCode::NOT_FOUND { "not_found" } else { "invalid_args" },
                            e.message,
                        )
                    })?)
                }
                None => None,
            },
        };
        // No mode asked for: the skill's default, which the policy may narrow to Suggest (H1 S15).
        let mode = match (mode, &skill) {
            // A research run changes nothing: there is nothing to apply.
            _ if research.is_some() => RunMode::Suggest,
            (Some(m), _) => m,
            (None, Some(s)) if s.mode == vangogh_ai::skills::SkillMode::Apply && policy.allow_apply => RunMode::Apply,
            (None, _) => RunMode::Suggest,
        };
        if direction.is_some()
            && (mode != RunMode::Suggest
                || skill.is_some()
                || thread_id.is_some()
                || requested_by.is_none()
                || display_prompt.is_some())
        {
            return Err(CommandError::invalid("Two directions require a design suggestion."));
        }
        if let Some(crate::sessions::Direction::Queue(next)) = &direction
            && (next.trim().is_empty() || next.trim() == prompt.trim() || next.len() > 256 * 1024)
        {
            return Err(CommandError::invalid("Provide a distinct second brief of up to 256 KiB."));
        }
        if mode == RunMode::Apply && !policy.allow_apply {
            return Err(CommandError::new(
                "policy",
                "This project's AI policy doesn't allow Apply mode. Switch to Suggest, or change the policy in the project's settings.",
            ));
        }
        if prompt.trim().is_empty() && skill.is_none() {
            return Err(CommandError::invalid("tell the AI what to do"));
        }
        // Only the actual composer text can expand native file or skill
        // mentions. Capture its boundary before adding skills or a handoff.
        let authored =
            display_prompt.is_none() && thread_id.is_none() && research.is_none() && !prompt.trim().is_empty();
        let user_prompt_bytes = if authored { prompt.len() } else { 0 };
        // A skill runs its own task; extra words in the prompt refine it.
        let prompt = match &skill {
            Some(s) if prompt.trim().is_empty() => format!("Run the skill /{} on the selection.", s.name),
            _ => prompt,
        };
        let mut cfg = RunConfig::new(model);
        if let Some(run) = &continues {
            cfg.run_id.clone_from(&run.run_id);
        }
        cfg.user_prompt_bytes = Some(user_prompt_bytes);
        if let Some(defaults) = personal {
            if requested_by.is_none() || research.is_some() || thread_id.is_some() || display_prompt.is_some() {
                return Err(CommandError::invalid("Personal defaults are only available for direct design requests."));
            }
            defaults.validate().map_err(CommandError::invalid)?;
            cfg.personal = Some(defaults);
        }
        cfg.runtime_name = Some(if requested_by.is_some() { runtime.name } else { "external" }.into());
        let binding = self.ws.bind_project(project_id).await.map_err(|e| CommandError::invalid(e.message))?;
        let project = binding.dir.clone();
        let meta = project.join(".vangogh");
        let file_id = doc.file_id.clone();
        let thread = session_id.clone();
        let attached = images.clone();
        cfg.blobs = Some(meta.join("blobs"));
        cfg.blob_reader = Some(crate::blobs::read_image);
        cfg.project_dir = Some(project);
        // Project inventory needs file-wide reads, independent of the run's write selection.
        if policy.read_scope == crate::policy::ReadScope::File {
            cfg.assets = Some(crate::assets::lookup(self.ws.clone(), project_id));
        }
        cfg.web = policy.research_web && has_web;
        cfg.pictures = pictures;
        let tuning = self.tuning();
        if requested_by.is_some() {
            cfg.effort = if matches!(direction, Some(crate::sessions::Direction::Continue { .. })) {
                effort
            } else {
                effort.or(tuning.effort)
            };
        }
        if let Some(n) = tuning.max_tokens {
            cfg.max_tokens = n;
        }
        let mut skill_session_name: Option<String> = None;
        let mut selection_only = match &continues {
            Some(run) => run.grant.is_some_and(|grant| grant.selection_only),
            None => !scope.is_empty(),
        };
        let is_external = requested_by.is_none();
        let (requested_by, snapshot) = {
            let mut st = doc.state.lock().await;
            for id in &scope {
                if st.doc.get(*id).is_none() {
                    return Err(CommandError::not_found(*id));
                }
            }
            if let Some(s) = skill.as_ref().filter(|_| research.is_none()) {
                // A run its agent goes on with keeps the scope its skill gave it.
                if continues.is_none() {
                    let targets = s.write_scope(&st.doc, &scope)?;
                    if skill_scope.is_some_and(|shown| shown != s.scope && (scope.is_empty() || targets != scope)) {
                        return Err(CommandError::new(
                            "skill_changed",
                            "The skill's canvas scope changed. Refresh Skills and review the target before starting again.",
                        ));
                    }
                    selection_only = !targets.is_empty()
                        && (targets == scope || {
                            let selected: std::collections::HashSet<_> = scope.iter().copied().collect();
                            targets.iter().all(|id| selected.contains(id))
                        });
                    scope = targets;
                }
                if !selection_only
                    && (policy.max_scope == crate::policy::MaxScope::Selection
                        || policy.read_scope == crate::policy::ReadScope::Selection)
                {
                    return Err(CommandError::new(
                        "policy",
                        "This skill needs a wider canvas scope. Select its full target or choose a selection-based skill.",
                    ));
                }
            }
            // A new session started by a skill is named after it and what it works on.
            if let (Some(s), None, None) = (&skill, &session_id, &session_name) {
                let target = scope.first().and_then(|id| st.doc.get(*id)).map(|n| n.name.clone());
                skill_session_name = Some(match target {
                    Some(t) => format!("/{} · {t}", s.name),
                    None => format!("/{}", s.name),
                });
            }
            // Keep this revision through preparation and staging. An edit
            // during I/O must not give the run a different readable subtree.
            (requested_by.unwrap_or_else(|| st.allocate_session()), st.doc.clone())
        };
        if scope.is_empty() && policy.max_scope == crate::policy::MaxScope::Selection && research.is_none() {
            return Err(CommandError::new(
                "policy",
                "This project's AI policy only lets the AI change layers you give it. Select or attach layers first.",
            ));
        }
        cfg.read_roots = match policy.read_scope {
            crate::policy::ReadScope::File => None,
            _ if research.is_some() => {
                return Err(CommandError::new(
                    "policy",
                    "This project's AI policy only lets the AI see the layers you give it, and research reads the whole file.",
                ));
            }
            narrower => {
                if scope.is_empty() {
                    return Err(CommandError::new(
                        "policy",
                        "This project's AI policy only lets the AI see the layers you give it (or their pages). Select or attach layers first.",
                    ));
                }
                narrower.roots(&snapshot, &scope)
            }
        };
        cfg.write_scope = scope.clone();
        // Resolve all design evidence from one snapshot, after skill expansion
        // and read policy, outside the document lock.
        let open = doc.clone();
        let roots = cfg.read_roots.clone();
        let selected = scope.clone();
        let design = research.is_none();
        let task = prompt.clone();
        let personal = cfg.personal.clone();
        let working_runtime = (design && !is_external).then_some(runtime.name);
        let (initial, working, mut reader, base);
        (initial, working, reader, cfg.images, cfg.design_system, base) = tokio::task::spawn_blocking(move || {
            let images = attachments(&meta.join("blobs"), &attached)?;
            let guidance = crate::guidance::context(
                &meta,
                &file_id,
                thread.as_deref(),
                &selected,
                Some(&snapshot),
                roots.as_deref(),
                &task,
            )
            .unwrap_or_else(|e| {
                tracing::warn!("no project guidance for this run: {}", e.message);
                crate::guidance::Initial {
                    excerpt: Some(
                        "<request-context>Project guidance is unreadable. Leave it untouched.</request-context>".into(),
                    ),
                    revision: crate::model::new_id(),
                    earlier: vec![],
                    brief_revision: String::new(),
                }
            });
            let access = crate::guidance::Reader::access(&file_id, policy.read_scope, roots.as_deref(), &snapshot);
            let note_scope = crate::guidance::Reader::note_scope(&access, personal.as_ref());
            let working = working_runtime.zip(thread.as_deref()).and_then(|(runtime, sid)| {
                vangogh_ai::research::WorkingNote::context(&meta, sid, runtime, Some(&note_scope))
            });
            let reader = crate::guidance::Reader {
                open,
                binding,
                base: snapshot.version(),
                roots: roots.clone(),
                selected,
                thread: thread.unwrap_or_default(),
                grant: policy.read_scope,
                revision: guidance.revision,
                earlier: guidance.earlier,
                brief_revision: guidance.brief_revision,
                access,
                note_scope,
                changed: Default::default(),
            };
            let system = if design { vangogh_ai::ds::digest(&snapshot, roots.as_deref()) } else { None };
            Ok::<_, CommandError>((guidance.excerpt, working, reader, images, system, snapshot))
        })
        .await
        .map_err(|e| CommandError::new("storage_error", e.to_string()))??;
        cfg.skill = skill.clone();
        // Skills that join design runs by themselves (design-sense), with the project's rule settings.
        let available = self.skills.loaded(project_id).await.unwrap_or_else(|e| {
            tracing::warn!("no loaded skills for this run: {}", e.message);
            vec![]
        });
        if research.is_none() {
            cfg.loaded = vangogh_ai::skills::autoload(&available, skill.as_ref());
        }
        if let Ok(dir) = self.ws.project_meta_dir(project_id).await {
            cfg.lint = crate::lint::load_or_default(&dir);
            // Also silences the lint hints of rules the project turned off (`run_lint`, checks).
            cfg.rules = crate::design_sense::load(&dir);
            let notes_dir = crate::research::notes_dir(&dir);
            if !is_external {
                cfg.library = Some(
                    vangogh_ai::research::Library::for_run(
                        notes_dir.clone(),
                        doc.file_id.clone(),
                        scope.clone(),
                        now().chars().take(10).collect(),
                    )
                    .await,
                );
            }
            if let Some(run) = research {
                let session = session_id.as_deref().unwrap_or_default();
                let record = vangogh_ai::research::ResearchSession::try_load(&notes_dir, session)
                    .map_err(|e| CommandError::new("storage_error", e.to_string()))?
                    .ok_or_else(|| CommandError::new("not_found", "a research run needs its research session"))?;
                let (phase, budget) =
                    match run {
                        crate::research::ResearchRun::Plan => {
                            (vangogh_ai::research::Phase::Plan, vangogh_ai::research::ResearchBudget::planning())
                        }
                        crate::research::ResearchRun::Research => (
                            vangogh_ai::research::Phase::Research,
                            record.plan.as_ref().map(|p| p.budget).ok_or_else(|| {
                                CommandError::invalid("this research session has no plan to start yet")
                            })?,
                        ),
                    };
                cfg.research = Some(vangogh_ai::research::Research {
                    phase,
                    project_dir: self.ws.project_folder(project_id).await.ok(),
                    notes_dir,
                    session_id: session.to_string(),
                    today: now().chars().take(10).collect(),
                    web: policy.research_web && has_web,
                    budget,
                });
            }
        } else if research.is_some() {
            return Err(CommandError::new("not_found", "research needs a project"));
        }
        // Open comments on the scope (or the whole file) go into the context, quoted as data.
        // A thread run already quotes its own thread in the prompt.
        if thread_id.is_none()
            && let Ok(threads) = self.comments.list(&doc.file_id).await
        {
            let in_scope =
                |id: NodeId| scope.is_empty() || scope.iter().any(|s| *s == id || base.ancestors(id).any(|a| a == *s));
            cfg.comments = threads
                .iter()
                .filter(|t| !t.resolved)
                .filter_map(|t| {
                    let layer = t.anchor.node_id.filter(|id| base.get(*id).is_some());
                    if !scope.is_empty() && !layer.is_some_and(in_scope) {
                        return None;
                    }
                    let first = t.comments.first()?;
                    let author = match &first.author {
                        crate::comments::Author::User { name } => name.clone(),
                        crate::comments::Author::Ai => "AI".into(),
                    };
                    Some(vangogh_ai::context::CommentNote {
                        author,
                        body: first.body.chars().take(500).collect(),
                        layer: layer.map(|id| (id, base.get(id).map(|n| n.name.clone()).unwrap_or_default())),
                        live: t.anchor.live.as_ref().map(|l| l.describe()),
                    })
                })
                .collect();
        }
        let (context_revision, outcome_contexts) = reader.replay_keys(&cfg, working.as_deref());
        cfg.guidance = match (working, initial) {
            (Some(note), Some(project)) => Some(format!("{note}\n\n{project}")),
            (note, project) => note.or(project),
        };
        let run_id = cfg.run_id.clone();
        // A move can win during discovery. Do not reserve the thread in
        // that case. Once admitted, retire only after the run is visible.
        let registration = doc.lifecycle.read().await;
        if let Some(error) = doc.refuses() {
            return Err(error);
        }
        let describe = |sid: &str| RunInfo {
            provider: Some(if is_external { "external" } else { runtime.name }.into()),
            project_id: Some(project_id.into()),
            input_revision: None,
            access_revision: Some(reader.note_scope.clone()),
            grant: Some(crate::policy::RunGrant {
                read_scope: policy.read_scope,
                selection_only,
                confirm_from: policy.confirm_deletes_from,
            }),
            context_revision: Some(context_revision),
            images,
            run_id: run_id.clone(),
            prompt: display_prompt.clone().unwrap_or_else(|| prompt.clone()),
            steering: vec![],
            skill: skill.as_ref().map(|s| s.name.clone()),
            mode,
            gate: None,
            scope,
            requested_by,
            status: RunStatus::Running,
            summary: None,
            error: None,
            stopped_early: None,
            work: None,
            session_id: Some(sid.to_string()),
            session: None,
            model: cfg.model.clone(),
            requested_model: Some(cfg.model.clone()),
            repeat_model: runtime.connection.provider.as_ref().and_then(|p| {
                (!(p.capabilities().pin_resolved && p.default_model() == cfg.model)).then(|| cfg.model.clone())
            }),
            effort: cfg.effort.clone(),
            warnings: vec![],
            verification: None,
            usage: RunUsage::default(),
            step_count: 0,
            created_at: now(),
            finished_at: None,
        };
        let (mut info, handoff, reservation) = match &continues {
            Some(run) => {
                let info = run.carried_on(describe(session_id.as_deref().unwrap_or_default()));
                let open = self.sessions.open_work(project_id, &doc.file_id, &info).await?;
                (info, open, None)
            }
            None => {
                let name = session_name.as_deref().or(skill_session_name.as_deref()).unwrap_or(&prompt);
                let (info, handoff, reservation) = self
                    .sessions
                    .begin_direction(project_id, session_id.as_deref(), &doc.file_id, name, direction, describe)
                    .await?;
                (info, handoff, Some(reservation))
            }
        };
        let prompt = match handoff {
            Some(h) => crate::handoff::continued_task(&h, &prompt),
            None => prompt,
        };
        cfg.session = info.session.clone();
        if let Some(lib) = &mut cfg.library {
            lib.thread = info.session_id.clone().unwrap_or_default();
            lib.note_scope = Some(reader.note_scope.clone());
        }
        let session_id = info.session_id.clone().unwrap_or_default();
        reader.thread.clone_from(&session_id);
        cfg.project_context = Some(Arc::new(reader));
        let (draft, ids) = {
            let mut st = doc.state.lock().await;
            // A conflicting write can still invalidate a document during I/O.
            if let Some(error) = doc.refuses() {
                return Err(error);
            }
            // Settings changes signal registered runs under this lock. A
            // change during preparation must also invalidate the initial context.
            let current =
                crate::policy::AiPolicy::load(&st.meta_dir).map_err(|e| CommandError::new("policy", e.message))?;
            if current.read_scope != policy.read_scope {
                return Err(CommandError::new("policy", crate::policy::READ_CHANGED));
            }
            let ai_session = st.allocate_session();
            info.input_revision = Some(base.version());
            // Never fetch a cold history payload or replay a mutation to seed a new view.
            // Suggestions, undos and another runtime's private trail are excluded.
            if cfg.write_scope.is_empty()
                && let Some(previous) = st.runs.values().rev().find(|r| {
                    r.info.session_id == info.session_id
                        && r.info.provider == info.provider
                        && r.info.status == RunStatus::Applied
                        && r.project_id == project_id
                })
            {
                let linked =
                    previous.info.work.iter().flat_map(|work| &work.commitments).flat_map(|c| &c.targets).copied();
                cfg.recent_targets = linked
                    .chain(previous.reverse.iter().map(|op| op.target()))
                    .take(64)
                    .filter(|&id| base.get(id).is_some() && cfg.can_read(&base, id))
                    .collect();
            }
            let draft = Draft::tracked(&base);
            let ids = IdGen::for_session(ai_session, &base);
            let Some(reservation) = reservation else {
                return Ok(Prepared { run_id, session_id, prompt, cfg, outcome_contexts, draft, ids, info });
            };
            let entry = RunEntry {
                info: info.clone(),
                draft: None,
                pending: None,
                carried: None,
                streamed: Default::default(),
                steps: vec![],
                text: String::new(),
                project_id: project_id.to_string(),
                thread_id: thread_id.clone(),
                abort: None,
                accepted_some: false,
                decisions: vec![],
                context: String::new(),
                reverse: vec![],
                undo_guard: None,
                requests: vec![],
            };
            cfg.stop = entry.streamed.stop.clone();
            announce(&self.sessions, doc, &entry);
            st.runs.insert(run_id.clone(), entry);
            reservation.registered();
            (draft, ids)
        };
        drop(registration);
        if let Some(t) = &thread_id
            && let Err(e) = self.comments.set_session(&doc.file_id, t, &session_id).await
        {
            tracing::warn!("could not link thread {t} to session {session_id}: {}", e.message);
        }
        Ok(Prepared { run_id, session_id, prompt, cfg, outcome_contexts, draft, ids, info })
    }

    /// The handoff card's start for continuing session `id` in a new one (S4.3): a local or AI summary
    /// of its record and the facts vanGogh recorded; facts only (with the reason) when the AI is off or
    /// the request fails.
    pub async fn session_handoff(
        &self,
        project_id: &str,
        id: &str,
    ) -> crate::error::ApiResult<crate::handoff::SessionHandoff> {
        let detail = self.sessions.detail(project_id, id).await?;
        let mut names = std::collections::HashMap::new();
        for r in &detail.runs {
            if !names.contains_key(&r.file_id) {
                let name = self.ws.file_meta(&r.file_id).await.ok().map(|m| m.name);
                names.insert(r.file_id.clone(), name);
            }
        }
        let facts = crate::handoff::facts(id, &detail.runs, |f| names.get(f).cloned().flatten());
        // Never redirect a private summary to today's default after a switch.
        let last = detail.runs.iter().rev().find(|r| r.info.session_id.as_deref() == Some(id) && !r.info.is_external());
        let target = last.and_then(|run| {
            let name = run.info.provider.as_deref()?;
            let rt = self.runtimes.get(Some(name)).ok()?;
            Some((name, rt.connection.provider.as_ref()?, &run.info.model))
        });
        let (summary, error) = match target {
            None => {
                (None, Some("The original runtime is unavailable or unknown. Only recorded facts are included.".into()))
            }
            Some((name, p, model)) => {
                // A handoff has no selection grant. The person may still review
                // recorded facts locally and choose what to carry forward.
                let file_access = self
                    .ws
                    .project_meta_dir(project_id)
                    .await
                    .and_then(|dir| crate::policy::AiPolicy::load(&dir))
                    .is_ok_and(|policy| policy.read_scope == crate::policy::ReadScope::File);
                if let Some(summary) = crate::handoff::local_summary(p, id, &detail.runs, file_access) {
                    return Ok(crate::handoff::SessionHandoff { summary: Some(summary), facts, error: None });
                }
                let same: Vec<_> = detail
                    .runs
                    .iter()
                    .filter(|r| {
                        r.info.provider.as_deref() == Some(name) && r.info.project_id.as_deref() == Some(project_id)
                    })
                    .cloned()
                    .collect();
                let record = crate::handoff::transcript(id, &same);
                match crate::handoff::summarize(p, model, &record, crate::handoff::SUMMARY_TIMEOUT).await {
                    Ok(s) => (Some(s), None),
                    Err(e) => (
                        None,
                        Some(format!(
                            "Couldn't get the AI's summary ({e}), so only the facts vanGogh recorded are here."
                        )),
                    ),
                }
            }
        };
        Ok(crate::handoff::SessionHandoff { summary, facts, error })
    }
}
/// Tell the file's clients a run's new state, after queueing it for its session: a client that
/// re-reads the session on the announcement must find that state there (session reads write the
/// queue first). Call under the document lock; [`Sessions::flush`] once it is released.
pub(crate) fn announce(sessions: &Sessions, doc: &OpenDoc, entry: &RunEntry) {
    sessions.note_run(&doc.file_id, entry);
    doc.publish(entry.wire());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn note_tools_do_not_read_or_write_a_replacement_project_during_a_turn() {
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let note = json!({"title":"Voice", "question":"Which label?",
            "answer":"Keep it simple.", "confidence":"moderate",
            "findings":[{"finding":"Simple words","grade":"J","source":"Hypothesis","soWhat":"Edit the title"}]});
        let calls = [
            ("save_research_note", note),
            ("save_working_note", json!({"text":"Private notes"})),
            ("list_research_notes", json!({})),
        ];
        let turn = vangogh_ai::messages::Turn {
            content: calls
                .iter()
                .map(|(name, input)| json!({"type":"tool_use","id":name,"name":name,"input":input}))
                .collect(),
            kind: vangogh_ai::messages::TurnKind::Tools,
            ..Default::default()
        };
        let provider = Arc::new(Provider::new(vangogh_adapters::FakeProvider::stateless(vec![turn])));
        let app = crate::AppState::open_with_ai(tmp.path(), AdapterConfig::Provider(provider.clone()), "test".into())
            .await
            .unwrap();
        let p = app.ws.create_project("Editorial", "").await.unwrap();
        let f = app.ws.create_file(&p.id, None).await.unwrap();
        let other = app.ws.create_project("Other", "").await.unwrap();
        let current = app.ws.project_folder(&p.id).await.unwrap();
        let second = app.ws.project_folder(&other.id).await.unwrap();
        let doc = app.hub.open(&f.id).await.unwrap();
        let request = RunRequest { prompt: "Review writing".into(), ..Default::default() };
        let mut run = app.ai.prepare(&doc, &p.id, Some(1), "test".into(), request).await.unwrap();
        let runner = Agent { provider: &provider, registry: &app.ai.registry, tools: &app.ai.tools };
        let mut replaced = false;
        let out = runner
            .run(&mut run.draft, &mut run.ids, &run.prompt, &run.cfg, &mut |event| {
                if !replaced && matches!(event, RunEvent::ToolStarted { .. }) {
                    std::fs::rename(&current, tmp.path().join("Previous")).unwrap();
                    std::fs::rename(&second, &current).unwrap();
                    replaced = true;
                }
            })
            .await;
        assert!(replaced);
        assert_eq!(out.steps.len(), calls.len());
        for step in out.steps {
            assert!(!step.ok && step.result.contains("policy"), "{step:?}");
        }
        assert_eq!(
            provider.implementation::<vangogh_adapters::FakeProvider>().unwrap().requests.lock().unwrap().len(),
            1
        );
        assert!(!current.join(".vangogh/research").exists());
    }

    /// How far along a run is: a later state never goes back to an earlier stage.
    fn stage(s: RunStatus) -> u8 {
        match s {
            RunStatus::Running => 0,
            RunStatus::AwaitingReview => 1,
            RunStatus::Completed
            | RunStatus::Applied
            | RunStatus::Rejected
            | RunStatus::Failed
            | RunStatus::Cancelled => 2,
            RunStatus::Reverted => 3,
        }
    }

    /// A client re-reads its session when a run's state is announced (`ai.run`): that read must
    /// never see an *older* state than it was told about, however long noting the run for its
    /// session takes (it may see a newer one: the run can finish before the read).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_session_read_on_a_runs_announcement_sees_that_state() {
        use crate::docs::DocEvent;
        let dir = tempfile::tempdir().unwrap();
        let finish = vangogh_ai::messages::Turn {
            content: vec![
                serde_json::json!({"type":"tool_use","id":"t1","name":"finish","input":{"summary":"Looked."}}),
            ],
            kind: vangogh_ai::messages::TurnKind::Tools,
            ..Default::default()
        };
        let provider = Arc::new(vangogh_ai::Provider::new(vangogh_adapters::FakeProvider::new(vec![finish])));
        let state = crate::AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into())
            .await
            .unwrap();
        let p = state.ws.create_project("P", "").await.unwrap();
        let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
        let doc = state.hub.open(&f.id).await.unwrap();
        let mut events = state.hub.join(&doc).await.events;
        *state.sessions.note_delay.lock().unwrap() = Duration::from_millis(400);
        let req = RunRequest { prompt: "Look".into(), ..Default::default() };
        let (run_id, session_id) = state.ai.start_run(doc.clone(), &p.id, 1, req).await.unwrap();
        let mut seen = vec![];
        while seen.last().is_none_or(|s| *s == RunStatus::Running) {
            let event = tokio::time::timeout(Duration::from_secs(60), events.recv()).await.unwrap().unwrap();
            let DocEvent::Message(m) = &*event else { continue };
            if m["type"] != "ai.run" || m["run"]["runId"] != run_id.as_str() {
                continue;
            }
            let announced: RunStatus = serde_json::from_value(m["run"]["status"].clone()).unwrap();
            if announced == RunStatus::Completed {
                // A clean stop immediately after this event must retain the
                // conversation even without a session read triggering a flush.
                let path = dir.path().join(format!("P/.vangogh/sessions/{session_id}.messages.jsonl"));
                let log = std::fs::read_to_string(path).unwrap();
                assert!(log.contains(&run_id) && log.contains("Look"));
                assert!(log.lines().all(|s| serde_json::from_str::<serde_json::Value>(s).is_ok()));
            }
            // What a client does on the announcement: re-read the session.
            let detail = state.sessions.detail(&p.id, &session_id).await.unwrap();
            let read = detail.runs[0].info.status;
            assert!(
                stage(read) >= stage(announced),
                "the session read after `ai.run` {announced:?} is stale: {read:?}"
            );
            seen.push(announced);
        }
        assert_eq!(seen.last(), Some(&RunStatus::Completed));
    }
}
