//! A saved proposal's geometry can outlive the font files it was measured with.
//! Refresh only the selected view. Its stored ops still own picks and conflict indices.
use super::*;
use crate::docs::OpenDoc;
use crate::wire::WelcomeDraft;
use std::collections::BTreeMap;
use vangogh_commands::CommandError;
use vangogh_schema::NodeId;

impl OpenDoc {
    pub(crate) async fn selected_preview(&self, id: &str) -> Result<Option<WelcomeDraft>, CommandError> {
        let snapshot = self
            .read_run(id, |run, live| {
                let (ops, base) = run.preview()?;
                let refresh = run.info.status == RunStatus::AwaitingReview
                    && !run.info.verification.as_ref().is_some_and(|v| v.fonts_current())
                    && ops.iter().any(|op| match op {
                        Op::Create { node } => node.text.is_some(),
                        Op::Set { id, path, .. } => path == "text" || live.get(*id).is_some_and(|n| n.text.is_some()),
                        _ => false,
                    });
                let replay = if refresh {
                    let batches = match &run.draft {
                        Some(draft) => draft.batch_lengths(),
                        None => &run.loaded()?.batches,
                    };
                    Some((Draft::reviewing(live, run.evidence().1), run.inputs().to_vec(), batches.to_vec()))
                } else {
                    None
                };
                let draft = WelcomeDraft {
                    run_id: run.info.run_id.clone(),
                    ops: ops.to_vec(),
                    base: base.clone(),
                    preview: None,
                    layout: None,
                };
                Some((draft, replay))
            })
            .await?
            .flatten();
        let Some((mut draft, replay)) = snapshot else { return Ok(None) };
        let Some((pending, inputs, batches)) = replay else { return Ok(Some(draft)) };
        // A retained proposal may have been read under the room lock. Replay outside it.
        tokio::task::spawn_blocking(move || {
            let actor = Actor::Agent { run_id: draft.run_id.clone() };
            let revision = vangogh_ai::fonts::revision();
            // A conflicting batch must not hide independent, still reviewable inputs.
            if let Ok(current) = restore_ops(pending, inputs, Some(&batches), actor)
                && revision == vangogh_ai::fonts::revision()
            {
                draft.layout = layout_delta(&draft.ops, &current);
            }
            Some(draft)
        })
        .await
        .map_err(|e| CommandError::new("storage_error", format!("Could not refresh the suggestion: {e}")))
    }
}

/// Last writes in either direction matter: a formerly derived size may now
/// match the base, leaving no size op in the freshly replayed transaction.
fn layout_delta(stored: &[Op], current: &Draft) -> Option<Vec<Op>> {
    fn geometry(op: &Op) -> Option<((NodeId, &'static str), &Op)> {
        match op {
            Op::Set { id, path, .. } if path == "size" => Some(((*id, "size"), op)),
            Op::Set { id, path, .. } if path == "transform" => Some(((*id, "transform"), op)),
            _ => None,
        }
    }
    let replay = current.staged_ops();
    // A changed component may materialize different children. Never graft
    // geometry from a different proposal onto the one the reviewer sees.
    let other = |op: &&Op| geometry(op).is_none();
    if stored == replay || !stored.iter().filter(other).eq(replay.iter().filter(other)) {
        return None;
    }
    let mut changed: BTreeMap<_, _> = stored.iter().filter_map(geometry).collect();
    for (key, op) in replay.iter().filter_map(geometry).collect::<BTreeMap<_, _>>() {
        if changed.insert(key, op) == Some(op) {
            changed.remove(&key);
        }
    }
    let mut delta = vec![];
    for (id, path) in changed.into_keys() {
        if let Some(n) = current.view().get(id) {
            delta.push(if path == "size" { Op::set(id, path, n.size) } else { Op::set(id, path, n.transform) });
        }
    }
    (!delta.is_empty()).then_some(delta)
}

#[test]
fn layout_clears_disappeared_writes_only_for_the_same_materialized_layers() {
    use vangogh_schema::{FractionalIndex, Node, NodeKind, Size};

    let base = Doc::new_with_page("Page");
    let id = NodeId::new(7, 1);
    let create =
        |id| Op::create(Node::new(id, NodeKind::Text, Some(base.pages()[0]), FractionalIndex::first(), "Text"));
    let mut current = Draft::new(&base);
    current.apply(Transaction::new(vec![create(id)], Actor::System, "layout")).unwrap();
    let size = current.view().get(id).unwrap().size;
    let mut stored = current.staged_ops().to_vec();
    stored.push(Op::set(id, "size", Size::new(777.0, 40.0)));
    assert_eq!(layout_delta(&stored, &current), Some(vec![Op::set(id, "size", size)]));
    let old_id = NodeId::new(7, 2);
    let stored = [create(old_id), Op::set(old_id, "size", Size::new(777.0, 40.0))];
    assert_eq!(layout_delta(&stored, &current), None);
}
