//! Boolean groups (P3.2): the outline of a `BooleanOp` node is its children's outlines combined
//! with Skia's path ops, live — union, subtract (bottom child minus the rest), intersect, exclude.
//! The result is drawn with the boolean node's own paints; `node.flatten` turns it into a vector.

use crate::memo::{Memo, memo};
use crate::{Scene, matrix, shape_path};
use skia_safe::{Path, PathFillType, PathOp, PathVerb as Verb};
use vangogh_geometry::Vec2;
use vangogh_geometry::path::PathEl;
use vangogh_schema::{BooleanOperation, Node, NodeId, NodeKind};

thread_local! {
    /// Outlines by boolean group, with the operation and the layers they were combined from.
    static OUTLINES: Memo<(Option<BooleanOperation>, Vec<Node>), Option<Path>> = Default::default();
}

/// A child's area in its parent's coordinates (the boolean group's space). Lines have none.
fn child_outline(scene: &dyn Scene, id: NodeId) -> Option<Path> {
    let n = scene.node(id)?;
    if !n.visible {
        return None;
    }
    let local = match n.kind {
        NodeKind::BooleanOp => outline(scene, id)?,
        NodeKind::Line => return None,
        _ => shape_path(n)?,
    };
    Some(local.with_transform(&matrix(&n.transform)))
}

/// The combined outline of boolean group `id`, in its own coordinates (`None` if empty).
/// Computed once while the group's layers stay the same.
pub fn outline(scene: &dyn Scene, id: NodeId) -> Option<Path> {
    let n = scene.node(id)?;
    let mut layers = vec![];
    let mut stack: Vec<NodeId> = scene.kids(id).iter().rev().copied().collect();
    while let Some(c) = stack.pop() {
        layers.extend(scene.node(c).cloned());
        stack.extend(scene.kids(c).iter().rev());
    }
    memo(&OUTLINES, id, (n.boolean.map(|b| b.op), layers), || combine(scene, id))
}

fn combine(scene: &dyn Scene, id: NodeId) -> Option<Path> {
    let n = scene.node(id)?;
    let op = n.boolean.map(|b| b.op).unwrap_or_default();
    let mut parts = scene.kids(id).iter().filter_map(|c| child_outline(scene, *c));
    let first = parts.next()?;
    let skia_op = match op {
        BooleanOperation::Union => PathOp::Union,
        BooleanOperation::Subtract => PathOp::Difference,
        BooleanOperation::Intersect => PathOp::Intersect,
        BooleanOperation::Exclude => PathOp::XOR,
    };
    // Subtract: the bottom child minus each of the others (= minus their union).
    let mut acc = first;
    for p in parts {
        acc = acc.op(&p, skia_op)?;
    }
    Some(acc)
}

/// A Skia path as path elements (quads and conics become cubics).
pub fn path_els(p: &Path) -> (Vec<PathEl>, bool) {
    let v = |pt: &skia_safe::Point| Vec2::new(pt.x as f64, pt.y as f64);
    let lerp = |a: Vec2, b: Vec2, t: f64| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let mut out = vec![];
    for rec in p.iter() {
        let pts = rec.points();
        match rec.verb() {
            Verb::Move => out.push(PathEl::MoveTo(v(&pts[0]))),
            Verb::Line => out.push(PathEl::LineTo(v(&pts[1]))),
            Verb::Quad => {
                let (a, c, b) = (v(&pts[0]), v(&pts[1]), v(&pts[2]));
                out.push(PathEl::CubicTo(lerp(a, c, 2.0 / 3.0), lerp(b, c, 2.0 / 3.0), b));
            }
            Verb::Conic => {
                // A conic arc as one cubic: control points pulled toward the conic's by 4w/(3(1+w)).
                let (a, c, b) = (v(&pts[0]), v(&pts[1]), v(&pts[2]));
                let w = rec.conic_weight() as f64;
                let k = 4.0 * w / (3.0 * (1.0 + w));
                out.push(PathEl::CubicTo(lerp(a, c, k), lerp(b, c, k), b));
            }
            Verb::Cubic => out.push(PathEl::CubicTo(v(&pts[1]), v(&pts[2]), v(&pts[3]))),
            Verb::Close => out.push(PathEl::Close),
        }
    }
    (out, matches!(p.fill_type(), PathFillType::EvenOdd | PathFillType::InverseEvenOdd))
}
