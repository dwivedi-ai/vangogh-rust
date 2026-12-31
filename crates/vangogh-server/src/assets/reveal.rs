//! Resolve an indexed original for an explicit Reveal action. Neither an
//! arbitrary filesystem path nor a source URL is a valid reveal target.
use super::{Folder, check_dir, conflict};
use crate::AppState;
use crate::error::{ApiError, ApiResult};
use crate::workspace::Workspace;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use tokio::fs;

pub async fn asset(State(app): State<AppState>, Path((project, id)): Path<(String, String)>) -> ApiResult<StatusCode> {
    reveal_with(&app.ws, &project, &id, crate::fsbrowse::reveal).await
}

async fn reveal_with(
    ws: &Workspace,
    project: &str,
    id: &str,
    show: impl FnOnce(&std::path::Path) -> ApiResult<()>,
) -> ApiResult<StatusCode> {
    let _guard = super::lock_project(project).await;
    let folder = Folder::open(ws, project).await?;
    let original = folder.records.iter().find(|a| a.id == id).ok_or_else(|| ApiError::not_found("No such asset"))?;
    let missing = || conflict("Original unavailable. Refresh the asset list or restore the original.");
    if original.missing {
        return Err(missing());
    }

    // Folder::open validates relative paths. The tree itself may have changed
    // since indexing. Check every component without following symbolic links.
    let mut target = folder.root;
    for part in original.path.split('/') {
        if !check_dir(&target, false).await? {
            return Err(missing());
        }
        target.push(part);
    }
    if !fs::symlink_metadata(&target).await.is_ok_and(|m| m.is_file())
        || fs::canonicalize(&target).await.map_err(|_| missing())? != target
    {
        return Err(missing());
    }
    // Platform file-manager selection only. On Linux this opens the parent.
    show(&target)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::INDEX;
    use serde_json::Value;

    #[tokio::test]
    async fn reveals_only_the_indexed_original_and_refuses_stale_or_unsafe_paths() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppState::open(dir.path()).await.unwrap();
        let project = app.ws.create_project("Brand", "").await.unwrap();
        let root = app.ws.project_folder(&project.id).await.unwrap();
        let nested = root.join("assets/Brand kit");
        fs::create_dir_all(&nested).await.unwrap();
        let original = nested.join("logo.desktop");
        fs::write(&original, b"never execute this").await.unwrap();
        let list = crate::assets::list(State(app.clone()), Path(project.id.clone())).await.unwrap();
        let id = &list.0.assets[0].id;
        let mut shown = None;
        let s = reveal_with(&app.ws, &project.id, id, |path| {
            shown = Some(path.to_owned());
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(s, StatusCode::NO_CONTENT);
        assert_eq!(shown.as_deref(), Some(original.as_path()));
        #[cfg(target_os = "linux")]
        assert_eq!(crate::fsbrowse::reveal_command(&original), ("xdg-open".into(), vec![nested.display().to_string()]));

        let refused = async || {
            let error = reveal_with(&app.ws, &project.id, id, |_| panic!("must not invoke the file manager"))
                .await
                .unwrap_err();
            assert_eq!(error.status, StatusCode::CONFLICT);
        };
        fs::remove_file(&original).await.unwrap();
        refused().await;
        fs::create_dir(&original).await.unwrap();
        refused().await;
        fs::remove_dir(&original).await.unwrap();
        #[cfg(unix)]
        {
            let outside = root.join("outside");
            fs::create_dir(&outside).await.unwrap();
            fs::write(outside.join("logo.desktop"), b"elsewhere").await.unwrap();
            fs::symlink(outside.join("logo.desktop"), &original).await.unwrap();
            refused().await;
            fs::remove_file(&original).await.unwrap();
            fs::remove_dir(&nested).await.unwrap();
            fs::symlink(&outside, &nested).await.unwrap();
            refused().await;
        }
        let index = root.join(".vangogh").join(INDEX);
        let mut records: Value = serde_json::from_slice(&fs::read(&index).await.unwrap()).unwrap();
        records[0]["path"] = Value::String("../outside/logo.desktop".into());
        fs::write(index, records.to_string()).await.unwrap();
        refused().await;
    }
}
