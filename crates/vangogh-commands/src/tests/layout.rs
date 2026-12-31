//! Auto layout, resizing and constraints (TODO P4.1–P4.4). `T::run` checks that every command's
//! inverse restores the document exactly — including the layout ops `Doc::apply` adds.

use super::*;
mod constraints;
mod conversion;
mod spacing;
use vangogh_schema::{AutoLayout, CrossAlign, LayoutMode, MainAlign, Node, Sizing, TextResize};

/// What a fresh layout of every auto-layout frame changes: nothing when stored geometry is current.
fn fresh_layout(doc: &vangogh_doc::Doc) -> Vec<vangogh_doc::Op> {
    let all: Vec<_> = doc.document().nodes.values().filter(|n| n.auto_layout.is_some()).map(|n| n.id).collect();
    vangogh_doc::layout::layout_ops(doc, &all)
}

impl T {
    fn node(&self, id: NodeId) -> &Node {
        self.doc.get(id).unwrap()
    }

    /// Box relative to the parent: (x, y, w, h).
    pub(super) fn rel(&self, id: NodeId) -> (f64, f64, f64, f64) {
        let n = self.node(id);
        (n.transform.e, n.transform.f, n.size.w, n.size.h)
    }

    fn al(&self, id: NodeId) -> &AutoLayout {
        self.node(id).auto_layout.as_ref().expect("auto layout")
    }

    fn frame(&mut self, parent: NodeId, x: f64, y: f64, w: f64, h: f64) -> NodeId {
        self.run("frame.create", json!({"parent": parent.to_string(), "x": x, "y": y, "w": w, "h": h}))[0]
    }

    fn text(&mut self, parent: NodeId, s: &str) -> NodeId {
        self.run("text.create", json!({"parent": parent.to_string(), "characters": s}))[0]
    }

    /// Stored geometry is what layout computes (nothing left to re-lay out).
    pub(super) fn assert_laid_out(&self) {
        assert!(fresh_layout(&self.doc).is_empty(), "stale layout: {:?}", fresh_layout(&self.doc));
    }
}

fn s(ids: &[NodeId]) -> Vec<String> {
    ids.iter().map(NodeId::to_string).collect()
}

/// Three 40×20 rectangles in a row with 10 px gaps, inside a plain 400×300 frame at (100, 100).
fn row() -> (T, NodeId, [NodeId; 3]) {
    let mut t = T::new();
    let f = t.frame(t.page(), 100.0, 100.0, 400.0, 300.0);
    let a = t.rect(f, 20.0, 30.0, 40.0, 20.0);
    let c = t.rect(f, 120.0, 30.0, 40.0, 20.0);
    let b = t.rect(f, 70.0, 30.0, 40.0, 20.0);
    (t, f, [a, b, c])
}

#[test]
fn add_wraps_layers_with_inferred_direction_gap_and_order() {
    let (mut t, f, [a, b, c]) = row();
    let w = t.run("autoLayout.add", json!({"ids": s(&[a, b, c])}))[0];
    let al = t.al(w);
    assert_eq!((al.mode, al.gap, al.cross_align), (LayoutMode::Horizontal, 10.0, CrossAlign::Start));
    assert_eq!(t.node(w).parent, Some(f));
    // Hugs its children exactly where they were; children ordered by position.
    assert_eq!(t.rel(w), (20.0, 30.0, 140.0, 20.0));
    assert_eq!(t.doc.children(w), &[a, b, c]);
    assert_eq!(t.rel(a).0, 0.0);
    assert_eq!(t.rel(b).0, 50.0);
    assert_eq!(t.rel(c).0, 100.0);
    let layout = t.node(w).layout.unwrap();
    assert_eq!((layout.sizing_h, layout.sizing_v), (Sizing::Hug, Sizing::Hug));
    t.assert_laid_out();

    // A child grows: the frame hugs it and the next child moves along.
    t.run("node.resize", json!({"ids": [b.to_string()], "w": 60}));
    assert_eq!(t.rel(c).0, 120.0);
    assert_eq!(t.rel(w).2, 160.0);
    // Reordering reflows.
    t.run("node.reorder", json!({"ids": [a.to_string()], "direction": "front"}));
    assert_eq!(t.doc.children(w), &[b, c, a]);
    assert_eq!((t.rel(b).0, t.rel(c).0, t.rel(a).0), (0.0, 70.0, 120.0));
    // Deleting a child shrinks the frame; hiding one too.
    t.run("node.delete", json!({"ids": [c.to_string()]}));
    assert_eq!(t.rel(w).2, 110.0);
    t.run("node.setProperties", json!({"ids": [a.to_string()], "properties": {"visible": false}}));
    assert_eq!(t.rel(w).2, 60.0);
    t.assert_laid_out();
}

#[test]
fn add_to_a_frame_infers_padding_and_hugs() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 300.0, 300.0);
    let card = t.frame(f, 10.0, 10.0, 200.0, 200.0);
    let a = t.rect(card, 16.0, 24.0, 100.0, 20.0);
    let b = t.rect(card, 16.0, 56.0, 100.0, 30.0);
    t.run("autoLayout.add", json!({"ids": [card.to_string()]}));
    let al = t.al(card).clone();
    assert_eq!((al.mode, al.gap), (LayoutMode::Vertical, 12.0));
    assert_eq!(al.padding.values(), [24.0, 84.0, 114.0, 16.0]);
    // Hug both axes: the padding inferred from the old size keeps it.
    assert_eq!(t.rel(card), (10.0, 10.0, 200.0, 200.0));
    assert_eq!((t.rel(a).1, t.rel(b).1), (24.0, 56.0));
    // Tighter padding: the card shrinks around its content.
    t.run("autoLayout.set", json!({"ids": [card.to_string()], "padding": 16}));
    assert_eq!(t.rel(card), (10.0, 10.0, 132.0, 94.0));
    assert_eq!((t.rel(a).0, t.rel(a).1, t.rel(b).1), (16.0, 16.0, 48.0));
    t.run("autoLayout.set", json!({"ids": [card.to_string()], "padding": [8, 4], "gap": 0}));
    assert_eq!(t.rel(card).2, 108.0);
    assert_eq!(t.rel(card).3, 66.0);
    t.assert_laid_out();
}

#[test]
fn screens_keep_their_size_and_reflow_on_device_change() {
    let mut t = T::new();
    let screen = t.run("frame.create", json!({"device": "phone"}))[0];
    let (w0, h0) = (t.rel(screen).2, t.rel(screen).3);
    let header = t.rect(screen, 0.0, 0.0, 100.0, 60.0);
    let body = t.rect(screen, 0.0, 80.0, 100.0, 200.0);
    t.run("autoLayout.add", json!({"ids": [screen.to_string()], "padding": 16, "gap": 16}));
    assert_eq!((t.rel(screen).2, t.rel(screen).3), (w0, h0), "screens keep their device size");
    t.run("node.setLayout", json!({"ids": s(&[header, body]), "sizingH": "fill"}));
    assert_eq!(t.rel(header).2, w0 - 32.0);
    t.run("node.setLayout", json!({"ids": [body.to_string()], "sizingV": "fill"}));
    assert_eq!(t.rel(body).3, h0 - 32.0 - 60.0 - 16.0);
    // Switching the device reflows: fills follow the new size.
    t.run("screen.setDevice", json!({"id": screen.to_string(), "device": "desktop"}));
    let (w1, h1) = (t.rel(screen).2, t.rel(screen).3);
    assert!(w1 > w0);
    assert_eq!(t.rel(header).2, w1 - 32.0);
    assert_eq!(t.rel(body).3, h1 - 32.0 - 60.0 - 16.0);
    t.assert_laid_out();
}

#[test]
fn fill_inside_a_hugging_parent() {
    let (mut t, _f, [a, b, c]) = row();
    let w = t.run("autoLayout.add", json!({"ids": s(&[a, b, c])}))[0];
    t.run("node.resize", json!({"ids": [a.to_string()], "h": 30}));
    t.run("node.setLayout", json!({"ids": [b.to_string()], "sizingV": "fill"}));
    // Cross axis: the row keeps hugging its height (set by a) and b stretches to it, like
    // Figma's Fill in a Hug parent (CSS `align-self: stretch`).
    let l = t.node(w).layout.unwrap();
    assert_eq!((l.sizing_h, l.sizing_v), (Sizing::Hug, Sizing::Hug));
    assert_eq!(t.rel(b).3, 30.0);
    t.run("node.resize", json!({"ids": [w.to_string()], "h": 50}));
    assert_eq!(t.node(w).layout.unwrap().sizing_v, Sizing::Fixed);
    assert_eq!(t.rel(b).3, 50.0);
    assert_eq!(t.rel(a).3, 30.0);
    // Resizing a hugging axis by hand makes it fixed, like Figma.
    t.run("node.resize", json!({"ids": [w.to_string()], "w": 300}));
    assert_eq!(t.node(w).layout.unwrap().sizing_h, Sizing::Fixed);
    assert_eq!(t.rel(w).2, 300.0);
    // Space between: free space goes between the children.
    t.run("autoLayout.set", json!({"ids": [w.to_string()], "mainAlign": "spaceBetween"}));
    assert_eq!((t.rel(a).0, t.rel(b).0, t.rel(c).0), (0.0, 130.0, 260.0));
    t.run("node.setLayout", json!({"ids": [b.to_string()], "sizingH": "fill"}));
    // Auto gives Fill the entire remainder. Restoring Start reactivates the two fixed gaps.
    assert_eq!(t.rel(b).2, 300.0 - 80.0);
    assert_eq!((t.rel(b).0, t.rel(c).0), (40., 260.));
    t.run("autoLayout.set", json!({"ids": [w.to_string()], "mainAlign": "start"}));
    assert_eq!(t.rel(b).2, 300.0 - 80.0 - 20.0);
    assert_eq!((t.rel(b).0, t.rel(c).0), (50., 260.));
    t.run("autoLayout.set", json!({"ids": [w.to_string()], "mainAlign": "spaceBetween"}));
    t.run("node.setLayout", json!({"ids": [b.to_string()], "maxW": 100}));
    assert_eq!(t.rel(b).2, 100.0);
    t.run("node.setLayout", json!({"ids": [b.to_string()], "maxW": null}));
    assert_eq!(t.node(b).layout.unwrap().max_w, None);
    t.assert_laid_out();
}

#[test]
fn fill_on_a_hugging_parents_main_axis_makes_it_fixed() {
    let (mut t, _f, [a, b, c]) = row();
    let w = t.run("autoLayout.add", json!({"ids": s(&[a, b, c])}))[0];
    t.run("node.setLayout", json!({"ids": [b.to_string()], "sizingH": "fill"}));
    let l = t.node(w).layout.unwrap();
    assert_eq!((l.sizing_h, l.sizing_v), (Sizing::Fixed, Sizing::Hug));
    assert_eq!(t.rel(w).2, 140.0);
    assert_eq!(t.rel(b).2, 40.0);
    t.assert_laid_out();
}

#[test]
fn invalid_layout_settings_are_refused() {
    let (mut t, f, [a, b, _c]) = row();
    assert_eq!(t.err("node.setLayout", json!({"ids": [a.to_string()], "sizingH": "fill"})), "invalid_args");
    assert_eq!(t.err("node.setLayout", json!({"ids": [a.to_string()], "sizingH": "hug"})), "invalid_args");
    assert_eq!(t.err("autoLayout.set", json!({"ids": [f.to_string()], "gap": 4})), "invalid_args");
    let w = t.run("autoLayout.add", json!({"ids": s(&[a, b])}))[0];
    assert_eq!(t.err("autoLayout.set", json!({"ids": [w.to_string()], "padding": -1})), "invalid_args");
    assert_eq!(t.err("autoLayout.set", json!({"ids": [w.to_string()], "padding": [1, 2, 3]})), "invalid_args");
    assert_eq!(t.err("node.setLayout", json!({"ids": [a.to_string()], "minW": 50, "maxW": 10})), "invalid_args");
    assert_eq!(t.err("autoLayout.remove", json!({"ids": [f.to_string()]})), "no_op");
}

#[test]
fn absolute_children_keep_their_place() {
    let (mut t, _f, [a, b, c]) = row();
    let w = t.run("autoLayout.add", json!({"ids": s(&[a, b, c])}))[0];
    t.run("node.setLayout", json!({"ids": [b.to_string()], "absolute": true}));
    // b stays put; c closes the gap.
    assert_eq!(t.rel(b).0, 50.0);
    assert_eq!(t.rel(c).0, 50.0);
    assert_eq!(t.rel(w).2, 90.0);
    // An absolute child can be moved freely.
    t.run("node.setProperties", json!({"ids": [b.to_string()], "properties": {"transform.e": 5}}));
    assert_eq!(t.rel(b).0, 5.0);
    t.assert_laid_out();
}

#[test]
fn remove_keeps_children_in_place_and_fixes_sizes() {
    let (mut t, _f, [a, b, c]) = row();
    let w = t.run("autoLayout.add", json!({"ids": s(&[a, b, c]), "gap": 4}))[0];
    t.run("node.setLayout", json!({"ids": [b.to_string()], "sizingV": "fill"}));
    let before: Vec<_> = [a, b, c].iter().map(|id| t.rel(*id)).collect();
    t.run("autoLayout.remove", json!({"ids": [w.to_string()]}));
    assert!(t.node(w).auto_layout.is_none());
    assert_eq!(t.node(w).layout, None, "a later markup rename must not also clear a default layout");
    assert_eq!(t.node(b).layout, None, "fill becomes fixed (and the default item is dropped)");
    let after: Vec<_> = [a, b, c].iter().map(|id| t.rel(*id)).collect();
    assert_eq!(before, after);
    // Now it's a plain frame: children move freely.
    t.run("node.setProperties", json!({"ids": [a.to_string()], "properties": {"transform.e": 300}}));
    assert_eq!(t.rel(a).0, 300.0);
}

#[test]
fn text_hugs_and_fills() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 300.0, 100.0);
    let label = t.text(f, "Hi");
    let w = t.run("autoLayout.add", json!({"ids": [label.to_string()], "padding": [8, 12]}))[0];
    let tw = t.rel(label).2;
    assert_eq!(t.rel(w).2, tw + 24.0);
    // Longer text: the button grows.
    t.run("text.setContent", json!({"id": label.to_string(), "characters": "Hello there"}));
    assert!(t.rel(label).2 > tw);
    assert_eq!(t.rel(w).2, t.rel(label).2 + 24.0);
    // Fixed width, text fills it and wraps (auto height).
    t.run("node.resize", json!({"ids": [w.to_string()], "w": 60}));
    t.run("node.setLayout", json!({"ids": [label.to_string()], "sizingH": "fill"}));
    assert_eq!(t.node(label).text.as_ref().unwrap().resize, TextResize::AutoHeight);
    assert_eq!(t.rel(label).2, 36.0);
    let one_line = t.rel(label).3;
    t.run("text.setContent", json!({"id": label.to_string(), "characters": "Hello there, how are you"}));
    assert!(t.rel(label).3 > one_line, "wraps onto more lines");
    assert_eq!(t.rel(w).3, t.rel(label).3 + 16.0);
    // Hug again → auto width.
    t.run("node.setLayout", json!({"ids": [label.to_string()], "sizingH": "hug"}));
    assert_eq!(t.node(label).text.as_ref().unwrap().resize, TextResize::AutoWidth);
    assert_eq!(t.node(label).layout, None);
    t.assert_laid_out();
}

#[test]
fn scaling_an_auto_layout_frame_is_uniform() {
    // H1 R11: padding, gaps, fixed tracks and min/max stayed put, so the layout pass undid the scale.
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 800.0, 600.0);
    let a = t.rect(f, 0.0, 0.0, 40.0, 20.0);
    let b = t.rect(f, 50.0, 0.0, 40.0, 20.0);
    let card = t.run("autoLayout.add", json!({"ids": s(&[a, b]), "gap": 10, "padding": [4, 8]}))[0];
    t.run("node.setLayout", json!({"ids": [b.to_string()], "minW": 50}));
    let g = t.frame(f, 0.0, 100.0, 100.0, 100.0);
    let tracks = json!({"columns": [{"kind": "fixed", "size": 120}, {"kind": "fr", "fr": 1}], "rows": [{"kind": "hug"}], "columnGap": 6, "rowGap": 0});
    t.run("autoLayout.add", json!({"ids": [g.to_string()]}));
    t.run("autoLayout.set", json!({"ids": [g.to_string()], "mode": "grid", "grid": tracks}));
    let before = (t.rel(card), t.rel(a), t.rel(b));
    t.run("node.scale", json!({"ids": [card.to_string(), g.to_string()], "factor": 2, "origin": {"x": 0, "y": 0}}));
    let x2 = |r: (f64, f64, f64, f64)| (r.0 * 2.0, r.1 * 2.0, r.2 * 2.0, r.3 * 2.0);
    assert_eq!((t.rel(card), t.rel(a), t.rel(b)), (x2(before.0), x2(before.1), x2(before.2)));
    assert_eq!((t.al(card).gap, t.al(card).padding.left), (20.0, 16.0));
    assert_eq!(t.node(b).layout.unwrap().min_w, Some(100.0));
    let grid = t.al(g).grid.clone().unwrap();
    assert_eq!((grid.columns[0], grid.column_gap), (vangogh_schema::GridTrack::Fixed { size: 240.0 }, 12.0));
    t.assert_laid_out();
}

#[test]
fn text_is_measured_whatever_changed_it() {
    // H1 R12: only the text commands measured, so raw property edits left stale boxes.
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 400.0, 300.0);
    let a = t.text(f, "Hi");
    let (w0, h0) = (t.rel(a).2, t.rel(a).3);
    let props = |t: &mut T, p: Value| t.run("node.setProperties", json!({"ids": [a.to_string()], "properties": p}));
    props(&mut t, json!({"text.characters": "Hello there"}));
    let w1 = t.rel(a).2;
    assert!(w1 > w0 && t.rel(a).3 == h0, "auto width grows with the text");
    props(&mut t, json!({"text.fontSize": 32}));
    assert!(t.rel(a).2 > w1 && t.rel(a).3 > h0, "and with the font");
    // Auto height: a narrower box wraps, so the height follows the width.
    props(&mut t, json!({"text.resize": "autoHeight", "size.w": 60}));
    assert_eq!(t.rel(a).2, 60.0);
    assert!(t.rel(a).3 > 2.0 * h0, "wraps onto more lines");
    // Inside a group too (the group fits the measured text).
    let g = t.run("node.group", json!({"ids": [a.to_string()]}))[0];
    props(&mut t, json!({"text.resize": "autoWidth"}));
    assert_eq!(t.node(g).size, t.node(a).size);
    // Resizing auto-sizing text by hand keeps what was asked for (Figma: width → wraps).
    t.run("node.resize", json!({"ids": [a.to_string()], "w": 50}));
    assert_eq!((t.rel(a).2, t.node(a).text.as_ref().unwrap().resize), (50.0, TextResize::AutoHeight));
    t.run("node.resize", json!({"ids": [a.to_string()], "h": 200}));
    assert_eq!((t.rel(a).3, t.node(a).text.as_ref().unwrap().resize), (200.0, TextResize::Fixed));
}

#[test]
fn baseline_alignment_lines_up_text() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 600.0, 200.0);
    let big = t.run("text.create", json!({"parent": f.to_string(), "characters": "Big", "fontSize": 40}))[0];
    let small =
        t.run("text.create", json!({"parent": f.to_string(), "characters": "small", "x": 100, "fontSize": 12}))[0];
    let w = t.run("autoLayout.add", json!({"ids": s(&[big, small]), "crossAlign": "baseline"}))[0];
    assert_eq!(t.al(w).cross_align, CrossAlign::Baseline);
    let (yb, ys) = (t.rel(big).1, t.rel(small).1);
    assert!(ys > yb + 10.0, "the small text sits lower so baselines match ({yb} vs {ys})");
}

#[test]
fn switching_a_stack_to_grid_keeps_its_spacing() {
    let mut t = T::new();
    let col = t.frame(t.page(), 0.0, 0.0, 200.0, 200.0);
    let rows: Vec<NodeId> = (0..3).map(|i| t.rect(col, 0.0, i as f64 * 36.0, 40.0, 20.0)).collect();
    let col = t.run("autoLayout.add", json!({"ids": s(&rows)}))[0];
    assert_eq!(t.al(col).gap, 16.0);
    t.run("autoLayout.set", json!({"ids": [col.to_string()], "mode": "grid"}));
    let g = t.al(col).grid.clone().unwrap();
    assert_eq!((g.column_gap, g.row_gap), (16.0, 16.0), "the column's 16 px gap, not a fixed 8");
    // A wrapping row: items 12 apart, lines 20 apart.
    let row = t.frame(t.page(), 300.0, 0.0, 200.0, 200.0);
    t.run(
        "autoLayout.add",
        json!({"ids": [row.to_string()], "mode": "horizontal", "gap": 12, "wrap": true, "crossGap": 20}),
    );
    t.run("autoLayout.set", json!({"ids": [row.to_string()], "mode": "grid"}));
    let g = t.al(row).grid.clone().unwrap();
    assert_eq!((g.column_gap, g.row_gap), (12.0, 20.0));
    // Space-between ignores the item gap: nothing to keep, and its variable isn't handed over.
    let spread = t
        .markup(r#"<Frame x=1200 w=200 h=60 layout="horizontal" gap=auto><Rect w=40 h=10/><Rect w=40 h=10/></Frame>"#)
        [0];
    t.run("autoLayout.set", json!({"ids": [spread.to_string()], "mode": "grid"}));
    let g = t.al(spread).grid.clone().unwrap();
    assert_eq!((g.column_gap, g.row_gap), (8.0, 8.0));
    // A grid with nothing to take spacing from starts at the default, in either path.
    let fresh = t.frame(t.page(), 600.0, 0.0, 200.0, 200.0);
    t.run("autoLayout.add", json!({"ids": [fresh.to_string()], "mode": "grid"}));
    let g = t.al(fresh).grid.clone().unwrap();
    assert_eq!((g.column_gap, g.row_gap), (8.0, 8.0));
    let made = t.markup(r#"<Frame x=900 w=200 h=200 layout="grid"/>"#)[0];
    let g = t.al(made).grid.clone().unwrap();
    assert_eq!((g.column_gap, g.row_gap), (8.0, 8.0));
    // A bound gap hands its variable to the grid gaps, in either path; the stack keeps it too.
    let space = t.run("variable.create", json!({"type":"float","name":"space","value":14,"scopes":["gap"]}))[0];
    let mut grids = vec![];
    for markup in [false, true] {
        let f = t.markup(
            r#"<Frame y=300 w=200 h=200 layout="vertical" gap="{space}"><Rect w=40 h=20/><Rect w=40 h=20/></Frame>"#,
        )[0];
        if markup {
            t.markup(&format!(r#"<Frame id="{f}" layout="grid"/>"#));
        } else {
            t.run("autoLayout.set", json!({"ids": [f.to_string()], "mode": "grid"}));
        }
        let b = t.node(f).bound_variables.clone().unwrap_or_default();
        let paths = ["autoLayout.gap", "autoLayout.grid.columnGap", "autoLayout.grid.rowGap"];
        assert!(paths.iter().all(|p| b.get(*p) == Some(&space)), "markup {markup}: {b:?}");
        grids.push(f);
    }
    t.run("variable.setValue", json!({"id": space, "value": 6}));
    for f in grids {
        let g = t.al(f).grid.clone().unwrap();
        assert_eq!((g.column_gap, g.row_gap), (6.0, 6.0), "the grid follows the variable");
    }
    // An explicit gap in the same call wins, and that axis isn't bound.
    let f = t.markup(r#"<Frame y=600 w=200 h=200 layout="vertical" gap="{space}"><Rect w=40 h=20/></Frame>"#)[0];
    t.run("autoLayout.set", json!({"ids": [f.to_string()], "mode": "grid", "rowGap": 3}));
    let b = t.node(f).bound_variables.clone().unwrap_or_default();
    assert_eq!((b.get("autoLayout.grid.columnGap"), b.get("autoLayout.grid.rowGap")), (Some(&space), None));
    t.assert_laid_out();
}

#[test]
fn grid_places_children_in_cells() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 400.0, 400.0);
    let ids: Vec<NodeId> = (0..4).map(|i| t.rect(f, i as f64 * 50.0, 0.0, 40.0, 40.0)).collect();
    let w = t.run("autoLayout.add", json!({"ids": s(&ids), "mode": "grid", "columns": 2}))[0];
    let g = t.al(w).grid.clone().unwrap();
    assert_eq!(g.columns.len(), 2);
    t.run("node.setLayout", json!({"ids": [w.to_string()], "sizingH": "fixed"}));
    t.run("node.resize", json!({"ids": [w.to_string()], "w": 208}));
    // Two 100 px columns, 8 px gap; rows hug 40 px.
    assert_eq!((t.rel(ids[1]).0, t.rel(ids[1]).1), (108.0, 0.0));
    assert_eq!((t.rel(ids[2]).0, t.rel(ids[2]).1), (0.0, 48.0));
    t.run(
        "node.setLayout",
        json!({"ids": [ids[0].to_string()], "gridColumn": {"start": 0, "span": 2}, "sizingH": "fill"}),
    );
    assert_eq!(t.rel(ids[0]).2, 208.0);
    t.assert_laid_out();
    // The gap shorthands (the canvas's gap handles, P4.4a) change one gap and keep the tracks.
    t.run("autoLayout.set", json!({"ids": [w.to_string()], "columnGap": 20, "rowGap": 4}));
    let g2 = t.al(w).grid.clone().unwrap();
    assert_eq!((g2.column_gap, g2.row_gap, g2.columns.len()), (20.0, 4.0, 2));
    // ids[0] spans both columns, so ids[3] is in the third row: 40 + 4 + 40 + 4 (was 96 with 8 px gaps).
    assert_eq!(t.rel(ids[3]).1, 88.0, "the rows close up to the new 4 px gap");
    t.assert_laid_out();
}

#[test]
fn constraints_on_frame_resize() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 200.0, 100.0);
    let left = t.rect(f, 10.0, 10.0, 20.0, 20.0);
    let right = t.rect(f, 170.0, 10.0, 20.0, 20.0);
    let both = t.rect(f, 10.0, 40.0, 180.0, 20.0);
    let center = t.rect(f, 90.0, 70.0, 20.0, 20.0);
    let scale = t.rect(f, 50.0, 70.0, 20.0, 20.0);
    t.run("node.setConstraints", json!({"ids": [right.to_string()], "horizontal": "max", "vertical": "max"}));
    t.run("node.setConstraints", json!({"ids": [both.to_string()], "horizontal": "stretch"}));
    t.run("node.setConstraints", json!({"ids": [center.to_string()], "horizontal": "center"}));
    t.run("node.setConstraints", json!({"ids": [scale.to_string()], "horizontal": "scale"}));
    t.run("node.resize", json!({"ids": [f.to_string()], "w": 400, "h": 150}));
    assert_eq!(t.rel(left), (10.0, 10.0, 20.0, 20.0));
    assert_eq!(t.rel(right), (370.0, 60.0, 20.0, 20.0));
    assert_eq!(t.rel(both), (10.0, 40.0, 380.0, 20.0));
    assert_eq!(t.rel(center).0, 190.0);
    assert_eq!((t.rel(scale).0, t.rel(scale).2), (100.0, 40.0));
    // ⌘-resize ignores constraints.
    t.run("node.resize", json!({"ids": [f.to_string()], "w": 200, "ignoreConstraints": true}));
    assert_eq!(t.rel(right).0, 370.0);
    // Default constraints are not stored.
    t.run("node.setConstraints", json!({"ids": [right.to_string()], "horizontal": "min", "vertical": "min"}));
    assert_eq!(t.node(right).constraints, None);
    // Device switch on a plain screen applies constraints too.
    let screen = t.run("frame.create", json!({"device": "phone", "x": 1000}))[0];
    let bar = t.rect(screen, 0.0, 0.0, t.rel(screen).2, 50.0);
    assert_eq!(t.node(bar).constraints.unwrap().horizontal, vangogh_schema::Constraint::Stretch);
    t.run("node.setConstraints", json!({"ids": [bar.to_string()], "horizontal": "min"}));
    assert_eq!(t.node(bar).constraints, None);
    t.run("node.setConstraints", json!({"ids": [bar.to_string()], "horizontal": "stretch"}));
    t.run("screen.setDevice", json!({"id": screen.to_string(), "device": "tablet"}));
    assert_eq!(t.rel(bar).2, t.rel(screen).2);
    // …and so does duplicating it as another device.
    let copy = t.run("screen.duplicateAsDevice", json!({"id": screen.to_string(), "device": "desktop"}))[0];
    let bar2 = t.doc.children(copy)[0];
    assert_eq!(t.rel(bar2).2, t.rel(copy).2);
}

#[test]
fn nested_auto_layout_propagates_through_hugging_parents() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 800.0, 600.0);
    let a = t.rect(f, 0.0, 0.0, 50.0, 50.0);
    let b = t.rect(f, 0.0, 60.0, 50.0, 50.0);
    let inner = t.run("autoLayout.add", json!({"ids": s(&[a, b]), "gap": 10}))[0];
    let side = t.rect(f, 100.0, 0.0, 30.0, 30.0);
    let outer = t.run("autoLayout.add", json!({"ids": s(&[inner, side]), "gap": 20, "padding": 10}))[0];
    assert_eq!(t.al(outer).mode, LayoutMode::Horizontal);
    assert_eq!(t.rel(outer).3, 110.0 + 20.0);
    // Growing a leaf of the inner stack grows both stacks and moves the sibling.
    t.run("node.resize", json!({"ids": [a.to_string()], "w": 80}));
    assert_eq!(t.rel(inner).2, 80.0);
    assert_eq!(t.rel(side).0, 10.0 + 80.0 + 20.0);
    assert_eq!(t.rel(outer).2, 10.0 + 80.0 + 20.0 + 30.0 + 10.0);
    t.run("autoLayout.set", json!({"ids": [outer.to_string()], "crossAlign": "center"}));
    assert_eq!(t.rel(side).1, 10.0 + (110.0 - 30.0) / 2.0);
    t.run("autoLayout.set", json!({"ids": [outer.to_string()], "mainAlign": "end", "crossAlign": "end"}));
    assert_eq!(t.al(outer).main_align, MainAlign::End);
    t.assert_laid_out();
}

#[test]
fn changes_inside_groups_reach_the_auto_layout_around_them() {
    // H1 R9: only a direct auto-layout parent used to start a relayout.
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 800.0, 600.0);
    let r = t.rect(f, 0.0, 0.0, 40.0, 20.0);
    let (b1, b2) = (t.rect(f, 50.0, 0.0, 30.0, 20.0), t.rect(f, 60.0, 0.0, 30.0, 20.0));
    let c = t.rect(f, 100.0, 0.0, 40.0, 20.0);
    let g = t.run("node.group", json!({"ids": s(&[r])}))[0];
    let bool_ = t.run("boolean.create", json!({"ids": s(&[b1, b2]), "op": "union"}))[0];
    let w = t.run("autoLayout.add", json!({"ids": s(&[g, bool_, c]), "gap": 10}))[0];
    assert_eq!((t.rel(c).0, t.rel(w).2), (100.0, 140.0));
    // A rect inside the group grows: the row hugs it and the siblings move along.
    t.run("node.resize", json!({"ids": [r.to_string()], "w": 80}));
    assert_eq!((t.rel(c).0, t.rel(w).2), (140.0, 180.0));
    // The same through a boolean group (its union is 40 wide; now 70).
    t.run("node.resize", json!({"ids": [b2.to_string()], "w": 60}));
    assert_eq!((t.rel(c).0, t.rel(w).2), (170.0, 210.0));
    t.assert_laid_out();
}

#[test]
fn groups_keep_fitting_their_contents() {
    // H1 R10: a group's stored box was set once and went stale, so align, export and the web
    // used a box that disagreed with what the group holds.
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 400.0, 300.0);
    let a = t.rect(f, 10.0, 10.0, 40.0, 20.0);
    let b = t.rect(f, 60.0, 10.0, 40.0, 20.0);
    let g = t.run("node.group", json!({"ids": s(&[a, b])}))[0];
    assert_eq!(t.bounds(g), Rect::new(10.0, 10.0, 90.0, 20.0));
    // Growing a child grows the group.
    t.run("node.resize", json!({"ids": [b.to_string()], "w": 100}));
    assert_eq!(t.bounds(g), Rect::new(10.0, 10.0, 150.0, 20.0));
    // Moving a child up-left moves the group's origin; nothing else moves on the page.
    t.run("node.translate", json!({"ids": [a.to_string()], "dx": -10, "dy": -10}));
    assert_eq!(t.bounds(g), Rect::new(0.0, 0.0, 160.0, 30.0));
    assert_eq!((t.bounds(a), t.bounds(b)), (Rect::new(0.0, 0.0, 40.0, 20.0), Rect::new(60.0, 10.0, 100.0, 20.0)));
    assert_eq!(t.rel(a).0, 0.0, "the box starts at the group's origin");
    // Align uses the real box.
    t.run("node.align", json!({"ids": [g.to_string()], "edge": "right"}));
    assert_eq!(t.bounds(g), Rect::new(240.0, 0.0, 160.0, 30.0));
    assert_eq!(t.bounds(b).right(), 400.0);
    // Groups of groups, and rotated groups, fit too.
    let outer = t.run("node.group", json!({"ids": [g.to_string()]}))[0];
    t.run("node.rotate", json!({"ids": [outer.to_string()], "degrees": 30}));
    let before = t.doc.world_transform(b);
    t.run("node.resize", json!({"ids": [a.to_string()], "w": 300}));
    assert!(t.doc.world_transform(b).approx_eq(&before, 1e-9), "siblings stay put");
    assert!((t.node(outer).size.w - 300.0).abs() < 1e-9 && (t.node(g).size.w - 300.0).abs() < 1e-9);
}

#[test]
fn auto_layout_inside_a_group_inside_auto_layout() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 800.0, 600.0);
    let a = t.rect(f, 0.0, 0.0, 40.0, 20.0);
    let inner = t.run("autoLayout.add", json!({"ids": s(&[a])}))[0];
    let g = t.run("node.group", json!({"ids": s(&[inner])}))[0];
    let c = t.rect(f, 50.0, 0.0, 40.0, 20.0);
    let row = t.run("autoLayout.add", json!({"ids": s(&[g, c]), "gap": 10}))[0];
    assert_eq!((t.rel(c).0, t.rel(row).2), (50.0, 90.0));
    // The leaf grows: the inner stack hugs it, the group fits it, and the row reflows.
    t.run("node.resize", json!({"ids": [a.to_string()], "w": 100}));
    assert_eq!((t.rel(inner).2, t.node(g).size.w), (100.0, 100.0));
    assert_eq!((t.rel(c).0, t.rel(row).2), (110.0, 150.0));
    t.assert_laid_out();
}

#[test]
fn undo_of_layout_changes_is_exact_in_history() {
    let (mut t, _f, [a, b, c]) = row();
    let mut h = vangogh_doc::History::new(100);
    let before = t.doc.document().clone();
    let (applied, _) = t
        .reg
        .exec(&mut t.doc, &mut t.ids, Actor::System, "autoLayout.add", json!({"ids": s(&[a, b, c]), "gap": 2}))
        .unwrap();
    assert!(applied.tx.ops.iter().any(|o| matches!(o, vangogh_doc::Op::Set { path, .. } if path == "transform")));
    h.record(&applied);
    h.undo(&mut t.doc, Actor::System).unwrap().unwrap();
    assert_eq!(t.doc.document(), &before);
}

mod props {
    use super::*;
    use proptest::prelude::*;

    #[derive(Debug, Clone)]
    enum Action {
        Resize { child: usize, w: f64, h: f64 },
        Sizing { child: usize, h: u8, v: u8 },
        Settings { mode: u8, wrap: bool, gap: f64, padding: f64, main: u8, cross: u8 },
        Reorder { child: usize },
        Toggle { child: usize },
        Absolute { child: usize, on: bool },
        ResizeFrame { w: f64, h: f64 },
        Nest { child: usize },
    }

    fn action() -> impl Strategy<Value = Action> {
        let child = 0usize..6;
        prop_oneof![
            (child.clone(), 1.0..120.0f64, 1.0..80.0f64).prop_map(|(child, w, h)| Action::Resize { child, w, h }),
            (child.clone(), 0u8..3, 0u8..3).prop_map(|(child, h, v)| Action::Sizing { child, h, v }),
            (0u8..3, any::<bool>(), -10.0..30.0f64, 0.0..24.0f64, 0u8..4, 0u8..4).prop_map(
                |(mode, wrap, gap, padding, main, cross)| Action::Settings { mode, wrap, gap, padding, main, cross }
            ),
            child.clone().prop_map(|child| Action::Reorder { child }),
            child.clone().prop_map(|child| Action::Toggle { child }),
            (child.clone(), any::<bool>()).prop_map(|(child, on)| Action::Absolute { child, on }),
            (20.0..500.0f64, 20.0..400.0f64).prop_map(|(w, h)| Action::ResizeFrame { w, h }),
            child.prop_map(|child| Action::Nest { child }),
        ]
    }

    const SIZING: [&str; 3] = ["fixed", "hug", "fill"];
    const MODES: [&str; 3] = ["horizontal", "vertical", "grid"];
    const MAIN: [&str; 4] = ["start", "center", "end", "spaceBetween"];
    const CROSS: [&str; 4] = ["start", "center", "end", "baseline"];

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

        /// Whatever happens, stored geometry is the computed layout, and every step undoes exactly
        /// (checked by `T::run`).
        #[test]
        fn layout_stays_current_and_undoable(actions in prop::collection::vec(action(), 1..12)) {
            let mut t = T::new();
            let f = t.frame(t.page(), 0.0, 0.0, 300.0, 200.0);
            let kids: Vec<NodeId> = (0..4).map(|i| t.rect(f, i as f64 * 60.0, 10.0, 50.0, 30.0)).collect();
            let label = t.text(f, "Label");
            let mut all = kids.clone();
            all.push(label);
            t.run("autoLayout.add", json!({"ids": [f.to_string()]}));
            for a in actions {
                let live: Vec<NodeId> = all.iter().copied().filter(|id| t.doc.get(*id).is_some()).collect();
                let pick = |i: usize| live[i % live.len()];
                let before = t.doc.document().clone();
                let result = match a.clone() {
                    Action::Resize { child, w, h } => t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "node.resize",
                        json!({"ids": [pick(child).to_string()], "w": w.round(), "h": h.round()})),
                    Action::Sizing { child, h, v } => t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "node.setLayout",
                        json!({"ids": [pick(child).to_string()], "sizingH": SIZING[h as usize], "sizingV": SIZING[v as usize]})),
                    Action::Settings { mode, wrap, gap, padding, main, cross } => {
                        let targets: Vec<String> = std::iter::once(f).chain(live.iter().copied())
                            .filter(|id| t.doc.get(*id).is_some_and(|n| n.auto_layout.is_some())).map(|id| id.to_string()).collect();
                        t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "autoLayout.set", json!({"ids": targets,
                            "mode": MODES[mode as usize], "wrap": wrap, "gap": gap.round(), "padding": padding.round(),
                            "mainAlign": MAIN[main as usize], "crossAlign": CROSS[cross as usize]}))
                    }
                    Action::Reorder { child } => t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "node.reorder",
                        json!({"ids": [pick(child).to_string()], "direction": "front"})),
                    Action::Toggle { child } => {
                        let v = t.node(pick(child)).visible;
                        t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "node.setProperties",
                            json!({"ids": [pick(child).to_string()], "properties": {"visible": !v}}))
                    }
                    Action::Absolute { child, on } => t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "node.setLayout",
                        json!({"ids": [pick(child).to_string()], "absolute": on})),
                    Action::ResizeFrame { w, h } => t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "node.resize",
                        json!({"ids": [f.to_string()], "w": w.round(), "h": h.round()})),
                    Action::Nest { child } => {
                        let a = pick(child);
                        let b = pick(child + 1);
                        if a != b && t.node(a).parent == t.node(b).parent {
                            t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "autoLayout.add",
                                json!({"ids": [a.to_string(), b.to_string()]})).inspect(|(_, sel)| {
                                    all.extend(sel.iter().flatten().copied());
                                })
                        } else {
                            continue;
                        }
                    }
                };
                t.doc.check_invariants().unwrap();
                prop_assert!(fresh_layout(&t.doc).is_empty(), "stale layout after {a:?}");
                if let Ok((applied, _)) = result {
                    // The inverse (layout ops included) restores the document exactly; redo too.
                    let after = t.doc.document().clone();
                    let undo = t.doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
                    prop_assert_eq!(t.doc.document(), &before, "undo of {:?}", a);
                    t.doc.apply(Transaction::new(undo.inverse, Actor::System, "redo")).unwrap();
                    prop_assert_eq!(t.doc.document(), &after, "redo of {:?}", a);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ markup (P4.2 AI side, P2.1.8)

impl T {
    pub(super) fn markup(&mut self, m: &str) -> Vec<NodeId> {
        self.run("markup.apply", json!({"markup": m}))
    }

    pub(super) fn markup_err(&mut self, m: &str) -> String {
        let before = self.doc.document().clone();
        let e = self
            .reg
            .exec(&mut self.doc, &mut self.ids, vangogh_doc::Actor::System, "markup.apply", json!({"markup": m}))
            .expect_err("markup should fail");
        assert_eq!(self.doc.document(), &before);
        e.message
    }
}

#[test]
fn markup_builds_auto_layout_that_is_laid_out_at_once() {
    let mut t = T::new();
    let card = t.markup(
        r##"<Frame name="Card" layout="vertical" gap=12 padding="16 24" w=320>
  <Text size=20 weight=600>Title</Text>
  <Rect w="fill" h=40/>
  <Frame name="Row" layout="horizontal" gap="auto" sizingH="fill" crossAlign="center">
    <Rect w=20 h=20/>
    <Rect w=30 h=10/>
  </Frame>
  <Rect absolute x=290 y=4 w=16 h=16 constraints="right top"/>
</Frame>"##,
    )[0];
    let al = t.al(card);
    assert_eq!((al.mode, al.gap, al.padding.top, al.padding.left), (LayoutMode::Vertical, 12.0, 16.0, 24.0));
    // w=320 is fixed; no h = hugs.
    let item = t.node(card).layout.unwrap();
    assert_eq!((item.sizing_h, item.sizing_v), (Sizing::Fixed, Sizing::Hug));
    let kids = t.doc.children(card).to_vec();
    let (title, bar, row, badge) = (kids[0], kids[1], kids[2], kids[3]);
    let (_, ty, _, th) = t.rel(title);
    assert_eq!(ty, 16.0);
    // Fill takes the inner width; positions follow the gap.
    assert_eq!(t.rel(bar), (24.0, 16.0 + th + 12.0, 272.0, 40.0));
    let (rx, _, rw, rh) = t.rel(row);
    assert_eq!((rx, rw, rh), (24.0, 272.0, 20.0));
    assert_eq!(t.node(row).auto_layout.as_ref().unwrap().main_align, MainAlign::SpaceBetween);
    let r2 = t.doc.children(row)[1];
    assert_eq!(t.rel(r2), (242.0, 5.0, 30.0, 10.0));
    // Absolute: keeps its place and its constraints.
    assert_eq!(t.rel(badge), (290.0, 4.0, 16.0, 16.0));
    assert!(t.node(badge).layout.unwrap().absolute);
    assert_eq!(t.node(badge).constraints.unwrap().horizontal, vangogh_schema::Constraint::Max);
    let (_, _, _, h) = t.rel(card);
    assert_eq!(h, 16.0 + th + 12.0 + 40.0 + 12.0 + 20.0 + 16.0);
    t.assert_laid_out();
}

#[test]
fn markup_text_fill_wraps_and_hug_frames_default() {
    let mut t = T::new();
    let f = t.markup(r#"<Frame layout="vertical" padding=10><Text w="fill">Hello</Text><Rect w=200 h=10/></Frame>"#)[0];
    let txt = t.doc.children(f)[0];
    // Fill width + text = auto height; the frame hugs the 200 px rectangle (wider than the text).
    assert_eq!(t.node(txt).text.as_ref().unwrap().resize, TextResize::AutoHeight);
    assert_eq!(t.node(txt).layout.unwrap().sizing_h, Sizing::Fill);
    assert_eq!(t.rel(f).2, 220.0);
    assert_eq!(t.rel(txt).2, 200.0);
    t.assert_laid_out();
}

#[test]
fn markup_fill_under_a_hugging_parent_makes_the_parent_fixed() {
    let mut t = T::new();
    let f = t.markup(r#"<Frame layout="horizontal" h=50><Rect w=10 h="fill"/></Frame>"#)[0];
    // Width still hugs (no w), height was given (fixed), the rect fills it.
    let item = t.node(f).layout.unwrap();
    assert_eq!((item.sizing_h, item.sizing_v), (Sizing::Hug, Sizing::Fixed));
    assert_eq!(t.rel(t.doc.children(f)[0]).3, 50.0);
    let g = t.markup(r#"<Frame layout="vertical"><Rect h="fill" w=10/></Frame>"#)[0];
    // A new hugging frame becomes fixed on the main axis its child fills.
    assert_eq!(t.node(g).layout.unwrap().sizing_h, Sizing::Hug);
    assert_eq!(t.node(g).layout.unwrap().sizing_v, Sizing::Fixed);
    // On the cross axis Fill stretches to what the other children make the hugging parent.
    let c = t.markup(r#"<Frame layout="vertical"><Rect w="fill" h=10/><Rect w=80 h=10/></Frame>"#)[0];
    assert_eq!(t.node(c).layout.unwrap().sizing_h, Sizing::Hug);
    assert_eq!(t.rel(t.doc.children(c)[0]).2, 80.0);
}

#[test]
fn markup_patches_layout_settings_and_removes_auto_layout() {
    let mut t = T::new();
    let f = t.markup(r#"<Frame layout="horizontal" gap=8><Rect w="fill" h=10/><Rect w=10 h=10/></Frame>"#)[0];
    let r = t.doc.children(f)[0];
    t.markup(&format!(r#"<Frame id="{f}" layout="vertical" padding="4 8 12" crossAlign="end"/>"#));
    let al = t.al(f).clone();
    assert_eq!(
        (al.mode, al.padding.top, al.padding.right, al.padding.bottom, al.padding.left),
        (LayoutMode::Vertical, 4.0, 8.0, 12.0, 8.0)
    );
    assert_eq!(al.cross_align, CrossAlign::End);
    // A number turns gap Auto off.
    t.markup(&format!(r#"<Frame id="{f}" gap="auto"/>"#));
    assert_eq!(t.al(f).main_align, MainAlign::SpaceBetween);
    t.markup(&format!(r#"<Frame id="{f}" gap=6/>"#));
    assert_eq!((t.al(f).main_align, t.al(f).gap), (MainAlign::Start, 6.0));
    // Resizing a hugging frame by number makes it fixed.
    t.markup(&format!(r#"<Frame id="{f}" h=200/>"#));
    assert_eq!(t.node(f).layout.unwrap_or_default().sizing_v, Sizing::Fixed);
    assert_eq!(t.rel(f).3, 200.0);
    // layout="none": children stop filling, the frame stops hugging.
    t.markup(&format!(r#"<Frame id="{f}" layout="none"/>"#));
    assert!(t.node(f).auto_layout.is_none());
    assert_eq!(t.node(f).layout.map(|l| l.sizing_h).unwrap_or_default(), Sizing::Fixed);
    assert!(t.node(r).layout.is_none());
}

#[test]
fn markup_grid_tracks_and_placement() {
    let mut t = T::new();
    let g = t.markup(
        r#"<Frame layout="grid" columns="1fr 1fr 60" rows=2 gap=10 w=300><Rect gridColumn="1 / span 2" w="fill" h=20/><Rect w=10 h=10 gridColumn="3" gridRow="2"/></Frame>"#,
    )[0];
    let grid = t.al(g).grid.clone().unwrap();
    assert_eq!(grid.columns.len(), 3);
    assert_eq!(grid.rows.len(), 2);
    assert_eq!((grid.column_gap, grid.row_gap), (10.0, 10.0));
    let [a, b] = [t.doc.children(g)[0], t.doc.children(g)[1]];
    assert_eq!(t.node(a).layout.unwrap().grid_column, Some(vangogh_schema::GridLine { start: Some(0), span: 2 }));
    // (300 - 60 - 20) / 2 = 110 per fr column; the span covers both plus the gap.
    assert_eq!(t.rel(a).2, 230.0);
    assert_eq!(t.rel(b).0, 240.0);
    t.assert_laid_out();
}

#[test]
fn markup_layout_errors_explain_themselves() {
    let mut t = T::new();
    let e = t.markup_err(r#"<Frame w=100 h=100><Rect w="fill" h=10/></Frame>"#);
    assert!(e.contains("isn't inside auto layout"), "{e}");
    let e = t.markup_err(r#"<Rect w="hug" h=10/>"#);
    assert!(e.contains("can't hug"), "{e}");
    let e = t.markup_err(r#"<Frame gap=8/>"#);
    assert!(e.contains("add layout="), "{e}");
    let e = t.markup_err(r#"<Frame layout="horizontal" columns=3/>"#);
    assert!(e.contains("layout=\"grid\""), "{e}");
    let e = t.markup_err(r#"<Rect w=10 h=10 constraints="top left"/>"#);
    assert!(e.contains("constraints is"), "{e}");
    let e = t.markup_err(r#"<Frame layout="vertical" padding="1 2 3 4 5"/>"#);
    assert!(e.contains("padding"), "{e}");
}

#[test]
fn markup_parent_attribute_is_an_alias_with_a_warning() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0.0, 0.0, 200.0, 200.0);
    let m = format!(r#"<Rect parent="{f}" w=10 h=10/><Rect parent="{f}" x=20 w=10 h=10/>"#);
    let out = t
        .reg
        .plan(
            &mut crate::CommandCtx::new(&t.doc, &mut t.ids, vangogh_doc::Actor::System),
            "markup.apply",
            json!({"markup": m}),
        )
        .unwrap();
    assert_eq!(out.warnings.len(), 2);
    assert!(out.warnings[0].contains("nest elements"), "{:?}", out.warnings);
    let ids = t.markup(&m);
    assert_eq!(t.doc.children(f), &ids[..]);
    // Nested elements take their parent from nesting.
    let e = t.markup_err(&format!(r#"<Frame><Rect parent="{f}" w=1 h=1/></Frame>"#));
    assert!(e.contains("nest it inside"), "{e}");
    let e = t.markup_err(r#"<Rect parent="9:999" w=1 h=1/>"#);
    assert!(e.contains("no layer has id"), "{e}");
}

#[test]
fn markup_accepts_quoted_numbers() {
    // What Claude wrote in a live run (the first try failed on x="0").
    let mut t = T::new();
    let id = t.markup(r##"<Screen name="Sign In" device="phone" x="0" y="0" w="393" h="852" fill="#FFFFFF"><Rect x="161" y="120px" w="72" h="72" radius="20"/></Screen>"##)[0];
    assert_eq!(t.rel(id), (0.0, 0.0, 393.0, 852.0));
    let r = t.doc.children(id)[0];
    assert_eq!(t.rel(r), (161.0, 120.0, 72.0, 72.0));
    assert_eq!(t.node(r).corner_radius, 20.0);
    let e = t.markup_err(r#"<Rect x="left" w=1 h=1/>"#);
    assert!(e.contains("x needs a number"), "{e}");
}

#[test]
fn ai_screens_reflow_when_the_device_changes() {
    // P4.9: a phone screen the AI builds without auto layout gets constraints that adapt it…
    let mut t = T::new();
    let s = t.markup(
        r##"<Screen name="Plain" device="phone" fill="#FFFFFF">
  <Rect name="Banner" x=24 y=80 w=345 h=120/>
  <Text name="Title" x=146 y=230 size=20>Welcome</Text>
  <Rect name="Badge" x=24 y=230 w=40 h=40/>
  <Rect name="Tab bar" x=0 y=769 w=393 h=83/>
  <Rect name="CTA" x=24 y=760 w=345 h=48/>
</Screen>"##,
    )[0];
    let id = |name: &str| t.doc.children(s).iter().copied().find(|c| t.node(*c).name == name).unwrap();
    let (banner, title, badge, tab, cta) = (id("Banner"), id("Title"), id("Badge"), id("Tab bar"), id("CTA"));
    let c = |t: &T, n| t.node(n).constraints.unwrap_or_default();
    use vangogh_schema::Constraint::*;
    assert_eq!((c(&t, banner).horizontal, c(&t, banner).vertical), (Stretch, Min));
    assert_eq!(c(&t, badge), vangogh_schema::Constraints::default());
    assert_eq!(c(&t, tab).horizontal, Stretch);
    assert_eq!(c(&t, tab).vertical, Max);
    assert_eq!(c(&t, cta).vertical, Max, "44 px above the bottom, in the lower part");
    // The title was placed centered (auto-width text centers rather than stretching).
    let (tx, _, tw, _) = t.rel(title);
    let centered = ((tx + tw / 2.0) - 393.0 / 2.0).abs() <= 0.5;
    assert_eq!(c(&t, title).horizontal == Center, centered);
    // …so switching to desktop reflows it.
    t.run("screen.setDevice", json!({"id": s.to_string(), "device": "desktop"}));
    let (w, h) = (t.rel(s).2, t.rel(s).3);
    assert!(w > 1000.0);
    assert_eq!(t.rel(banner), (24.0, 80.0, w - 48.0, 120.0));
    assert_eq!(t.rel(badge), (24.0, 230.0, 40.0, 40.0));
    assert_eq!(t.rel(tab), (0.0, h - 83.0, w, 83.0));
    assert_eq!(t.rel(cta).1, h - 92.0);
    // An auto-layout screen reflows by its layout.
    let al = t.markup(r#"<Screen device="phone" layout="vertical" padding="64 24" gap=16><Rect w="fill" h=48/><Text w="fill">Hello</Text></Screen>"#)[0];
    t.run("screen.setDevice", json!({"id": al.to_string(), "device": "desktop"}));
    let w = t.rel(al).2;
    assert_eq!(t.rel(t.doc.children(al)[0]).2, w - 48.0);
    assert_eq!(t.rel(t.doc.children(al)[1]).2, w - 48.0);
    t.assert_laid_out();
}

// ------------------------------------------------------------------ H1 R2: bounded recursion

#[test]
fn deep_trees_are_refused_before_anything_recurses() {
    let mut t = T::new();
    // Markup nesting is capped while parsing.
    let deep = "<Frame>".repeat(150) + &"</Frame>".repeat(150);
    assert!(t.markup_err(&deep).contains("at most 100 levels"));
    // One pair of braces only (200k braces used to overflow the stack).
    let braces = format!("<Rect x={}24{} w=1 h=1/>", "{".repeat(2000), "}".repeat(2000));
    assert!(t.markup_err(&braces).contains("one pair of braces"));
    assert_eq!(t.markup(r#"<Rect x={24} w=1 h=1/>"#).len(), 1);
    // The document refuses nesting past MAX_TREE_DEPTH (paste, create, move).
    // Every level is an auto-layout frame: layout and rendering recurse the whole chain.
    let mut parent = t.page();
    let mut depth = 1; // the page
    let mut top = None;
    while depth < vangogh_doc::MAX_TREE_DEPTH {
        let f = t.run("frame.create", json!({"parent": parent.to_string(), "w": 10, "h": 10}))[0];
        // Direct exec (the undo check in `run` re-applies the whole chain each time).
        t.reg
            .exec(&mut t.doc, &mut t.ids, vangogh_doc::Actor::System, "autoLayout.add", json!({"ids": [f.to_string()]}))
            .unwrap();
        top.get_or_insert(f);
        parent = f;
        depth += 1;
    }
    assert_eq!(t.err("frame.create", json!({"parent": parent.to_string(), "w": 10, "h": 10})), "too_deep");
    t.assert_laid_out();
    // Moving a subtree under a deep parent counts the subtree's height too.
    let other = t.frame(t.page(), 0.0, 0.0, 10.0, 10.0);
    t.frame(other, 0.0, 0.0, 5.0, 5.0);
    let deep_parent = t.doc.get(parent).unwrap().parent.unwrap();
    assert_eq!(t.err("node.move", json!({"ids": [other.to_string()], "parent": deep_parent.to_string()})), "too_deep");
    // Rendering the deepest chain fits a test thread's stack (2 MiB, like tokio's workers).
    vangogh_render::render(&t.doc, &[top.unwrap()], 1.0, vangogh_render::ImageFormat::Png).unwrap();
}

// ------------------------------------------------------------------ H1 R3: validation = commands

#[test]
fn raw_property_edits_get_the_commands_limits() {
    let mut t = T::new();
    let star = t.markup(r#"<Star w=40 h=40 points=5/>"#)[0];
    let r = t.rect(t.page(), 0.0, 0.0, 40.0, 40.0);
    let set = |t: &mut T, id: NodeId, props: serde_json::Value| {
        t.err("node.setProperties", json!({"ids": [id.to_string()], "properties": props}))
    };
    // A 4e9-point star used to make rendering allocate 137 GB.
    assert_eq!(set(&mut t, star, json!({"polygon.pointCount": 4_000_000_000u64})), "invalid_value");
    assert_eq!(set(&mut t, star, json!({"polygon.innerRadius": 3})), "invalid_value");
    // Tiny dash patterns took ~1 s per draw.
    assert_eq!(set(&mut t, r, json!({"strokeStyle.dashes": [0.001]})), "invalid_value");
    assert_eq!(t.err("node.setStrokeStyle", json!({"ids": [r.to_string()], "dashes": [0.1, 0.1]})), "invalid_args");
    // Invalid effects were silently dropped; unbounded counts were accepted.
    assert_eq!(
        set(&mut t, r, json!({"effects": [{"type": "layerBlur", "blur": -1, "visible": true}]})),
        "invalid_value"
    );
    let fills: Vec<_> = (0..17).map(|_| json!({"type": "solid", "color": {"r": 0, "g": 0, "b": 0, "a": 1}})).collect();
    assert_eq!(set(&mut t, r, json!({"fills": fills})), "invalid_value");
    assert_eq!(
        set(
            &mut t,
            r,
            json!({"layout": {"sizingH": "fixed", "sizingV": "fixed", "absolute": false, "minW": 50, "maxW": 10}})
        ),
        "invalid_value"
    );
    // Markup goes through the same validation.
    let shadows = vec!["0 1 2 0 #000000"; 20].join(", ");
    assert!(t.markup_err(&format!(r#"<Rect w=1 h=1 shadow="{shadows}"/>"#)).contains("effects"));
    // And drawing never trusts a stored count beyond the limit.
    let pts = vangogh_schema::shapes::polygon_points(
        vangogh_schema::NodeKind::Polygon,
        Some(vangogh_schema::PolygonData { point_count: u32::MAX, inner_radius: None }),
        vangogh_geometry::Size::new(10.0, 10.0),
    );
    assert_eq!(pts.len(), vangogh_schema::POLYGON_POINTS_MAX as usize);
}

/// CPU time this thread has used, in seconds: what a test that compares the cost of two runs
/// measures, since other work on the machine doesn't add to it (wall time it does, unevenly).
pub(super) fn thread_cpu_secs() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `ts` is a valid timespec to write to; the clock exists on every unix.
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) }, 0);
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

#[test]
fn long_list_markup_is_linear() {
    // H1 R4: 52 KB of <li> markup took 46 s (each item re-normalized every run). Compared as
    // the ratio of two sizes' thread CPU time (load on the machine doesn't count), sizes
    // interleaved and each the median of 3 (what does count, a busy core's cache, hits both).
    let mut t = T::new();
    let markup = |n: usize| {
        let items: String = (0..n).map(|i| format!("<li ordered indent={}><b>Item</b> {i}</li>\n", i % 3)).collect();
        format!("<Text w=300>{items}</Text>")
    };
    let (small, large) = (markup(250), markup(2500));
    t.markup(&markup(10)); // fonts load once
    let mut cost = |m: &str| {
        let started = thread_cpu_secs();
        let id = t.markup(m)[0];
        (thread_cpu_secs() - started, id)
    };
    let (mut s, mut l, mut id) = (vec![], vec![], None);
    for _ in 0..3 {
        s.push(cost(&small).0);
        let (secs, made) = cost(&large);
        l.push(secs);
        id = Some(made);
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[1]
    };
    let (small, large) = (median(&mut s), median(&mut l));
    // 10× the items: about 12× the time measured (linear), about 100× when quadratic.
    assert!(large / small < 30.0, "10× the items took {:.0}× as long", large / small);
    let text = t.node(id.unwrap()).text.clone().unwrap();
    assert_eq!(text.paragraphs.len(), 2500);
    assert!(text.paragraphs.iter().all(|p| p.list == Some(vangogh_schema::ListKind::Ordered)));
    assert_eq!(text.paragraphs[4].indent, 1);
    // Over the run limit fails before the work: cheaper than applying the 2500 items.
    let many: String = (0..10_001).map(|_| "<b>x</b> ").collect();
    let started = thread_cpu_secs();
    assert!(t.markup_err(&format!("<Text>{many}</Text>")).contains("style runs"));
    let refused = thread_cpu_secs() - started;
    assert!(refused < large, "refusing took {refused:.3} s, applying {large:.3} s");
}

#[test]
fn dropping_with_absolute_joins_auto_layout_outside_its_flow() {
    // UF1.13 (Figma C9): ⌃ / S held while dropping into auto layout → Ignore auto layout, where dropped.
    let (mut t, f, [a, b, c]) = row();
    t.run("autoLayout.add", json!({"ids": [f.to_string()]}));
    let flow_before: Vec<_> = [a, b, c].iter().map(|id| t.rel(*id)).collect();
    let loose = t.rect(t.page(), 600.0, 600.0, 30.0, 30.0);
    // Drop it at page (300, 250): 200, 150 inside the frame at (100, 100).
    t.run(
        "node.translate",
        json!({"ids": [loose.to_string()], "dx": -300, "dy": -350, "parent": f.to_string(), "absolute": true}),
    );
    let n = t.node(loose);
    assert_eq!(n.parent, Some(f));
    assert!(n.layout.is_some_and(|l| l.absolute), "Ignore auto layout is on");
    assert_eq!((n.transform.e, n.transform.f), (200.0, 150.0), "it stays where it was dropped");
    let flow_after: Vec<_> = [a, b, c].iter().map(|id| t.rel(*id)).collect();
    assert_eq!(flow_before, flow_after, "the flow doesn't move");
    t.assert_laid_out();
    // Without `absolute` it joins the flow (the layout places it).
    let other = t.rect(t.page(), 600.0, 600.0, 30.0, 30.0);
    t.run("node.translate", json!({"ids": [other.to_string()], "dx": -300, "dy": -350, "parent": f.to_string()}));
    assert!(!t.node(other).layout.is_some_and(|l| l.absolute));
    assert_ne!((t.node(other).transform.e, t.node(other).transform.f), (200.0, 150.0));
    // Into a frame without auto layout, `absolute` changes nothing else.
    let plain = t.frame(t.page(), 0.0, 800.0, 200.0, 200.0);
    let third = t.rect(t.page(), 600.0, 600.0, 30.0, 30.0);
    t.run(
        "node.translate",
        json!({"ids": [third.to_string()], "dx": -590, "dy": 210, "parent": plain.to_string(), "absolute": true}),
    );
    assert!(t.node(third).layout.is_none());
}

#[test]
fn add_with_a_flow_converts_a_frame_that_way() {
    // UF2.17: the Layout section's flow buttons on a frame without auto layout.
    for mode in ["vertical", "horizontal", "grid"] {
        let (mut t, f, _) = row();
        t.run("autoLayout.add", json!({"ids": [f.to_string()], "mode": mode}));
        let al = t.al(f);
        assert_eq!(serde_json::to_value(al.mode).unwrap(), json!(mode), "{mode}");
        t.assert_laid_out();
    }
}

#[test]
fn gap_targets_the_active_layout_and_specific_axes_win() {
    let mut t = T::new();
    let items = r#"<Rect w=fill h=36/><Rect w=fill h=36/><Rect w=fill h=36/><Rect w=fill h=36/>"#;
    let grids = t.markup(&format!(
        r#"<Frame w=210 h=120 layout="grid" gap=13 rowGap=7>{items}</Frame>
           <Frame w=210 h=120 layout="horizontal" gap=auto>{items}</Frame>"#
    ));
    let a = grids[0];
    let b = grids[1];
    t.run("autoLayout.set", json!({"ids":[b],"mode":"grid","gap":13,"rowGap":7}));
    let positions = |t: &T, id| t.doc.children(id).iter().map(|&i| t.rel(i)).collect::<Vec<_>>();
    assert_eq!(positions(&t, a), positions(&t, b));
    assert_eq!(t.al(a).grid, t.al(b).grid);
    assert_eq!(positions(&t, b)[3], (111.5, 43.0, 98.5, 36.0));
    t.run("autoLayout.set", json!({"ids":[b],"gap":21}));
    assert_eq!(positions(&t, b)[3], (115.5, 57.0, 94.5, 36.0));
    t.markup(&format!(r#"<Frame id="{b}" columnGap=7 gap=13/>"#));
    assert_eq!(positions(&t, b)[3], (108.5, 49.0, 101.5, 36.0));
    t.assert_laid_out();
}

#[test]
fn grid_gap_bindings_follow_the_solved_tracks_through_edits() {
    let mut t = T::new();
    let token = t.run("variable.create", json!({"type":"float","name":"space","value":13,"scopes":["gap"]}))[0];
    let mark = r#"<Frame w=210 h=120 layout="grid" gap="{space}"><Rect w=fill h=36/><Rect w=fill h=36/><Rect w=fill h=36/></Frame>"#;
    let id = t.markup(mark)[0];
    let origin = |t: &T| {
        let children = t.doc.children(id);
        (t.rel(children[1]).0, t.rel(children[2]).1)
    };
    assert_eq!(origin(&t), (111.5, 49.0));
    t.run("variable.setValue", json!({"id":token,"value":21}));
    assert_eq!(origin(&t), (115.5, 57.0));
    t.run("autoLayout.set", json!({"ids":[id],"columnGap":6}));
    t.run("variable.setValue", json!({"id":token,"value":17}));
    assert_eq!(origin(&t), (108.0, 53.0), "only the edited axis detaches");
    t.markup(&format!(r#"<Frame id="{id}" columnGap="{{space}}" rowGap=8/>"#));
    t.run("variable.setValue", json!({"id":token,"value":11}));
    assert_eq!(origin(&t), (110.5, 44.0));
    t.markup(&format!(r#"<Frame id="{id}" columnGap=5 gap="{{space}}"/>"#));
    t.run("variable.setValue", json!({"id":token,"value":15}));
    assert_eq!(origin(&t), (107.5, 51.0));
    t.assert_laid_out();
}

#[test]
fn fixed_gap_exits_space_between_unless_explicitly_retained() {
    let mut t = T::new();
    let id =
        t.markup(r#"<Frame w=200 h=60 layout="horizontal" gap=auto><Rect w=40 h=10/><Rect w=40 h=10/></Frame>"#)[0];
    let child = t.doc.children(id)[1];
    assert_eq!(t.rel(child).0, 160.);
    t.run("autoLayout.set", json!({"ids":[id],"gap":9}));
    assert_eq!(t.rel(child).0, 49.);
    t.run("autoLayout.set", json!({"ids":[id],"gap":13,"mainAlign":"spaceBetween"}));
    assert_eq!(t.rel(child).0, 160.);
    t.assert_laid_out();
}

#[test]
fn a_grid_rejects_an_ineffective_stack_setting_with_the_correct_paths() {
    let mut t = T::new();
    let g = t.markup(r#"<Frame layout="grid" w=120 h=100/>"#)[0];
    let v = t.run("variable.create", json!({"type":"float","value":9}))[0];
    let issue = t.markup_err(&format!(r#"<Frame id="{g}" gap=auto/>"#));
    assert!(issue.contains("columnGap") && issue.contains("rowGap"), "{issue}");
    assert_eq!(t.err("variable.bind", json!({"ids":[g],"variable":v,"path":"autoLayout.gap"})), "invalid_args");
    t.run("variable.bind", json!({"ids":[g],"variable":v,"path":"autoLayout.grid.columnGap"}));
    assert_eq!(t.al(g).grid.as_ref().unwrap().column_gap, 9.);
}
