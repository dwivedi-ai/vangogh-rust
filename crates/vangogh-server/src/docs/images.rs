//! Clipboard and library transfers keep their links but must render independently of their
//! source. Only copy revisions actually introduced by the planned command. A missing pin may
//! come from one named workspace file or publication, never a search through other projects.
use super::{ApiError, ApiResult, CommandError, DocHub, DocState, OpenDoc, blocking, store_err};
use crate::blobs::node_images;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::MutexGuard;
use vangogh_doc::{Op, Ref};
use vangogh_io::CarriedImages;

pub(crate) struct ImageSource {
    file: String,
    version: Option<String>,
}

pub(crate) struct Transfer {
    source: ImageSource,
    hashes: HashSet<String>,
}

impl ImageSource {
    pub(crate) fn for_command(command: &str, args: &Value) -> Option<Self> {
        let source = match command {
            "node.paste" | "instance.create" | "instance.swap" => args.get("from")?,
            "library.import" | "library.update" => args,
            "library.swap" => args.get("to")?,
            _ => return None,
        };
        let file = source.get("file")?.as_str()?.to_owned();
        let version = source.get("version").and_then(Value::as_str).filter(|v| *v != "0").map(str::to_owned);
        Some(Self { file, version })
    }

    pub(crate) fn requested(self, ops: &[Op]) -> Option<Transfer> {
        let hashes = vangogh_doc::image_refs_in_ops(ops, None);
        (!hashes.is_empty()).then_some(Transfer { source: self, hashes })
    }
}

impl DocHub {
    /// Plan under the destination lock. Release it before touching another document or
    /// copying pixels. A concurrent edit invalidates the plan, never the person's edit.
    pub(crate) async fn transfer_images<'a>(
        &self,
        d: &'a OpenDoc,
        guard: MutexGuard<'a, DocState>,
        session: u32,
        transfers: Vec<Transfer>,
    ) -> Result<MutexGuard<'a, DocState>, CommandError> {
        if transfers.is_empty() {
            return Ok(guard);
        }
        let version = guard.doc.version();
        drop(guard);
        if let Some(error) = d.refuses() {
            return Err(error);
        }
        let command_error = |err: ApiError| CommandError::new(&err.code, err.message);
        d.check_write().await.map_err(command_error)?;
        for transfer in transfers {
            self.copy_missing_images(&d.project_id, transfer).await.map_err(command_error)?;
        }
        let guard = d.state.lock().await;
        if guard.doc.version() != version {
            return Err(CommandError::new("conflict", "The design changed while copying images. Try again."));
        }
        if !guard.sessions.contains_key(&session) {
            return Err(CommandError::new("no_session", "session has ended"));
        }
        Ok(guard)
    }

    async fn copy_missing_images(&self, destination: &str, transfer: Transfer) -> ApiResult<()> {
        // Re-pasting an image already owned here works even after its source goes away.
        let blobs = self.ws.project_meta_dir(destination).await?.join("blobs");
        let missing = blocking(move || crate::blobs::missing_images(&blobs, transfer.hashes)).await?;
        if missing.is_empty() {
            return Ok(());
        }
        let ImageSource { file, version } = transfer.source;
        let unavailable = || {
            ApiError::not_found(
                "The original design or an image it used is unavailable. Reconnect the source or restore the missing image.",
            )
        };
        let project = self.ws.project_of_file(&file).await.map_err(|_| unavailable())?;
        let (path, _) = self.ws.file_paths(&file).await?;
        blocking(move || vangogh_store::fs::open_regular(&path).map(drop)).await.map_err(|_| unavailable())?;
        let carried = if let Some(version) = version {
            let version = version.parse().map_err(|_| ApiError::bad_request("Invalid published library version."))?;
            let published = crate::libraries::published_images(&self.ws, &file, version).await?;
            if !missing.is_subset(&published) {
                return Err(unavailable());
            }
            None
        } else {
            let (authorized, images) = self.live_images(&file, missing.clone()).await?;
            if !authorized {
                return Err(unavailable());
            }
            Some(images)
        };
        // Keep memory bounded by one revision. Newly stored pins have the normal upload
        // grace period if the destination has changed or the command is interrupted.
        for hash in missing {
            let bytes = match carried.as_ref().and_then(|images| images.get(&hash)) {
                Some(image) => image.clone(),
                None => self
                    .blobs
                    .get(&project, &hash)
                    .await
                    .map_err(|e| match e {
                        vangogh_store::Error::Corrupt(_) => ApiError::new(
                            axum::http::StatusCode::CONFLICT,
                            "damaged_revision",
                            "The source image is damaged. Restore the original before copying.",
                        ),
                        e => store_err(e),
                    })?
                    .ok_or_else(unavailable)?,
            };
            crate::blobs::dimensions(&bytes)?;
            let _scan = crate::assets::lock_project(destination).await;
            let saved = self.blobs.put(destination, bytes).await.map_err(store_err)?;
            if saved != hash {
                return Err(ApiError::internal("The source image changed while it was being copied."));
            }
        }
        Ok(())
    }

    async fn live_images(&self, file: &str, mut missing: HashSet<String>) -> ApiResult<(bool, Arc<CarriedImages>)> {
        let (missing, images) = self
            .inspect_saved(file, move |doc, carried| {
                missing.retain(|hash| doc.users_of(&Ref::Image(hash.clone())).next().is_none());
                (missing, carried)
            })
            .await?;
        if missing.is_empty() {
            return Ok((true, images));
        }
        // Cut removed the original before paste. Scan the retained inverse operations
        // outside the lock. Their immutable entries are shared, even for large designs.
        let Some(source) = self.loaded(file).await else { return Ok((false, images)) };
        let histories: Vec<_> = source.state.lock().await.sessions.values().map(|s| s.history.clone()).collect();
        let available = blocking(move || -> ApiResult<_> {
            let retained = node_images(histories.iter().flat_map(|history| history.restorable_nodes()));
            Ok(missing.is_subset(&retained))
        })
        .await?;
        Ok((available, images))
    }
}
