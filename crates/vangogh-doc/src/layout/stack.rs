//! A row or column of freely positioned siblings, in page space. Lint and
//! the command applying a suggested spacing edit must see the same neighbors.

use crate::Doc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vangogh_geometry::{Affine, Rect, Vec2};
use vangogh_schema::{Node, NodeId, NodeKind};

/// A measured input to a spacing edit. The commands emit ordinary transforms
/// and bindings, but a reviewer must still be looking at the same spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpacingCheck {
    Stack { parent: NodeId, start: NodeId },
    Minimum { cross: bool, variable: NodeId },
}

pub fn spacing_locked(doc: &Doc, id: NodeId) -> bool {
    std::iter::once(id).chain(doc.ancestors(id)).any(|id| doc.get(id).is_some_and(|n| n.locked))
}

impl SpacingCheck {
    pub(crate) fn signature(self, doc: &Doc, target: NodeId) -> Option<String> {
        if spacing_locked(doc, target) {
            return None;
        }
        let mut hash = Sha256::new();
        match self {
            Self::Stack { parent, start } => {
                let stack = FreeStack::current(doc, parent)?;
                let first = stack.items.iter().position(|c| c.0 == start)?;
                let moved = stack.items.iter().position(|c| c.0 == target)?;
                if moved <= first {
                    return None;
                }
                let unit = stack.unit?;
                hash.update(stack.order(first));
                hash.update(unit.x.to_le_bytes());
                hash.update(unit.y.to_le_bytes());
                // Include the stationary reference and all affected positions.
                // Translating the containing frame never changes these edges.
                let world = Affine { e: 0., f: 0., ..doc.world_transform(parent) };
                for &(id, _) in &stack.items[moved - 1..] {
                    let node = doc.get(id)?;
                    let bounds = world.mul(&node.transform).bounds_of(node.size);
                    let (pos, extent) = if stack.vertical { (bounds.y, bounds.h) } else { (bounds.x, bounds.w) };
                    hash.update(pos.to_le_bytes());
                    hash.update(extent.to_le_bytes());
                    if id != stack.items[moved - 1].0 {
                        hash.update([node.locked as u8]);
                    }
                }
            }
            Self::Minimum { cross, variable } => {
                let n = doc.get(target)?;
                let al = n.auto_layout.as_ref()?;
                let path = if cross { "autoLayout.crossGap" } else { "autoLayout.gap" };
                if !al.wrap || super::gap_distribution(n, path).is_none() {
                    return None;
                }
                // An unbound layer may inherit its mode from a parent. A
                // changed alias value need not touch either endpoint.
                let gap = if cross { al.cross_gap } else { al.gap };
                serde_json::to_writer(&mut hash, &(al.mode, gap, doc.resolve_variable(variable, target))).unwrap();
            }
        }
        Some(format!("{:x}", hash.finalize()))
    }
}

pub struct FreeStack {
    pub vertical: bool,
    pub items: Vec<(NodeId, Rect)>,
    /// One page pixel in parent coordinates. A near-singular transform can
    /// still be measured, but applying a page delta as a local one is unsafe.
    pub unit: Option<Vec2>,
    parent: NodeId,
}

impl FreeStack {
    /// The parent's ancestors must be visible. Callers with a scene index can
    /// pass the world transforms and page bounds they already have.
    pub fn measure<'a>(
        parent: &Node,
        world: Affine,
        children: impl Iterator<Item = (&'a Node, Affine, Rect)>,
    ) -> Option<Self> {
        let straight = |t: Affine| t.is_finite() && t.b.abs() < 1e-9 && t.c.abs() < 1e-9 && t.a > 0.0 && t.d > 0.0;
        if !straight(world)
            || !parent.visible
            || parent.auto_layout.is_some()
            || parent.instance_source.is_some()
            || !matches!(parent.kind, NodeKind::Frame | NodeKind::Component | NodeKind::Group)
        {
            return None;
        }
        let mut items = Vec::new();
        for (child, world, bounds) in children {
            if child.visible && child.kind.is_scene() && bounds.w > 0. && bounds.h > 0. {
                if !straight(world) {
                    return None;
                }
                items.push((child.id, bounds));
            }
        }
        if items.len() < 3 {
            return None;
        }
        for vertical in [true, false] {
            let across = |b: Rect| {
                if vertical { [b.x, b.x + b.w / 2.0, b.right()] } else { [b.y, b.y + b.h / 2.0, b.bottom()] }
            };
            let along = |b: Rect| if vertical { (b.y, b.bottom()) } else { (b.x, b.right()) };
            items.sort_by(|a, b| along(a.1).0.total_cmp(&along(b.1).0));
            let first = across(items[0].1);
            if items.windows(2).all(|w| along(w[1].1).0 >= along(w[0].1).1 - 0.01)
                && (0..3).any(|k| items.iter().all(|c| (across(c.1)[k] - first[k]).abs() <= 0.5))
            {
                let unit = Affine { e: 0., f: 0., ..world }
                    .invert()
                    .filter(Affine::is_finite)
                    .map(|inv| if vertical { Vec2::new(inv.c, inv.d) } else { Vec2::new(inv.a, inv.b) });
                return Some(Self { vertical, items, unit, parent: parent.id });
            }
        }
        None
    }

    /// Measure again against the current document before applying a correction.
    pub fn current(doc: &Doc, parent: NodeId) -> Option<Self> {
        if doc.ancestors(parent).any(|id| doc.get(id).is_none_or(|n| !n.visible)) {
            return None;
        }
        let world = doc.world_transform(parent);
        Self::measure(
            doc.get(parent)?,
            world,
            doc.children(parent).iter().map(|id| {
                let n = doc.get(*id).expect("child in document");
                let t = world.mul(&n.transform);
                (n, t, t.bounds_of(n.size))
            }),
        )
    }

    /// Gap after item i, in page pixels.
    pub fn gap(&self, i: usize) -> f64 {
        let (a, b) = (self.items[i].1, self.items[i + 1].1);
        if self.vertical { b.y - a.bottom() } else { b.x - a.right() }
    }

    /// A stale-edit guard shared by every correction on this suffix. Exact
    /// gaps are checked separately so independent corrections stay applicable.
    pub fn order(&self, start: usize) -> String {
        let mut hash = Sha256::new();
        hash.update([u8::from(self.vertical)]);
        for id in std::iter::once(self.parent).chain(self.items[start..].iter().map(|c| c.0)) {
            hash.update(id.session.to_le_bytes());
            hash.update(id.counter.to_le_bytes());
        }
        let digest = hash.finalize();
        format!("{:016x}", u64::from_le_bytes(digest[..8].try_into().unwrap()))
    }
}
