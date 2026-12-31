//! Only free children of pages and sections can be placed after layout.
//! Their translation cannot resize a parent or change an instance override.

use super::*;
use crate::layout::{EPS, PAINT_BOUNDS};
use vangogh_geometry::Size;

/// Only the planning transaction carries placement. Review and replay use
/// the resulting Create ops, never a new search for space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    goal: Goal,
    pub(crate) within: Option<NodeId>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    Beside(NodeId, f64),
    Selection(Rect, f64),
    Check { bounds: Option<Rect>, selection: bool },
}

impl Placement {
    pub fn beside(source: NodeId, gap: f64) -> Self {
        Self { goal: Goal::Beside(source, gap), within: None }
    }

    pub fn selection(bounds: Rect, gap: f64) -> Self {
        Self { goal: Goal::Selection(bounds, gap), within: None }
    }

    pub(crate) fn check(bounds: Option<Rect>, within: Option<NodeId>, selection: bool) -> Self {
        Self { goal: Goal::Check { bounds, selection }, within }
    }
}

impl Transaction {
    /// Split review needs to recognize earlier members of a duplicated
    /// selection. A single creation and independent placements need no group.
    pub(crate) fn placement_group(&self) -> Option<NodeId> {
        let (&id, placement) = self.placements.first_key_value()?;
        (self.placements.len() > 1 && matches!(placement.goal, Goal::Selection(..))).then_some(id)
    }

    /// A new layer's coordinates must not reveal a board outside the caller's
    /// read scope. A new section has no existing neighbors inside it.
    pub fn restrict_placements(&mut self, doc: &Doc, readable: impl Fn(NodeId) -> bool) -> bool {
        if self.placements.is_empty() {
            return true;
        }
        for op in &self.ops {
            let Op::Create { node } = op else { continue };
            let Some(rule) = self.placements.get_mut(&node.id) else { continue };
            let Some(parent) = node.parent else { return false };
            if doc.get(parent).is_some() && !readable(parent)
                || matches!(rule.goal, Goal::Beside(src, _) if doc.get(src).is_some() && !readable(src))
            {
                return false;
            }
            rule.within = Some(doc.ancestors(parent).take_while(|&p| readable(p)).last().unwrap_or(parent));
        }
        true
    }
}

/// Reuse measured boxes only for the duration of one placement or review
/// pass. A new parent or read grant invalidates the set.
#[derive(Default)]
pub(crate) struct Occupied {
    scope: Option<(NodeId, Option<NodeId>)>,
    boxes: Vec<(NodeId, Rect)>,
    right: f64,
}

impl Occupied {
    fn add(&mut self, id: NodeId, bounds: Rect) {
        self.right = self.right.max(bounds.right());
        self.boxes.push((id, bounds));
    }

    /// A copy can extend beyond a section. Include the section's neighbors
    /// in the destination's parent space, skipping the section itself.
    pub(crate) fn measure(&mut self, doc: &Doc, parent: NodeId, within: Option<NodeId>, skip: impl Fn(NodeId) -> bool) {
        let scope = Some((parent, within));
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.boxes.clear();
        self.right = f64::NEG_INFINITY;
        let mut level = parent;
        let mut child = None;
        let mut t = Affine::IDENTITY;
        loop {
            for &id in doc.children(level) {
                if Some(id) == child || skip(id) {
                    continue;
                }
                if let Some(n) = doc.get(id)
                    && n.visible
                    && n.kind != NodeKind::Slice
                {
                    let mut b = doc.placement_bounds(n);
                    if t != Affine::IDENTITY {
                        b = t.mul(&Affine::translate(b.x, b.y)).bounds_of(Size::new(b.w, b.h));
                    }
                    self.add(id, b);
                }
            }
            let Some(n) = doc.get(level) else { break };
            if Some(level) == within || n.kind != NodeKind::Section {
                break;
            }
            let (Some(p), Some(inv)) = (n.parent, n.transform.invert()) else { break };
            t = t.mul(&inv);
            child = Some(level);
            level = p;
        }
    }

    pub(crate) fn overlapping(&self, area: Rect) -> impl Iterator<Item = NodeId> + '_ {
        // A batch extending a row can pass every existing layer. The rest
        // then costs a single comparison per review, regardless of page size.
        let boxes = if area.x < self.right { &self.boxes[..] } else { &[] };
        boxes.iter().filter_map(move |&(id, b)| {
            (b.x < area.right() && b.right() > area.x && b.y < area.bottom() && b.bottom() > area.y).then_some(id)
        })
    }
}

impl Doc {
    /// Include visible overflow and effects. Headless documents may have no
    /// renderer registered, in which case the layer box is all we know.
    pub(crate) fn placement_bounds(&self, node: &Node) -> Rect {
        PAINT_BOUNDS.get().map_or_else(|| node.transform.bounds_of(node.size), |measure| measure(self, node))
    }

    /// Resolve only this command's new boards, once their actual sizes are
    /// known. Save the resulting translation in their Create ops so undo is
    /// still Delete and replay never chooses a different position.
    pub(super) fn place(&mut self, tx: &mut Transaction) -> Result<(), DocError> {
        let mut pending = std::mem::take(&mut tx.placements);
        let mut row: Option<(_, Row)> = None;
        let mut occupied = Occupied::default();
        let mut remaining = pending.len();
        for (i, op) in tx.ops.iter_mut().enumerate() {
            if remaining == 0 {
                break;
            }
            let Op::Create { node } = op else { continue };
            let Some(&rule) = pending.get(&node.id) else { continue };
            remaining -= 1;
            let invalid =
                || DocError::new(i, "invalid_args", "Automatic placement needs a new layer on a page or section.");
            let parent = node.parent.and_then(|p| self.get(p)).ok_or_else(invalid)?;
            let n = self.get(node.id).ok_or_else(invalid)?;
            if !parent.kind.is_screen_parent() || node.parent != n.parent || node.transform != n.transform {
                return Err(invalid());
            }
            occupied.measure(self, parent.id, rule.within, |id| pending.contains_key(&id));
            let painted = self.placement_bounds(n);
            let (area, gap) = match rule.goal {
                Goal::Beside(_, gap) => (painted, gap),
                Goal::Selection(bounds, gap) => (bounds, gap),
                // A later authored move supersedes this temporary position.
                // Keep it out of the way of other placements in this batch.
                Goal::Check { bounds: None, .. } => continue,
                Goal::Check { bounds: Some(expected), selection } => {
                    let changed = [
                        painted.x - expected.x,
                        painted.y - expected.y,
                        painted.w - expected.w,
                        painted.h - expected.h,
                    ];
                    if changed.iter().any(|v| v.abs() > EPS) || occupied.overlapping(painted).next().is_some() {
                        return Err(DocError::new(i, "conflict", "The approved placement is no longer available."));
                    }
                    // Only copied selections may deliberately overlap. Independent
                    // instances can grow into a peer when a missing font loads.
                    if !selection {
                        pending.remove(&node.id);
                        if n.visible && remaining > 0 {
                            occupied.add(n.id, painted);
                        }
                    }
                    continue;
                }
            };
            pending.remove(&node.id);
            // Reuse a row until a narrower copy could fill an earlier hole.
            let size = Size::new(area.w, area.h);
            let key = (parent.id, rule, size.h);
            if row.as_ref().is_none_or(|(k, row)| *k != key || row.hole > size.w) {
                let boxes = occupied.boxes.iter().map(|&(_, b)| b);
                let anchor = match rule.goal {
                    Goal::Beside(source, _) if source == parent.id => Rect::union_all(boxes.clone()),
                    Goal::Beside(source, _) => std::iter::once(source)
                        .chain(self.ancestors(source))
                        .filter_map(|id| self.get(id))
                        .find(|n| n.parent == Some(parent.id))
                        .map(|n| self.placement_bounds(n)),
                    _ => Some(area),
                };
                row = Some((key, Row::new(anchor, size, gap, boxes)));
            }
            let row = &mut row.as_mut().unwrap().1;
            // Members of one selection all get the same translation.
            let dx = row.vacancy(size.w, matches!(rule.goal, Goal::Beside(..))) - area.x;
            let dy = row.y - area.y;
            let t = Affine { e: n.transform.e + dx, f: n.transform.f + dy, ..n.transform };
            if !t.is_finite() {
                return Err(DocError::new(i, "invalid_value", "No finite position beside that layer."));
            }
            if n.visible && remaining > 0 {
                occupied.add(n.id, Rect { x: painted.x + dx, y: painted.y + dy, ..painted });
            }
            if t != n.transform {
                Arc::make_mut(self.doc.nodes.get_mut(&node.id).expect("new layer")).transform = t;
                Arc::make_mut(node).transform = t;
            }
        }
        // An unchanged member accepted in a previous review has no Create
        // in this batch. It only participates in the collision exclusion.
        if remaining != 0 && pending.values().any(|p| !matches!(p.goal, Goal::Check { .. })) {
            return Err(DocError::new(0, "invalid_args", "Placement requires a Create op."));
        }
        Ok(())
    }
}

struct Row {
    y: f64,
    edge: Option<f64>,
    gap: f64,
    hole: f64,
    intervals: Vec<(f64, f64)>,
}

impl Row {
    /// Project obstacles crossing the destination's height onto this row.
    fn new(source: Option<Rect>, size: Size, fallback: f64, occupied: impl Iterator<Item = Rect>) -> Self {
        let y = source.map_or(0.0, |b| b.y);
        let edge = source.map(|b| b.right());
        let mut intervals = Vec::new();
        let mut gap = f64::INFINITY;
        for b in occupied {
            if b.bottom() <= y || b.y >= y + size.h {
                continue;
            }
            if let Some(s) = source
                && (b.y - y).abs() < EPS
            {
                // Room for a whole board is a vacancy, not an inferred gap.
                let separation = (b.x - s.right()).max(s.x - b.right());
                if separation > EPS && separation < s.w.min(size.w) {
                    gap = gap.min(separation);
                }
            }
            if b.right() > edge.unwrap_or(0.0) {
                intervals.push((b.x, b.right()));
            }
        }
        if !gap.is_finite() {
            gap = source.map_or(fallback, |b| fallback.min(b.w).min(b.h));
        }
        intervals.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        Self { y, edge, gap, hole: 0.0, intervals }
    }

    /// Walk the union once, consuming intervals in left-to-right order.
    fn vacancy(&mut self, width: f64, advance: bool) -> f64 {
        let x = loop {
            let Some(&(left, right)) = self.intervals.last() else {
                break self.edge.map_or(0.0, |x| x + self.gap);
            };
            let edge = self.edge.unwrap_or(0.0);
            let spare = left - edge - width;
            if spare > 0.0 {
                break self.edge.map_or(0.0, |x| x + self.gap.min(spare / 2.0));
            }
            self.intervals.pop();
            self.hole = self.hole.max(left - edge);
            self.edge = Some(edge.max(right));
        };
        if advance {
            self.hole = self.hole.max(x - self.edge.unwrap_or(0.0));
            self.edge = Some(x + width);
        }
        x
    }
}
