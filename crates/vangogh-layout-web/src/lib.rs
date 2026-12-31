//! The document's auto layout pass in the browser (TODO P4.4; decision D15 in docs/02).
//!
//! The server lays out every transaction (`vangogh_doc::layout`). While a gesture is in progress the
//! editor previews uncommitted changes locally; this module runs the *same* pass on the affected
//! subtree so siblings, fills and hugging parents move live and land exactly where the commit
//! puts them. Text keeps its stored size here (no font measurement in this module).
//!
//! `new Subtree(nodes)` keeps the top auto-layout frame of a chain and all its descendants, as
//! the document has them; a gesture's moves then send only the layers its preview changes:
//!
//! - `relayout(changed, dirty)`: the `set` ops (`transform`, `size`) layout adds once `changed`
//!   (whole layers, as the preview makes them) replace the kept ones and `dirty` changed, as JSON.
//! - `gridGeometry(changed, id)`: the columns, rows and cells of grid frame `id` then (P4.4a: the
//!   canvas's grid handles), as `vangogh_doc::layout::grid_geometry` computes them.
//!
//! Sending the whole chain on every pointer move cost a big screen about 20 ms a move, nearly all
//! of it copying and reading layers that hadn't changed.

use std::collections::BTreeSet;
use vangogh_doc::{Doc, Op, layout};
use vangogh_schema::{Document, FractionalIndex, Node, NodeId};
use wasm_bindgen::prelude::*;

/// A chain's subtree, kept for laying out previews of changes to it (see the module docs).
#[wasm_bindgen]
pub struct Subtree {
    doc: Doc,
    root: NodeId,
    /// The scratch page the root sits on (its real parent isn't needed: chains stop at it).
    page: NodeId,
}

impl Subtree {
    /// The subtree of `nodes` (its first node is the root), as the layout pass sees it.
    pub fn from_nodes(nodes: Vec<Node>) -> Result<Subtree, String> {
        let root = nodes.first().ok_or("an empty subtree")?.id;
        let ids: BTreeSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        let mut doc = Document::new_with_page("Preview");
        let page = doc.nodes.keys().copied().find(|id| *id != vangogh_schema::ROOT_ID).expect("a page");
        for mut n in nodes {
            if n.id == root {
                Self::on_page(&mut n, page);
            } else if !n.parent.is_some_and(|p| ids.contains(&p)) {
                return Err(format!("{} is not inside the subtree of {root}", n.id));
            }
            doc.nodes.insert(n.id, n.into());
        }
        // Indexed for layout alone: what its layers' bindings, styles and instances point at is
        // outside the subtree.
        let doc = Doc::for_layout(doc).map_err(|e| e.message)?;
        Ok(Subtree { doc, root, page })
    }

    fn on_page(root: &mut Node, page: NodeId) {
        root.parent = Some(page);
        root.index = FractionalIndex::first();
    }

    /// The kept subtree with `changed` in place of its layers.
    fn with(&self, mut changed: Vec<Node>) -> Result<Doc, String> {
        for n in changed.iter_mut().filter(|n| n.id == self.root) {
            Self::on_page(n, self.page);
        }
        self.doc.with_layers(changed)
    }

    /// The ops that lay out the subtree once `changed` replace its layers and `dirty` changed.
    pub fn layout_ops(&self, changed: Vec<Node>, dirty: &[NodeId]) -> Result<Vec<Op>, String> {
        Ok(layout::layout_ops(&self.with(changed)?, dirty))
    }

    /// The grid geometry of frame `id` once `changed` replace its layers.
    pub fn grid(&self, changed: Vec<Node>, id: NodeId) -> Result<Option<layout::GridGeometry>, String> {
        Ok(layout::grid_geometry(&self.with(changed)?, id))
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str, what: &str) -> Result<T, JsError> {
    serde_json::from_str(json).map_err(|e| JsError::new(&format!("{what}: {e}")))
}

/// JSON in, JSON out (see the module docs).
#[wasm_bindgen]
impl Subtree {
    #[wasm_bindgen(constructor)]
    pub fn new(nodes_json: &str) -> Result<Subtree, JsError> {
        Subtree::from_nodes(parse(nodes_json, "nodes")?).map_err(|e| JsError::new(&e))
    }

    pub fn relayout(&self, changed_json: &str, dirty_json: &str) -> Result<String, JsError> {
        let dirty: Vec<NodeId> = parse(dirty_json, "dirty")?;
        let ops = self.layout_ops(parse(changed_json, "changed")?, &dirty).map_err(|e| JsError::new(&e))?;
        Ok(serde_json::to_string(&ops).expect("ops serialize"))
    }

    /// `null` unless `id` is a grid auto-layout frame.
    #[wasm_bindgen(js_name = gridGeometry)]
    pub fn grid_geometry(&self, changed_json: &str, id_json: &str) -> Result<String, JsError> {
        let g = self.grid(parse(changed_json, "changed")?, parse(id_json, "id")?).map_err(|e| JsError::new(&e))?;
        Ok(serde_json::to_string(&g).expect("geometry serializes"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::{AutoLayout, LayoutItem, LayoutMode, NodeKind, Sizing};

    fn node(id: u32, kind: NodeKind, parent: Option<u32>, w: f64, h: f64) -> Node {
        let mut n =
            Node::new(NodeId::new(1, id), kind, parent.map(|p| NodeId::new(1, p)), FractionalIndex::first(), "n");
        n.size = vangogh_schema::Size::new(w, h);
        n
    }

    #[test]
    fn a_resized_child_pushes_its_siblings_and_the_hugging_parent_grows() {
        let mut f = node(1, NodeKind::Frame, Some(99), 100.0, 40.0);
        f.auto_layout = Some(AutoLayout { mode: LayoutMode::Horizontal, gap: 10.0, ..Default::default() });
        f.layout = Some(LayoutItem { sizing_h: Sizing::Hug, sizing_v: Sizing::Hug, ..Default::default() });
        let mut a = node(2, NodeKind::Rectangle, Some(1), 60.0, 40.0); // was 40 wide; the preview made it 60
        a.index = FractionalIndex("a".into());
        let mut b = node(3, NodeKind::Rectangle, Some(1), 40.0, 40.0);
        b.index = FractionalIndex("b".into());
        b.transform = vangogh_schema::Affine::translate(50.0, 0.0);
        let ops = Subtree::from_nodes(vec![f, a, b]).unwrap().layout_ops(vec![], &[NodeId::new(1, 2)]).unwrap();
        let get = |id: u32, path: &str| {
            ops.iter().find_map(|o| match o {
                Op::Set { id: i, path: p, value, .. } if *i == NodeId::new(1, id) && p == path => Some(value.clone()),
                _ => None,
            })
        };
        assert_eq!(get(3, "transform").unwrap()["e"], 70.0);
        assert_eq!(get(1, "size").unwrap()["w"], 110.0);
    }

    #[test]
    fn a_grids_geometry_comes_back() {
        let mut f = node(1, NodeKind::Frame, Some(99), 200.0, 100.0);
        f.auto_layout = Some(AutoLayout {
            mode: LayoutMode::Grid,
            grid: Some(vangogh_schema::GridTracks {
                columns: vec![vangogh_schema::GridTrack::Fr { fr: 1.0 }, vangogh_schema::GridTrack::Fr { fr: 1.0 }],
                rows: vec![vangogh_schema::GridTrack::Hug],
                column_gap: 10.0,
                row_gap: 0.0,
            }),
            ..Default::default()
        });
        let mut a = node(2, NodeKind::Rectangle, Some(1), 40.0, 40.0);
        a.index = FractionalIndex("a".into());
        let mut b = node(3, NodeKind::Rectangle, Some(1), 40.0, 40.0);
        b.index = FractionalIndex("b".into());
        let g = Subtree::from_nodes(vec![f.clone(), a, b]).unwrap().grid(vec![], NodeId::new(1, 1)).unwrap().unwrap();
        assert_eq!(g.columns, vec![[0.0, 95.0], [105.0, 95.0]]);
        assert_eq!(g.cells[1].id, NodeId::new(1, 3));
        assert_eq!(g.cells[1].column, 1);
        assert!(Subtree::from_nodes(vec![f]).unwrap().grid(vec![], NodeId::new(1, 2)).unwrap().is_none());
    }

    /// A design-system document: an auto layout row holding a layer bound to a variable and an
    /// instance (both point outside the subtree the browser sends). The browser's relayout of the
    /// previewed change lands every layer where the server's layout pass puts it.
    #[test]
    fn the_preview_of_a_design_system_subtree_matches_the_server() {
        use std::collections::BTreeMap;
        use vangogh_doc::{Actor, IdGen, Transaction};
        use vangogh_schema::{CollectionData, Color, InstanceData, Paint, VariableData, VariableMode, VariableScope};
        use vangogh_schema::{VariableType, VariableValue};
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let mut ids = IdGen::for_session(1, &doc);
        let apply = |doc: &mut Doc, ops: Vec<Op>| doc.apply(Transaction::new(ops, Actor::System, "t")).unwrap();
        let mut make = |doc: &Doc, kind: NodeKind, parent: NodeId, name: &str| {
            Node::new(ids.next_id(), kind, Some(parent), doc.index_for_append(parent), name)
        };
        // A colour variable in Definitions.
        let defs = make(&doc, NodeKind::Definitions, vangogh_schema::ROOT_ID, "Definitions");
        let defs_id = defs.id;
        apply(&mut doc, vec![Op::create(defs)]);
        let mut col = make(&doc, NodeKind::VariableCollection, defs_id, "Theme");
        let light = NodeId::new(1, 900);
        col.variable_collection = Some(Box::new(CollectionData {
            modes: vec![VariableMode { mode_id: light, name: "Light".into() }],
            default_mode_id: light,
            hidden_from_publishing: false,
        }));
        let col_id = col.id;
        apply(&mut doc, vec![Op::create(col)]);
        let mut bg = make(&doc, NodeKind::Variable, col_id, "bg");
        bg.variable = Some(Box::new(VariableData {
            resolved_type: VariableType::Color,
            values_by_mode: BTreeMap::from([(light, VariableValue::Color(Color::WHITE))]),
            description: String::new(),
            scopes: vec![VariableScope::AllScopes],
            code_syntax: Default::default(),
            hidden_from_publishing: false,
        }));
        let bg_id = bg.id;
        apply(&mut doc, vec![Op::create(bg)]);
        // A main component with one layer.
        let mut main = make(&doc, NodeKind::Component, page, "Chip");
        main.size = vangogh_schema::Size::new(30.0, 20.0);
        let main_id = main.id;
        apply(&mut doc, vec![Op::create(main)]);
        let mut dot = make(&doc, NodeKind::Rectangle, main_id, "Dot");
        dot.size = vangogh_schema::Size::new(10.0, 10.0);
        apply(&mut doc, vec![Op::create(dot)]);
        // The row: a bound layer, an instance of the chip, a plain layer.
        let mut row = make(&doc, NodeKind::Frame, page, "Row");
        row.transform = vangogh_schema::Affine::translate(0.0, 100.0);
        row.auto_layout = Some(AutoLayout { mode: LayoutMode::Horizontal, gap: 10.0, ..Default::default() });
        row.layout = Some(LayoutItem { sizing_h: Sizing::Hug, sizing_v: Sizing::Hug, ..Default::default() });
        let row_id = row.id;
        apply(&mut doc, vec![Op::create(row)]);
        let mut a = make(&doc, NodeKind::Rectangle, row_id, "A");
        a.size = vangogh_schema::Size::new(40.0, 40.0);
        a.fills = vec![Paint::solid(Color::WHITE)];
        a.bound_variables = Some(BTreeMap::from([("fills.0.color".to_string(), bg_id)]));
        let a_id = a.id;
        let mut inst = make(&doc, NodeKind::Instance, row_id, "Chip");
        inst.instance = Some(Box::new(InstanceData {
            component_id: main_id,
            component_properties: BTreeMap::new(),
            overrides: BTreeMap::new(),
            is_exposed_instance: false,
        }));
        let mut b = make(&doc, NodeKind::Rectangle, row_id, "B");
        b.size = vangogh_schema::Size::new(40.0, 40.0);
        apply(&mut doc, vec![Op::create(a), Op::create(inst), Op::create(b)]);

        // The gesture: A grows to 70 wide. The browser keeps the row's subtree and previews the
        // change on it…
        let wide = vangogh_schema::Size::new(70.0, 40.0);
        let subtree: Vec<Node> = doc.subtree(row_id).into_iter().map(|id| doc.get(id).unwrap().clone()).collect();
        assert!(subtree.iter().any(|n| n.instance_source.is_some()), "the instance is materialized");
        let kept = Subtree::from_nodes(subtree.clone()).unwrap();
        let changed = Node { size: wide, ..doc.get(a_id).unwrap().clone() };
        let preview = kept.layout_ops(vec![changed.clone()], &[a_id]).unwrap();
        // …and the server commits it.
        apply(&mut doc, vec![Op::set(a_id, "size", wide)]);
        for n in subtree.into_iter().map(|n| if n.id == a_id { changed.clone() } else { n }) {
            let mut want = serde_json::json!({ "transform": n.transform, "size": n.size });
            for op in &preview {
                if let Op::Set { id, path, value, .. } = op
                    && *id == n.id
                {
                    want[path.as_ref()] = (**value).clone();
                }
            }
            let at = doc.get(n.id).unwrap();
            let server = serde_json::json!({ "transform": at.transform, "size": at.size });
            assert_eq!(want, server, "{} ({})", n.name, n.id);
        }
        assert_eq!(doc.get(row_id).unwrap().size.w, 70.0 + 10.0 + 30.0 + 10.0 + 40.0, "the row hugs");
    }

    /// A horizontal row (gap 10) of three 40-wide rects, kept as a subtree.
    fn row() -> (Subtree, Vec<Node>) {
        let mut f = node(1, NodeKind::Frame, Some(99), 140.0, 40.0);
        f.auto_layout = Some(AutoLayout { mode: LayoutMode::Horizontal, gap: 10.0, ..Default::default() });
        f.layout = Some(LayoutItem { sizing_h: Sizing::Hug, sizing_v: Sizing::Hug, ..Default::default() });
        let mut nodes = vec![f];
        for (i, index) in ["a", "b", "c"].into_iter().enumerate() {
            let mut r = node(2 + i as u32, NodeKind::Rectangle, Some(1), 40.0, 40.0);
            r.index = FractionalIndex(index.into());
            r.transform = vangogh_schema::Affine::translate(50.0 * i as f64, 0.0);
            nodes.push(r);
        }
        (Subtree::from_nodes(nodes.clone()).unwrap(), nodes)
    }

    fn x_of(ops: &[Op], id: u32) -> Option<f64> {
        ops.iter().find_map(|o| match o {
            Op::Set { id: i, path, value, .. } if *i == NodeId::new(1, id) && path == "transform" => {
                value["e"].as_f64()
            }
            _ => None,
        })
    }

    #[test]
    fn a_kept_subtree_lays_out_a_reorder_and_forgets_it_after() {
        let (kept, nodes) = row();
        // The first rect dragged to the end of the row: a new index after the others.
        let last = Node { index: FractionalIndex("d".into()), ..nodes[1].clone() };
        let ops = kept.layout_ops(vec![last], &[NodeId::new(1, 1)]).unwrap();
        assert_eq!([x_of(&ops, 3), x_of(&ops, 4), x_of(&ops, 2)], [Some(0.0), Some(50.0), Some(100.0)]);
        // The next move sends nothing changed: the row is as the document has it.
        let ops = kept.layout_ops(vec![], &[NodeId::new(1, 1)]).unwrap();
        assert_eq!([x_of(&ops, 2), x_of(&ops, 3), x_of(&ops, 4)], [None, None, None], "already in place: {ops:?}");
    }

    #[test]
    fn a_change_to_the_chains_top_frame_lays_it_out_too() {
        let (kept, nodes) = row();
        let mut wider = nodes[0].clone();
        wider.auto_layout.as_mut().unwrap().gap = 20.0;
        let ops = kept.layout_ops(vec![wider], &[NodeId::new(1, 1)]).unwrap();
        assert_eq!([x_of(&ops, 3), x_of(&ops, 4)], [Some(60.0), Some(120.0)]);
        // A layer the subtree doesn't hold is refused, not added.
        assert!(kept.layout_ops(vec![node(9, NodeKind::Rectangle, Some(1), 1.0, 1.0)], &[]).is_err());
    }

    #[test]
    fn foreign_nodes_are_refused() {
        let f = node(1, NodeKind::Frame, Some(99), 100.0, 40.0);
        let stray = node(2, NodeKind::Rectangle, Some(7), 10.0, 10.0);
        assert!(Subtree::from_nodes(vec![f, stray]).is_err());
    }
}
