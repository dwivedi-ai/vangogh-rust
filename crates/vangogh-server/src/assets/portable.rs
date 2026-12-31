//! A portable design import is an explicit request to add the resources
//! used by that design. Opening a file in place never creates originals.

use super::{Folder, check_dir, conflict, original};
use crate::AppState;
use crate::error::{ApiError, ApiResult};
use axum::body::Bytes;
use std::collections::{HashMap, HashSet};

impl Folder {
    pub(super) async fn write_import(&self, name: &str, bytes: Bytes) -> ApiResult<String> {
        if !super::safe(name) {
            return Err(conflict("Invalid asset path"));
        }
        check_dir(&self.root, true).await?;
        let (prefix, filename) = match name.rsplit_once('/') {
            Some((folder, file)) => {
                let mut dir = self.root.clone();
                for part in folder.split('/') {
                    dir.push(part);
                    check_dir(&dir, true).await?;
                }
                (&name[..=folder.len()], file)
            }
            None => ("", name),
        };
        let mut candidate = name.to_owned();
        while self.records.iter().any(|a| a.path == candidate)
            || !original::write_new(self.root.join(&candidate), bytes.clone()).await?
        {
            candidate = format!("{prefix}{}-{filename}", crate::model::new_id());
        }
        Ok(candidate)
    }
}

/// `carried` has been checked in full, with unrelated originals excluded.
/// Reconcile in batches, so importing many images scans the folder twice at
/// most. An existing revision keeps its original identity and attribution.
pub(crate) async fn import_carried(app: &AppState, project: &str, carried: vangogh_io::CarriedImages) -> ApiResult<()> {
    let _guard = super::lock_project(project).await;
    let mut folder = Folder::editable(&app.ws, project).await?;
    folder.records = folder.reconcile(&app.storage, project, None).await?.assets;
    let present: HashSet<_> = folder.records.iter().flat_map(|a| &a.revisions).collect();
    let mut imported = HashMap::new();
    // Verify the entire set before publishing any visible original.
    for bytes in carried.values() {
        app.storage.blobs.put(project, bytes.clone()).await.map_err(crate::docs::store_err)?;
    }
    folder.check_current().await?;
    let partial = |count, e| match count {
        0 => e,
        1 => super::saved("one original in assets/", e),
        _ => super::saved(&format!("{count} originals in assets/"), e),
    };
    for (hash, bytes) in carried {
        if present.contains(&hash) {
            continue;
        }
        let extension = match vangogh_io::sniff(&bytes) {
            Some("image/png") => "png",
            Some("image/jpeg") => "jpg",
            Some("image/gif") => "gif",
            Some("image/webp") => "webp",
            _ => return Err(partial(imported.len(), ApiError::bad_request("Unsupported portable image"))),
        };
        let name = format!("Imported {}.{extension}", &hash[..12]);
        let path = folder.write_import(&name, bytes.into()).await.map_err(|e| partial(imported.len(), e))?;
        imported.insert(path, hash);
    }
    if !imported.is_empty() {
        let count = imported.len();
        let inventory = folder
            .reconcile_imports(&app.storage, project, |path| imported.contains_key(path))
            .await
            .map_err(|e| partial(imported.len(), e))?;
        for asset in inventory.assets {
            if !asset.missing && imported.get(&asset.path) == Some(&asset.hash) {
                imported.remove(&asset.path);
            }
        }
        if !imported.is_empty() {
            return Err(partial(count, conflict("An imported image changed while importing the design.")));
        }
    }
    Ok(())
}
