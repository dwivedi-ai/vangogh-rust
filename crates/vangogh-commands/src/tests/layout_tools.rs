//! Guides, layout grids, sections and slices (P4.5a–c, P3.9a). `T::run` checks exact undo and redo.

use super::*;
use vangogh_schema::{GridAlign, GridPattern, Guide, GuideAxis, LayoutGrid};

#[test]
fn pages_and_frames_keep_guides() {
    let mut t = T::new();
    let page = t.page();
    let g = json!([{"axis": "x", "offset": 120}, {"axis": "y", "offset": -40.5}]);
    t.run("node.setGuides", json!({"id": page.to_string(), "guides": g}));
    let guides = t.doc.get(page).unwrap().page.as_ref().unwrap().guides.clone().unwrap();
    assert_eq!(guides, vec![Guide { axis: GuideAxis::X, offset: 120.0 }, Guide { axis: GuideAxis::Y, offset: -40.5 }]);
    assert_eq!(t.err("node.setGuides", json!({"id": page.to_string(), "guides": g})), "no_op");
    let f = t.run("frame.create", json!({"x": 0, "y": 0, "w": 300, "h": 200}))[0];
    t.run("node.setGuides", json!({"id": f.to_string(), "guides": [{"axis": "y", "offset": 50}]}));
    assert_eq!(t.doc.get(f).unwrap().guides.as_ref().unwrap().len(), 1);
    t.run("node.setGuides", json!({"id": f.to_string(), "guides": []}));
    assert!(t.doc.get(f).unwrap().guides.is_none(), "an empty list removes them");
    let r = t.rect(page, 0.0, 0.0, 10.0, 10.0);
    assert_eq!(t.err("node.setGuides", json!({"id": r.to_string(), "guides": g})), "invalid_args");
}

#[test]
fn frames_take_layout_grids() {
    let mut t = T::new();
    let f = t.run("frame.create", json!({"x": 0, "y": 0, "w": 1000, "h": 600}))[0];
    let cols = LayoutGrid { count: Some(12), ..LayoutGrid::new(GridPattern::Columns) };
    t.run("node.setLayoutGrids", json!({"ids": [f.to_string()], "grids": [cols, LayoutGrid::new(GridPattern::Grid)]}));
    let grids = t.doc.get(f).unwrap().layout_grids.clone().unwrap();
    assert_eq!((grids.len(), grids[0].count, grids[0].align), (2, Some(12), GridAlign::Stretch));
    let bad = LayoutGrid { gutter: -1.0, ..cols };
    assert_eq!(t.err("node.setLayoutGrids", json!({"ids": [f.to_string()], "grids": [bad]})), "invalid_args");
    let r = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    assert_eq!(t.err("node.setLayoutGrids", json!({"ids": [r.to_string()], "grids": []})), "invalid_args");
    t.run("node.setLayoutGrids", json!({"ids": [f.to_string()], "grids": []}));
    assert!(t.doc.get(f).unwrap().layout_grids.is_none());
}

#[test]
fn sections_hold_frames_and_wrap_layers() {
    let mut t = T::new();
    let s = t.run("section.create", json!({"x": 0, "y": 0, "w": 800, "h": 600}))[0];
    let n = t.doc.get(s).unwrap();
    assert_eq!((n.kind, n.name.as_str(), n.fills.len()), (NodeKind::Section, "Section 1", 1));
    // Frames and sections go in sections; sections don't go in frames.
    let f = t.run("frame.create", json!({"parent": s.to_string(), "x": 40, "y": 40, "w": 200, "h": 100}))[0];
    assert_eq!(t.doc.get(f).unwrap().parent, Some(s));
    let inner = t.run("section.create", json!({"parent": s.to_string(), "x": 300, "y": 40, "w": 200, "h": 200}))[0];
    assert_eq!(t.doc.get(inner).unwrap().parent, Some(s));
    assert_eq!(t.err("section.create", json!({"parent": f.to_string()})), "invalid_args");
    // Wrapping layers keeps them where they are on the canvas.
    let a = t.rect(t.page(), 1000.0, 100.0, 50.0, 50.0);
    let b = t.rect(t.page(), 1100.0, 200.0, 50.0, 50.0);
    let w = t.run("section.create", json!({"ids": [a.to_string(), b.to_string()]}))[0];
    assert_eq!(t.doc.get(a).unwrap().parent, Some(w));
    assert_eq!(t.bounds(a), Rect::new(1000.0, 100.0, 50.0, 50.0));
    // 100 px around by default (Figma's Wrap in new section: 10 × Big nudge, UF2.33).
    assert_eq!(t.bounds(w), Rect::new(900.0, 0.0, 350.0, 350.0));
    // The app passes 10 × the person's Big nudge.
    let c = t.rect(t.page(), 2000.0, 100.0, 50.0, 50.0);
    let w2 = t.run("section.create", json!({"ids": [c.to_string()], "padding": 80}))[0];
    assert_eq!(t.bounds(w2), Rect::new(1920.0, 20.0, 210.0, 210.0));
    assert_eq!(t.err("section.create", json!({"ids": [c.to_string()], "padding": -1})), "invalid_args");
}

#[test]
fn slices_are_undrawn_export_areas() {
    let mut t = T::new();
    let s = t.run("slice.create", json!({"x": 10, "y": 20, "w": 64, "h": 32}))[0];
    let n = t.doc.get(s).unwrap();
    assert_eq!((n.kind, n.fills.len(), n.exports.as_ref().unwrap().len()), (NodeKind::Slice, 0, 1));
    assert_eq!(
        t.err("node.setPaints", json!({"ids": [s.to_string()], "list": "fills", "paints": [{"type": "solid", "color": {"r": 0, "g": 0, "b": 0}}]})),
        "invalid_value",
        "slices draw nothing"
    );
}
