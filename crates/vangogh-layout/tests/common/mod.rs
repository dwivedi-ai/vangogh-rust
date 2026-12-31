//! Builders shared by the integration tests, the conformance fixtures and the property tests.
#![allow(dead_code)]

use vangogh_layout::*;

/// An auto-layout container style.
pub fn stack(mode: LayoutMode, sizing: Axes<Sizing>, size: (f64, f64)) -> LayoutStyle {
    LayoutStyle {
        size: Size::new(size.0, size.1),
        sizing,
        layout: Some(AutoLayout { mode, gap: Gap::Fixed(0.0), ..AutoLayout::default() }),
        ..LayoutStyle::default()
    }
}

pub fn row(sizing: Axes<Sizing>, size: (f64, f64)) -> LayoutStyle {
    stack(LayoutMode::Horizontal, sizing, size)
}

pub fn col(sizing: Axes<Sizing>, size: (f64, f64)) -> LayoutStyle {
    stack(LayoutMode::Vertical, sizing, size)
}

pub const FIXED: Axes<Sizing> = Axes { x: Sizing::Fixed, y: Sizing::Fixed };
pub const HUG: Axes<Sizing> = Axes { x: Sizing::Hug, y: Sizing::Hug };
pub const FILL: Axes<Sizing> = Axes { x: Sizing::Fill, y: Sizing::Fill };

pub fn sz(x: Sizing, y: Sizing) -> Axes<Sizing> {
    Axes::new(x, y)
}

/// Mutate the auto layout of a style.
pub fn al(mut s: LayoutStyle, f: impl FnOnce(&mut AutoLayout)) -> LayoutStyle {
    f(s.layout.as_mut().expect("auto layout"));
    s
}

/// Mutate a style.
pub fn with(mut s: LayoutStyle, f: impl FnOnce(&mut LayoutStyle)) -> LayoutStyle {
    f(&mut s);
    s
}

pub fn node(id: u64, style: LayoutStyle, children: Vec<LayoutNode>) -> LayoutNode {
    LayoutNode::new(id, style).with_children(children)
}

/// A fixed-size box (a rectangle).
pub fn rect(id: u64, w: f64, h: f64) -> LayoutNode {
    LayoutNode::new(id, LayoutStyle::fixed(w, h))
}

/// A box with the given sizing and stored size.
pub fn boxed(id: u64, sizing: Axes<Sizing>, w: f64, h: f64) -> LayoutNode {
    LayoutNode::new(id, LayoutStyle { sizing, ..LayoutStyle::fixed(w, h) })
}

/// A text-like leaf with a static measured size and baseline, hugging both axes.
pub fn text(id: u64, w: f64, h: f64, baseline: f64) -> LayoutNode {
    LayoutNode::new(id, LayoutStyle { sizing: HUG, ..LayoutStyle::default() })
        .with_measure(Measure::Static(baseline_at(w, h, baseline)))
}

/// A single-line text measurement: `w` × `h` with its baseline at `baseline`.
pub fn baseline_at(w: f64, h: f64, baseline: f64) -> Measured {
    Measured { first_baseline: Some(baseline), last_baseline: Some(baseline), ..Measured::size(w, h) }
}

/// Every node and its layout, depth first in document order (through the tree's queries).
pub fn layouts(t: &LayoutTree) -> Vec<(NodeId, Layout)> {
    let mut out = Vec::new();
    let mut stack = vec![t.root()];
    while let Some(id) = stack.pop() {
        out.push((id, *t.layout(id).unwrap()));
        stack.extend(t.children(id).into_iter().rev());
    }
    out
}

/// Each node's parent (the root has none).
pub fn parents(t: &LayoutTree) -> std::collections::HashMap<NodeId, NodeId> {
    layouts(t).into_iter().flat_map(|(p, _)| t.children(p).into_iter().map(move |c| (c, p))).collect()
}

/// Wrapping text: `chars` glyphs of `glyph` px, `line` px line height, baseline at 0.8 × line.
/// Wraps at the given width (whole glyphs per line, at least one).
pub fn wrapping_text(id: u64, sizing: Axes<Sizing>, chars: u32, glyph: f64, line: f64) -> LayoutNode {
    LayoutNode::new(id, LayoutStyle { sizing, ..LayoutStyle::default() }).with_measure(Measure::func(move |input| {
        let total = chars as f64 * glyph;
        let (w, lines) = match input.width {
            Some(w) => {
                let per_line = ((w / glyph).floor()).max(1.0);
                (w, (chars as f64 / per_line).ceil().max(1.0))
            }
            None => (total, 1.0),
        };
        Measured {
            size: Size::new(w, lines * line),
            first_baseline: Some(line * 0.8),
            last_baseline: Some((lines - 1.0) * line + line * 0.8),
        }
    }))
}

pub fn tree(root: LayoutNode) -> LayoutTree {
    let mut t = LayoutTree::new(root).expect("valid tree");
    t.compute();
    t
}

/// `(x, y, w, h)` of a node.
pub fn r(t: &LayoutTree, id: u64) -> (f64, f64, f64, f64) {
    let l = t.layout(NodeId(id)).expect("node");
    (l.x, l.y, l.width, l.height)
}
