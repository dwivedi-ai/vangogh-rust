//! `layout::grid_geometry` (P4.4a): the tracks and cells the canvas draws its grid handles with
//! must be the ones the layout pass placed the children in, so the handles can never disagree
//! with the stored layout.

use vangogh_doc::layout::grid_geometry;
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_schema::{
    AutoLayout, GridLine, GridTrack, GridTracks, LayoutItem, LayoutMode, Node, NodeId, NodeKind, Padding, Size, Sizing,
};

/// A child: width, height, column and row placement, visible, absolute.
type Spec = (f64, f64, Option<GridLine>, Option<GridLine>, bool, bool);

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "test")
}

/// A 3-column grid (100 px · 1fr · hug) with padding and gaps, five children: one spans two
/// columns, one is placed in row 2 / column 3, one is hidden, one absolute.
fn setup(sizing: Sizing) -> (Doc, NodeId, Vec<NodeId>) {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let mut frame = Node::new(ids.next_id(), NodeKind::Frame, Some(page), doc.index_for_append(page), "Grid");
    frame.size = Size::new(420.0, 300.0);
    frame.auto_layout = Some(AutoLayout {
        mode: LayoutMode::Grid,
        padding: Padding { top: 12.0, right: 10.0, bottom: 14.0, left: 16.0 },
        grid: Some(GridTracks {
            columns: vec![GridTrack::Fixed { size: 100.0 }, GridTrack::Fr { fr: 1.0 }, GridTrack::Hug],
            rows: vec![GridTrack::Hug, GridTrack::Fixed { size: 70.0 }],
            column_gap: 8.0,
            row_gap: 6.0,
        }),
        ..Default::default()
    });
    frame.layout = Some(LayoutItem { sizing_h: Sizing::Fixed, sizing_v: sizing, ..Default::default() });
    let f = frame.id;
    doc.apply(tx(vec![Op::create(frame)])).unwrap();
    let mut kids = vec![];
    let specs: [Spec; 6] = [
        (40.0, 30.0, None, None, true, false),
        (60.0, 50.0, Some(GridLine { start: None, span: 2 }), None, true, false),
        (
            30.0,
            20.0,
            Some(GridLine { start: Some(2), span: 1 }),
            Some(GridLine { start: Some(1), span: 1 }),
            true,
            false,
        ),
        (20.0, 20.0, None, None, true, false),
        (25.0, 25.0, None, None, false, false),
        (15.0, 15.0, None, None, true, true),
    ];
    for (w, h, column, row, visible, absolute) in specs {
        let mut n = Node::new(ids.next_id(), NodeKind::Rectangle, Some(f), doc.index_for_append(f), "Cell");
        n.size = Size::new(w, h);
        n.visible = visible;
        n.layout = Some(LayoutItem { grid_column: column, grid_row: row, absolute, ..Default::default() });
        kids.push(n.id);
        doc.apply(tx(vec![Op::create(n)])).unwrap();
    }
    (doc, f, kids)
}

#[test]
fn the_geometry_is_where_layout_put_the_children() {
    for sizing in [Sizing::Fixed, Sizing::Hug] {
        let (doc, f, kids) = setup(sizing);
        let g = grid_geometry(&doc, f).expect("a grid");
        let frame = doc.get(f).unwrap();
        assert_eq!((g.column_gap, g.row_gap), (8.0, 6.0));
        assert_eq!(g.columns.len(), 3);
        assert_eq!(g.columns[0], [16.0, 100.0], "the first column starts after the left padding");
        // Columns and rows tile the content box: each starts a gap after the previous one ends.
        for t in [&g.columns, &g.rows] {
            for w in t.windows(2) {
                let gap = if std::ptr::eq(t, &g.columns) { 8.0 } else { 6.0 };
                assert!((w[1][0] - (w[0][0] + w[0][1] + gap)).abs() < 1e-9, "{t:?}");
            }
        }
        let last = g.columns.last().unwrap();
        assert!((last[0] + last[1] - (frame.size.w - 10.0)).abs() < 1e-6, "the fr column fills the fixed width");
        if sizing == Sizing::Hug {
            let r = g.rows.last().unwrap();
            assert!((r[0] + r[1] + 14.0 - frame.size.h).abs() < 1e-6, "a hugging grid ends at its last row");
        }
        // Hidden and absolute children have no cell; the others sit at their cell's top-left
        // (default alignment: start), inside its area.
        assert_eq!(g.cells.len(), 4);
        assert!(g.cells.iter().all(|c| c.id != kids[4] && c.id != kids[5]));
        for c in &g.cells {
            let n = doc.get(c.id).unwrap();
            let col = g.columns[c.column];
            let row = g.rows[c.row];
            let area_w =
                g.columns[c.column + c.column_span - 1][0] + g.columns[c.column + c.column_span - 1][1] - col[0];
            assert_eq!((n.transform.e, n.transform.f), (col[0], row[0]), "{:?}", c);
            assert!(
                n.size.w <= area_w + 1e-9
                    && n.size.h
                        <= g.rows[c.row + c.row_span - 1][0] + g.rows[c.row + c.row_span - 1][1] - row[0] + 1e-9
            );
        }
        let placed = |id: NodeId| g.cells.iter().find(|c| c.id == id).copied().unwrap();
        assert_eq!((placed(kids[0]).column, placed(kids[0]).row), (0, 0));
        assert_eq!(
            (placed(kids[1]).column, placed(kids[1]).column_span),
            (1, 2),
            "the span takes the next two columns"
        );
        assert_eq!((placed(kids[2]).column, placed(kids[2]).row), (2, 1), "an explicit placement");
        assert_eq!((placed(kids[3]).column, placed(kids[3]).row), (0, 1), "auto placement fills the next free cell");
    }
}

#[test]
fn only_grids_have_one() {
    let (mut doc, f, kids) = setup(Sizing::Fixed);
    assert!(grid_geometry(&doc, kids[0]).is_none());
    let mut al = doc.get(f).unwrap().auto_layout.clone().unwrap();
    al.mode = LayoutMode::Horizontal;
    doc.apply(tx(vec![Op::set(f, "autoLayout", serde_json::to_value(&al).unwrap())])).unwrap();
    assert!(grid_geometry(&doc, f).is_none());
}
