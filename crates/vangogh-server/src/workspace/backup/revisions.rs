//! A byte-for-byte rescue copy can faithfully preserve missing or damaged pins.
//! Inspect the private staging directory during the existing checksum pass.
//! Count each stored image once and never prevent saving a rescue copy.
use super::valid_id;
use crate::{blobs, drafts::SavedDraft};
use std::collections::HashSet;
use std::io::{self, BufReader, Read};
use std::path::Path;

#[derive(Default)]
pub(super) struct Check<'a> {
    designs: HashSet<&'a str>,
    required: HashSet<String>,
    present: HashSet<String>,
    damaged: u64,
}

impl<'a> Check<'a> {
    pub fn new(designs: HashSet<&'a str>) -> Self {
        Self { designs, ..Self::default() }
    }

    pub fn file(&mut self, root: &Path, name: &str, size: u64, digest: &impl std::fmt::LowerHex) {
        if let Some(id) = name.strip_prefix(".vangogh/blobs/").filter(|id| vangogh_schema::is_blob_hash(id)) {
            self.present.insert(id.into());
            if size > blobs::MAX_BLOB_BYTES as u64 || format!("{digest:x}") != id {
                self.damaged += 1;
            }
            return;
        }
        if let Err(error) = self.read_pins(root, name) {
            tracing::warn!(%error, "Could not verify a backed-up design's image pins");
            self.damaged += 1;
        }
    }

    fn read_pins(&mut self, root: &Path, name: &str) -> io::Result<()> {
        let trashed = name.strip_prefix(".vangogh/trash/").is_some_and(|n| {
            n.ends_with(".vangogh") && !n.contains('/') && n.split_once(' ').is_some_and(|(id, _)| valid_id(id))
        });
        if trashed || self.designs.contains(name) {
            let mut text = String::new();
            vangogh_store::fs::open_regular(&root.join(name))?.read_to_string(&mut text)?;
            let (doc, carried) = vangogh_io::checked_unbundle(&text, name).map_err(io::Error::other)?;
            for (reference, _) in doc.refs() {
                if let vangogh_doc::Ref::Image(hash) = reference
                    && !carried.contains_key(hash)
                {
                    self.required.insert(hash.clone());
                }
            }
            return Ok(());
        }
        let Some(path) = name.strip_prefix(".vangogh/").and_then(|s| s.strip_suffix(".json")) else {
            return Ok(());
        };
        let mut parts = path.split('/');
        let (Some(kind), Some(file), Some(record), None) = (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Ok(());
        };
        if !valid_id(file) {
            return Ok(());
        }
        if kind == "drafts" && valid_id(record) {
            let file = vangogh_store::fs::open_regular(&root.join(name))?;
            let saved: SavedDraft = serde_json::from_reader(BufReader::new(file))?;
            for ops in [&saved.ops, &saved.reverse].into_iter().chain(saved.preview.as_ref()) {
                self.required.extend(vangogh_doc::image_refs_in_ops(ops, None));
            }
        } else if kind == "libraries"
            && let Ok(version) = record.parse::<u32>()
            && record == version.to_string()
        {
            let dir = root.join(".vangogh/libraries").join(file);
            let library = crate::libraries::read_version(&dir, version).map_err(|e| io::Error::other(e.message))?;
            self.required.extend(blobs::node_images(library.document.nodes.values().map(AsRef::as_ref)));
        }
        Ok(())
    }

    pub fn finish(mut self, root: &Path) -> (u64, u64) {
        let meta = root.join(".vangogh");
        if let Err(error) = crate::assets::index::retain_revisions(&meta, |id| {
            self.required.insert(id);
        }) {
            tracing::warn!(%error, "Could not verify the backup asset index");
            self.damaged += 1;
        }
        match vangogh_versions::unavailable_images(&meta, blobs::MAX_BLOB_BYTES, node_images) {
            Ok(missing) => self.required.extend(missing),
            Err(error) => {
                tracing::warn!(%error, "Could not verify versioned images in the backup");
                self.damaged += 1;
            }
        }
        self.required.retain(|hash| {
            let valid = vangogh_schema::is_blob_hash(hash);
            self.damaged += u64::from(!valid);
            valid
        });
        (self.required.difference(&self.present).count() as u64, self.damaged)
    }
}

fn node_images(key: &str, json: &[u8]) -> vangogh_versions::Result<HashSet<String>> {
    let Ok(id) = key.parse::<vangogh_schema::NodeId>() else { return Ok(HashSet::new()) };
    let node: vangogh_schema::Node =
        serde_json::from_slice(json).map_err(|e| vangogh_versions::Error::InvalidJson(e.to_string()))?;
    if node.id != id {
        return Err(vangogh_versions::Error::InvalidJson("Invalid image owner".into()));
    }
    Ok(blobs::node_images(std::iter::once(&node)))
}
