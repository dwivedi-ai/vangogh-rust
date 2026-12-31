//! Layout conversion and spacing corrections read inputs their operations
//! need not overwrite. Keep a digest for review and check each command
//! against its actual prerequisites when accepting a partial proposal.
use super::*;
use crate::layout::{PAINT_BOUNDS, SpacingCheck, first_on_top, paint_children};
use sha2::{Digest, Sha256};
use std::io::{BufWriter, Write};
use std::ops::Range;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct LayoutInput {
    // Preserve the original fields in saved conversion evidence.
    #[serde(flatten)]
    read: Measurement,
    // Live baseline, and only when different, the state the planner saw
    // after earlier edits in the same suggestion. Those can be rejected.
    digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    planned: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Measurement {
    Conversion(Geometry),
    Spacing { target: NodeId, check: SpacingCheck },
    Reparent { layer: NodeId, space: NodeId },
    MaskGroup { members: Vec<NodeId> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Geometry {
    parent: NodeId,
    // Plain-parent wrappers read only the span between the selected slots.
    span: Option<(NodeId, NodeId)>,
    // Moving a mask can reveal siblings just outside that span.
    #[serde(default)]
    mask: bool,
    paint: bool,
    #[serde(default)]
    removal: bool,
}

impl LayoutInput {
    fn capture(
        original: &Doc,
        prior: Option<&Doc>,
        staged: &Doc,
        op: &Op,
        spacing: Option<SpacingCheck>,
    ) -> Option<Self> {
        let before = prior.unwrap_or(original);
        let target = op.target();
        let read = match (op, spacing) {
            (Op::Create { node }, _) if node.kind == NodeKind::Group => {
                Measurement::MaskGroup { members: staged.children(target).to_vec() }
            }
            (Op::Move { id, parent, .. }, _) => {
                // A wrapper introduced by this command uses the source
                // parent's coordinates. Its own transform is in the Create.
                let space = if before.get(*parent).is_some() { *parent } else { before.get(*id)?.parent? };
                Measurement::Reparent { layer: *id, space }
            }
            (_, Some(check)) => Measurement::Spacing { target, check },
            (Op::Set { id, path, .. }, _) if path == "transform" => {
                Measurement::Reparent { layer: *id, space: before.get(*id)?.parent? }
            }
            _ => Measurement::Conversion(Geometry::capture(before, staged, target)?),
        };
        let mut input = Self { read, digest: None, planned: None };
        input.digest = input.signature(original);
        if prior.is_some() {
            let expected = input.signature(before)?;
            if input.digest.as_ref() != Some(&expected) {
                input.planned = Some(expected);
            }
        }
        Some(input)
    }

    fn signature(&self, doc: &Doc) -> Option<String> {
        match &self.read {
            Measurement::Conversion(geometry) => geometry.signature(doc),
            Measurement::Spacing { target, check } => check.signature(doc, *target),
            Measurement::MaskGroup { members } => {
                // Unchanged masks have no property write. A new or removed
                // mask within the selection would change what gets clipped.
                let mut hash = Sha256::new();
                for &id in members {
                    serde_json::to_writer(&mut hash, &doc.get(id)?.mask).unwrap();
                }
                Some(format!("{:x}", hash.finalize()))
            }
            Measurement::Reparent { layer, space } => {
                let node = doc.get(*layer)?;
                let parent = node.parent?;
                doc.get(*space)?;
                let mut hash = Sha256::new();
                serde_json::to_writer(&mut hash, &(parent, node.transform)).unwrap();
                if parent != *space {
                    // The new local transform depends on both bases and
                    // their relative origins, never a common translation.
                    let a = doc.world_transform(parent);
                    let b = doc.world_transform(*space);
                    for n in [a.a, a.b, a.c, a.d, b.a, b.b, b.c, b.d, a.e - b.e, a.f - b.f] {
                        hash.update(n.to_le_bytes());
                    }
                }
                Some(format!("{:x}", hash.finalize()))
            }
        }
    }
}

impl Geometry {
    fn capture(before: &Doc, staged: &Doc, frame: NodeId) -> Option<Self> {
        let (parent, span) = if before.get(frame).is_some() {
            (frame, None)
        } else {
            let parent = staged.get(frame)?.parent?;
            let members = staged.children(frame).iter().filter_map(|&id| before.get(id));
            let first = members.clone().min_by_key(|n| (&n.index, n.id))?;
            let last = members.max_by_key(|n| (&n.index, n.id))?;
            let span = before.get(parent)?.auto_layout.is_none().then_some((first.id, last.id));
            (parent, span)
        };
        let mask = span.is_some()
            && staged.children(frame).iter().any(|&id| staged.get(id).is_some_and(|n| n.visible && n.mask.is_some()));
        let removal = staged.get(frame)?.auto_layout.is_none();
        let mut input = Self { parent, span, mask, paint: false, removal };
        // A reversal with reverseZ keeps exactly the original paint order.
        // Only a permutation relies on the non-overlap of the painted boxes.
        let children = before.children(parent);
        input.paint = !removal
            && paint_children(before.get(parent)?, &children[input.range(children)?])
                .ne(paint_children(staged.get(frame)?, staged.children(frame)));
        Some(input)
    }

    fn range(&self, children: &[NodeId]) -> Option<Range<usize>> {
        let Some((first, last)) = self.span else { return Some(0..children.len()) };
        let start = children.iter().position(|&id| id == first)?;
        let end = children[start..].iter().position(|&id| id == last)?;
        Some(start..start + end + 1)
    }

    fn signature(&self, doc: &Doc) -> Option<String> {
        let parent = doc.get(self.parent)?;
        let mut hash = BufWriter::new(Sha256::new());
        if self.removal {
            // Removing reverseZ writes indices for the original children.
            // A new visible sibling would be left on the wrong side.
            for id in paint_children(parent, doc.children(self.parent)) {
                if doc.get(id)?.visible {
                    hash.write_all(&id.session.to_le_bytes()).unwrap();
                    hash.write_all(&id.counter.to_le_bytes()).unwrap();
                }
            }
            return Some(format!("{:x}", hash.into_inner().unwrap().finalize()));
        }
        serde_json::to_writer(
            &mut hash,
            &(parent.size, parent.layout, &parent.auto_layout, doc.layout_direction(self.parent)),
        )
        .unwrap();
        let children = doc.children(self.parent);
        let range = self.range(children)?;
        if self.mask {
            // An earlier mask would now clip the wrapper. The last selected
            // mask would stop clipping any following layer up to the next
            // mask. Keep only these two facts about unselected siblings.
            let visible = |id: &NodeId| doc.get(*id).filter(|n| n.visible);
            let masked = children[..range.start].iter().filter_map(visible).any(|n| n.mask.is_some());
            let masks_next = children[range.end..].iter().find_map(visible).is_some_and(|n| n.mask.is_none());
            hash.write_all(&[masked as u8, masks_next as u8]).unwrap();
        }
        // A permutation can rely on non-overlap even when the layout boxes
        // don't change. Compare exactly the extents the planner used, including
        // glyphs, strokes and overflowing descendants through open frames.
        let measure = if self.paint { Some(PAINT_BOUNDS.get()?) } else { None };
        for &id in &children[range] {
            let n = doc.get(id)?;
            hash.write_all(&id.session.to_le_bytes()).unwrap();
            hash.write_all(&id.counter.to_le_bytes()).unwrap();
            let t = n.transform;
            for value in [t.a, t.b, t.c, t.d, t.e, t.f, n.size.w, n.size.h] {
                hash.write_all(&value.to_le_bytes()).unwrap();
            }
            serde_json::to_writer(&mut hash, &(n.visible, n.layout, n.mask)).unwrap();
            if let Some(bounds) = measure.filter(|_| n.visible) {
                let rect = bounds(doc, n);
                for value in [rect.x, rect.y, rect.w, rect.h] {
                    hash.write_all(&value.to_le_bytes()).unwrap();
                }
            }
        }
        Some(format!("{:x}", hash.into_inner().unwrap().finalize()))
    }
}

// Match the operation that introduces the layout, even after partial review
// changes batch numbers or a subsequent command edits the same frame.
fn key(op: &Op) -> Option<String> {
    match op {
        Op::Create { node } if node.kind == NodeKind::Group => return Some(format!("{}/group", node.id)),
        Op::Create { node } if node.auto_layout.is_some() => {}
        Op::Set { path, .. } if path == "autoLayout" => {}
        Op::Move { id, parent, index } => return Some(format!("{id}/move/{parent}/{}", index.0)),
        // All writes to the same property are reviewed together. Count
        // these by field instead of hashing a transform for every sibling.
        Op::Set { id, path, .. } if matches!(path.as_ref(), "transform" | "boundVariables") => {
            return Some(format!("{id}/{path}"));
        }
        _ => return None,
    }
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, op).unwrap();
    Some(format!("{:x}", hash.finalize()))
}

// Identical writes to a property always travel together in partial review.
// Count their occurrences so an add → remove → add sequence cannot overwrite
// its first proof. Keep the original key for the first write in saved drafts.
fn occurrence(key: String, n: usize) -> String {
    if n == 0 { key } else { format!("{key}.{n}") }
}

type Counts = BTreeMap<String, usize>;

fn next_key(op: &Op, seen: &mut Counts) -> Option<String> {
    let key = key(op)?;
    let n = seen.entry(key.clone()).or_default();
    let value = occurrence(key, *n);
    *n += 1;
    Some(value)
}

impl Dependencies {
    /// Pick a correction as a whole. Two corrections can share a moved
    /// sibling and therefore the very same reviewable transform field.
    pub fn review_links(&self, live: &Doc, inputs: &[Op], batches: &[usize]) -> Vec<(usize, usize)> {
        let mut links = self.instance_links(live, inputs, batches);
        let stack =
            |read: &LayoutInput| matches!(read.read, Measurement::Spacing { check: SpacingCheck::Stack { .. }, .. });
        if !self.layouts.values().flatten().any(stack) {
            return links;
        }
        let mut seen = Counts::new();
        let mut adjacent = BTreeMap::<NodeId, Vec<NodeId>>::new();
        let mut start = 0;
        for &len in batches {
            let mut first = None;
            for (_, op) in Draft::direct_inputs(&inputs[start..start + len], &[len]) {
                let Op::Set { id, path, .. } = op else { continue };
                if path != "transform" {
                    continue;
                }
                let read = next_key(op, &mut seen).and_then(|key| self.layouts.get(&key)?.as_ref());
                if read.is_some_and(stack) {
                    first = Some(*id);
                } else if let Some(owner) = first {
                    adjacent.entry(owner).or_default().push(*id);
                    adjacent.entry(*id).or_default().push(owner);
                }
            }
            start += len;
        }
        // A property pick includes every write to that property. Give each
        // connected set one owner, even when gaps were fixed individually.
        let mut owners = BTreeMap::new();
        for (i, op) in Draft::direct_inputs(inputs, batches) {
            let Op::Set { id, path, .. } = op else { continue };
            if path != "transform" {
                continue;
            }
            if adjacent.contains_key(id) {
                let mut todo = vec![*id];
                while let Some(target) = todo.pop() {
                    if let Some(related) = adjacent.remove(&target) {
                        owners.insert(target, i);
                        todo.extend(related);
                    }
                }
            }
            if let Some(&owner) = owners.get(id)
                && inputs[owner].target() != *id
            {
                links.push((i, owner));
            }
        }
        links
    }

    pub(in crate::draft) fn layout_input(
        original: Option<&Doc>,
        doc: &Doc,
        tx: &Transaction,
        i: usize,
        op: &Op,
    ) -> bool {
        match op {
            Op::Move { id, parent, .. } => {
                let Some(original) = original else { return false };
                let Some(node) = doc.get(*id) else { return false };
                // Simple reorders use no coordinate conversion. Wrapper
                // positions already check the original transform through
                // the ordinary Set base, unless a prior edit changed it.
                node.kind.is_scene()
                    && node.parent != Some(*parent)
                    && tx.preserve_geometry != Some(*parent)
                    && (doc.get(*parent).is_some()
                        || (Draft::writes_position(&tx.ops, i, *id)
                            && original.get(*id).is_some_and(|n| n.transform != node.transform)))
            }
            Op::Set { id, path, .. } if path == "transform" => {
                if matches!(tx.spacing, Some(SpacingCheck::Stack { .. })) {
                    return i == 0;
                }
                // A later local position may have been authored inside
                // a proposed wrapper. It means something else outside it.
                original
                    .and_then(|d| d.get(*id))
                    .is_some_and(|n| doc.get(*id).is_some_and(|was| n.parent != was.parent))
                    && !(i > 0 && matches!(tx.ops[i - 1], Op::Move { id: moved, .. } if moved == *id))
            }
            Op::Set { path, .. } if path == "boundVariables" => {
                matches!(tx.spacing, Some(SpacingCheck::Minimum { .. }))
            }
            Op::Create { node } if node.kind == NodeKind::Group => {
                original.is_some() && matches!(tx.ops.get(i + 1), Some(Op::Move { parent, .. }) if *parent == node.id)
            }
            Op::Create { node } => tx.preserve_geometry == Some(node.id),
            Op::Set { id, path, value, .. } if path == "autoLayout" => {
                tx.preserve_geometry == Some(*id) || (value.is_null() && doc.get(*id).is_some_and(first_on_top))
            }
            _ => false,
        }
    }

    pub(in crate::draft) fn preserve_layout(
        &mut self,
        original: Option<&Doc>,
        before: Option<&Doc>,
        staged: &Doc,
        op: &Op,
        prior: usize,
        spacing: Option<SpacingCheck>,
    ) {
        if let Op::Create { node } = op
            && node.kind == NodeKind::Group
            && !staged.children(node.id).iter().any(|&id| staged.get(id).is_some_and(|n| n.mask.is_some()))
        {
            return;
        }
        if let Some(key) = key(op) {
            self.layouts.insert(
                occurrence(key, prior),
                original.and_then(|doc| LayoutInput::capture(doc, before, staged, op, spacing)),
            );
        }
    }

    pub(in crate::draft) fn check_layouts(
        &self,
        doc: &Doc,
        tx: &mut Transaction,
        advanced: bool,
        seen: &mut Counts,
    ) -> Result<(), DocError> {
        if self.layouts.is_empty() {
            return Ok(());
        }
        for (i, op) in Draft::direct_inputs(&tx.ops, &[tx.ops.len()]) {
            let Some(input) = next_key(op, seen).and_then(|k| self.layouts.get(&k)) else { continue };
            if matches!(op, Op::Create { node } if node.auto_layout.is_some())
                || matches!(op, Op::Set { path, value, .. } if path == "autoLayout" && !value.is_null())
            {
                tx.preserve_geometry = Some(op.target());
            }
            // The live input check already covered a first, independent batch.
            // Verify actual prerequisites when replaying a partial selection.
            if let Some(input) = input
                && (advanced || input.planned.is_some())
                && input.signature(doc).as_ref() != input.planned.as_ref().or(input.digest.as_ref())
            {
                return Err(DocError {
                    code: "conflict".into(),
                    op_index: i,
                    message: "This layout depends on other edits to these layers. Review them together or check the layout again.".into(),
                });
            }
        }
        Ok(())
    }

    pub(super) fn layout_conflict(&self, live: &Doc, op: &Op, seen: &mut Counts) -> bool {
        !self.layouts.is_empty()
            && next_key(op, seen)
                .and_then(|k| self.layouts.get(&k)?.as_ref())
                .is_some_and(|i| i.signature(live) != i.digest)
    }

    pub(super) fn advance_layouts(&mut self, before: &Doc, after: &Doc) {
        for input in self.layouts.values_mut().flatten() {
            if input.signature(before) == input.digest {
                let expected = input.planned.take().or(input.digest.take());
                input.digest = input.signature(after);
                input.planned = expected.filter(|value| Some(value) != input.digest.as_ref());
            }
        }
    }

    pub(in crate::draft) fn restage_layouts(&mut self, before: &Doc, ops: &[Op], seen: &mut Counts) {
        if self.layouts.is_empty() {
            return;
        }
        for (_, op) in Draft::direct_inputs(ops, &[ops.len()]) {
            if let Some(Some(input)) = next_key(op, seen).and_then(|key| self.layouts.get_mut(&key))
                && input.planned.is_some()
                && input.signature(before) != input.planned
            {
                // The remaining proposal no longer supplies an earlier edit.
                // Require the planned input on the canvas itself. Never adopt
                // the current (possibly unrelated) manual edit as a baseline.
                input.digest = input.planned.take();
            }
        }
    }

    pub(super) fn retain_layouts(&mut self, ops: &[Op], batches: &[usize]) {
        if !self.layouts.is_empty() {
            let mut seen = Counts::new();
            let needed: BTreeSet<_> =
                Draft::direct_inputs(ops, batches).filter_map(|(_, op)| next_key(op, &mut seen)).collect();
            self.layouts.retain(|k, _| needed.contains(k));
        }
    }
}
