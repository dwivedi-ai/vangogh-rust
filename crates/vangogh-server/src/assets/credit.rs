//! Attribution belongs to exact bytes. A stale editor cannot overwrite another
//! tab's credits, and an agent may only supply a previously unknown source.
use super::{Asset, Folder, Revision, conflict};
use crate::{
    AppState,
    error::{ApiError, ApiResult},
    storage::Storage,
    workspace::Workspace,
};
use axum::{
    Json,
    extract::{Path, State},
};
use serde::Deserialize;
use vangogh_ai::research::{AssetSource, source_url};

#[derive(Deserialize)]
struct Fields {
    origin: String,
    attribution: String,
    license: String,
}

/// A person's edit: the new fields, and the ones their editor showed (a stale tab is refused).
#[derive(Deserialize)]
pub struct Credit {
    hash: String,
    #[serde(flatten)]
    changes: Fields,
    expected: Fields,
}

/// Who changes the credits: a person, from the fields their editor showed, or an agent.
enum By<'a> {
    Person(&'a Fields),
    Agent,
}

impl Fields {
    fn matches(&self, revision: &Revision) -> bool {
        self.origin == revision.origin && self.attribution == revision.attribution && self.license == revision.license
    }
}

pub(super) fn public_field(s: &str) -> String {
    match s.trim() {
        "" => "unknown".into(),
        text => source_url(text).unwrap_or_else(|| text.to_owned()),
    }
}

pub async fn credit(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    crate::error::Json(body): crate::error::Json<Credit>,
) -> ApiResult<Json<Asset>> {
    apply(&app.ws, &app.storage, &project, &id, &body.hash, &body.changes, By::Person(&body.expected)).await.map(Json)
}

pub(super) async fn record(
    ws: &std::sync::Arc<Workspace>,
    project: &str,
    credit: AssetSource,
) -> Result<String, String> {
    let AssetSource { id, hash, origin, attribution, license } = credit;
    let changes = Fields { origin, attribution, license };
    let storage = Storage::local(ws);
    let asset = apply(ws, &storage, project, &id, &hash, &changes, By::Agent).await.map_err(|e| e.message)?;
    Ok(format!("Recorded source for asset:{}@{}. Canvas undo keeps these credits.", asset.id, asset.hash))
}

async fn apply(
    ws: &Workspace,
    storage: &Storage,
    project: &str,
    id: &str,
    hash: &str,
    changes: &Fields,
    by: By<'_>,
) -> ApiResult<Asset> {
    let agent = matches!(by, By::Agent);
    if [&changes.origin, &changes.attribution, &changes.license].iter().any(|s| s.chars().count() > 1000) {
        return Err(ApiError::bad_request("Use up to 1,000 characters per field."));
    }
    let _guard = super::lock_project(project).await;
    let mut folder = Folder::editable(ws, project).await?;
    let mut index = folder.reconcile(storage, project, None).await?;
    let asset = index.assets.iter_mut().find(|a| a.id == id).ok_or_else(|| ApiError::not_found("No such asset"))?;
    if asset.hash != hash {
        return Err(conflict("The original changed. Refresh before editing its source."));
    }
    let current = &asset.current;
    if let By::Person(expected) = by
        && !expected.matches(current)
    {
        return Err(conflict("Asset details changed in another tab. Refresh before saving."));
    }
    let source = match changes.origin.trim() {
        "" if !agent => current.origin.clone(),
        "unknown" if !agent => "unknown".into(),
        "generated" => "generated".into(),
        raw => source_url(raw).ok_or_else(|| ApiError::bad_request("Use an HTTP or HTTPS source URL."))?,
    };
    let next = Fields {
        origin: source,
        attribution: public_field(&changes.attribution),
        license: public_field(&changes.license),
    };
    if next.matches(current) {
        return Ok(asset.clone());
    }
    if agent
        && (asset.missing
            || !matches!(current.origin.as_str(), "filesystem" | "unknown")
            || current.attribution != "unknown"
            || current.license != "unknown")
    {
        return Err(conflict(
            "Only a present, uncredited original can receive a new agent source. Existing credits are preserved.",
        ));
    }
    asset.current.origin = next.origin;
    asset.current.attribution = next.attribution;
    asset.current.license = next.license;
    let updated = asset.clone();
    ws.ensure_project_writable(project).await?;
    folder.save(&index.assets).await?;
    Ok(updated)
}
