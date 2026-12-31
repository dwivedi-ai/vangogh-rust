//! Explicit project settings for automatic skills: the rules a project turned off. The file's
//! `kept` entries are history, never written here. Only the guidance API can approve a preference.
//!
//! A rule that is off also silences `vangogh-lint`'s hints that implement it (`data.skillRule`,
//! S4.6b) wherever vanGogh shows lint: the Design check, `run_lint` and the AI's write checks, and a
//! run's lint delta (`vangogh_ai::verify::silence_off_hints`).

use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use std::path::{Path as FsPath, PathBuf};
use vangogh_ai::skills::{DesignSenseConfig, RuleNote};

pub fn path(meta_dir: &FsPath) -> PathBuf {
    meta_dir.join("config").join("design-sense.json")
}

/// The project's rule settings (empty without a file; a broken file is ignored with a warning,
/// so runs don't fail over it — the endpoint reports it).
pub fn load(meta_dir: &FsPath) -> DesignSenseConfig {
    read(&path(meta_dir)).map(|config| DesignSenseConfig { off: config.off, ..Default::default() }).unwrap_or_else(
        |e| {
            tracing::warn!("ignoring the design-sense settings: {e}");
            DesignSenseConfig::default()
        },
    )
}

fn read(file: &FsPath) -> Result<DesignSenseConfig, String> {
    match crate::metadata::bytes(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DesignSenseConfig::default()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// One read-modify-write of a settings file at a time.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A rule the settings can name: its id and text, from the loaded skills.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleInfo {
    id: String,
    skill: String,
    text: String,
}

async fn rules(app: &AppState, project_id: &str) -> ApiResult<Vec<RuleInfo>> {
    let loaded = app.skills.loaded(project_id).await?;
    Ok(loaded
        .iter()
        .flat_map(|s| {
            s.instructions.lines().filter_map(|l| {
                let (id, text) = l.strip_prefix("- [")?.split_once("] ")?;
                Some(RuleInfo { id: id.to_string(), skill: s.name.clone(), text: text.to_string() })
            })
        })
        .collect())
}

/// `GET /api/projects/:projectId/design-sense` → `{ config, rules }`: the settings (400 naming
/// the problem when the file is broken) and every rule they can name.
pub async fn get_config(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let dir = app.ws.project_meta_dir(&project_id).await?;
    let config = read(&path(&dir)).map_err(ApiError::bad_request)?;
    let rules = rules(&app, &project_id).await?;
    Ok(Json(serde_json::json!({ "config": config, "rules": rules })))
}

/// `PUT` body: the rules turned off (the whole list).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignSenseUpdate {
    off: Vec<RuleNote>,
}

/// Replace the disabled rules. Each must belong to a loaded skill. Missing dates default to today.
pub async fn put_config(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    Json(DesignSenseUpdate { mut off }): Json<DesignSenseUpdate>,
) -> ApiResult<Json<serde_json::Value>> {
    let rules = rules(&app, &project_id).await?;
    let unknown: Vec<&str> =
        off.iter().map(|n| n.rule.as_str()).filter(|id| !rules.iter().any(|r| r.id == *id)).collect();
    if !unknown.is_empty() {
        return Err(ApiError::bad_request(format!("unknown rule(s): {}", unknown.join(", "))));
    }
    let today = crate::model::now().chars().take(10).collect::<String>();
    for n in &mut off {
        if n.date.is_empty() {
            n.date = today.clone();
        }
    }
    let dir = app.ws.project_meta_dir(&project_id).await?;
    let config = {
        let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let file = path(&dir);
        let config = DesignSenseConfig { off, kept: read(&file).map_err(ApiError::bad_request)?.kept };
        crate::metadata::save_config(&file, &serde_json::to_vec_pretty(&config).expect("serializes"))?;
        config
    };
    Ok(Json(serde_json::json!({ "config": config, "rules": rules })))
}
