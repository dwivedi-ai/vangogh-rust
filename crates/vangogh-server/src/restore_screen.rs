//! "Restore this screen" (PLAN-P5-P6 5.14, decision D33): put one screen back the way it was in a
//! version, from the Versions panel's preview — not the whole file.
//!
//! The screen's own layers come back (what was added since goes, what was removed or changed
//! returns, a layer moved into it since goes back where it was). **Today's component definitions
//! stay** by default: the screen's instances keep the overrides they had then, on today's mains
//! (the instance pass rebuilds them in the same transaction). The preview lists each component
//! the screen uses whose definition changed (or was deleted) since, with how many other screens
//! use it today; the person opts in per component ("Also restore Button — used on 12 other
//! screens"), and an opted-in main comes back for every screen that uses it. Variables and styles
//! the screen used that are gone today come back with it (nothing today is replaced).
//!
//! One transaction on the requesting session's undo history, computed by [`vangogh_doc::diff_ops`]
//! against a target document built from the live one; then a `restore` version is recorded.
//! Contract: docs/api/local-server-api.md § Versions ▸ Restore this screen.

use crate::AppState;
use crate::docs::DocState;
use crate::error::{ApiError, ApiResult, Json};
use crate::versions::{Made, Restored, title, version_document};
use crate::workspace::blocking;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use ts_rs::TS;
use vangogh_doc::{Doc, LayerChanges, Ref, refs_of};
use vangogh_schema::{Document, NodeId, NodeKind};
use vangogh_versions::CheckpointReason;

/// What restoring a screen from a version would do (the preview).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenRestorePlan {
    pub screen: NodeId,
    /// Its name in the version.
    pub name: String,
    /// Whether the file has it today (else restoring brings it back).
    pub exists: bool,
    /// The layers restoring it (with today's components) changes.
    pub layers: LayerChanges,
    /// Components the screen uses whose definition changed or went since: each an opt-in.
    pub components: Vec<ChangedComponent>,
}

/// A component the screen used whose definition is different today.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChangedComponent {
    /// The main component, or the component set of a variant.
    pub id: NodeId,
    pub name: String,
    /// Deleted since (restoring it brings it back).
    pub removed: bool,
    /// Other screens that use it today (they change too when it is restored).
    pub other_screens: usize,
    /// Its instances outside this screen today.
    pub other_instances: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenRestoreBody {
    /// The editing session (`welcome.sessionId`) whose undo history gets the restore.
    session: u32,
    /// Components (ids from the plan) to restore too; default none: today's stay.
    #[serde(default)]
    components: Vec<NodeId>,
}

/// The unit a component is restored as: its set when it is a variant, else itself.
fn unit(doc: &Doc, main: NodeId) -> NodeId {
    match doc.get(main).and_then(|m| m.parent).and_then(|p| doc.get(p)) {
        Some(p) if p.kind == NodeKind::ComponentSet => p.id,
        _ => main,
    }
}

/// The screen (top-level frame) a layer is in.
fn screen_of(doc: &Doc, id: NodeId) -> Option<NodeId> {
    std::iter::once(id).chain(doc.ancestors(id)).find(|a| doc.is_screen(*a))
}

/// The main components a unit holds (a set's variants, or the main itself).
fn mains_of(doc: &Doc, unit: NodeId) -> Vec<NodeId> {
    match doc.get(unit).map(|n| n.kind) {
        Some(NodeKind::ComponentSet) => doc.children(unit).to_vec(),
        Some(NodeKind::Component) => vec![unit],
        _ => vec![],
    }
}

/// Whether `id`'s subtree is the same in both (same layers, equal).
fn same_subtree(a: &Doc, b: &Doc, id: NodeId) -> bool {
    let (sa, sb) = (a.subtree(id), b.subtree(id));
    sa.len() == sb.len()
        && sa.iter().all(|n| match (a.document().nodes.get(n), b.document().nodes.get(n)) {
            (Some(x), Some(y)) => Arc::ptr_eq(x, y) || x == y,
            _ => false,
        })
}

/// The components `screen` (in `version`) uses whose definitions differ in `live`.
pub fn changed_components(live: &Doc, version: &Doc, screen: NodeId) -> Vec<ChangedComponent> {
    let mut units = BTreeSet::new();
    for id in version.subtree(screen) {
        if let Some(i) = version.get(id).and_then(|n| n.instance.as_ref())
            && version.get(i.component_id).is_some()
        {
            units.insert(unit(version, i.component_id));
        }
    }
    let mut out = vec![];
    for u in units {
        let removed = live.get(u).is_none();
        if !removed && same_subtree(live, version, u) {
            continue;
        }
        let mut screens = BTreeSet::new();
        let mut instances = 0;
        for m in mains_of(live, u) {
            for user in live.users_of(&Ref::Component(m)) {
                let s = screen_of(live, user);
                // Copies inside other instances follow theirs; count the instances placed by hand.
                if s == Some(screen) || live.get(user).is_some_and(|n| n.instance_source.is_some()) {
                    continue;
                }
                instances += 1;
                if let Some(s) = s {
                    screens.insert(s);
                }
            }
        }
        out.push(ChangedComponent {
            id: u,
            name: version.get(u).map(|n| n.name.clone()).unwrap_or_default(),
            removed,
            other_screens: screens.len(),
            other_instances: instances,
        });
    }
    out
}

/// The document `live` becomes when `screen` is restored from `version` (and the component units
/// in `components` with it). Err when `screen` isn't a screen in the version, or a component
/// asked for isn't one the screen uses.
pub fn screen_target(live: &Doc, version: &Doc, screen: NodeId, components: &[NodeId]) -> Result<Document, String> {
    if !version.is_screen(screen) {
        return Err(format!("{screen} isn't a screen in that version"));
    }
    let offered: BTreeSet<NodeId> = changed_components(live, version, screen).into_iter().map(|c| c.id).collect();
    if let Some(c) = components.iter().find(|c| !offered.contains(c)) {
        return Err(format!("{c} isn't a component of this screen that changed since"));
    }
    let ver = &version.document().nodes;
    let mut nodes = live.document().nodes.clone();
    let mut restored: BTreeSet<NodeId> = BTreeSet::new();
    // The screen, then the opted-in components: their layers as they were; what joined them since
    // goes back where the version had it, or goes.
    for root in std::iter::once(screen).chain(components.iter().copied()) {
        let then: BTreeSet<NodeId> = version.subtree(root).into_iter().collect();
        let now: Vec<NodeId> = if live.get(root).is_some() { live.subtree(root) } else { vec![] };
        for id in &then {
            nodes.insert(*id, Arc::clone(&ver[id]));
            restored.insert(*id);
        }
        for id in now.into_iter().filter(|id| !then.contains(id)) {
            match ver.get(&id) {
                // Elsewhere in the version: back there (its parent is checked below).
                Some(n) if !restored.contains(&id) => {
                    nodes.insert(id, Arc::clone(n));
                }
                _ => {
                    nodes.remove(&id);
                }
            }
        }
    }
    // What those layers need that the file doesn't have today: their page (and sections),
    // variables, collections, styles — as the version had them. Today's are never replaced.
    let mut queue: Vec<NodeId> = restored.into_iter().collect();
    while let Some(id) = queue.pop() {
        let Some(n) = nodes.get(&id).cloned() else { continue };
        let defs = refs_of(&n).into_iter().filter_map(|r| match r {
            Ref::Variable(v) | Ref::Style(v) | Ref::Collection(v) => Some(v),
            _ => None,
        });
        for need in n.parent.into_iter().chain(defs) {
            if !nodes.contains_key(&need)
                && let Some(t) = ver.get(&need)
            {
                nodes.insert(need, Arc::clone(t));
                queue.push(need);
            }
        }
    }
    // A layer whose parent is gone (removed above, nowhere in the version) goes with it.
    loop {
        let orphans: Vec<NodeId> = nodes
            .iter()
            .filter(|(_, n)| n.parent.is_some_and(|p| !nodes.contains_key(&p)))
            .map(|(id, _)| *id)
            .collect();
        if orphans.is_empty() {
            break;
        }
        for id in orphans {
            nodes.remove(&id);
        }
    }
    Ok(Document { nodes, ..live.document().clone() })
}

struct ScreenOps {
    ops: Vec<vangogh_doc::Op>,
    layers: LayerChanges,
}

/// [`screen_target`] as ops on `live`, and what they change once applied (the instance pass
/// rebuilds the screen's instances from today's mains, so this is measured after a dry run).
fn plan_ops(
    live: &Doc,
    version: &Doc,
    screen: NodeId,
    components: &[NodeId],
) -> ApiResult<(ScreenOps, HashSet<String>)> {
    let conflict =
        |e: String| ApiError::new(StatusCode::CONFLICT, "conflict", format!("this screen can't be restored: {e}"));
    let target = screen_target(live, version, screen, components).map_err(|e| {
        if e.contains("isn't a screen") || e.contains("isn't a component") {
            ApiError::bad_request(e)
        } else {
            conflict(e)
        }
    })?;
    let ops = vangogh_doc::diff_ops(live, &target).map_err(conflict)?;
    let mut dry = live.clone();
    if !ops.is_empty() {
        dry.apply(vangogh_doc::Transaction::new(ops.clone(), vangogh_doc::Actor::System, "restore screen (preview)"))
            .map_err(|e| conflict(e.message))?;
    }
    // Include the resulting screen, selected components and any other
    // layers restored by the transaction (e.g. missing style definitions).
    // An unrelated historical screen may legitimately have missing images.
    let roots = std::iter::once(screen).chain(components.iter().copied());
    let mut images = crate::blobs::node_images(roots.flat_map(|id| dry.subtree(id)).filter_map(|id| dry.get(id)));
    images.extend(crate::blobs::node_images(dry.document().nodes.iter().filter_map(|(id, node)| {
        let old = live.document().nodes.get(id);
        old.is_none_or(|previous| !Arc::ptr_eq(previous, node) && previous != node).then_some(node.as_ref())
    })));
    let layers = LayerChanges::between(live.document(), dry.document());
    Ok((ScreenOps { ops, layers }, images))
}

fn version_doc(target: Document) -> ApiResult<Doc> {
    Doc::from_document(target).map_err(|e| ApiError::internal(format!("that version doesn't load: {}", e.message)))
}

/// The live document as it is now.
async fn snapshot(d: &crate::docs::OpenDoc) -> Doc {
    d.state.lock().await.doc.clone()
}

/// `GET /api/files/:fileId/versions/:versionId/screens/:screenId` → [`ScreenRestorePlan`].
/// Worked out on a snapshot, off the document's lock (it reads the whole file); a preview puts
/// no images back.
pub async fn plan(
    State(app): State<AppState>,
    Path((file_id, vid, screen)): Path<(String, String, NodeId)>,
) -> ApiResult<Json<ScreenRestorePlan>> {
    let (_, then) = version_document(&app, &file_id, vid).await?;
    let d = app.hub.open(&file_id).await?;
    let live = snapshot(&d).await;
    blocking(move || -> ApiResult<ScreenRestorePlan> {
        let version = version_doc(then)?;
        let (ScreenOps { layers, .. }, _) = plan_ops(&live, &version, screen, &[])?;
        Ok(ScreenRestorePlan {
            screen,
            name: version.get(screen).map(|n| n.name.clone()).unwrap_or_default(),
            exists: live.get(screen).is_some(),
            layers,
            components: changed_components(&live, &version, screen),
        })
    })
    .await
    .map(Json)
}

/// `POST /api/files/:fileId/versions/:versionId/screens/:screenId/restore` → [`Restored`].
/// The ops are worked out on the live file (`versions::plan_current`).
pub async fn restore(
    State(app): State<AppState>,
    Path((file_id, vid, screen)): Path<(String, String, NodeId)>,
    Json(body): Json<ScreenRestoreBody>,
) -> ApiResult<Json<Restored>> {
    let (info, then) = version_document(&app, &file_id, vid).await?;
    let version = blocking(move || version_doc(then)).await?;
    let name = version.get(screen).map(|n| n.name.clone()).unwrap_or_default();
    let d = app.hub.open(&file_id).await?;
    let components = body.components;
    let (mut guard, ScreenOps { ops, layers }) =
        crate::versions::plan_current(&app, &d, &info.id, body.session, move |live| {
            plan_ops(&live, &version, screen, &components)
        })
        .await?;
    let st: &mut DocState = &mut guard;
    if !st.sessions.contains_key(&body.session) {
        return Err(vangogh_commands::CommandError::new("no_session", "session has ended").into());
    }
    if ops.is_empty() {
        let s = &st.sessions[&body.session];
        let (can_undo, can_redo) = (s.history.can_undo(), s.history.can_redo());
        return Ok(Json(Restored { tx_id: None, layers, version: None, can_undo, can_redo }));
    }
    // What people did since the last version becomes a version of its own first.
    let _ = app.hub.versions.record_pending(&d, &st.doc, CheckpointReason::Idle);
    let label = format!("Restore “{name}” from: {}", title(&info));
    let committed = crate::docs::apply_ops_locked(&d, st, body.session, ops, &label).await?;
    let summary = format!("Restored “{name}” from “{}”", title(&info));
    let rx = app.hub.versions.record(&d, &st.doc, Made::Restore { from: info.id.clone(), summary });
    drop(guard);
    let version = crate::versions::restore_version(rx).await;
    Ok(Json(Restored {
        tx_id: committed.event.map(|e| e.tx.id.clone()),
        layers,
        version,
        can_undo: committed.can_undo,
        can_redo: committed.can_redo,
    }))
}
