//! A picture an agent's runtime made. It becomes an ordinary asset, credited as generated.
use super::{Asset, Folder, Revision};
use crate::{blobs, error::ApiResult, model, storage::Storage, workspace::Workspace};
use std::{path::PathBuf, sync::Arc};

pub(super) async fn save(ws: &Arc<Workspace>, project: &str, file: PathBuf) -> ApiResult<()> {
    let bytes = super::original::read_original(&file).await?;
    let info = blobs::inspect(&bytes)?;
    let storage = Storage::local(ws);
    let _guard = super::lock_project(project).await;
    let mut folder = Folder::editable(ws, project).await?;
    // Files copied into the folder since are older than this picture, or the same picture.
    folder.records = folder.reconcile(&storage, project, None).await?.assets;
    if folder.records.iter().any(|a| !a.missing && a.hash == info.hash) {
        return Ok(());
    }
    storage.blobs.put(project, bytes.clone()).await.map_err(crate::docs::store_err)?;
    folder.check_current().await?;
    let kind = info.mime.rsplit('/').next().unwrap_or("png");
    let name = format!("generated/{}.{kind}", &info.hash[..12]);
    let path = folder.write_import(&name, bytes.into()).await?;
    let place = format!("assets/{path}");
    let asset = Asset {
        id: model::new_id(),
        path,
        hash: info.hash.clone(),
        missing: false,
        revisions: vec![info.hash],
        history: Default::default(),
        current: Revision {
            bytes: info.bytes,
            mime: info.mime.into(),
            width: Some(info.width),
            height: Some(info.height),
            retrieved_at: model::now(),
            origin: "generated".into(),
            attribution: "unknown".into(),
            license: "unknown".into(),
        },
    };
    let mut records = std::mem::take(&mut folder.records);
    records.push(asset);
    records.sort_by(|a, b| a.path.cmp(&b.path));
    folder.save(&records).await.map_err(|e| super::saved(&place, e))
}
