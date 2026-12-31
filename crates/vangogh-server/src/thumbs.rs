//! File thumbnails for the file cards (TODO P1.7.3): `GET /api/files/:fileId/thumbnail`, and
//! one screen's (P1.7.3b: the Screens overview, Recent screens) with `?node=<screenId>`.
//!
//! Rendered with vangogh-render from the saved file, on a blocking thread, at most
//! [`MAX_W`]×[`MAX_H`] px, and kept in `<project>/.vangogh/thumbs/<fileId>.png` (a screen's in
//! `<fileId>-<session>_<counter>.png`).
//! An ancillary PNG chunk binds the image to the source's modification time
//! and rendering resources. One atomic write, even across concurrent saves.
//! With `?live=true` a layer's picture comes from the open document as it is now (the swap preview,
//! Assets: a main made or edited a moment ago, not saved yet) and isn't kept on disk.

use crate::AppState;
use crate::error::ApiResult;
use crate::workspace::blocking;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use vangogh_doc::Doc;
use vangogh_render::BlobDir;
use vangogh_schema::NodeId;

/// Largest thumbnail, px (the file cards show them at about half that, on 2× screens).
pub const MAX_W: f64 = 480.0;
pub const MAX_H: f64 = 360.0;

#[derive(Debug, Default, Deserialize)]
pub struct ThumbQuery {
    /// The file and font revision from `FileMeta.thumbnailUrl`: such a URL never changes content.
    #[serde(default)]
    pub v: Option<String>,
    /// A screen (or any layer) instead of the file's first screen.
    #[serde(default)]
    pub node: Option<NodeId>,
    /// With `node`: from the open document as it is now (falls back to the saved file when it
    /// isn't open). Not kept on disk; `v` (the client's document version) makes it immutable.
    #[serde(default)]
    pub live: bool,
    /// Pending direction. Never use the saved file cache for an unaccepted proposal.
    pub proposal: Option<String>,
    /// With `proposal`: the whole screen the change is on, not the changed layers (Home's
    /// review cards show the screen the suggestion changes).
    #[serde(default)]
    pub screen: bool,
}

/// `GET /api/files/:fileId/thumbnail` → PNG; 204 No Content while the file shows nothing (an
/// empty page isn't an error: the card keeps its placeholder, and browsers log nothing).
pub async fn thumbnail(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<ThumbQuery>,
) -> ApiResult<Response> {
    if let Some(run) = q.proposal {
        let png = proposal_thumbnail(&app, &file_id, &run, q.node, q.screen).await?;
        return Ok(thumbnail_response(png, "private, no-store"));
    }
    let mut thumb = app.ws.thumb_path(&file_id).await?;
    if let Some(n) = q.node {
        thumb.set_file_name(format!("{file_id}-{}_{}.png", n.session, n.counter));
    }
    let blobs = app.ws.blobs_dir(&file_id).await?;
    let open = match (q.live, q.node) {
        (true, Some(_)) => app.hub.loaded(&file_id).await,
        _ => None,
    };
    let source = match open {
        Some(d) => Saved::Live(app.hub.document(&d).await, d.carried.clone()),
        None => Saved::File(app.ws.file_paths(&file_id).await?.0),
    };
    let writable = match app.ws.ensure_file_writable(&file_id).await {
        Ok(()) => true,
        Err(error) if error.code == "read_only" => false,
        Err(error) => return Err(error),
    };
    let png = blocking(move || fresh_or_render(source, &thumb, &blobs, q.node, writable)).await?;
    let cache = if q.v.is_some() { "private, max-age=31536000, immutable" } else { "private, no-cache" };
    Ok(thumbnail_response(png, cache))
}

fn thumbnail_response(png: Option<Vec<u8>>, cache: &'static str) -> Response {
    match png {
        Some(png) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, cache)], png).into_response(),
        None => (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, cache)]).into_response(),
    }
}

// The review list can contain many alternatives. Limit simultaneous temporary
// views and drop each one after rendering. Never mutate the open document or
// install a preview in its run. Resolution can race a lazy image request.
async fn proposal_thumbnail(
    app: &AppState,
    file: &str,
    run: &str,
    layer: Option<NodeId>,
    screen: bool,
) -> ApiResult<Option<Vec<u8>>> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = SLOT.acquire().await.expect("thumbnail semaphore stays open");
    // Home asks for a waiting suggestion's preview while its file is closed (the hub unloads idle
    // files): load it, as the drafts awaiting review are restored with the document.
    let open = match app.hub.open(file).await {
        Ok(open) => open,
        Err(error) => {
            tracing::debug!(file, run, reason = error.message, "proposal preview unavailable: file not opened");
            return Ok(None);
        }
    };
    let blobs = app.ws.blobs_dir(file).await?;
    let draft = open
        .read_run(run, move |entry, live| {
            if entry.info.status != crate::runs::RunStatus::AwaitingReview {
                return None;
            }
            let draft = entry
                .review_draft(live)
                .inspect_err(|e| {
                    tracing::debug!(run = %entry.info.run_id, reason = %e.message, "proposal cannot be rendered");
                })
                .ok()?;
            let id = layer.or_else(|| proposal_crop(live, &draft, &entry.info.scope))?;
            let id = if screen { screen_of(draft.view(), id) } else { id };
            Some((draft, id))
        })
        .await;
    let (draft, id) = match draft {
        Ok(Some(Some(draft))) => draft,
        Ok(_) => return Ok(None),
        Err(error) => {
            tracing::warn!(run, reason = error.message, "proposal preview unavailable");
            return Ok(None);
        }
    };
    let carried = open.carried.clone();
    blocking(move || -> ApiResult<_> {
        let _permit = permit;
        let view = draft.view();
        let images = BlobDir::with_reader(blobs, crate::blobs::read_image).with_carried(carried);
        let png = view.get(id).filter(|n| n.kind.is_scene()).and_then(|_| render_layers(view, &[id], &images, None));
        drop(draft);
        crate::memory::give_back();
        Ok(png)
    })
    .await
}

/// A single-layer change uses its own crop. Related edits share their
/// nearest visible container. Never shrink a whole page of distant screens
/// into one thumbnail. For a deletion, show the surviving parent.
fn proposal_crop(live: &Doc, draft: &vangogh_doc::Draft, scope: &[NodeId]) -> Option<NodeId> {
    let view = draft.view();
    let visible = |id: &NodeId| view.get(*id).is_some_and(|n| n.visible && n.kind.is_scene());
    let mut changed = draft.input_ops().iter().filter_map(|op| {
        let id = op.target();
        let tree = if view.get(id).is_some() { view } else { live };
        std::iter::once(id).chain(tree.ancestors(id)).find(visible)
    });
    let Some(mut crop) = changed.next() else { return scope.iter().copied().find(visible) };
    for id in changed {
        while crop != id && !view.is_ancestor(crop, id) {
            if view.is_screen(crop) {
                return Some(crop);
            }
            let Some(parent) = view.get(crop)?.parent.filter(visible) else { return Some(crop) };
            crop = parent;
        }
    }
    Some(crop)
}

/// The screen that holds `id` (itself when it is one), or `id` when it is on no screen.
fn screen_of(view: &Doc, id: NodeId) -> NodeId {
    std::iter::once(id).chain(view.ancestors(id)).find(|a| view.is_screen(*a)).unwrap_or(id)
}

/// A file's saved document (or the open one, as it is now).
enum Saved {
    File(std::path::PathBuf),
    Live(vangogh_schema::Document, Arc<vangogh_io::CarriedImages>),
}

// A private ancillary chunk before IEND (PNG §5). Never parse or rewrite
// input images here. Only tag our own freshly encoded thumbnails.
const IEND: &[u8] = b"\0\0\0\0IEND\xaeB`\x82";

fn cache_tail(saved: std::time::SystemTime) -> Vec<u8> {
    use std::hash::{Hash, Hasher};
    let mut key = std::collections::hash_map::DefaultHasher::new();
    saved.hash(&mut key);
    vangogh_render::fonts::render_fingerprint().hash(&mut key);
    let mut tail = Vec::with_capacity(20 + IEND.len());
    tail.extend_from_slice(b"\0\0\0\x08vgFT");
    tail.extend_from_slice(&key.finish().to_be_bytes());
    tail.extend_from_slice(&crc32fast::hash(&tail[4..]).to_be_bytes());
    tail.extend_from_slice(IEND);
    tail
}

struct SavedDoc {
    doc: Doc,
    carried: Arc<vangogh_io::CarriedImages>,
}

/// A document read for a picture. The last picture drawn from it returns its memory to the system:
/// a read takes about twelve times the file's size.
struct Shared(Option<Arc<SavedDoc>>);

impl Shared {
    fn new(read: SavedDoc) -> Self {
        Self(Some(Arc::new(read)))
    }
}

impl std::ops::Deref for Shared {
    type Target = SavedDoc;
    fn deref(&self) -> &SavedDoc {
        self.0.as_ref().expect("taken only by drop")
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Some(last) = self.0.take().and_then(Arc::into_inner) {
            drop(last);
            crate::memory::give_back();
        }
    }
}

/// Read a saved file, or share the read another picture of the same version is being drawn from.
/// Home asks for a file's screens all at once: one read serves them, and files are read one at a
/// time, so memory follows the largest file and not the number of pictures.
fn read_saved(file: &FsPath, version: Option<&[u8]>) -> ApiResult<Shared> {
    type Reads = HashMap<PathBuf, (Vec<u8>, Weak<SavedDoc>)>;
    static READS: Mutex<Option<Reads>> = Mutex::new(None);
    let mut reads = READS.lock().unwrap_or_else(PoisonError::into_inner);
    let reads = reads.get_or_insert_default();
    if let Some((at, read)) = reads.get(file)
        && Some(at.as_slice()) == version
        && let Some(read) = read.upgrade()
    {
        return Ok(Shared(Some(read)));
    }
    let (mut doc, carried) = vangogh_io::load_with_images(file)?;
    doc.remeasure_text(None).map_err(|e| crate::error::ApiError::internal(e.message))?;
    let read = Arc::new(SavedDoc { doc, carried: carried.into() });
    reads.retain(|_, (_, read)| read.strong_count() > 0);
    if let Some(version) = version {
        reads.insert(file.to_owned(), (version.to_owned(), Arc::downgrade(&read)));
    }
    Ok(Shared(Some(read)))
}

/// The saved thumbnail if the file hasn't changed since, else a new one (saved too): of `node`,
/// or of the file at a glance.
fn fresh_or_render(
    source: Saved,
    thumb: &FsPath,
    blobs: &FsPath,
    node: Option<NodeId>,
    writable: bool,
) -> ApiResult<Option<Vec<u8>>> {
    // Never follow user-supplied cache directory symlinks on a copied project.
    let cache = match &source {
        Saved::File(file) if !thumb.ancestors().take(3).any(FsPath::is_symlink) => {
            std::fs::metadata(file).and_then(|m| m.modified()).ok().map(cache_tail)
        }
        _ => None,
    };
    if let Some(tail) = &cache
        && let Ok(png) = std::fs::read(thumb)
        && png.ends_with(tail)
    {
        return Ok(Some(png));
    }
    let read = match source {
        Saved::File(file) => read_saved(&file, cache.as_deref())?,
        Saved::Live(document, carried) => {
            let doc = Doc::from_document(document).map_err(|e| crate::error::ApiError::internal(e.message))?;
            Shared::new(SavedDoc { doc, carried })
        }
    };
    let SavedDoc { doc, carried } = &*read;
    let images = BlobDir::with_reader(blobs, crate::blobs::read_image).with_carried(carried.clone());
    let png = match node {
        Some(id) if doc.get(id).is_none_or(|n| !n.kind.is_scene()) => {
            return Err(crate::error::ApiError::not_found(format!("no layer {id} in this file")));
        }
        Some(id) => render_layers(doc, &[id], &images, None),
        None => render_page(doc, &images),
    };
    let Some(mut png) = png else { return Ok(None) };
    if let Some(tail) = cache
        && writable
        && png.ends_with(IEND)
    {
        png.truncate(png.len() - IEND.len());
        png.extend_from_slice(&tail);
        if let Some(dir) = thumb.parent() {
            std::fs::create_dir_all(dir)?;
        }
        vangogh_io::write_atomic(thumb, &png)?;
    }
    Ok(Some(png))
}

/// What a file looks like at a glance: the first screen of its first page, or, without screens,
/// everything on that page — fitted into [`MAX_W`]×[`MAX_H`]. `None` when the page is empty.
pub fn render(doc: &Doc, blobs: &FsPath) -> Option<Vec<u8>> {
    render_page(doc, &BlobDir::with_reader(blobs, crate::blobs::read_image))
}

fn render_page(doc: &Doc, images: &BlobDir) -> Option<Vec<u8>> {
    let page = *doc.pages().first()?;
    let shown: Vec<NodeId> =
        doc.children(page).iter().copied().filter(|id| doc.get(*id).is_some_and(|n| n.visible)).collect();
    let ids = match shown.iter().find(|id| doc.get(**id).is_some_and(|n| n.screen.is_some())) {
        Some(screen) => vec![*screen],
        None => shown,
    };
    render_layers(doc, &ids, images, None)
}

/// Render `ids` together over a backdrop (the library preview).
pub(crate) fn render_layers_on(
    doc: &Doc,
    ids: &[NodeId],
    blobs: &FsPath,
    background: Option<vangogh_schema::Color>,
) -> Option<Vec<u8>> {
    render_layers(doc, ids, &BlobDir::with_reader(blobs, crate::blobs::read_image), background)
}

fn render_layers(
    doc: &Doc,
    ids: &[NodeId],
    images: &BlobDir,
    background: Option<vangogh_schema::Color>,
) -> Option<Vec<u8>> {
    let bounds = ids.iter().filter_map(|id| vangogh_render::export_bounds(doc, *id)).reduce(|a, b| a.union(&b))?;
    if bounds.w <= 0.0 || bounds.h <= 0.0 {
        return None;
    }
    // Small layers aren't blown up past 2× (they would only blur).
    let scale = (MAX_W / bounds.w).min(MAX_H / bounds.h).min(2.0) as f32;
    let rendered = vangogh_render::render_on(doc, images, ids, scale, vangogh_render::ImageFormat::Png, background);
    if let Some((hash, reason)) = images.first_error() {
        tracing::warn!(hash, "No thumbnail because an image {reason}");
        return None;
    }
    match rendered {
        Ok(png) => Some(png),
        Err(e) => {
            tracing::warn!("no thumbnail: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_doc::{Actor, Draft, Op, Transaction};
    use vangogh_schema::{FractionalIndex, Node, NodeKind};

    #[test]
    fn pictures_of_one_saved_version_share_a_read_and_keep_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Home.vangogh");
        let none = vangogh_io::CarriedImages::default();
        vangogh_io::save_with_images(&file, Doc::new_with_page("Home").document(), &none).unwrap();
        let at = |r: &Shared| Arc::as_ptr(r.0.as_ref().unwrap());

        let first = read_saved(&file, Some(b"v1")).unwrap();
        let second = read_saved(&file, Some(b"v1")).unwrap();
        assert_eq!(at(&first), at(&second), "screens asked for together share one read");
        let saved_again = read_saved(&file, Some(b"v2")).unwrap();
        assert_ne!(at(&first), at(&saved_again), "a newer save is read again");

        let kept = Arc::downgrade(first.0.as_ref().unwrap());
        drop(first);
        assert!(kept.upgrade().is_some(), "still being drawn from");
        drop(second);
        assert!(kept.upgrade().is_none(), "the last picture frees it");
    }

    #[test]
    fn proposal_crops_group_related_edits_without_including_a_distant_screen() {
        let mut live = Doc::new_with_page("Checkout");
        let page = live.pages()[0];
        let frame = NodeId::new(1, 1);
        let group = NodeId::new(1, 2);
        let total = NodeId::new(1, 3);
        let action = NodeId::new(1, 4);
        let other = NodeId::new(1, 5);
        let create =
            |id, kind, parent| Op::create(Node::new(id, kind, Some(parent), FractionalIndex::first(), "Layer"));
        let tx = |ops| Transaction::new(ops, Actor::System, "change");
        live.apply(tx(vec![
            create(frame, NodeKind::Frame, page),
            create(group, NodeKind::Frame, frame),
            create(total, NodeKind::Rectangle, group),
            create(action, NodeKind::Rectangle, group),
            create(other, NodeKind::Frame, page),
        ]))
        .unwrap();
        let mut draft = Draft::new(&live);
        for (id, expected) in [(total, total), (action, group), (other, frame)] {
            draft.apply(tx(vec![Op::set(id, "opacity", 0.7)])).unwrap();
            assert_eq!(proposal_crop(&live, &draft, &[frame]), Some(expected));
        }
        let mut draft = Draft::new(&live);
        draft.apply(tx(vec![Op::Delete { id: total }])).unwrap();
        assert_eq!(proposal_crop(&live, &draft, &[frame]), Some(group));
    }

    #[test]
    fn a_screen_preview_shows_the_whole_screen_the_change_is_on() {
        let mut live = Doc::new_with_page("Checkout");
        let page = live.pages()[0];
        let (screen, group, total, loose) =
            (NodeId::new(1, 1), NodeId::new(1, 2), NodeId::new(1, 3), NodeId::new(1, 4));
        let create =
            |id, kind, parent| Op::create(Node::new(id, kind, Some(parent), FractionalIndex::first(), "Layer"));
        live.apply(Transaction::new(
            vec![
                create(screen, NodeKind::Frame, page),
                create(group, NodeKind::Frame, screen),
                create(total, NodeKind::Rectangle, group),
                create(loose, NodeKind::Rectangle, page),
            ],
            Actor::System,
            "build",
        ))
        .unwrap();
        assert!(live.is_screen(screen));
        assert_eq!(screen_of(&live, total), screen);
        assert_eq!(screen_of(&live, screen), screen);
        assert_eq!(screen_of(&live, loose), loose);
    }
}
