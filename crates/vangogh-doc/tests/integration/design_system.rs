//! The Phase 5 model (5.1; D27–D31): definitions beside the pages, variables, styles, modes,
//! components and materialized instances — where each may sit, what each may point at, and that
//! a rejected transaction leaves the document as it was.

use std::collections::BTreeMap;
use vangogh_doc::{Actor, Doc, IdGen, Op, Query, Ref, Selector, Transaction};
use vangogh_schema::{
    AutoLayout, CollectionData, Color, ComponentData, ComponentPropertyReferences, InstanceData, LayoutDirection, Node,
    NodeId, NodeKind, Paint, Size, StyleData, StyleRefs, StyleType, VariableAlias, VariableData, VariableMode,
    VariableScope, VariableType, VariableValue,
};

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "test")
}

struct F {
    doc: Doc,
    ids: IdGen,
    page: NodeId,
}

impl F {
    fn new() -> F {
        let doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let ids = IdGen::for_session(1, &doc);
        F { doc, ids, page }
    }

    fn node(&mut self, kind: NodeKind, parent: NodeId, name: &str) -> Node {
        Node::new(self.ids.next_id(), kind, Some(parent), self.doc.index_for_append(parent), name)
    }

    fn apply(&mut self, ops: Vec<Op>) -> Result<(), String> {
        let before = self.doc.document().clone();
        let r = self.doc.apply(tx(ops)).map(|_| ()).map_err(|e| format!("{}: {}", e.code, e.message));
        if r.is_err() {
            assert_eq!(self.doc.document(), &before, "a rejected transaction changes nothing");
        }
        self.doc.check_invariants().unwrap();
        r
    }

    fn add(&mut self, n: Node) -> NodeId {
        let id = n.id;
        self.apply(vec![Op::create(n)]).unwrap();
        id
    }

    fn definitions(&mut self) -> NodeId {
        if let Some(d) = self.doc.definitions() {
            return d;
        }
        let d = self.node(NodeKind::Definitions, vangogh_schema::ROOT_ID, "Definitions");
        self.add(d)
    }

    /// A collection with modes Light and Dark (ids returned).
    fn collection(&mut self, name: &str) -> (NodeId, NodeId, NodeId) {
        let defs = self.definitions();
        let (light, dark) = (self.ids.next_id(), self.ids.next_id());
        let mut c = self.node(NodeKind::VariableCollection, defs, name);
        c.variable_collection = Some(Box::new(CollectionData {
            modes: vec![
                VariableMode { mode_id: light, name: "Light".into() },
                VariableMode { mode_id: dark, name: "Dark".into() },
            ],
            default_mode_id: light,
            hidden_from_publishing: false,
        }));
        (self.add(c), light, dark)
    }

    fn variable(&mut self, col: NodeId, name: &str, t: VariableType, values: &[VariableValue]) -> Node {
        let modes = self.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.clone();
        let mut v = self.node(NodeKind::Variable, col, name);
        v.variable = Some(Box::new(VariableData {
            resolved_type: t,
            values_by_mode: modes.iter().map(|m| m.mode_id).zip(values.iter().cloned()).collect(),
            description: String::new(),
            scopes: vec![VariableScope::AllScopes],
            code_syntax: Default::default(),
            hidden_from_publishing: false,
        }));
        v
    }

    fn rect(&mut self, parent: NodeId) -> Node {
        let mut r = self.node(NodeKind::Rectangle, parent, "Rect");
        r.size = Size::new(40.0, 40.0);
        r.fills = vec![Paint::solid(Color::WHITE)];
        r
    }
}

fn color(hex: &str) -> VariableValue {
    VariableValue::Color(Color::from_hex(hex).unwrap())
}

#[test]
fn definitions_sit_beside_the_pages_once() {
    let mut f = F::new();
    let defs = f.definitions();
    assert_eq!(f.doc.pages(), vec![f.page], "Definitions isn't a page");
    let again = f.node(NodeKind::Definitions, vangogh_schema::ROOT_ID, "More");
    assert!(f.apply(vec![Op::create(again)]).unwrap_err().contains("at most one"));
    // Only definition kinds and (library) components go in; definitions go nowhere else.
    let frame = f.node(NodeKind::Frame, defs, "F");
    assert!(f.apply(vec![Op::create(frame)]).is_err());
    let style_on_page = f.node(NodeKind::Style, f.page, "S");
    assert!(f.apply(vec![Op::create(style_on_page)]).is_err());
    // The last page still can't go, Definitions or not.
    assert!(f.apply(vec![Op::Delete { id: f.page }]).unwrap_err().contains("at least one page"));
    // A new page appended after Definitions is listed.
    let p2 = f.node(NodeKind::Page, vangogh_schema::ROOT_ID, "Page 2");
    let p2 = f.add(p2);
    assert_eq!(f.doc.pages(), vec![f.page, p2]);
}

#[test]
fn variables_hold_one_value_per_mode_and_aliases_fit() {
    let mut f = F::new();
    let (col, light, dark) = f.collection("Theme");
    let blue = f.variable(col, "blue/500", VariableType::Color, &[color("#1473E6"), color("#1473E6")]);
    let blue = f.add(blue);

    // Missing a mode's value.
    let mut v = f.variable(col, "color/bg", VariableType::Color, &[color("#FFFFFF")]);
    assert!(f.apply(vec![Op::create(v.clone())]).unwrap_err().contains("one value per mode"));
    // An alias to a variable of another type.
    let (other, ..) = f.collection("Spacing");
    let space =
        f.variable(other, "space/1", VariableType::Float, &[VariableValue::Float(4.0), VariableValue::Float(4.0)]);
    let space = f.add(space);
    v.variable.as_mut().unwrap().values_by_mode.insert(dark, VariableValue::Alias(VariableAlias::to(space)));
    assert!(f.apply(vec![Op::create(v.clone())]).unwrap_err().contains("can't alias"));
    // An alias across collections, of the same type.
    v.variable.as_mut().unwrap().values_by_mode.insert(dark, VariableValue::Alias(VariableAlias::to(blue)));
    let bg = f.add(v);
    assert_eq!(f.doc.users_of(&Ref::Variable(blue)).collect::<Vec<_>>(), vec![bg]);

    // A cycle: in Dark, bg follows blue already. In Light it doesn't, so there blue may follow bg.
    let follow_bg =
        |mode| Op::set(blue, format!("variable.valuesByMode.{mode}"), VariableValue::Alias(VariableAlias::to(bg)));
    let err = f.apply(vec![follow_bg(dark)]).unwrap_err();
    assert!(err.contains("cycle") && err.contains("Dark"), "{err}");
    f.apply(vec![follow_bg(light)]).unwrap();
    // A duplicate name in the collection.
    assert!(f.apply(vec![Op::set(bg, "name", "blue/500")]).unwrap_err().contains("named"));
    // A variable that something aliases can't be deleted on its own.
    assert!(f.apply(vec![Op::Delete { id: blue }]).unwrap_err().contains("still uses it"));
    // Deleting the whole collection takes both.
    f.apply(vec![Op::Delete { id: col }]).unwrap();
}

#[test]
fn modes_change_with_their_values_in_one_transaction() {
    let mut f = F::new();
    let (col, light, dark) = f.collection("Theme");
    let v = f.variable(col, "fg", VariableType::Color, &[color("#000000"), color("#FFFFFF")]);
    let v = f.add(v);
    let dim = f.ids.next_id();
    let mut modes = f.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.clone();
    modes.push(VariableMode { mode_id: dim, name: "Dim".into() });
    let set_modes = Op::set(col, "variableCollection.modes", &modes);
    assert!(f.apply(vec![set_modes.clone()]).unwrap_err().contains("one value per mode"));
    let value = Op::set(v, format!("variable.valuesByMode.{dim}"), color("#333333"));
    f.apply(vec![set_modes, value]).unwrap();
    // A layer choosing a mode the collection doesn't have.
    let mut frame = f.node(NodeKind::Frame, f.page, "Screen");
    frame.explicit_variable_modes = Some(BTreeMap::from([(col, NodeId::new(9, 9))]));
    assert!(f.apply(vec![Op::create(frame.clone())]).unwrap_err().contains("has no mode"));
    frame.explicit_variable_modes = Some(BTreeMap::from([(col, dark)]));
    let screen = f.add(frame);
    assert_eq!(f.doc.users_of(&Ref::Collection(col)).collect::<Vec<_>>(), vec![screen]);
    // Removing a mode a layer uses is refused until the layer lets go of it.
    let without_dark: Vec<_> = modes.iter().filter(|m| m.mode_id != dark).cloned().collect();
    let values: BTreeMap<_, _> = [(light, color("#000000")), (dim, color("#333333"))].into_iter().collect();
    let remove =
        vec![Op::set(col, "variableCollection.modes", &without_dark), Op::set(v, "variable.valuesByMode", &values)];
    assert!(f.apply(remove.clone()).unwrap_err().contains("has no mode"));
    let mut ops = vec![Op::set(screen, "explicitVariableModes", serde_json::Value::Null)];
    ops.extend(remove);
    f.apply(ops).unwrap();
    // Mode ids are minted from the session counter: a new generator doesn't hand them out again.
    let mut ids = IdGen::for_session(1, &f.doc);
    assert!(ids.next_id().counter > dim.counter);
}

#[test]
fn bindings_point_at_variables_of_the_property_type() {
    let mut f = F::new();
    let (col, ..) = f.collection("Theme");
    let bg = f.variable(col, "bg", VariableType::Color, &[color("#FFFFFF"), color("#000000")]);
    let bg = f.add(bg);
    let radius =
        f.variable(col, "radius", VariableType::Float, &[VariableValue::Float(8.0), VariableValue::Float(8.0)]);
    let radius = f.add(radius);
    let mut r = f.rect(f.page);
    r.bound_variables = Some(BTreeMap::from([("fills.0.color".into(), bg), ("cornerRadius".into(), radius)]));
    let r = f.add(r);
    let bind = |path: &str, var: NodeId| Op::set(r, "boundVariables", BTreeMap::from([(path.to_string(), var)]));
    assert!(f.apply(vec![bind("cornerRadius", bg)]).unwrap_err().contains("takes"));
    assert!(f.apply(vec![bind("cornerRadius", f.page)]).unwrap_err().contains("isn't a variable"));
    assert!(f.apply(vec![bind("fill", bg)]).unwrap_err().contains("can be bound"));
    assert!(
        f.apply(vec![Op::set(r, "boundVariables", BTreeMap::<String, NodeId>::new())]).unwrap_err().contains("null")
    );
    // Bound variables can't be deleted; unbinding first, they can — and undo brings both back.
    assert!(f.apply(vec![Op::Delete { id: bg }]).unwrap_err().contains("still uses it"));
    let before = f.doc.document().clone();
    let a = f.doc.apply(tx(vec![bind("cornerRadius", radius), Op::Delete { id: bg }])).unwrap();
    f.doc.apply(tx(a.inverse)).unwrap();
    assert_eq!(f.doc.document(), &before);
    f.doc.check_invariants().unwrap();
    // A variable's type can't change under a binding.
    let mut as_string = f.doc.get(radius).unwrap().variable.clone().unwrap();
    as_string.resolved_type = VariableType::String;
    as_string.values_by_mode.values_mut().for_each(|v| *v = VariableValue::String("8".into()));
    let ops = vec![Op::set(radius, "variable", &as_string)];
    assert!(f.apply(ops).unwrap_err().contains("takes"));
    // Styles can bind variables to their own values.
    let defs = f.definitions();
    let mut s = f.node(NodeKind::Style, defs, "Surface");
    s.style = Some(Box::new(StyleData {
        hidden_from_publishing: false,
        style_type: StyleType::Fill,
        description: String::new(),
        paints: Some(vec![Paint::solid(Color::WHITE)]),
        text: None,
        effects: None,
        layout_grids: None,
    }));
    s.bound_variables = Some(BTreeMap::from([("style.paints.0.color".into(), bg)]));
    f.add(s);
}

#[test]
fn style_links_need_a_style_of_their_type() {
    let mut f = F::new();
    let defs = f.definitions();
    let mut s = f.node(NodeKind::Style, defs, "Brand/Primary");
    s.style = Some(Box::new(StyleData {
        hidden_from_publishing: false,
        style_type: StyleType::Fill,
        description: String::new(),
        paints: Some(vec![Paint::solid(Color::WHITE)]),
        text: None,
        effects: None,
        layout_grids: None,
    }));
    let s = f.add(s);
    let mut r = f.rect(f.page);
    r.styles = Some(Box::new(StyleRefs { fill: Some(s), stroke: Some(s), ..Default::default() }));
    let r = f.add(r);
    let link = |refs: StyleRefs| Op::set(r, "styles", refs);
    assert!(
        f.apply(vec![link(StyleRefs { effect: Some(s), ..Default::default() })]).unwrap_err().contains("Effect style")
    );
    assert!(
        f.apply(vec![link(StyleRefs { text: Some(s), ..Default::default() })]).unwrap_err().contains("text layers")
    );
    assert!(
        f.apply(vec![link(StyleRefs { fill: Some(r), ..Default::default() })]).unwrap_err().contains("isn't a style")
    );
    assert!(f.apply(vec![Op::Delete { id: s }]).unwrap_err().contains("still uses it"));
    assert_eq!(f.doc.users_of(&Ref::Style(s)).collect::<Vec<_>>(), vec![r]);
}

/// A main `Button` with a label, and an instance of it on the page (materialized by the pass):
/// (main, label, instance, the instance's copy of the label).
fn button(f: &mut F) -> (NodeId, NodeId, NodeId, NodeId) {
    let mut main = f.node(NodeKind::Component, f.page, "Button");
    main.size = Size::new(120.0, 40.0);
    let main = f.add(main);
    let label = f.rect(main);
    let label = f.add(label);
    let mut inst = f.node(NodeKind::Instance, f.page, "Button");
    inst.instance = Some(Box::new(InstanceData {
        component_id: main,
        component_properties: BTreeMap::new(),
        overrides: BTreeMap::new(),
        is_exposed_instance: false,
    }));
    let i = f.add(inst);
    assert_eq!(f.doc.get(i).unwrap().size, Size::new(120.0, 40.0), "sized like its main");
    let c = f.doc.children(i)[0];
    assert_eq!(f.doc.get(c).unwrap().instance_source, Some(vec![label]));
    (main, label, i, c)
}

#[test]
fn instances_hold_only_materialized_layers() {
    let mut f = F::new();
    let (_, label, inst, copy) = button(&mut f);
    assert_eq!(f.doc.main_component(inst), f.doc.get(inst).unwrap().instance.as_ref().map(|i| i.component_id));
    // A layer of one's own can't be added to an instance…
    let stray = f.rect(inst);
    assert!(f.apply(vec![Op::create(stray.clone())]).unwrap_err().contains("only its main component's layers"));
    // …nor moved into one; and a materialized layer can't leave.
    let free = f.rect(f.page);
    let free = f.add(free);
    let into = Op::Move { id: free, parent: inst, index: f.doc.index_for_append(inst) };
    assert!(f.apply(vec![into]).is_err());
    let out = Op::Move { id: copy, parent: f.page, index: f.doc.index_for_append(f.page) };
    assert!(f.apply(vec![out]).unwrap_err().contains("layer of an instance"));
    // instanceSource can't be added or removed by a set.
    assert!(
        f.apply(vec![Op::set(copy, "instanceSource", serde_json::Value::Null)]).unwrap_err().contains("instanceSource")
    );
    assert!(f.apply(vec![Op::set(free, "instanceSource", vec![label])]).is_err());
    // A copy claiming another source is put right: the right one comes back, the stray goes.
    f.apply(vec![Op::set(copy, "instanceSource", vec![label, label])]).unwrap();
    assert!(f.doc.get(copy).is_none());
    let back = f.doc.children(inst)[0];
    assert_eq!(f.doc.get(back).unwrap().instance_source, Some(vec![label]));
    f.doc.check_instances().unwrap();
}

#[test]
fn slots_hold_the_instances_own_layers() {
    let mut f = F::new();
    let (main, ..) = button(&mut f);
    let mut slot_main = f.node(NodeKind::Frame, main, "Content");
    slot_main.component_property_references =
        Some(Box::new(ComponentPropertyReferences { slot: Some("Content#1:9".into()), ..Default::default() }));
    let slot_main = f.add(slot_main);
    // The instance's copy of the slot frame takes layers of its own.
    let inst = f.doc.find(f.page, |n| n.kind == NodeKind::Instance)[0];
    let slot = f.doc.find(inst, |n| n.instance_source.as_deref() == Some(&[slot_main][..]))[0];
    let own = f.rect(slot);
    let own = f.add(own);
    assert!(f.doc.get(own).unwrap().instance_source.is_none());
    // Inside that content, anything goes (it isn't the instance's).
    let g = f.node(NodeKind::Frame, slot, "Card");
    let g = f.add(g);
    let inner = f.rect(g);
    f.add(inner);
}

#[test]
fn components_dont_nest_and_instances_dont_contain_themselves() {
    let mut f = F::new();
    let (main, ..) = button(&mut f);
    // A main inside a main (directly or through a frame) is refused, as in Figma.
    let inner = f.node(NodeKind::Component, main, "Inner");
    assert!(f.apply(vec![Op::create(inner)]).is_err());
    let frame = f.node(NodeKind::Frame, main, "Wrap");
    let frame = f.add(frame);
    let inner = f.node(NodeKind::Component, frame, "Inner");
    assert!(f.apply(vec![Op::create(inner)]).unwrap_err().contains("inside another component"));
    // Moving a frame that holds a main into a main, likewise.
    let holder = f.node(NodeKind::Frame, f.page, "Holder");
    let holder = f.add(holder);
    let other = f.node(NodeKind::Component, holder, "Other");
    let other = f.add(other);
    let into = Op::Move { id: holder, parent: main, index: f.doc.index_for_append(main) };
    assert!(f.apply(vec![into]).unwrap_err().contains("inside another component"));

    // An instance of a main inside that main, directly or through another component.
    let self_inst = |f: &mut F, of: NodeId, parent: NodeId| {
        let mut i = f.node(NodeKind::Instance, parent, "I");
        i.instance = Some(Box::new(InstanceData {
            component_id: of,
            component_properties: BTreeMap::new(),
            overrides: BTreeMap::new(),
            is_exposed_instance: false,
        }));
        i
    };
    let i = self_inst(&mut f, main, frame);
    assert!(f.apply(vec![Op::create(i)]).unwrap_err().contains("cycle"));
    let i = self_inst(&mut f, main, other);
    f.add(i); // Other contains a Button.
    let i = self_inst(&mut f, other, frame);
    assert!(f.apply(vec![Op::create(i)]).unwrap_err().contains("cycle"), "Button ⊃ Other ⊃ Button");
    // Instances may point only at components.
    let page = f.page;
    let i = self_inst(&mut f, frame, page);
    assert!(f.apply(vec![Op::create(i)]).unwrap_err().contains("not a component"));
}

#[test]
fn variants_live_in_sets_which_declare_the_properties() {
    let mut f = F::new();
    let mut set = f.node(NodeKind::ComponentSet, f.page, "Button");
    set.component = Some(Box::new(ComponentData::default()));
    let set = f.add(set);
    let v = f.node(NodeKind::Component, set, "Size=sm");
    f.add(v);
    let frame = f.node(NodeKind::Frame, set, "x");
    assert!(f.apply(vec![Op::create(frame)]).is_err(), "a set holds variants only");
    let mut v2 = f.node(NodeKind::Component, set, "Size=lg");
    v2.component.as_mut().unwrap().component_property_definitions = serde_json::from_value(serde_json::json!({
        "Label#1:2": {"type": "text", "defaultValue": "OK"}
    }))
    .unwrap();
    assert!(f.apply(vec![Op::create(v2)]).unwrap_err().contains("set declares"));
}

#[test]
fn a_deleted_main_leaves_its_instances_missing_it() {
    let mut f = F::new();
    let (main, _, inst, copy) = button(&mut f);
    f.apply(vec![Op::Delete { id: main }]).unwrap();
    assert_eq!(f.doc.main_component(inst), None);
    assert!(f.doc.get(copy).is_some(), "the instance keeps its layers");
    // Something that isn't a component can't take the id's place… (ids aren't reused anyway)
    f.doc.check_invariants().unwrap();
}

#[test]
fn whole_file_queries_skip_definitions() {
    let mut f = F::new();
    let (col, ..) = f.collection("Theme");
    let v = f.variable(col, "bg", VariableType::Color, &[color("#FFFFFF"), color("#000000")]);
    let v = f.add(v);
    let r = f.rect(f.page);
    let r = f.add(r);
    let all = f.doc.select(&Selector::parse("*").unwrap(), vangogh_schema::ROOT_ID, 100);
    assert!(all.contains(&r) && !all.contains(&v) && !all.contains(&col));
    let q = f.doc.query(&Query::default()).unwrap();
    assert!(q.contains(&r) && !q.contains(&v));
    // Within the definitions, they're found.
    let defs = f.doc.definitions().unwrap();
    assert!(f.doc.select(&Selector::parse("*").unwrap(), defs, 100).contains(&v));
    assert!(f.doc.in_definitions(v) && !f.doc.in_definitions(r));
}

#[test]
fn layout_direction_is_inherited_and_mirrors_auto_layout() {
    let mut f = F::new();
    let mut screen = f.node(NodeKind::Frame, f.page, "Screen");
    screen.size = Size::new(400.0, 200.0);
    let screen = f.add(screen);
    let mut row = f.node(NodeKind::Frame, screen, "Row");
    row.size = Size::new(300.0, 50.0);
    row.auto_layout = Some(AutoLayout::default());
    let row = f.add(row);
    let (a, b) = (f.rect(row), f.rect(row));
    let (a, b) = (f.add(a), f.add(b));
    let x = |f: &F, id| f.doc.get(id).unwrap().transform.e;
    assert_eq!((x(&f, a), x(&f, b)), (0.0, 40.0));
    // Right to left on the screen reaches the row inside it.
    f.apply(vec![Op::set(screen, "layoutDirection", LayoutDirection::Rtl)]).unwrap();
    assert_eq!(f.doc.layout_direction(a), LayoutDirection::Rtl);
    assert_eq!((x(&f, a), x(&f, b)), (260.0, 220.0));
    // The row's own setting wins.
    f.apply(vec![Op::set(row, "layoutDirection", LayoutDirection::Ltr)]).unwrap();
    assert_eq!((x(&f, a), x(&f, b)), (0.0, 40.0));
    f.apply(vec![Op::set(row, "layoutDirection", serde_json::Value::Null)]).unwrap();
    assert_eq!((x(&f, a), x(&f, b)), (260.0, 220.0));
    // Moving the row out to the (left-to-right) page flips it back.
    let out = Op::Move { id: row, parent: f.page, index: f.doc.index_for_append(f.page) };
    f.apply(vec![out]).unwrap();
    assert_eq!((x(&f, a), x(&f, b)), (0.0, 40.0));
}

#[test]
fn design_system_documents_load_and_reject_broken_links() {
    let mut f = F::new();
    let (col, ..) = f.collection("Theme");
    let bg = f.variable(col, "bg", VariableType::Color, &[color("#FFFFFF"), color("#000000")]);
    let bg = f.add(bg);
    let mut r = f.rect(f.page);
    r.bound_variables = Some(BTreeMap::from([("fills.0.color".into(), bg)]));
    let r = f.add(r);
    button(&mut f);
    let json = serde_json::to_value(f.doc.document()).unwrap();
    // Shared with the web (`packages/engine/src/designSystem.test.ts`): the TS types and the
    // mirror read the same document. `BLESS=1` rewrites it.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../vangogh-schema/tests/fixtures/design-system.json");
    if std::env::var("BLESS").is_ok() {
        std::fs::write(path, serde_json::to_string_pretty(&json).unwrap() + "\n").unwrap();
    }
    let fixture: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(fixture, json, "BLESS=1 updates the shared fixture");
    let back: vangogh_schema::Document = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(&back, f.doc.document());
    Doc::from_document(back).unwrap();
    // A file whose binding points nowhere doesn't load.
    let mut broken = json;
    broken["nodes"][r.to_string()]["boundVariables"]["fills.0.color"] = "7:7".into();
    let err = Doc::from_document(serde_json::from_value(broken).unwrap()).unwrap_err();
    assert!(err.message.contains("isn't a variable"), "{}", err.message);
}

/// Created layers with links are found among many without (the transaction notes them as it
/// creates them instead of looking every layer up again): their links are checked, their bound
/// values resolved and their instances materialized — also when an undo re-creates them.
#[test]
fn created_layers_with_links_among_plain_ones_are_checked_and_derived() {
    let mut f = F::new();
    let (col, ..) = f.collection("Theme");
    let bg = f.variable(col, "bg", VariableType::Color, &[color("#FFFFFF"), color("#000000")]);
    let bg = f.add(bg);
    let (main, label, ..) = button(&mut f);
    let plain = |f: &mut F, n: usize| -> Vec<Op> { (0..n).map(|_| Op::create(f.rect(f.page))).collect() };

    // A broken link among 500 plain layers rejects the transaction.
    let mut broken = f.rect(f.page);
    broken.bound_variables = Some(BTreeMap::from([("fills.0.color".into(), f.page)]));
    let mut ops = plain(&mut f, 500);
    ops.push(Op::create(broken));
    assert!(f.apply(ops).unwrap_err().contains("isn't a variable"));

    // A bound layer (holding a stale colour) and an instance among them: resolved, materialized.
    let mut bound = f.rect(f.page);
    bound.fills = vec![Paint::solid(Color::BLACK)];
    bound.bound_variables = Some(BTreeMap::from([("fills.0.color".into(), bg)]));
    let bound_id = bound.id;
    let mut inst = f.node(NodeKind::Instance, f.page, "Button");
    inst.instance = Some(Box::new(InstanceData {
        component_id: main,
        component_properties: BTreeMap::new(),
        overrides: BTreeMap::new(),
        is_exposed_instance: false,
    }));
    let inst_id = inst.id;
    let mut ops = plain(&mut f, 250);
    ops.extend([Op::create(bound), Op::create(inst)]);
    ops.extend(plain(&mut f, 250));
    f.apply(ops).unwrap();
    assert_eq!(f.doc.get(bound_id).unwrap().fills, vec![Paint::solid(Color::WHITE)], "resolved from bg");
    let copy = f.doc.children(inst_id)[0];
    assert_eq!(f.doc.get(copy).unwrap().instance_source, Some(vec![label]));

    // Delete the page's layers (the main too: its instances stay, missing it) and undo.
    let before = f.doc.document().clone();
    let all: Vec<Op> = f.doc.children(f.page).iter().map(|id| Op::Delete { id: *id }).collect();
    let deleted = f.doc.apply(tx(all)).unwrap();
    assert!(f.doc.get(bound_id).is_none());
    f.doc.apply(tx(deleted.inverse)).unwrap();
    assert_eq!(f.doc.document(), &before);
    f.doc.check_invariants().unwrap();
    assert_eq!(f.doc.users_of(&Ref::Variable(bg)).collect::<Vec<_>>(), vec![bound_id]);
}
