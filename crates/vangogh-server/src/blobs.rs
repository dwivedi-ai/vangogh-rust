//! The project blob store (TODO P3.4): image files referenced by image paints, content-addressed
//! by SHA-256 in `<project>/.vangogh/blobs/<hash>`, so the same image is stored once per project
//! however often it is used, and a hash in a document always means the same pixels.

use crate::error::{ApiError, ApiResult};
use axum::http::StatusCode;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;
use ts_rs::TS;
use vangogh_store::BlobStore;

pub use vangogh_store::fs::MAX_BLOB_BYTES;
pub(crate) use vangogh_store::fs::read_checked;

/// What an upload returns: enough to build an image paint.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BlobInfo {
    pub hash: String,
    pub width: u32,
    pub height: u32,
    pub mime: &'static str,
    pub bytes: usize,
}

pub use vangogh_io::sniff;

/// Check and describe an image file.
pub fn inspect(bytes: &[u8]) -> ApiResult<BlobInfo> {
    let (mime, width, height) = dimensions(bytes)?;
    Ok(BlobInfo { hash: vangogh_store::sha256_hex(bytes), width, height, mime, bytes: bytes.len() })
}

/// Reconciliation obtains the digest from the immutable store on publish.
/// Reading image dimensions alone avoids hashing every original twice.
pub(crate) fn dimensions(bytes: &[u8]) -> ApiResult<(&'static str, u32, u32)> {
    vangogh_io::image_dimensions(bytes).map_err(|message| {
        if bytes.len() > MAX_BLOB_BYTES {
            ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", message)
        } else {
            ApiError::bad_request(message)
        }
    })
}

/// Store `bytes` in the project's blob store (once) and describe them.
pub async fn put(store: &dyn BlobStore, project_id: &str, bytes: &[u8]) -> ApiResult<BlobInfo> {
    let info = inspect(bytes)?;
    let _guard = crate::assets::lock_project(project_id).await;
    store.put_upload(project_id, bytes.to_vec()).await.map_err(crate::docs::store_err)?;
    Ok(info)
}

/// Read a blob: (bytes, content type).
pub async fn get(store: &dyn BlobStore, project_id: &str, hash: &str) -> ApiResult<(Vec<u8>, &'static str)> {
    if !vangogh_schema::is_blob_hash(hash) {
        return Err(ApiError::bad_request("a blob id is a 64-character SHA-256"));
    }
    let bytes = store
        .get(project_id, hash)
        .await
        .map_err(crate::docs::store_err)?
        .ok_or_else(|| ApiError::not_found(format!("image {hash} is not in this project")))?;
    let mime = sniff(&bytes).unwrap_or("application/octet-stream");
    Ok((bytes, mime))
}

pub(crate) use vangogh_store::fs::read_image;

/// Only actual image paints request bytes, never a hash-shaped piece of text.
pub(crate) fn node_images<'a>(nodes: impl Iterator<Item = &'a vangogh_schema::Node>) -> HashSet<String> {
    nodes
        .flat_map(vangogh_doc::refs_of)
        .filter_map(|reference| match reference {
            vangogh_doc::Ref::Image(hash) => Some(hash),
            _ => None,
        })
        .collect()
}

/// Check all existing pins on a blocking worker. Missing revisions may be recovered
/// from a named source. A different or unreadable payload is never overwritten.
pub(crate) fn missing_images(blobs: &Path, hashes: HashSet<String>) -> ApiResult<HashSet<String>> {
    let mut missing = HashSet::new();
    for hash in hashes {
        match read_checked(blobs, &hash, std::io::sink()) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.insert(hash);
            }
            Err(_) => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "damaged_revision",
                    "An image is damaged. Preserve a backup and restore the original before proceeding.",
                ));
            }
        }
    }
    Ok(missing)
}

/// Make a copied design's referenced images available to project consumers
/// (including history, AI and libraries). Never replace a different revision
/// or unpack unrelated payloads. Call only for a writable destination.
pub(crate) async fn pin_carried(
    store: &dyn BlobStore,
    project: &str,
    doc: &vangogh_schema::Document,
    carried: &vangogh_io::CarriedImages,
) -> ApiResult<()> {
    let _guard = crate::assets::lock_project(project).await;
    for hash in node_images(doc.nodes.values().map(AsRef::as_ref)) {
        if let Some(bytes) = carried.get(&hash) {
            store.put(project, bytes.clone()).await.map_err(crate::docs::store_err)?;
        }
    }
    Ok(())
}

/// A new image may wait this long for the layer that uses it (an upload before its
/// `image.place`, a pasted image for an AI request) before it can be collected.
pub const GRACE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
/// How often every project's unused images are collected (besides after a purge).
pub const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

mod collect;
pub(crate) use collect::sweep_project;
pub use collect::{collect, sweep};
#[cfg(test)]
mod tests {
    use super::*;

    /// A valid 2×1 PNG: a red and a blue pixel.
    pub const PNG_2X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8, 0xDD, 0x00, 0x00, 0x00,
        0x0F, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xC0, 0xC0, 0xF0, 0x1F, 0x00, 0x07, 0x00,
        0x01, 0xFF, 0x7E, 0x08, 0xB1, 0xD0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn inspects_images_by_their_bytes() {
        let info = inspect(PNG_2X1).unwrap();
        assert_eq!((info.width, info.height, info.mime), (2, 1, "image/png"));
        assert!(vangogh_schema::is_blob_hash(&info.hash));
        assert_eq!(inspect(b"<svg/>").unwrap_err().status, StatusCode::BAD_REQUEST);
        assert_eq!(inspect(b"").unwrap_err().status, StatusCode::BAD_REQUEST);
        assert_eq!(inspect(b"\x89PNG\r\n\x1a\nbroken").unwrap_err().message, "the image file is damaged");
    }

    #[test]
    fn sweeping_a_blank_project_neither_fails_nor_initializes_metadata() {
        let project = tempfile::tempdir().unwrap();
        let meta = project.path().join(".vangogh");
        assert_eq!(collect(&meta, &[], GRACE).unwrap(), 0);
        assert!(!meta.exists());
        assert!(collect(&project.path().join("missing/.vangogh"), &[], GRACE).is_err());
    }

    #[test]
    fn unused_images_are_collected_once_old_enough() {
        let project = tempfile::tempdir().unwrap();
        let meta = project.path().join(".vangogh");
        let blobs = meta.join("blobs");
        std::fs::create_dir_all(meta.join("drafts/F1")).unwrap();
        std::fs::create_dir_all(&blobs).unwrap();
        let (doc, draft, gone) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        for h in [&doc, &draft, &gone] {
            std::fs::write(blobs.join(h), b"img").unwrap();
        }
        std::fs::write(blobs.join(format!(".{gone}.tmp-1")), b"half").unwrap();
        let file = project.path().join("Home.vangogh");
        std::fs::write(&file, format!(r#"{{"fills":[{{"type":"image","hash":"{doc}"}}]}}"#)).unwrap();
        std::fs::write(meta.join("drafts/F1/R1.json"), format!(r#"{{"ops":["{draft}"]}}"#)).unwrap();
        let referrers = [file, meta.join("drafts"), meta.join("runs")];
        assert_eq!(collect(&meta, &referrers, GRACE).unwrap(), 0, "everything is new");
        assert_eq!(collect(&meta, &referrers, std::time::Duration::ZERO).unwrap(), 2);
        let left: std::collections::BTreeSet<String> =
            std::fs::read_dir(&blobs).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, [doc, draft].into_iter().collect(), "the file's and the draft's stay");
    }

    #[test]
    fn an_unlisted_design_and_unrelated_hidden_files_survive_collection() {
        let dir = tempfile::tempdir().unwrap();
        let meta = dir.path().join(".vangogh");
        let blobs = meta.join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        let hash = "d".repeat(64);
        let hidden = blobs.join(".photo.tmp-personal");
        std::fs::write(&hidden, b"unowned").unwrap();
        std::fs::write(blobs.join(&hash), b"keep").unwrap();
        std::fs::write(dir.path().join("Unlisted.vangogh"), &hash).unwrap();
        assert_eq!(collect(&meta, &[], std::time::Duration::ZERO).unwrap(), 0);
        assert!(hidden.exists());
        assert!(blobs.join(hash).exists());
    }

    #[test]
    fn incomplete_scans_never_collect_and_hashes_span_buffers() {
        let project = tempfile::tempdir().unwrap();
        let meta = project.path().join(".vangogh");
        let blobs = meta.join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        let hash = "b".repeat(64);
        let saved = blobs.join(&hash);
        let orphan = blobs.join("a".repeat(64));
        std::fs::write(&saved, b"keep").unwrap();
        std::fs::write(&orphan, b"orphan").unwrap();
        let file = project.path().join("Art.vangogh");
        let refs = std::slice::from_ref(&file);
        assert!(collect(&meta, refs, std::time::Duration::ZERO).is_err());
        assert!(orphan.exists());
        std::fs::write(&file, format!("{}{hash}", " ".repeat(16380))).unwrap();
        #[cfg(unix)]
        {
            let link = meta.join("drafts");
            std::os::unix::fs::symlink(&meta, &link).unwrap();
            assert!(collect(&meta, std::slice::from_ref(&link), std::time::Duration::ZERO).is_err());
            assert!(orphan.exists());
        }
        assert_eq!(collect(&meta, refs, std::time::Duration::ZERO).unwrap(), 1);
        assert!(saved.exists());
    }

    #[tokio::test]
    async fn stores_once_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let ws = std::sync::Arc::new(crate::workspace::Workspace::open(dir.path()).await.unwrap());
        let p = ws.create_project("P", "").await.unwrap().id;
        let store = vangogh_store::fs::FsStore::new(ws.clone());
        let a = put(&store, &p, PNG_2X1).await.unwrap();
        let meta = ws.project_meta_dir(&p).await.unwrap();
        let path = meta.join("blobs").join(&a.hash);
        std::fs::File::open(&path).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        let b = put(&store, &p, PNG_2X1).await.unwrap();
        assert_eq!(collect(&meta, &[], GRACE).unwrap(), 0, "duplicate uploads refresh the placement grace period");
        assert_eq!(a, b);
        let blobs = ws.project_meta_dir(&p).await.unwrap().join("blobs");
        assert_eq!(std::fs::read_dir(blobs).unwrap().count(), 1, "deduplicated, no temp files left");
        let (bytes, mime) = get(&store, &p, &a.hash).await.unwrap();
        assert_eq!((bytes.as_slice(), mime), (PNG_2X1, "image/png"));
        assert_eq!(get(&store, &p, &"0".repeat(64)).await.unwrap_err().status, StatusCode::NOT_FOUND);
        assert_eq!(get(&store, &p, "../etc").await.unwrap_err().status, StatusCode::BAD_REQUEST);
        assert_eq!(put(&store, &p, b"<svg/>").await.unwrap_err().status, StatusCode::BAD_REQUEST);
    }
}
