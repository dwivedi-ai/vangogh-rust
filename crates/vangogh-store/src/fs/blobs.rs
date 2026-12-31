//! Bounded image access shared by the store, exporters and backup verification.
use super::{FsStore, blocking, layout, open_regular, publish_immutable, reject_link};
use crate::{BlobMeta, BlobStore, Error, Result, check_hash};
use async_trait::async_trait;
use std::path::Path;

pub use vangogh_io::MAX_BLOB_BYTES;

/// Verify the exact revision on a blocking thread. Backups discard the bytes,
/// while exports consume them only after the entire digest has matched.
pub fn read_checked(dir: &Path, hash: &str, mut output: impl std::io::Write) -> std::io::Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::{self, Read};

    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid image revision");
    if !crate::is_blob_hash(hash)
        || !dir.parent().ok_or_else(invalid)?.symlink_metadata()?.is_dir()
        || !dir.symlink_metadata()?.is_dir()
    {
        return Err(invalid());
    }
    let mut file = open_regular(&dir.join(hash))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_BLOB_BYTES as u64 {
        return Err(invalid());
    }
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    let mut size = 0;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        size += count;
        if size > MAX_BLOB_BYTES {
            return Err(invalid());
        }
        digest.update(&buffer[..count]);
        output.write_all(&buffer[..count])?;
    }
    if format!("{:x}", digest.finalize()) != hash {
        return Err(invalid());
    }
    Ok(())
}

/// Native renders and attachments must consume the pinned bytes, even if an
/// original or another project's file exists at a similar path.
pub fn read_image(dir: &Path, hash: &str) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    read_checked(dir, hash, &mut bytes)?;
    Ok(bytes)
}

impl FsStore {
    async fn store_blob(&self, project: &str, bytes: Vec<u8>, upload: bool) -> Result<String> {
        if bytes.len() > MAX_BLOB_BYTES {
            return Err(Error::Invalid("images can be at most 32 MB".into()));
        }
        let meta = layout::meta_dir(&self.layout.writable_project(project).await?);
        reject_link(&meta)?;
        reject_link(&layout::blobs(&meta))?;
        blocking(move || {
            let hash = crate::sha256_hex(&bytes);
            publish_immutable(&layout::blob(&meta, &hash), &bytes, upload)?;
            Ok(hash)
        })
        .await
    }
}

#[async_trait]
impl BlobStore for FsStore {
    async fn put(&self, project: &str, bytes: Vec<u8>) -> Result<String> {
        self.store_blob(project, bytes, false).await
    }

    async fn put_upload(&self, project: &str, bytes: Vec<u8>) -> Result<String> {
        self.store_blob(project, bytes, true).await
    }

    async fn get(&self, project: &str, hash: &str) -> Result<Option<Vec<u8>>> {
        check_hash(hash)?;
        let dir = layout::blobs(&self.project_meta(project).await?);
        let hash = hash.to_owned();
        blocking(move || {
            let mut bytes = Vec::new();
            match read_checked(&dir, &hash, &mut bytes) {
                Ok(()) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    Err(Error::Corrupt(format!("Invalid image revision {hash}")))
                }
                Err(e) => Err(e.into()),
            }
        })
        .await
    }

    async fn exists(&self, project: &str, hash: &str) -> Result<bool> {
        check_hash(hash)?;
        let path = layout::blob(&self.project_meta(project).await?, hash);
        match tokio::fs::symlink_metadata(&path).await {
            Ok(m) if m.is_file() && m.len() <= MAX_BLOB_BYTES as u64 => Ok(true),
            Ok(_) => Err(Error::Corrupt(format!("Invalid image revision {hash}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    async fn list(&self, project: &str) -> Result<Vec<BlobMeta>> {
        let dir = layout::blobs(&self.project_meta(project).await?);
        blocking(move || {
            let read = match std::fs::read_dir(&dir) {
                Ok(read) => read,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
                Err(e) => return Err(e.into()),
            };
            let mut out = vec![];
            for entry in read {
                let e = entry?;
                let hash = e.file_name().to_string_lossy().into_owned();
                if !crate::is_blob_hash(&hash) {
                    continue; // an unfinished upload or unrelated entry
                }
                if !e.file_type()?.is_file() {
                    return Err(Error::Corrupt(format!("{} is not a regular image file", e.path().display())));
                }
                let m = e.metadata()?;
                let stored_at = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as i64);
                out.push(BlobMeta { hash, size: m.len(), stored_at });
            }
            out.sort_by(|a, b| a.hash.cmp(&b.hash));
            Ok(out)
        })
        .await
    }

    async fn delete(&self, project: &str, hash: &str) -> Result<()> {
        check_hash(hash)?;
        let meta = layout::meta_dir(&self.layout.writable_project(project).await?);
        reject_link(&meta)?;
        reject_link(&layout::blobs(&meta))?;
        match tokio::fs::remove_file(layout::blob(&meta, hash)).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
