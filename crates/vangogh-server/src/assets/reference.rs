//! User-requested text references are ordinary assets. They use the same
//! immutable blob store, collision-safe publication, index lock and credits.
use super::{Asset, Folder, Revision, check_dir, original};
use crate::{model, storage::Storage, workspace::Workspace};
use std::sync::Arc;
use vangogh_ai::research::TextReference;

pub(super) fn text_mime(name: &str, bytes: &[u8]) -> Option<&'static str> {
    let mime = match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        _ => return None,
    };
    plain(bytes).then_some(mime)
}

pub(super) fn plain(bytes: &[u8]) -> bool {
    bytes.len() <= 256 * 1024
        && std::str::from_utf8(bytes)
            .is_ok_and(|s| !s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')))
}

fn receipt(verb: &str, asset: &Asset) -> String {
    let citation = serde_json::json!({ "id": asset.id, "hash": asset.hash });
    format!(
        "{verb} asset:{}@{} · Canvas undo keeps this file.\nassets/{}\nCitation {citation}",
        asset.id, asset.hash, asset.path
    )
}

pub(super) async fn save(ws: &Arc<Workspace>, project: &str, item: TextReference) -> Result<String, String> {
    let name = format!("references/{}", item.filename());
    let data = format!(
        "{}\n\n{}\n\nSource {}\nAttribution {}\nLicense {}\n",
        item.title, item.summary, item.url, item.attribution, item.license
    )
    .into_bytes();
    let _guard = super::lock_project(project).await;
    let mut folder = Folder::editable(ws, project).await.map_err(|e| e.message)?;
    let references = check_dir(&folder.root, false).await.map_err(|e| e.message)?
        && check_dir(&folder.root.join("references"), false).await.map_err(|e| e.message)?;
    let storage = Storage::local(ws);
    let hash = storage.blobs.put(project, data.clone()).await.map_err(|e| crate::docs::store_err(e).message)?;
    // A repeated request can reuse only the same credited, unchanged file.
    // Never infer that a deleted or renamed original should be restored.
    for asset in &folder.records {
        if references
            && !asset.missing
            && asset.hash == hash
            && asset.current.origin == item.url
            && asset.current.attribution == item.attribution
            && asset.current.license == item.license
            && asset.path.strip_prefix("references/").is_some_and(|s| !s.contains('/'))
        {
            let path = folder.root.join(&asset.path);
            if tokio::fs::symlink_metadata(&path).await.is_ok_and(|m| m.is_file() && m.len() == data.len() as u64)
                && original::read_original(&path).await.map_err(|e| e.message)? == data
            {
                return Ok(receipt("Reused", asset));
            }
        }
    }

    let bytes = data.len();
    folder.check_current().await.map_err(|e| e.message)?;
    let path = folder.write_import(&name, data.into()).await.map_err(|e| e.message)?;
    let asset = Asset {
        id: model::new_id(),
        path: path.clone(),
        hash: hash.clone(),
        missing: false,
        revisions: vec![hash],
        history: Default::default(),
        current: Revision {
            bytes,
            mime: "text/plain".into(),
            width: None,
            height: None,
            retrieved_at: model::now(),
            origin: item.url,
            attribution: item.attribution,
            license: item.license,
        },
    };
    let result = receipt("Saved", &asset);
    let mut records = std::mem::take(&mut folder.records);
    records.push(asset);
    records.sort_by(|a, b| a.path.cmp(&b.path));
    // Preserve the new original on a stale index. Removing by filename
    // could erase a user's edit that raced with the metadata update.
    folder.save(&records).await.map_err(|e| {
        format!("Saved assets/{path} but could not record its credits. Refresh project assets. {}", e.message)
    })?;
    Ok(result)
}
