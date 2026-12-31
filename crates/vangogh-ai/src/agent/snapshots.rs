//! One path for model turns and external calls. Hold references only: an
//! unchanged view costs no second picture, and no run needs a PNG cache.

use super::{Doc, Draft, Effect, Feedback, RunConfig, Spent, Value, unreadable};
use crate::snapshot::{Observation, View};
use serde::Deserialize;
use std::sync::Arc;
use vangogh_render::{BlobDir, fonts};
use vangogh_schema::NodeKind;

/// Delivered views an agent can still be pointed back to.
const MAX_REFERENCES: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reference {
    run: String,
    revision: String,
    number: usize,
    observation: Arc<Observation>,
}

impl Reference {
    pub(super) fn marked(&self) -> bool {
        self.observation.plan.marked()
    }

    /// Reopen only originals used by this view. A deleted or damaged
    /// revision must not turn a previous success into current evidence.
    fn check_images(&self, source: &BlobDir) -> Result<(), String> {
        for hash in &self.observation.images {
            if source.read(hash).is_none() {
                return Err(format!("Cannot verify image {hash}. Restore its revision or replace the fill."));
            }
        }
        Ok(())
    }
}

impl RunConfig {
    /// The image pixels this run may load: its blob store, through the
    /// host's checked reader when it has one, and images carried with the
    /// file.
    pub fn images(&self) -> BlobDir {
        use std::io::ErrorKind;
        let source = match (&self.blobs, self.blob_reader) {
            (Some(dir), Some(read)) => BlobDir::with_reader(dir, read),
            // Standalone hosts may not have the server's checked reader.
            (Some(dir), None) => BlobDir::with_reader(dir, |dir, hash| {
                let bytes = BlobDir::new(dir).read(hash).ok_or(ErrorKind::NotFound)?;
                if vangogh_io::sha256_hex(&bytes) != hash {
                    return Err(ErrorKind::InvalidData.into());
                }
                Ok(bytes)
            }),
            (None, _) => BlobDir::with_reader("", |_, _| Err(ErrorKind::NotFound.into())),
        };
        match &self.carried {
            Some(images) => source.with_carried(images.clone()),
            None => source,
        }
    }
}

impl Spent {
    pub(super) fn stale_snapshot(&self, doc: &Doc) -> Option<String> {
        crate::completion::stale_text(self.observations.iter().map(Arc::as_ref), doc)
    }

    pub(super) fn snapshot(
        &mut self,
        cfg: &RunConfig,
        draft: &Draft,
        input: &Value,
        feedback: &mut Feedback,
    ) -> Result<String, String> {
        let doc = draft.view();
        let view = View::deserialize(input).map_err(|e| format!("invalid_args: {e}"))?;
        let id = view.node;
        let node = doc.get(id).ok_or("invalid_args: node must be an existing layer id like \"3:17\"")?;
        // Slices render siblings on their page, even outside their subtree.
        if !cfg.can_read(doc, id)
            || (node.kind == NodeKind::Slice && !doc.page_of(id).is_some_and(|p| cfg.can_read(doc, p)))
        {
            return Err(unreadable(cfg));
        }
        if let Some(project) = &cfg.project_context {
            project.authorize()?;
        }
        let plan = view.plan(doc)?;
        let (w, h) = plan.size();
        let stamp = draft.stamp();
        let generation = self.font_generation.unwrap_or(cfg.font_generation);
        let images = cfg.images();
        let description = format!("{w}×{h} px at {}×", plan.scale);
        if !view.resend
            && let Some(previous) = self
                .references
                .iter()
                .rev()
                .find(|r| cfg.run_id == r.run && stamp == Some(&r.revision) && r.observation.plan == plan)
        {
            previous.check_images(&images)?;
            if generation != fonts::generation() {
                return Err("Fonts changed during lookup. Retry the snapshot.".into());
            }
            feedback.effect = Effect::Snapshot { view: previous.observation.clone(), delivered: false };
            return Ok(format!(
                "Same view of {id} as snapshot {} ({description}). No image sent. Use resend:true if needed.\ndraft revision {}",
                previous.number, previous.revision
            ));
        }
        let shot = plan.render(doc, Some(&images))?;
        if !shot.observation.is_empty() {
            if generation != fonts::generation() {
                return Err("Fonts changed while rendering. Retry the snapshot.".into());
            }
            self.observations.push(shot.observation.clone());
        }
        self.snapshots += 1;
        self.snapshot_pixels += plan.pixels();
        let mut text = format!("snapshot of {id}: {description} (snapshot {})", self.snapshots);
        if let Some(revision) = stamp {
            text.push_str(&format!("\ndraft revision {revision}"));
            if self.references.len() == MAX_REFERENCES {
                self.references.pop_front();
            }
            self.references.push_back(Reference {
                run: cfg.run_id.clone(),
                revision: revision.to_owned(),
                number: self.snapshots,
                observation: shot.observation.clone(),
            });
        }
        if !node.visible || node.opacity <= 0.0 {
            text.push_str("\nThis layer is hidden or transparent.");
        } else if doc.ancestors(id).any(|p| doc.get(p).is_some_and(|n| !n.visible || n.opacity <= 0.0)) {
            text.push_str("\nIsolated layer. An ancestor hides it on the page.");
        }
        for note in shot.fonts {
            text.push('\n');
            text.push_str(&note);
        }
        if !shot.legend.is_empty() {
            text.push_str("\nmarks:\n");
            text.push_str(&shot.legend);
        }
        feedback.effect = Effect::Snapshot { view: shot.observation, delivered: true };
        feedback.image = Some(shot.png);
        Ok(text)
    }
}
