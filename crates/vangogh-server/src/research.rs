//! Research mode (S4.6c; `docs/research/design-skill-and-research-mode.md` Part B): a read-only
//! session kind whose notes land in the project's library, `<project>/.vangogh/research/`.
//!
//! - `POST /api/files/:fileId/research` `{question, audience?, goal?, fixed?, model?}` starts a
//!   research session with its **plan** run (the three opening fields are optional: blank means
//!   "infer it from the project"). The plan run reads the design and the project's files and
//!   proposes questions; the plan and its budget are in the session record.
//! - `GET /api/projects/:projectId/research/sessions/:sessionId` → [`ResearchSession`].
//! - `POST /api/files/:fileId/research/:sessionId/start` `{questions?}` starts the **research**
//!   run on the (edited) plan: native web search and fetch, if the project's AI policy
//!   allows the web (`researchWeb`), and one note per question.
//! - `GET /api/projects/:projectId/research/notes` → [`NoteInfo`]s; `GET`/`DELETE
//!   …/notes/:noteId` → `{ note, content }` / 204.
//!
//! Runs go through [`crate::ai::AiService::start_run`] like any other: same session, steps,
//! Stop, run log. What makes them read-only is enforced in `vangogh_ai` (no commands, commands
//! refused), not by the prompt.

use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Mutex};
use ts_rs::TS;
use vangogh_ai::research::{
    MAX_QUESTIONS, NoteInfo, ResearchAnswers, ResearchBudget, ResearchSession, note_detail, plan_text, try_list_notes,
};

/// Which run of a research session ([`crate::ai::RunRequest::research`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResearchRun {
    Plan,
    Research,
}

/// `<project>/.vangogh/research/`.
pub fn notes_dir(meta_dir: &std::path::Path) -> std::path::PathBuf {
    meta_dir.join("research")
}

/// A research run that started: follow it like any run (`ai.*` messages on the file's socket).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResearchStarted {
    pub run_id: String,
    pub session_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartResearch {
    question: String,
    #[serde(default)]
    audience: String,
    #[serde(default)]
    goal: String,
    #[serde(default)]
    fixed: String,
    #[serde(default)]
    model: Option<String>,
    provider: Option<String>,
    effort: Option<String>,
}

fn field(s: &str, max: usize, what: &str) -> ApiResult<String> {
    let s = s.trim();
    if s.chars().count() > max {
        return Err(ApiError::bad_request(format!("{what}: at most {max} characters")));
    }
    Ok(s.to_string())
}

fn or_skipped(s: &str) -> &str {
    if s.is_empty() { "(skipped: infer it from the project)" } else { s }
}

fn plan_prompt(s: &ResearchSession) -> String {
    format!(
        "Research request: {}\n\nThe owner's answers to the opening questions:\n- Who must this work for first? {}\n- \
         What is the one thing a first-time visitor should do? {}\n- Anything fixed? {}\n\nRead the project, then \
         propose the research plan with propose_plan and finish with what you see.",
        s.question,
        or_skipped(&s.answers.audience),
        or_skipped(&s.answers.goal),
        or_skipped(&s.answers.fixed)
    )
}

fn research_prompt(s: &ResearchSession, web: bool) -> String {
    let plan = s.plan.as_ref().map(plan_text).unwrap_or_default();
    let web = if web {
        "Web: search and fetch are on for this run."
    } else {
        "Web: internet access is off for this run (the project's AI policy or the AI provider); use project files and saved notes."
    };
    format!(
        "Approved plan for: {}\n\nThe owner's answers: who first: {}; first-time visitor should: {}; fixed: {}\n\n{plan}\n{web}\n\n\
         Start each question with begin_question using its number in the approved plan. Check its sources, save one note per question with save_note, then finish.",
        s.question,
        or_skipped(&s.answers.audience),
        or_skipped(&s.answers.goal),
        or_skipped(&s.answers.fixed)
    )
}

async fn start(
    app: &AppState,
    file_id: &str,
    session: &ResearchSession,
    run: ResearchRun,
    prompt: String,
    runtime: crate::ai::RuntimeChoice,
) -> ApiResult<ResearchStarted> {
    let doc = app.hub.open(file_id).await?;
    let project_id = app.ws.project_of_file(file_id).await?;
    let req = crate::ai::RunRequest {
        prompt,
        session_id: Some(session.session_id.clone()),
        display_prompt: Some(match run {
            ResearchRun::Plan => format!("Research: {}", session.question),
            ResearchRun::Research => format!("Start research: {}", session.question),
        }),
        research: Some(run),
        ..runtime.into()
    };
    let (run_id, session_id) = app.ai.start_run(doc, &project_id, 0, req).await.map_err(ApiError::from)?;
    Ok(ResearchStarted { run_id, session_id })
}

/// `POST /api/files/:fileId/research`: a new research session and its plan run.
pub async fn start_session(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<StartResearch>,
) -> ApiResult<(StatusCode, Json<ResearchStarted>)> {
    let question = field(&body.question, 500, "question")?;
    if question.is_empty() {
        return Err(ApiError::bad_request("question: say what the research should find out"));
    }
    let answers = ResearchAnswers {
        audience: field(&body.audience, 500, "audience")?,
        goal: field(&body.goal, 500, "goal")?,
        fixed: field(&body.fixed, 1000, "fixed")?,
    };
    let project_id = app.ws.project_of_file(&file_id).await?;
    let dir = notes_dir(&app.ws.project_meta_dir(&project_id).await?);
    let name: String = format!("Research · {question}").chars().take(80).collect();
    let info = app.sessions.create(&project_id, Some(&name)).await?;
    let new = ResearchSession {
        session_id: info.id.clone(),
        question,
        answers,
        created: crate::model::now().chars().take(10).collect(),
        ..Default::default()
    };
    let session = match ResearchSession::update(&dir, &info.id, || new, |_| {}) {
        Ok(s) => s,
        Err(e) => {
            app.sessions.discard_unused(&project_id, &info.id).await?;
            return Err(e.into());
        }
    };
    match start(
        &app,
        &file_id,
        &session,
        ResearchRun::Plan,
        plan_prompt(&session),
        crate::ai::RuntimeChoice { model: body.model, provider: body.provider, effort: body.effort },
    )
    .await
    {
        Ok(started) => Ok((StatusCode::CREATED, Json(started))),
        Err(e) => {
            // Nothing ran: leave no empty "Research · …" session behind.
            if let Err(e) = session.discard_if_unchanged(&dir) {
                tracing::warn!("Unable to remove unused research record: {e}");
            }
            if let Err(e) = app.sessions.discard_unused(&project_id, &info.id).await {
                tracing::warn!("could not remove the unused research session {}: {}", info.id, e.message);
            }
            Err(e)
        }
    }
}

/// `GET /api/projects/:projectId/research/sessions/:sessionId`.
pub async fn get_session(
    State(app): State<AppState>,
    Path((project_id, session_id)): Path<(String, String)>,
) -> ApiResult<Json<ResearchSession>> {
    let dir = notes_dir(&app.ws.project_meta_dir(&project_id).await?);
    let mut session = load_session(&dir, &session_id)?;
    if session.plan.is_some() {
        session.estimates = Some((1..=MAX_QUESTIONS).map(ResearchBudget::for_questions).collect());
    }
    Ok(Json(session))
}

fn load_session(dir: &std::path::Path, session_id: &str) -> ApiResult<ResearchSession> {
    if !crate::sessions::valid_id(session_id) {
        return Err(ApiError::not_found("no such research session"));
    }
    ResearchSession::try_load(dir, session_id)?.ok_or_else(|| ApiError::not_found("no such research session"))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartPlan {
    /// The plan's questions as the person edited them (default: as proposed).
    #[serde(default)]
    questions: Option<Vec<String>>,
    /// The last research run the editor showed: starting is refused if another tab moved on.
    after_run_id: String,
    #[serde(default)]
    model: Option<String>,
    provider: Option<String>,
    effort: Option<String>,
}

// Reserve a session during admission, including any rollback. No lock is
// held across an await or a provider turn. Separate threads stay independent.
static STARTING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

struct Starting<'a>(&'a str);

impl<'a> Starting<'a> {
    fn reserve(id: &'a str) -> ApiResult<Self> {
        if !STARTING.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned()) {
            return Err(ApiError::new(StatusCode::CONFLICT, "research_busy", "This research is already starting."));
        }
        Ok(Self(id))
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        STARTING.lock().unwrap_or_else(|e| e.into_inner()).remove(self.0);
    }
}

/// `POST /api/files/:fileId/research/:sessionId/start`: research the (edited) plan.
pub async fn start_plan(
    State(app): State<AppState>,
    Path((file_id, session_id)): Path<(String, String)>,
    Json(body): Json<StartPlan>,
) -> ApiResult<Json<ResearchStarted>> {
    let project_id = app.ws.project_of_file(&file_id).await?;
    let meta = app.ws.project_meta_dir(&project_id).await?;
    let dir = notes_dir(&meta);
    let _starting = Starting::reserve(&session_id)?;
    let before = load_session(&dir, &session_id)?;
    let Some(mut plan) = before.plan.clone() else {
        return Err(ApiError::bad_request("this research session has no plan yet: wait for the plan run"));
    };
    let detail = app.sessions.detail(&project_id, &session_id).await?;
    let mut runs = detail.runs.iter().rev().map(|r| &r.info).filter(|r| r.session_id.as_ref() == Some(&session_id));
    if runs.clone().any(|r| r.status == crate::runs::RunStatus::Running) {
        return Err(ApiError::new(StatusCode::CONFLICT, "session_busy", "Wait for this session to finish first."));
    }
    let latest = runs.find(|r| r.skill.as_deref() == Some(vangogh_ai::research::SKILL));
    if latest.is_none_or(|r| r.run_id != body.after_run_id) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "research_changed",
            "Research changed in another tab. Review the latest plan.",
        ));
    }
    if let Some(questions) = body.questions {
        plan.questions = questions.iter().map(|q| q.trim().to_string()).filter(|q| !q.is_empty()).collect();
    }
    if plan.questions.is_empty() || plan.questions.len() > MAX_QUESTIONS {
        return Err(ApiError::bad_request(format!("questions: keep 1–{MAX_QUESTIONS}")));
    }
    plan.budget = ResearchBudget::for_questions(plan.questions.len());
    let web = crate::policy::AiPolicy::load(&meta)?.research_web && app.ai.has_web_for(body.provider.as_deref());
    // The run reads the plan from the record: save it first, and put the record back if the
    // run can't start (busy, paused), so the session doesn't say it started.
    let save_error = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::WouldBlock => ApiError::new(StatusCode::CONFLICT, "research_busy", e.to_string()),
        _ => ApiError::from(e),
    };
    let session = before.set_plan(&dir, Some(plan), true).map_err(save_error)?;
    let prompt = research_prompt(&session, web);
    match start(
        &app,
        &file_id,
        &session,
        ResearchRun::Research,
        prompt,
        crate::ai::RuntimeChoice { model: body.model, provider: body.provider, effort: body.effort },
    )
    .await
    {
        Ok(started) => Ok(Json(started)),
        Err(e) => {
            session.set_plan(&dir, before.plan, before.started).map_err(save_error)?;
            Err(e)
        }
    }
}

/// `GET /api/projects/:projectId/research/notes`: the library's notes, by id.
pub async fn list(State(app): State<AppState>, Path(project_id): Path<String>) -> ApiResult<Json<Vec<NoteInfo>>> {
    let dir = notes_dir(&app.ws.project_meta_dir(&project_id).await?);
    Ok(Json(crate::workspace::blocking(move || try_list_notes(&dir)).await?))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteDetail {
    note: NoteInfo,
    /// The note's Markdown.
    content: String,
}

/// `GET /api/projects/:projectId/research/notes/:noteId`.
pub async fn get_note(
    State(app): State<AppState>,
    Path((project_id, note_id)): Path<(String, String)>,
) -> ApiResult<Json<NoteDetail>> {
    let dir = notes_dir(&app.ws.project_meta_dir(&project_id).await?);
    let (note, content) = crate::workspace::blocking(move || note_detail(&dir, &note_id))
        .await?
        .ok_or_else(|| ApiError::not_found("No such research note"))?;
    Ok(Json(NoteDetail { note, content }))
}

/// `DELETE /api/projects/:projectId/research/notes/:noteId`.
pub async fn delete_note(
    State(app): State<AppState>,
    Path((project_id, note_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let dir = notes_dir(&app.ws.project_meta_dir(&project_id).await?);
    if !crate::workspace::blocking(move || vangogh_ai::research::delete_note(&dir, &note_id)).await? {
        return Err(ApiError::not_found("No such research note"));
    }
    Ok(StatusCode::NO_CONTENT)
}
