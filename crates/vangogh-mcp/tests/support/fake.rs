//! An in-memory [`Backend`] for tests: one design file, scripted run behavior, and a record of
//! every request. It does not execute commands (the end-to-end tests run the real server).

use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use vangogh_commands::{CommandInfo, Registry};
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_mcp::backend::{
    AiPolicy, Backend, BackendError, BackendResult, CallResult, CallsResult, Decision, Export, FileMeta, Project,
    RunInfo, RunMode, RunStarted, RunStatus, StartRun, ToolCall,
};
use vangogh_schema::{Document, NodeId};

/// Ids of the fixture's layers.
#[derive(Debug, Clone, Copy)]
pub struct Fixture {
    pub page: NodeId,
    /// Screen "Login" with a text "Welcome".
    pub login: NodeId,
    pub welcome: NodeId,
    /// Screen "Home".
    pub home: NodeId,
}

/// A page with two phone screens: "Login" (with a text) and "Home".
pub fn fixture_document() -> (Document, Fixture) {
    let registry = Registry::standard();
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let mut exec = |doc: &mut Doc, name: &str, args: Value| {
        let (applied, _) = registry
            .exec(doc, &mut ids, Actor::User { id: "test".into() }, name, args)
            .unwrap_or_else(|e| panic!("{name}: {}", e.message));
        applied.changes.created[0]
    };
    let login = exec(&mut doc, "frame.create", json!({ "device": "phone", "name": "Login" }));
    let welcome = exec(&mut doc, "text.create", json!({ "parent": login.to_string(), "characters": "Welcome" }));
    let home = exec(&mut doc, "frame.create", json!({ "device": "phone", "name": "Home", "x": 500 }));
    (doc.into_document(), Fixture { page, login, welcome, home })
}

#[derive(Debug, Default)]
pub struct FakeState {
    pub files: Vec<FileMeta>,
    pub documents: HashMap<String, Document>,
    pub policies: HashMap<String, AiPolicy>,
    /// `false`: the server is unreachable (every request fails).
    pub reachable: bool,
    pub runs: HashMap<String, (String, RunInfo)>,
    pub started: Vec<(String, StartRun)>,
    pub calls: Vec<(String, ToolCall)>,
    pub finished: Vec<(String, String)>,
    pub reviews: Vec<(String, Decision, Option<Value>)>,
    pub projects: Vec<Project>,
    pub exported: Vec<(String, Export)>,
    /// A person stops a run after this many calls, keeping what it staged.
    pub stopped_after: Option<usize>,
    /// The destructive-change gate the next finished run gets.
    pub gate: Option<String>,
    next_run: usize,
}

/// A run's connection: closing it tells the server its agent is gone.
pub struct FakeLink {
    run: String,
    closed: Arc<Mutex<Vec<String>>>,
}

impl Drop for FakeLink {
    fn drop(&mut self) {
        self.closed.lock().unwrap().push(std::mem::take(&mut self.run));
    }
}

pub struct FakeBackend {
    pub state: Mutex<FakeState>,
    /// The runs whose connection closed.
    pub closed: Arc<Mutex<Vec<String>>>,
    commands: Vec<CommandInfo>,
}

impl FakeBackend {
    /// One project "P1" with one file "F1" ([`fixture_document`]).
    pub fn new() -> (FakeBackend, Fixture) {
        let (document, fixture) = fixture_document();
        let mut state = FakeState { reachable: true, ..Default::default() };
        state.files = vec![
            FileMeta {
                id: "F1".into(),
                project_id: "P1".into(),
                project_name: "Project".into(),
                name: "Home".into(),
                page_count: 1,
                screen_count: 2,
                updated_at: "2026-10-08T00:00:00Z".into(),
            },
            FileMeta {
                id: "F2".into(),
                project_id: "P2".into(),
                project_name: "Other".into(),
                name: "Elsewhere".into(),
                page_count: 1,
                screen_count: 2,
                updated_at: "2026-10-07T00:00:00Z".into(),
            },
        ];
        state.projects = vec![project("P1", "Project"), project("P2", "Other")];
        state.documents.insert("F1".into(), document.clone());
        state.documents.insert("F2".into(), document);
        let commands = Registry::standard().list();
        (FakeBackend { state: Mutex::new(state), closed: Default::default(), commands }, fixture)
    }

    pub fn set_policy(&self, project: &str, policy: AiPolicy) {
        self.state.lock().unwrap().policies.insert(project.into(), policy);
    }

    pub fn set_reachable(&self, reachable: bool) {
        self.state.lock().unwrap().reachable = reachable;
    }

    fn check(&self) -> BackendResult<std::sync::MutexGuard<'_, FakeState>> {
        let st = self.state.lock().unwrap();
        if !st.reachable {
            return Err(BackendError::new("unreachable", "vanGogh isn't reachable at fake://vangogh"));
        }
        Ok(st)
    }
}

fn project(id: &str, name: &str) -> Project {
    Project { id: id.into(), name: name.into() }
}

fn run_mut<'a>(st: &'a mut FakeState, file_id: &str, run_id: &str) -> BackendResult<&'a mut RunInfo> {
    match st.runs.get_mut(run_id) {
        Some((f, info)) if f == file_id => Ok(info),
        _ => Err(BackendError::new("not_found", format!("no run {run_id} in this file"))),
    }
}

impl Backend for FakeBackend {
    fn describe(&self) -> String {
        "fake://vangogh".into()
    }

    async fn files(&self) -> BackendResult<Vec<FileMeta>> {
        Ok(self.check()?.files.clone())
    }

    async fn projects(&self) -> BackendResult<Vec<Project>> {
        Ok(self.check()?.projects.clone())
    }

    async fn create_project(&self, name: &str) -> BackendResult<Project> {
        let mut st = self.check()?;
        let made = project(&format!("P{}", st.projects.len() + 1), name);
        st.projects.push(made.clone());
        Ok(made)
    }

    async fn create_file(&self, project_id: &str, name: &str) -> BackendResult<FileMeta> {
        let mut st = self.check()?;
        let project = st.projects.iter().find(|p| p.id == project_id).cloned();
        let project = project.ok_or_else(|| BackendError::new("not_found", "no such project"))?;
        let file = FileMeta {
            id: format!("F{}", st.files.len() + 1),
            project_id: project.id,
            project_name: project.name,
            name: name.into(),
            page_count: 1,
            ..Default::default()
        };
        st.documents.insert(file.id.clone(), Doc::new_with_page("Page 1").into_document());
        st.files.push(file.clone());
        Ok(file)
    }

    async fn export(&self, file_id: &str, export: &Export) -> BackendResult<Vec<u8>> {
        self.check()?.exported.push((file_id.into(), export.clone()));
        Ok(format!("{:?}", export.format).into_bytes())
    }

    async fn waiting_runs(&self, file_id: &str, agent: &str) -> BackendResult<Vec<RunInfo>> {
        let st = self.check()?;
        let model = format!("external:{agent}");
        let mine = st.runs.values().filter(|(file, run)| file == file_id && run.model == model);
        Ok(mine.filter(|(_, run)| run.status == RunStatus::AwaitingReview).map(|(_, run)| run.clone()).collect())
    }

    async fn document(&self, file_id: &str) -> BackendResult<Document> {
        self.check()?.documents.get(file_id).cloned().ok_or_else(|| BackendError::new("not_found", "no such file"))
    }

    async fn commands(&self) -> BackendResult<Vec<CommandInfo>> {
        drop(self.check()?);
        Ok(self.commands.clone())
    }

    async fn ai_policy(&self, project_id: &str) -> BackendResult<AiPolicy> {
        Ok(self.check()?.policies.get(project_id).cloned().unwrap_or_default())
    }

    async fn lint_config(&self, _project_id: &str) -> BackendResult<vangogh_lint::Config> {
        drop(self.check()?); // an unreachable fake still fails
        Ok(vangogh_lint::Config::default())
    }

    type Link = FakeLink;

    async fn start_run(&self, file_id: &str, req: &StartRun) -> BackendResult<(RunStarted, FakeLink)> {
        let mut st = self.check()?;
        let link = |run: &str| FakeLink { run: run.into(), closed: self.closed.clone() };
        if let Some(run_id) = &req.continues {
            let info = run_mut(&mut st, file_id, run_id)?;
            info.status = RunStatus::Running;
            let run = info.clone();
            st.started.push((file_id.to_string(), req.clone()));
            let started =
                RunStarted { run_id: run_id.clone(), session_id: "S1".into(), context: "<design>".into(), run };
            return Ok((started, link(run_id)));
        }
        st.next_run += 1;
        let run_id = format!("R{}", st.next_run);
        let info = RunInfo {
            work: None,
            run_id: run_id.clone(),
            prompt: req.prompt.clone(),
            scope: req.scope.clone(),
            skill: req.skill.clone(),
            mode: req.mode.unwrap_or_default(),
            gate: None,
            status: RunStatus::Running,
            summary: None,
            error: None,
            session_id: Some("S1".into()),
            model: format!("external:{}", req.agent.name),
            step_count: 0,
            created_at: "2026-10-08T00:00:00Z".into(),
            finished_at: None,
        };
        st.runs.insert(run_id.clone(), (file_id.to_string(), info.clone()));
        st.started.push((file_id.to_string(), req.clone()));
        let link = link(&run_id);
        let context = format!("<design>…</design>\n{}", req.prompt);
        Ok((RunStarted { run_id, session_id: "S1".into(), context, run: info }, link))
    }

    async fn call_tools(&self, file_id: &str, run_id: &str, calls: &[ToolCall]) -> BackendResult<CallsResult> {
        let mut st = self.check()?;
        let stopped_after = st.stopped_after;
        let done_before = st.calls.iter().filter(|(r, _)| r == run_id).count();
        let info = run_mut(&mut st, file_id, run_id)?;
        if info.status != RunStatus::Running {
            return Err(BackendError::new("invalid_state", format!("run {run_id} is not running")));
        }
        let mut results = vec![];
        for (i, call) in calls.iter().enumerate() {
            if stopped_after.is_some_and(|n| done_before + i >= n) {
                info.status = RunStatus::AwaitingReview;
                info.error = Some("Stopped. Completed design changes are ready for review.".into());
                results.push(CallResult {
                    name: call.name.clone(),
                    ok: false,
                    result: "not run: the run was stopped".into(),
                    summary: String::new(),
                    changed: vec![],
                    image: None,
                });
                continue;
            }
            info.step_count += 1;
            results.push(CallResult {
                name: call.name.clone(),
                ok: true,
                result: format!("ok: {}", call.name),
                summary: call.name.clone(),
                changed: vec![],
                // A snapshot answers with a (1×1) PNG, like the server's.
                image: (call.name == "get_snapshot").then(|| "iVBORw0KGgo=".to_string()),
            });
        }
        let run = info.clone();
        for call in calls.iter().take(results.iter().filter(|r| r.ok).count()) {
            st.calls.push((run_id.to_string(), call.clone()));
        }
        Ok(CallsResult { results, run })
    }

    async fn finish_run(
        &self,
        file_id: &str,
        run_id: &str,
        submission: &vangogh_ai::completion::Submission,
    ) -> BackendResult<RunInfo> {
        let mut st = self.check()?;
        let summary = &submission.summary;
        let gate = st.gate.take();
        let staged = st.calls.iter().any(|(r, c)| {
            r == run_id && !c.name.starts_with("get_") && !matches!(c.name.as_str(), "find_layers" | "find_fonts")
        });
        let info = run_mut(&mut st, file_id, run_id)?;
        if info.status != RunStatus::Running {
            return Err(BackendError::new("invalid_state", format!("run {run_id} is not running")));
        }
        info.summary = Some(summary.to_string());
        info.status = match (staged, info.mode, &gate) {
            (false, _, _) => RunStatus::Completed,
            _ if !submission.remaining.is_empty() => RunStatus::AwaitingReview,
            (true, RunMode::Apply, None) => RunStatus::Applied,
            _ => RunStatus::AwaitingReview,
        };
        if staged {
            info.gate = gate;
        }
        let info = info.clone();
        st.finished.push((run_id.to_string(), summary.to_string()));
        Ok(info)
    }

    async fn get_run(&self, file_id: &str, run_id: &str) -> BackendResult<RunInfo> {
        let mut st = self.check()?;
        Ok(run_mut(&mut st, file_id, run_id)?.clone())
    }

    async fn review(&self, file_id: &str, run_id: &str, decision: Decision, only: Option<Value>) -> BackendResult<()> {
        let mut st = self.check()?;
        let info = run_mut(&mut st, file_id, run_id)?;
        let allowed = match decision {
            Decision::Cancel => matches!(info.status, RunStatus::Running | RunStatus::AwaitingReview),
            _ => info.status == RunStatus::AwaitingReview,
        };
        if !allowed {
            return Err(BackendError::new("invalid_state", format!("this run is already {}", info.status.as_str())));
        }
        info.status = match decision {
            Decision::Accept => RunStatus::Applied,
            Decision::Reject => RunStatus::Rejected,
            Decision::Cancel => RunStatus::Cancelled,
        };
        st.reviews.push((run_id.to_string(), decision, only));
        Ok(())
    }
}
