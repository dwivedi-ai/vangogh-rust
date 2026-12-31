//! File-backed document and image storage for one local workspace.

use crate::workspace::Workspace;
use std::sync::Arc;
use vangogh_store::{BlobStore, DocStore};

#[derive(Clone)]
pub struct Storage {
    pub docs: Arc<dyn DocStore>,
    pub blobs: Arc<dyn BlobStore>,
}

impl Storage {
    pub fn local(ws: &Arc<Workspace>) -> Self {
        let fs = Arc::new(vangogh_store::fs::FsStore::new(ws.clone()));
        Self { docs: fs.clone(), blobs: fs }
    }
}
