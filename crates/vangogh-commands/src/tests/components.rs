//! Components and instances (5.4): ⌥⌘K in place and wrapping, instances that follow their
//! main, edits inside instances becoming overrides (and what's refused), wired text editing the
//! property, restoring a deleted main. `T::run` checks every command undoes and redoes exactly.

use super::T;
use serde_json::json;
use vangogh_schema::{NodeId, NodeKind, Paint};

fn s(id: NodeId) -> String {
    id.to_string()
}

impl T {
    pub(super) fn hex(&self, id: NodeId) -> String {
        match &self.doc.get(id).unwrap().fills[0] {
            Paint::Solid { color, .. } => color.to_hex(),
            p => panic!("{p:?}"),
        }
    }

    /// The layer of `inst` copied from `path`.
    pub(super) fn copy_of(&self, inst: NodeId, path: &[NodeId]) -> NodeId {
        self.doc
            .subtree(inst)
            .into_iter()
            .find(|d| self.doc.get(*d).unwrap().instance_source.as_deref() == Some(path))
            .unwrap_or_else(|| panic!("{inst} has no layer from {path:?}"))
    }

    pub(super) fn overrides(&self, inst: NodeId) -> std::collections::BTreeMap<String, Vec<String>> {
        self.doc.get(inst).unwrap().instance.as_ref().unwrap().overrides.clone()
    }

    /// A Button main: a frame with a background and a label, made a component.
    pub(super) fn button(&mut self) -> (NodeId, NodeId, NodeId) {
        let page = s(self.page());
        let f = self.run(
            "frame.create",
            json!({"parent": page, "x": 0, "y": 0, "w": 120, "h": 40, "name": "Button", "fill": "#1473E6"}),
        )[0];
        let bg = self.run(
            "shape.createRectangle",
            json!({"parent": s(f), "x": 0, "y": 0, "w": 120, "h": 40, "fill": "#222222", "name": "Bg"}),
        )[0];
        let label = self
            .run("text.create", json!({"parent": s(f), "x": 10, "y": 10, "characters": "Button", "name": "Label"}))[0];
        let main = self.run("component.create", json!({"ids": [s(f)]}))[0];
        (main, bg, label)
    }
}

#[test]
fn a_frame_becomes_a_component_in_place_and_layers_are_wrapped() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let m = t.doc.get(main).unwrap();
    assert_eq!((m.kind, m.name.as_str(), m.size.w), (NodeKind::Component, "Button", 120.0));
    assert_eq!(t.doc.children(main), &[bg, label], "same layers, same order");
    assert_eq!(t.hex(main), "#1473E6");
    // A lone shape is wrapped in a component that fits it, where it was.
    let r = t.rect(t.page(), 300.0, 50.0, 30.0, 20.0);
    let c = t.run("component.create", json!({"ids": [s(r)]}))[0];
    assert_eq!(t.bounds(c), t.bounds(r));
    assert_eq!(t.doc.get(r).unwrap().parent, Some(c));
    // Several layers: one component around them; createMultiple: one each.
    let a = t.rect(t.page(), 500.0, 0.0, 10.0, 10.0);
    let b = t.rect(t.page(), 520.0, 0.0, 10.0, 10.0);
    let both = t.run("component.create", json!({"ids": [s(a), s(b)]}))[0];
    assert_eq!(t.doc.children(both).len(), 2);
    assert!(t.doc.get(both).unwrap().name.starts_with("Component"));
    let x = t.rect(t.page(), 600.0, 0.0, 10.0, 10.0);
    let y = t.rect(t.page(), 620.0, 0.0, 10.0, 10.0);
    assert_eq!(t.run("component.createMultiple", json!({"ids": [s(x), s(y)]})).len(), 2);
    // No main inside a main.
    assert_eq!(t.err("component.create", json!({"ids": [s(bg)]})), "invalid_args");
    assert_eq!(t.err("component.create", json!({"ids": [s(main)]})), "invalid_args");
}

#[test]
fn instances_follow_their_main_and_keep_overrides() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    assert_eq!(t.bounds(i).x, 160.0, "beside the main");
    assert_eq!(t.doc.get(i).unwrap().name, "Button");
    let (ibg, ilabel) = (t.copy_of(i, &[bg]), t.copy_of(i, &[label]));
    assert_eq!(t.hex(ibg), "#222222");
    // Overrides: a fill and a text, recorded on the instance.
    t.run("node.setFill", json!({"ids": [s(ibg)], "color": "#FF0000"}));
    t.run("text.setContent", json!({"id": s(ilabel), "characters": "Buy now"}));
    let o = t.overrides(i);
    assert_eq!(o[&s(bg)], vec!["fills"]);
    assert_eq!(o[&s(label)], vec!["text.characters"]);
    // Main edits reach the instance except what it overrides.
    t.run("node.setFill", json!({"ids": [s(bg)], "color": "#00FF00"}));
    t.run("text.setContent", json!({"id": s(label), "characters": "Go"}));
    t.run("text.setStyle", json!({"ids": [s(label)], "fontSize": 20}));
    assert_eq!(t.hex(ibg), "#FF0000");
    let it = t.doc.get(ilabel).unwrap().text.clone().unwrap();
    assert_eq!((it.characters.as_str(), it.font_size), ("Buy now", 20.0));
    // The instance itself: resizing and recolouring it are overrides; moving it isn't.
    t.run("node.resize", json!({"ids": [s(i)], "w": 200, "h": 40}));
    t.run("node.setFill", json!({"ids": [s(i)], "color": "#000000"}));
    t.run("node.translate", json!({"ids": [s(i)], "dx": 10, "dy": 0}));
    assert_eq!(t.overrides(i)[""], vec!["fills", "size"]);
    t.run("node.resize", json!({"ids": [s(main)], "w": 150, "h": 50}));
    assert_eq!(t.doc.get(i).unwrap().size.w, 200.0);
    // Renaming: an override of the name.
    t.run("node.rename", json!({"id": s(i), "name": "Checkout"}));
    t.run("node.rename", json!({"id": s(main), "name": "Primary button"}));
    assert_eq!(t.doc.get(i).unwrap().name, "Checkout");
}

#[test]
fn what_an_instance_cant_change_is_refused() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    let (ibg, ilabel) = (t.copy_of(i, &[bg]), t.copy_of(i, &[label]));
    assert_eq!(t.err("node.translate", json!({"ids": [s(ibg)], "dx": 5, "dy": 0})), "forbidden");
    assert_eq!(t.err("node.delete", json!({"ids": [s(ilabel)]})), "forbidden");
    assert_eq!(t.err("node.duplicate", json!({"ids": [s(ilabel)]})), "forbidden");
    assert_eq!(t.err("node.reorder", json!({"ids": [s(ibg)], "direction": "front"})), "forbidden");
    assert_eq!(t.err("node.setConstraints", json!({"ids": [s(ibg)], "horizontal": "max"})), "forbidden");
    let r = t.rect(t.page(), 500.0, 500.0, 10.0, 10.0);
    assert!(
        ["forbidden", "invalid_parent"].contains(&t.err("node.move", json!({"ids": [s(r)], "parent": s(i)})).as_str())
    );
    // Hiding a layer is fine (an override), as is deleting or duplicating the whole instance.
    t.run("node.setVisible", json!({"ids": [s(ilabel)], "value": false}));
    assert_eq!(t.overrides(i)[&s(label)], vec!["visible"]);
    let copy = t.run("node.duplicate", json!({"ids": [s(i)]}))[0];
    assert!(!t.doc.get(t.copy_of(copy, &[label])).unwrap().visible, "the copy keeps the override");
    t.run("node.delete", json!({"ids": [s(i)]}));
}

#[test]
fn a_wired_text_edits_its_property() {
    let mut t = T::new();
    let (main, _, label) = t.button();
    // Wire the label to a text property (5.6 does this through commands).
    let mut c = t.doc.get(main).unwrap().component.as_deref().unwrap().clone();
    c.component_property_definitions =
        serde_json::from_value(json!({"Label#1:99": {"type": "text", "defaultValue": "Button"}})).unwrap();
    let refs =
        vangogh_schema::ComponentPropertyReferences { characters: Some("Label#1:99".into()), ..Default::default() };
    t.doc
        .apply(vangogh_doc::Transaction::new(
            vec![
                vangogh_doc::Op::set(main, "component", c),
                vangogh_doc::Op::set(label, "componentPropertyReferences", refs),
            ],
            vangogh_doc::Actor::System,
            "wire",
        ))
        .unwrap();
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    let ilabel = t.copy_of(i, &[label]);
    t.run("text.setContent", json!({"id": s(ilabel), "characters": "Save"}));
    let data = t.doc.get(i).unwrap().instance.clone().unwrap();
    assert_eq!(data.component_properties["Label#1:99"], vangogh_schema::ComponentPropertyValue::String("Save".into()));
    assert!(data.overrides.is_empty(), "a property value, not an override");
    // Nested: the instance inside a Card main, edited in a Card instance — an override of the
    // nested instance's property values.
    let page = s(t.page());
    let card = t.run("frame.create", json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Card"}))[0];
    let nested = t.run("instance.create", json!({"component": s(main), "parent": s(card), "x": 10, "y": 10}))[0];
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    let ci = t.run("instance.create", json!({"component": s(card)}))[0];
    let deep = t.copy_of(ci, &[nested, label]);
    t.run("text.setContent", json!({"id": s(deep), "characters": "Pay"}));
    assert_eq!(t.overrides(ci)[&s(nested)], vec!["instance.componentProperties"]);
    assert_eq!(t.doc.get(deep).unwrap().text.as_ref().unwrap().characters, "Pay");
    // The main's own text is the default; instances without a value follow it.
    t.run("text.setContent", json!({"id": s(label), "characters": "Continue"}));
    assert_eq!(t.doc.get(t.copy_of(ci, &[nested, label])).unwrap().text.as_ref().unwrap().characters, "Pay");
}

#[test]
fn a_deleted_main_is_restored_from_an_instance() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    let j = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    t.run("node.setFill", json!({"ids": [s(bg)], "color": "#00FF00"}));
    t.run("node.delete", json!({"ids": [s(main)]}));
    assert_eq!(t.doc.main_component(i), None);
    assert_eq!(t.hex(t.copy_of(i, &[bg])), "#00FF00", "instances keep their layers");
    assert_eq!(t.err("component.restore", json!({"id": s(t.copy_of(i, &[bg]))})), "invalid_args");
    let back = t.run("component.restore", json!({"id": s(i)}))[0];
    assert_eq!(back, main, "the main comes back under its id");
    assert_eq!(t.doc.children(main), &[bg, label]);
    assert_eq!(t.doc.main_component(j), Some(main));
    // Linked again: edits reach both instances.
    t.run("node.setFill", json!({"ids": [s(bg)], "color": "#0000FF"}));
    assert_eq!((t.hex(t.copy_of(i, &[bg])), t.hex(t.copy_of(j, &[bg]))), ("#0000FF".into(), "#0000FF".into()));
    assert_eq!(t.err("component.restore", json!({"id": s(i)})), "invalid_args");
}

#[test]
fn resizing_an_instance_places_its_layers_by_their_constraints() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    t.run("node.setConstraints", json!({"ids": [s(bg)], "horizontal": "stretch", "vertical": "stretch"}));
    t.run("node.setConstraints", json!({"ids": [s(label)], "horizontal": "max"}));
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    t.run("node.resize", json!({"ids": [s(i)], "w": 220, "h": 40}));
    let (ibg, ilabel) = (t.copy_of(i, &[bg]), t.copy_of(i, &[label]));
    assert_eq!(t.doc.get(ibg).unwrap().size.w, 220.0);
    let (lm, li) = (t.doc.get(label).unwrap().transform.e, t.doc.get(ilabel).unwrap().transform.e);
    assert_eq!(li - lm, 100.0, "right-pinned");
    assert!(!t.overrides(i).contains_key(&s(bg)), "placement isn't an override");
    // A layer inside can be resized (an override); its position stays the constraints'.
    t.run("node.resize", json!({"ids": [s(ibg)], "w": 100, "h": 30}));
    assert_eq!(t.overrides(i)[&s(bg)], vec!["size"]);
}

// --- 5.5 Overrides lifecycle (docs/08 rules 1–5) ------------------------------------------------

#[test]
fn overrides_survive_edits_orphans_wait_and_reset_clears() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    let (ibg, ilabel) = (t.copy_of(i, &[bg]), t.copy_of(i, &[label]));
    t.run("node.setFill", json!({"ids": [s(ibg)], "color": "#FF0000"}));
    t.run("text.setContent", json!({"id": s(ilabel), "characters": "Buy"}));
    t.run("node.setOpacity", json!({"ids": [s(i)], "opacity": 0.5}));
    // Rule 2: the label goes from the main; its override stays (hidden) for undo safety.
    t.run("node.delete", json!({"ids": [s(label)]}));
    assert!(t.overrides(i).contains_key(&s(label)));
    assert_eq!(t.doc.children(i).len(), 1);
    // Reset one property of one layer, then everything (orphans purged).
    t.run("instance.resetOverrides", json!({"ids": [s(ibg)], "units": ["fills"]}));
    assert_eq!(t.hex(ibg), "#222222");
    assert_eq!(t.doc.get(i).unwrap().opacity, 0.5, "the instance's own change stays");
    t.run("instance.resetOverrides", json!({"ids": [s(i)]}));
    assert!(t.overrides(i).is_empty());
    assert_eq!(t.doc.get(i).unwrap().opacity, 1.0);
    assert_eq!(t.err("instance.resetOverrides", json!({"ids": [s(i)]})), "no_op");
    assert_eq!(t.err("instance.resetOverrides", json!({"ids": [s(main)]})), "invalid_args");
    // Go to main: the instance's main, a layer's source.
    assert_eq!(t.doc.go_to_main(i), Some(main));
    assert_eq!(t.doc.go_to_main(ibg), Some(bg));
}

#[test]
fn push_changes_to_main_reaches_every_instance() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let i = t.run("instance.create", json!({"component": s(main)}))[0];
    let j = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    t.run("node.setFill", json!({"ids": [s(t.copy_of(i, &[bg]))], "color": "#00FF00"}));
    t.run("text.setContent", json!({"id": s(t.copy_of(i, &[label])), "characters": "Pushed"}));
    t.run("node.setFill", json!({"ids": [s(i)], "color": "#0000FF"}));
    t.run("instance.pushToMain", json!({"id": s(i)}));
    assert!(t.overrides(i).is_empty());
    assert_eq!((t.hex(bg), t.hex(main)), ("#00FF00".into(), "#0000FF".into()));
    assert_eq!(t.hex(t.copy_of(j, &[bg])), "#00FF00");
    assert_eq!(t.doc.get(t.copy_of(j, &[label])).unwrap().text.as_ref().unwrap().characters, "Pushed");
    assert_eq!(t.err("instance.pushToMain", json!({"id": s(i)})), "no_op");
}

#[test]
fn detach_keeps_the_look_nested_instances_stay_and_take_their_overrides() {
    let mut t = T::new();
    let (button, bg, label) = t.button();
    let page = s(t.page());
    let card = t.run(
        "frame.create",
        json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Card", "fill": "#EEEEEE"}),
    )[0];
    let nested = t.run("instance.create", json!({"component": s(button), "parent": s(card), "x": 10, "y": 10}))[0];
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    let ci = t.run("instance.create", json!({"component": s(card), "x": 400, "y": 300}))[0];
    t.run("node.setFill", json!({"ids": [s(t.copy_of(ci, &[nested, bg]))], "color": "#FF0000"}));
    t.run("text.setContent", json!({"id": s(t.copy_of(ci, &[nested, label])), "characters": "Deep"}));
    let look = |t: &T, root: NodeId| -> Vec<(String, vangogh_geometry::Rect, Vec<Paint>)> {
        t.doc
            .subtree(root)
            .into_iter()
            .map(|d| {
                let n = t.doc.get(d).unwrap();
                (n.name.clone(), t.doc.world_bounds(d).unwrap(), n.fills.clone())
            })
            .collect()
    };
    let before = look(&t, ci);
    let frame = t.run("instance.detach", json!({"ids": [s(ci)]}))[0];
    assert_eq!(t.doc.get(frame).unwrap().kind, NodeKind::Frame);
    assert_eq!(look(&t, frame), before, "same layers, same places, same paints");
    // The nested button stays an instance, placed by hand now, with its overrides.
    let b = t.doc.children(frame).iter().copied().find(|c| t.doc.get(*c).unwrap().kind == NodeKind::Instance).unwrap();
    assert_eq!(t.doc.main_component(b), Some(button));
    let mut keys: Vec<String> = t.overrides(b).into_keys().collect();
    keys.sort();
    assert_eq!(keys, vec![s(bg), s(label)]);
    t.run("node.setFill", json!({"ids": [s(bg)], "color": "#123456"}));
    assert_eq!(t.hex(t.copy_of(b, &[bg])), "#FF0000", "still overridden");
    // Detaching a nested instance detaches the ones around it (Figma).
    let ci2 = t.run("instance.create", json!({"component": s(card), "x": 800, "y": 300}))[0];
    let deep = t.copy_of(ci2, &[nested]);
    let top = t.run("instance.detach", json!({"ids": [s(deep)]}))[0];
    assert!(t.doc.subtree(top).iter().all(|d| t.doc.get(*d).unwrap().kind != NodeKind::Instance));
    assert_eq!(t.err("instance.detach", json!({"ids": [s(bg)]})), "invalid_args");
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig { cases: 24, ..Default::default() })]

    /// Swap A → B → A: every override on a layer whose name both mains have comes back as it was
    /// (Figma's carry by name); the rest of B's layers show B.
    #[test]
    fn swap_there_and_back_restores_overrides(names in proptest::collection::vec(0u8..5, 1..5), others in proptest::collection::vec(0u8..5, 1..5), picks in proptest::collection::vec((0usize..8, 0u32..0xFFFFFF), 1..6)) {
        let mut t = T::new();
        let page = s(t.page());
        let make = |t: &mut T, x: f64, names: &[u8]| -> (NodeId, Vec<NodeId>) {
            let f = t.run("frame.create", json!({"parent": page, "x": x, "y": 0, "w": 200, "h": 100}))[0];
            let mut layers = vec![];
            let mut seen = vec![];
            for (k, n) in names.iter().enumerate() {
                if seen.contains(n) { continue; }
                seen.push(*n);
                layers.push(t.run("shape.createRectangle", json!({"parent": s(f), "x": k * 20, "y": 0, "w": 10, "h": 10, "fill": "#808080", "name": format!("L{n}")}))[0]);
            }
            (t.run("component.create", json!({"ids": [s(f)]}))[0], layers)
        };
        let (a, la) = make(&mut t, 0.0, &names);
        let (b, _) = make(&mut t, 400.0, &others);
        let i = t.run("instance.create", json!({"component": s(a), "x": 0, "y": 300}))[0];
        let mut want = std::collections::BTreeMap::new();
        for (k, rgb) in picks {
            let l = la[k % la.len()];
            let hex = format!("#{rgb:06X}");
            t.run("node.setFill", json!({"ids": [s(t.copy_of(i, &[l]))], "color": hex}));
            want.insert(l, hex);
        }
        t.run("instance.swap", json!({"id": s(i), "component": s(b)}));
        t.run("instance.swap", json!({"id": s(i), "component": s(a)}));
        let b_names: Vec<String> = t.doc.children(b).iter().map(|c| t.doc.get(*c).unwrap().name.clone()).collect();
        for (l, hex) in want {
            let shared = b_names.contains(&t.doc.get(l).unwrap().name);
            let got = t.hex(t.copy_of(i, &[l]));
            proptest::prop_assert_eq!(got, if shared { hex } else { "#808080".to_string() });
        }
    }
}

#[test]
fn instances_take_their_mains_resizing_until_changed() {
    // Figma: a new instance hugs (or fills, or is fixed) as its main does, and keeps following
    // it until the person resizes the instance; a longer label grows a hugging instance.
    use vangogh_schema::Sizing;
    let mut t = T::new();
    let f = t.markup(r#"<Frame layout="horizontal" padding="0 12"><Text>Save</Text></Frame>"#)[0];
    let label = t.doc.children(f)[0];
    let main = t.run("component.create", json!({"ids": [s(f)]}))[0];
    t.run("component.addProperty", json!({"id": s(main), "name": "Label", "type": "text", "defaultValue": "Save"}));
    t.run("component.bindProperty", json!({"layer": s(label), "field": "characters", "key": "Label"}));
    let sizing = |t: &T, id: NodeId| {
        let l = t.doc.get(id).unwrap().layout.unwrap_or_default();
        (l.sizing_h, l.sizing_v)
    };
    assert_eq!(sizing(&t, main), (Sizing::Hug, Sizing::Hug));
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 100}))[0];
    assert_eq!(sizing(&t, i), (Sizing::Hug, Sizing::Hug));
    let short = t.rel(i).2;
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"Label": "Continue with GitHub"}}));
    let copy = t.copy_of(i, &[label]);
    assert_eq!(t.rel(i).2, t.rel(copy).2 + 24.0, "the instance hugs its longer label");
    assert!(t.rel(i).2 > short);
    // Text edited on the canvas grows it too.
    t.run("text.setContent", json!({"id": s(copy), "characters": "Go"}));
    assert_eq!(t.rel(i).2, t.rel(copy).2 + 24.0);
    t.assert_laid_out();
    // The main stops hugging: the instance follows.
    t.run("node.resize", json!({"ids": [s(main)], "w": 300}));
    assert_eq!(sizing(&t, main).0, Sizing::Fixed);
    assert_eq!((sizing(&t, i).0, t.rel(i).2), (Sizing::Fixed, 300.0));
    // Resizing the instance makes its size its own (an override) the main no longer changes.
    t.run("node.resize", json!({"ids": [s(i)], "w": 200}));
    assert_eq!(t.overrides(i)[""], vec!["size".to_string()]);
    t.run("node.resize", json!({"ids": [s(main)], "w": 250}));
    assert_eq!(t.rel(i).2, 200.0);
    // Reset: it follows its main again.
    t.run("instance.resetOverrides", json!({"ids": [s(i)]}));
    assert_eq!((sizing(&t, i).0, t.rel(i).2), (Sizing::Fixed, 250.0));
}

#[test]
fn swaps_follow_the_new_mains_resizing_unless_changed() {
    use vangogh_schema::Sizing;
    let mut t = T::new();
    let hug = t.markup(r#"<Frame layout="horizontal" padding=8><Text>Hug</Text></Frame>"#)[0];
    let hug = t.run("component.create", json!({"ids": [s(hug)]}))[0];
    let fixed = t.markup(r#"<Frame layout="horizontal" w=160 h=40><Text>Fixed</Text></Frame>"#)[0];
    let fixed = t.run("component.create", json!({"ids": [s(fixed)]}))[0];
    let w = |t: &T, id: NodeId| t.doc.get(id).unwrap().layout.unwrap_or_default().sizing_h;
    let (a, b) = (
        t.run("instance.create", json!({"component": s(hug), "x": 0, "y": 200}))[0],
        t.run("instance.create", json!({"component": s(hug), "x": 0, "y": 300}))[0],
    );
    t.run("node.resize", json!({"ids": [s(b)], "w": 90}));
    assert_eq!(t.overrides(b)[""], vec!["layout.sizingH".to_string(), "size".to_string()], "hug → fixed");
    for id in [a, b] {
        t.run("instance.swap", json!({"id": s(id), "component": s(fixed)}));
    }
    assert_eq!((w(&t, a), t.rel(a).2), (Sizing::Fixed, 160.0), "untouched: the new main's");
    assert_eq!((w(&t, b), t.rel(b).2), (Sizing::Fixed, 90.0), "resized by the person: kept");
    t.run("instance.swap", json!({"id": s(a), "component": s(hug)}));
    assert_eq!(w(&t, a), Sizing::Hug);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig { cases: 16, ..Default::default() })]

    /// Hugging instances — nested, in an auto-layout parent — measure what the same tree of
    /// plain frames measures, whatever their labels become (set as a property value or typed).
    #[test]
    fn hugging_instances_measure_like_plain_frames(
        labels in proptest::collection::vec(("[A-Za-z ]{1,24}", proptest::bool::ANY), 1..4)
    ) {
        let mut t = T::new();
        let b = t.markup(r#"<Frame layout="horizontal" padding="0 12"><Text>Save</Text></Frame>"#)[0];
        let label = t.doc.children(b)[0];
        let button = t.run("component.create", json!({"ids": [s(b)]}))[0];
        t.run("component.addProperty", json!({"id": s(button), "name": "Label", "type": "text", "defaultValue": "Save"}));
        t.run("component.bindProperty", json!({"layer": s(label), "field": "characters", "key": "Label"}));
        let c = t.markup(r#"<Frame layout="vertical" padding=16 y=200/>"#)[0];
        let nested = t.run("instance.create", json!({"component": s(button), "parent": s(c)}))[0];
        let card = t.run("component.create", json!({"ids": [s(c)]}))[0];
        let row = t.markup(r#"<Frame layout="horizontal" padding=4 y=400/>"#)[0];
        let i = t.run("instance.create", json!({"component": s(card), "parent": s(row)}))[0];
        let j = t.run("instance.create", json!({"component": s(button), "x": 600, "y": 0}))[0];
        let text_in_card = t.copy_of(i, &[nested, label]);
        let text_in_j = t.copy_of(j, &[label]);
        for (k, (text, typed)) in labels.iter().enumerate() {
            let text = format!("{text}{k}");
            if *typed {
                t.run("text.setContent", json!({"id": s(text_in_card), "characters": text}));
                t.run("text.setContent", json!({"id": s(text_in_j), "characters": text}));
            } else {
                t.run("instance.setProperties", json!({"id": s(j), "properties": {"Label": text}}));
                t.run("text.setContent", json!({"id": s(text_in_card), "characters": text}));
            }
            let plain = t.markup(&format!(
                r#"<Frame layout="horizontal" padding=4 x=900><Frame layout="vertical" padding=16><Frame layout="horizontal" padding="0 12"><Text>{text}</Text></Frame></Frame></Frame>"#
            ))[0];
            let plain_card = t.doc.children(plain)[0];
            let plain_button = t.doc.children(plain_card)[0];
            proptest::prop_assert_eq!(t.rel(j).2, t.rel(plain_button).2);
            proptest::prop_assert_eq!(t.rel(i).2, t.rel(plain_card).2);
            proptest::prop_assert_eq!(t.rel(row).2, t.rel(plain).2);
            proptest::prop_assert_eq!(t.rel(i).3, t.rel(plain_card).3);
        }
        t.assert_laid_out();
    }
}

#[test]
fn components_and_instances_are_frames_to_frame_commands() {
    // Figma: a component is a frame. ⇧A adds auto layout to it in place (an instance is wrapped:
    // its layout comes from its main), outlines write its auto layout, and corner radius,
    // smoothing, per-side strokes, layout grids and guides apply to it.
    let mut t = T::new();
    let (main, ..) = t.button();
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    let page = t.page();
    t.run("autoLayout.add", json!({"ids": [s(main)]}));
    assert!(t.doc.get(main).unwrap().auto_layout.is_some(), "added in place");
    assert_eq!(t.doc.get(main).unwrap().parent, Some(page));
    assert!(crate::layout_markup::outline_attrs(&t.doc, t.doc.get(main).unwrap()).contains("layout="));
    let wrapped = t.run("autoLayout.add", json!({"ids": [s(i)]}))[0];
    assert_eq!((t.doc.get(i).unwrap().parent, t.doc.get(wrapped).unwrap().kind), (Some(wrapped), NodeKind::Frame));
    t.run("node.setCornerRadius", json!({"ids": [s(main)], "radius": 8}));
    assert_eq!(t.doc.get(main).unwrap().corner_radius, 8.0);
    assert_eq!(t.doc.get(i).unwrap().corner_radius, 8.0, "the instance follows");
    t.run("node.setCornerSmoothing", json!({"ids": [s(main)], "smoothing": 0.6}));
    let grid = vangogh_schema::LayoutGrid::new(vangogh_schema::GridPattern::Grid);
    t.run("node.setLayoutGrids", json!({"ids": [s(main)], "grids": [grid]}));
    assert!(t.doc.get(main).unwrap().layout_grids.is_some());
    t.run("node.setGuides", json!({"id": s(main), "guides": [{"axis": "x", "offset": 10}]}));
    assert_eq!(t.doc.get(main).unwrap().guides.as_ref().map(Vec::len), Some(1));
}

/// A Card main holding a nested Button instance, and an instance of the card.
fn card_with_button(t: &mut T) -> (NodeId, NodeId, NodeId, NodeId, NodeId) {
    let (button, bg, label) = t.button();
    let page = s(t.page());
    let card = t.run(
        "frame.create",
        json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Card", "fill": "#EEEEEE"}),
    )[0];
    let nested = t.run("instance.create", json!({"component": s(button), "parent": s(card), "x": 10, "y": 10}))[0];
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    let ci = t.run("instance.create", json!({"component": s(card), "x": 400, "y": 300}))[0];
    (button, bg, label, nested, ci)
}

/// What a copy puts on the clipboard: the layer with everything under it.
fn clipboard(t: &T, id: NodeId) -> Vec<vangogh_schema::Node> {
    t.doc.subtree(id).into_iter().map(|d| t.doc.get(d).unwrap().clone()).collect()
}

/// How a layer tree looks, by path relative to its root (names, places, paints, text, opacity,
/// visibility).
fn looks(t: &T, root: NodeId) -> Vec<String> {
    let at = t.doc.world_bounds(root).unwrap();
    let prefix = t.doc.get(root).unwrap().instance_source.clone().unwrap_or_default();
    let mut out: Vec<String> = t
        .doc
        .subtree(root)
        .into_iter()
        .map(|d| {
            let n = t.doc.get(d).unwrap();
            let path = if d == root {
                vec![]
            } else {
                let p = n.instance_source.as_deref().unwrap_or_default();
                p.strip_prefix(prefix.as_slice()).unwrap_or(p).to_vec()
            };
            let b = t.doc.world_bounds(d).unwrap();
            format!(
                "{path:?} {} {:?} {} {:?} {:?} {} {} {:?}",
                n.name,
                n.kind,
                n.instance.as_ref().map(|i| i.component_id.to_string()).unwrap_or_default(),
                (b.x - at.x, b.y - at.y, b.w, b.h),
                n.fills,
                n.opacity,
                n.visible,
                n.text.as_ref().map(|x| x.characters.clone()),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn a_nested_instance_pasted_on_its_own_keeps_how_it_looked() {
    let mut t = T::new();
    let (button, bg, label, nested, ci) = card_with_button(&mut t);
    let deep = t.copy_of(ci, &[nested]);
    t.run("node.setFill", json!({"ids": [s(t.copy_of(ci, &[nested, bg]))], "color": "#FF0000"}));
    t.run("text.setContent", json!({"id": s(t.copy_of(ci, &[nested, label])), "characters": "Deep"}));
    t.run("node.setOpacity", json!({"ids": [s(deep)], "opacity": 0.5}));
    let before = looks(&t, deep);
    let page = s(t.page());
    let pasted = t.run("node.paste", json!({"nodes": clipboard(&t, deep), "parent": page}))[0];
    let p = t.doc.get(pasted).unwrap();
    assert!(p.instance_source.is_none() && p.kind == NodeKind::Instance);
    assert_eq!(t.doc.main_component(pasted), Some(button));
    assert_eq!(looks(&t, pasted), before, "the same look");
    // What the card instance overrode is the pasted button's own now.
    let o = t.overrides(pasted);
    assert_eq!(
        (o[""].clone(), o[&s(bg)].clone(), o[&s(label)].clone()),
        (vec!["opacity".to_string()], vec!["fills".to_string()], vec!["text.characters".to_string()])
    );
    // It follows its main except there.
    t.run("node.setFill", json!({"ids": [s(bg)], "color": "#123456"}));
    t.run("node.setCornerRadius", json!({"ids": [s(bg)], "radius": 4}));
    let pbg = t.copy_of(pasted, &[bg]);
    assert_eq!((t.hex(pbg), t.doc.get(pbg).unwrap().corner_radius), ("#FF0000".to_string(), 4.0));
    // Reset all brings the main's look back.
    t.run("instance.resetOverrides", json!({"ids": [s(pasted)]}));
    assert_eq!(t.hex(t.copy_of(pasted, &[bg])), "#123456");
    // Untouched, it pastes with no overrides at all.
    let ci2 =
        t.run("instance.create", json!({"component": s(t.doc.main_component(ci).unwrap()), "x": 800, "y": 300}))[0];
    let plain = t.run("node.paste", json!({"nodes": clipboard(&t, t.copy_of(ci2, &[nested])), "parent": page}))[0];
    assert!(t.overrides(plain).is_empty(), "{:?}", t.overrides(plain));
}

#[test]
fn a_nested_instance_swapped_by_its_outer_instance_pastes_swapped() {
    let mut t = T::new();
    let (_, _, _, nested, ci) = card_with_button(&mut t);
    let page = s(t.page());
    // Another main with a label of the same name; the card instance swaps its button to it and
    // overrides the swapped-in label.
    let f = t.run("frame.create", json!({"parent": page, "x": 0, "y": 600, "w": 80, "h": 30, "name": "Chip"}))[0];
    let chip_label =
        t.run("text.create", json!({"parent": s(f), "x": 4, "y": 4, "characters": "Chip", "name": "Label"}))[0];
    let chip = t.run("component.create", json!({"ids": [s(f)]}))[0];
    let deep = t.copy_of(ci, &[nested]);
    t.run("instance.swap", json!({"id": s(deep), "component": s(chip)}));
    t.run("text.setContent", json!({"id": s(t.copy_of(ci, &[nested, chip_label])), "characters": "Tag"}));
    let before = looks(&t, deep);
    let pasted = t.run("node.paste", json!({"nodes": clipboard(&t, deep), "parent": page}))[0];
    assert_eq!(t.doc.main_component(pasted), Some(chip));
    assert_eq!(looks(&t, pasted), before);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig { cases: 24, ..Default::default() })]

    /// Whatever the card instance overrides in its nested button (paints, text, opacity,
    /// visibility, on the button or its layers), the button pasted on its own looks the same and
    /// is an instance of the button main.
    #[test]
    fn nested_instances_paste_as_they_looked(edits in proptest::collection::vec((0u8..4, 0usize..3, 0u32..0xFFFFFF), 0..7)) {
        let mut t = T::new();
        let (button, bg, label, nested, ci) = card_with_button(&mut t);
        let targets = [vec![nested], vec![nested, bg], vec![nested, label]];
        for (what, at, v) in edits {
            let id = s(t.copy_of(ci, &targets[at]));
            match what {
                0 => { t.run("node.setFill", json!({"ids": [id], "color": format!("#{v:06X}")})); }
                1 if at == 2 => { t.run("text.setContent", json!({"id": id, "characters": format!("T{v}")})); }
                1 | 2 => { t.run("node.setOpacity", json!({"ids": [id], "opacity": f64::from(v % 100) / 100.0})); }
                _ if at > 0 => { t.run("node.setVisible", json!({"ids": [id], "value": v % 2 == 0})); }
                _ => {}
            }
        }
        let deep = t.copy_of(ci, &[nested]);
        let before = looks(&t, deep);
        let page = s(t.page());
        let pasted = t.run("node.paste", json!({"nodes": clipboard(&t, deep), "parent": page}))[0];
        proptest::prop_assert_eq!(t.doc.main_component(pasted), Some(button));
        proptest::prop_assert_eq!(looks(&t, pasted), before);
    }
}

mod review;

#[test]
fn an_instance_without_a_spot_in_a_frame_says_where_it_landed() {
    let mut t = T::new();
    let (main, _, _) = t.button();
    let plan = |t: &mut T, args| {
        let mut ctx = crate::CommandCtx::new(&t.doc, &mut t.ids, vangogh_doc::Actor::System);
        t.reg.plan(&mut ctx, "instance.create", args).unwrap().warnings
    };
    let card = t.run("frame.create", json!({"x": 400, "y": 0, "w": 100, "h": 100}))[0];
    t.run("shape.createRectangle", json!({"parent": s(card), "x": 0, "y": 0, "w": 60, "h": 30}));
    let crowded = plan(&mut t, json!({"component": s(main), "parent": s(card)}));
    assert_eq!(crowded.len(), 1, "{crowded:?}");
    assert!(
        crowded[0].contains("(0, 0)") && crowded[0].contains("overlaps") && crowded[0].contains("clipped edge"),
        "{crowded:?}"
    );
    assert!(crowded[0].contains("Pass x and y"), "{crowded:?}");
    // A free spot, an explicit spot and a page are quiet.
    assert!(plan(&mut t, json!({"component": s(main), "parent": s(card), "x": 0, "y": 40})).is_empty());
    let roomy = t.run("frame.create", json!({"x": 600, "y": 0, "w": 300, "h": 300}))[0];
    assert!(plan(&mut t, json!({"component": s(main), "parent": s(roomy)})).is_empty());
    // A divider through the spot counts; one along its edge doesn't.
    let edge = t.run("shape.createLine", json!({"parent": s(roomy), "x1": 0, "y1": 40, "x2": 200, "y2": 40}))[0];
    assert!(plan(&mut t, json!({"component": s(main), "parent": s(roomy)})).is_empty());
    t.run("node.translate", json!({"ids": [s(edge)], "dx": 0, "dy": -20}));
    let through = plan(&mut t, json!({"component": s(main), "parent": s(roomy)}));
    assert!(through.len() == 1 && through[0].contains(&s(edge)), "{through:?}");
    assert!(plan(&mut t, json!({"component": s(main)})).is_empty());
}
