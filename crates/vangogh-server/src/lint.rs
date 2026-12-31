//! Design lint (`vangogh-lint`) for people: `GET /api/files/:fileId/lint`, and the project's rules
//! in `<project>/.vangogh/config/lint.json` (`GET`/`PUT /api/projects/:id/lint-config`; also used by
//! the AI's `run_lint`).

use crate::AppState;
use crate::error::Json;
use crate::error::{ApiError, ApiResult};
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use std::path::Path as FsPath;
use vangogh_lint::Config;
use vangogh_schema::NodeId;

/// `<project>/.vangogh/config/lint.json`, if the project has one.
pub fn config_path(meta_dir: &FsPath) -> std::path::PathBuf {
    meta_dir.join("config").join("lint.json")
}

/// The project's lint rules (defaults without a `lint.json`); `Err` names what is wrong with it.
pub fn load(meta_dir: &FsPath) -> Result<Config, String> {
    load_saved(meta_dir).map(|(config, _)| config)
}

/// [`load`], plus the `lint.json` as saved (`{}` without one): what an editor changes, so the
/// defaults it doesn't override keep following vanGogh's.
fn load_saved(meta_dir: &FsPath) -> Result<(Config, serde_json::Value), String> {
    let path = config_path(meta_dir);
    match crate::metadata::bytes(&path) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            let config = Config::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            let saved = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((config, saved))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Config::default(), serde_json::json!({}))),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The rules for an AI run: a broken `lint.json` falls back to the defaults (the run shouldn't
/// fail over it; the lint endpoint reports the problem).
pub fn load_or_default(meta_dir: &FsPath) -> Config {
    load(meta_dir).unwrap_or_else(|e| {
        tracing::warn!("ignoring the lint rules: {e}");
        Config::default()
    })
}

/// `GET /api/projects/:projectId/lint-config` → `{ config, saved, rules }`: the project's lint
/// rules (defaults without a `lint.json`; 400 naming the problem when it is invalid), the
/// `lint.json` as saved, and every rule with its default severity and options.
pub async fn get_config(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (config, saved) = load_saved(&app.ws.project_meta_dir(&project_id).await?).map_err(ApiError::bad_request)?;
    Ok(Json(config_response(&config, saved)))
}

/// `PUT /api/projects/:projectId/lint-config` with the rules (a `lint.json`) → `{ config, rules }`
/// like `GET`. Invalid rules are refused (400 naming every problem) and the file is left alone;
/// valid ones are saved as sent, so `{}` goes back to the defaults (and follows them if they change).
pub async fn put_config(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Json<serde_json::Value>> {
    if !body.is_object() {
        return Err(ApiError::bad_request("lint config: expected a JSON object"));
    }
    let text = serde_json::to_string_pretty(&body).expect("a JSON value serializes");
    let config = Config::from_json(&text).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let dir = app.ws.project_meta_dir(&project_id).await?;
    let path = config_path(&dir);
    crate::metadata::save_config(&path, format!("{text}\n").as_bytes())?;
    Ok(Json(config_response(&config, body)))
}

/// The rules as the lint panel reads them: the effective config, the saved `lint.json`, and every
/// rule with its effective settings.
fn config_response(config: &Config, saved: serde_json::Value) -> serde_json::Value {
    let mut rules = vangogh_lint::Linter::standard().rules(config);
    // Only the author of a change sees these, so a person has nothing to configure.
    rules.retain(|r| !vangogh_lint::author_feedback(&r.id));
    serde_json::json!({ "config": config, "saved": saved, "rules": rules })
}

#[derive(Debug, Default, Deserialize)]
pub struct LintQuery {
    /// Comma-separated layer ids (default: the whole file).
    #[serde(default)]
    pub scope: Option<String>,
}

/// `GET /api/files/:fileId/lint?scope=1:1,1:4` → `Report` (findings + summary), with the
/// renderer's real fonts for reading measure; hints whose design-sense rule the project turned
/// off (`design-sense.json`) are left out.
pub async fn lint_file(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<LintQuery>,
) -> ApiResult<Json<vangogh_lint::Report>> {
    let scope: Option<Vec<NodeId>> = match q.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(list) => Some(
            list.split(',')
                .map(|s| s.trim().parse::<NodeId>().map_err(|_| ApiError::bad_request(format!("scope: bad id {s:?}"))))
                .collect::<ApiResult<_>>()?,
        ),
        None => None,
    };
    let project = app.ws.project_of_file(&file_id).await?;
    let meta_dir = app.ws.project_meta_dir(&project).await?;
    let config = load(&meta_dir).map_err(ApiError::bad_request)?;
    let rules = crate::design_sense::load(&meta_dir);
    let doc = app.hub.open(&file_id).await?;
    // Lint a copy on a blocking thread: a whole-file lint costs several times the copy, and edits
    // to the file shouldn't wait for it.
    let snapshot = {
        let st = doc.state.lock().await;
        if let Some(id) = scope.iter().flatten().find(|id| st.doc.get(**id).is_none()) {
            return Err(ApiError::not_found(format!("layer {id} not found")));
        }
        st.doc.clone()
    };
    let report = crate::workspace::blocking(move || {
        let mut report = vangogh_lint::lint_report(
            &snapshot,
            scope.as_deref(),
            &config.for_review(),
            &vangogh_ai::lint::LintProvider,
        );
        vangogh_ai::verify::silence_off_hints(&mut report, &rules);
        for finding in &mut report.findings {
            vangogh_lint::rules::MissingGlyphs::compact(&mut finding.data);
        }
        Ok::<_, ApiError>(report)
    })
    .await?;
    Ok(Json(report))
}
