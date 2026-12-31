//! Phase 5 exit fixes (5.X core): each test failed before its fix. Instances nested in mains
//! that have instances, library updates of nested components, deleting what instances inherit,
//! and the smaller parity gaps of the review (`docs/reviews/p5-exit/review-core.md`).

use super::T;
use serde_json::json;
use vangogh_schema::{NodeId, NodeKind};

fn s(id: NodeId) -> String {
    id.to_string()
}

/// A Button set (Variant=Primary / Secondary, a "Label" text property wired to both labels), a
/// Card main holding an exposed Button instance, and an instance of the Card on the page.
struct Ds {
    set: NodeId,
    primary: NodeId,
    secondary: NodeId,
    /// Primary's label.
    label: NodeId,
    card: NodeId,
    /// The Button instance in the Card main.
    nested: NodeId,
    /// The Card instance.
    ci: NodeId,
}

fn ds(t: &mut T) -> Ds {
    let (primary, _, label) = t.main_at("Variant=Primary", 0.0, "#111111");
    let (secondary, _, label2) = t.main_at("Variant=Secondary", 200.0, "#222222");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(primary), s(secondary)], "name": "Button"}))[0];
    t.run("component.addProperty", json!({"id": s(set), "name": "Label", "type": "text", "defaultValue": "Button"}));
    for l in [label, label2] {
        t.run("component.bindProperty", json!({"layer": s(l), "field": "characters", "key": "Label"}));
    }
    let page = s(t.page());
    let card = t.run("frame.create", json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Card"}))[0];
    let nested = t.run("instance.create", json!({"component": s(set), "parent": s(card), "x": 10, "y": 10}))[0];
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    t.run("component.setExposed", json!({"ids": [s(nested)], "exposed": true}));
    let ci = t.run("instance.create", json!({"component": s(card), "x": 400, "y": 300}))[0];
    Ds { set, primary, secondary, label, card, nested, ci }
}

/// pushToMain of an override of a nested instance's property values that went back to none
/// (the orchestrator's undo_props seed 2517745566382942445): the empty values are pushed, not
/// a JSON null the schema refuses.
#[test]
fn push_to_main_pushes_empty_property_values() {
    let mut t = T::new();
    let d = ds(&mut t);
    let copy = t.layer_of(d.ci, &[d.nested]);
    t.run("instance.setProperties", json!({"id": s(copy), "properties": {"Label": "Pay"}}));
    t.run("instance.setProperties", json!({"id": s(copy), "properties": {"Label": null}}));
    assert_eq!(t.overrides(d.ci)[&s(d.nested)], vec!["instance.componentProperties"]);
    t.run("instance.pushToMain", json!({"id": s(d.ci)}));
    assert!(t.overrides(d.ci).is_empty());
    let nested = t.doc.get(d.nested).unwrap().instance.as_ref().unwrap();
    assert!(nested.component_properties.is_empty());
    let _ = (d.set, d.primary, d.secondary, d.label, d.card, NodeKind::Frame);
}

/// H1: switching the variant of (or swapping) an instance inside a main whose instances copy it
/// is an edit of the main: the main's instances follow, nothing is refused.
#[test]
fn variant_switch_and_swap_inside_a_main_with_instances() {
    let mut t = T::new();
    let d = ds(&mut t);
    t.run("instance.setProperties", json!({"id": s(d.nested), "properties": {"Variant": "Secondary"}}));
    let main_of = |t: &T, id: NodeId| t.doc.get(id).unwrap().instance.as_ref().unwrap().component_id;
    assert_eq!(main_of(&t, d.nested), d.secondary);
    assert_eq!(main_of(&t, t.layer_of(d.ci, &[d.nested])), d.secondary, "the card's instance follows");
    assert!(t.overrides(d.ci).is_empty(), "the main's edit isn't an override of its instances");
    let (other, ..) = t.main_at("Avatar", 600.0, "#333333");
    t.run("instance.swap", json!({"id": s(d.nested), "component": s(other)}));
    assert_eq!(main_of(&t, t.layer_of(d.ci, &[d.nested])), other);
    assert!(t.overrides(d.ci).is_empty());
}

/// What a library publishes for `roots` at a version: their nodes and what they use.
fn published(t: &T, roots: &[NodeId]) -> Vec<vangogh_schema::Node> {
    let mut nodes = t.doc.definitions_closure(roots);
    for r in roots {
        nodes.extend(t.doc.subtree(*r).into_iter().map(|d| t.doc.get(d).unwrap().clone()));
    }
    nodes
}

/// H2: a library component nesting another whose content changed updates (the nested instance's
/// layers are the instance pass's, not the update's to write).
#[test]
fn library_update_of_a_component_nesting_one_that_changed() {
    let mut lib = T::new();
    let d = ds(&mut lib);
    let mut app = T::new();
    let v1 = published(&lib, &[d.card]);
    app.run("library.import", json!({"file": "lib", "version": "1", "definitions": &v1}));
    let card = vangogh_doc::library_id("lib", d.card);
    let ci = app.run("instance.create", json!({"component": s(card), "x": 0, "y": 0}))[0];
    // v2: the Button gains a layer.
    let dot = lib.rect(d.primary, 2.0, 2.0, 6.0, 6.0);
    let v2 = published(&lib, &[d.card]);
    app.run("library.update", json!({"file": "lib", "version": "2", "definitions": &v2}));
    let copy = app.layer_of(ci, &[vangogh_doc::library_id("lib", d.nested), vangogh_doc::library_id("lib", dot)]);
    assert_eq!(app.doc.get(copy).unwrap().kind, NodeKind::Rectangle, "the card's button shows the new layer");
    let nested_in_main = vangogh_doc::library_id("lib", d.nested);
    assert!(app.doc.subtree(nested_in_main).iter().any(
        |x| app.doc.get(*x).unwrap().instance_source.as_deref() == Some(&[vangogh_doc::library_id("lib", dot)][..])
    ));
}

/// A library update whose definitions bring one variable of a collection (what the updated items
/// use) leaves the file's other variables of that collection alone: they are items of their own.
#[test]
fn library_update_keeps_variables_it_does_not_list() {
    let mut lib = T::new();
    let col = lib.run("variable.createCollection", json!({"name": "Tokens"}))[0];
    let a =
        lib.run("variable.create", json!({"collection": s(col), "name": "a", "type": "color", "value": "#111111"}))[0];
    let b =
        lib.run("variable.create", json!({"collection": s(col), "name": "b", "type": "color", "value": "#222222"}))[0];
    let mut app = T::new();
    app.run("library.import", json!({"file": "lib", "version": "1", "definitions": published(&lib, &[a, b])}));
    lib.run("variable.setValue", json!({"id": s(a), "value": "#333333"}));
    app.run("library.update", json!({"file": "lib", "version": "2", "definitions": published(&lib, &[a])}));
    assert!(app.doc.get(vangogh_doc::library_id("lib", b)).is_some(), "b stays");
}

/// H3: deleting a variable, style or mode that instances have from their main changes the main;
/// the instances follow it with no override of their own — and keep following it.
#[test]
fn deleting_what_instances_inherit_makes_no_overrides() {
    let mut t = T::new();
    let (main, bg, label) = t.button();
    let col = t.run("variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark"]}))[0];
    let var = |t: &mut T, name: &str, hex: &str| {
        t.run("variable.create", json!({"collection": s(col), "name": name, "type": "color", "value": hex}))[0]
    };
    let (brand, accent) = (var(&mut t, "brand", "#FF0000"), var(&mut t, "accent", "#00FF00"));
    t.run("variable.bind", json!({"ids": [s(bg)], "path": "fills.0.color", "variable": s(brand)}));
    let dark = t.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes[1].mode_id;
    t.run("node.setMode", json!({"ids": [s(main)], "collection": s(col), "mode": s(dark)}));
    let style = t.run(
        "style.create",
        json!({"type": "fill", "name": "Ink", "paints": [{"type": "solid", "color": {"r": 0, "g": 0, "b": 1, "a": 1}}]}),
    )[0];
    t.run("style.apply", json!({"ids": [s(label)], "style": s(style), "slot": "fill"}));
    let a = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    let b = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 300}))[0];
    let copy = t.copy_of(a, &[bg]);
    assert_eq!(t.doc.get(copy).unwrap().bound_variables.as_ref().unwrap().values().next(), Some(&brand));

    t.run("variable.delete", json!({"ids": [s(brand)]}));
    t.run("style.delete", json!({"ids": [s(style)]}));
    t.run("variable.removeMode", json!({"collection": s(col), "mode": s(dark)}));
    for i in [a, b] {
        assert!(t.overrides(i).is_empty(), "{:?}", t.overrides(i));
    }
    assert!(t.doc.get(a).unwrap().explicit_variable_modes.is_none());
    assert!(t.doc.get(t.copy_of(a, &[label])).unwrap().styles.is_none());
    // Rebinding the main reaches them.
    t.run("variable.bind", json!({"ids": [s(bg)], "path": "fills.0.color", "variable": s(accent)}));
    assert_eq!(t.hex(t.copy_of(b, &[bg])), "#00FF00");
}

/// M4: a transaction touching every variable of a full collection (adding a mode) checks names
/// once per collection, not each variable against all the others (25M comparisons at 5000).
#[test]
fn adding_a_mode_to_a_full_collection_is_linear() {
    let mut t = T::new();
    let n = vangogh_schema::MAX_VARIABLES_PER_COLLECTION;
    let css: String = (0..n).map(|i| format!("--c{i}: #{:06X}; ", i * 97)).collect();
    t.run("variable.import", json!({"format": "css", "text": format!(":root {{ {css} }}")}));
    let col = t.doc.document().nodes.values().find(|n| n.kind == NodeKind::VariableCollection).unwrap().id;
    assert_eq!(t.doc.children(col).len(), n);
    // Processor time, which other work on the machine doesn't add to.
    let started = super::layout::thread_cpu_secs();
    t.reg
        .exec(&mut t.doc, &mut t.ids, vangogh_doc::Actor::System, "variable.addMode", json!({"collection": s(col)}))
        .unwrap();
    let took = super::layout::thread_cpu_secs() - started;
    eprintln!("addMode over {n} variables: {took:.2} s");
    assert!(took < 3.0, "{took:.2} s (14 s before the fix)");
}

/// M1: locking a main locks the main only; its instances' lock is their own (the fast path for
/// look-only edits of a main copied it).
#[test]
fn locking_a_main_leaves_its_instances_unlocked() {
    let mut t = T::new();
    let (main, ..) = t.button();
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    t.run("node.setLocked", json!({"ids": [s(main)], "value": true}));
    assert!(t.doc.get(main).unwrap().locked);
    assert!(!t.doc.get(i).unwrap().locked);
}

/// M2: renaming a property re-keys the values set on nested instances too (an exposed nested
/// instance's label set in a card instance keeps showing).
#[test]
fn renaming_a_property_keeps_values_on_nested_instances() {
    let mut t = T::new();
    let d = ds(&mut t);
    let copy = t.layer_of(d.ci, &[d.nested]);
    t.run("instance.setProperties", json!({"id": s(copy), "properties": {"Label": "Pay"}}));
    let key = t.defs(d.set).into_keys().find(|k| k.starts_with("Label#")).unwrap();
    t.run("component.editProperty", json!({"id": s(d.set), "key": key, "name": "Text"}));
    let props = &t.doc.get(copy).unwrap().instance.as_ref().unwrap().component_properties;
    assert!(props.keys().all(|k| k.starts_with("Text#")), "{props:?}");
    assert_eq!(t.chars(t.layer_of(d.ci, &[d.nested, d.label])), "Pay");
    // Removing it: the value goes, the label shows the default.
    let key = t.defs(d.set).into_keys().find(|k| k.starts_with("Text#")).unwrap();
    t.run("component.removeProperty", json!({"id": s(d.set), "key": key}));
    assert!(t.doc.get(copy).unwrap().instance.as_ref().unwrap().component_properties.is_empty());
}

/// M3: a size an instance in a main gives one of its layers survives when an instance of that
/// main rebuilds the nested instance (setting its property values).
#[test]
fn nested_size_overrides_survive_a_property_change() {
    let mut t = T::new();
    let d = ds(&mut t);
    let bg = t.doc.children(d.primary).iter().copied().find(|c| t.doc.get(*c).unwrap().name == "Bg").unwrap();
    let in_main = t.layer_of(d.nested, &[bg]);
    t.run("node.resize", json!({"ids": [s(in_main)], "w": 90, "h": 30}));
    assert_eq!(t.overrides(d.nested)[&s(bg)], vec!["size"]);
    let copy = t.layer_of(d.ci, &[d.nested, bg]);
    assert_eq!(t.doc.get(copy).unwrap().size.w, 90.0);
    t.run("instance.setProperties", json!({"id": s(t.layer_of(d.ci, &[d.nested])), "properties": {"Label": "Go"}}));
    assert_eq!(t.doc.get(copy).unwrap().size.w, 90.0, "the card's button keeps the size its main gave");
}

/// M5: copying from a library keeps a text property value that reads like an id ("1:30") as
/// it is; only instance-swap values name components to remap.
#[test]
fn library_copies_keep_id_like_text_values() {
    let mut lib = T::new();
    let d = ds(&mut lib);
    let id_like = s(d.label);
    lib.run("instance.setProperties", json!({"id": s(d.nested), "properties": {"Label": id_like}}));
    let mut app = T::new();
    app.run("library.import", json!({"file": "lib", "version": "1", "definitions": published(&lib, &[d.card])}));
    let nested = app.doc.get(vangogh_doc::library_id("lib", d.nested)).unwrap();
    let values: Vec<String> = nested
        .instance
        .as_ref()
        .unwrap()
        .component_properties
        .values()
        .map(|v| match v {
            vangogh_schema::ComponentPropertyValue::String(t) => t.clone(),
            v => panic!("{v:?}"),
        })
        .collect();
    assert_eq!(values, vec![id_like]);
}

/// L1: an instance-swap property carries overrides to the new component's layers with the same
/// names, as instance.swap does.
#[test]
fn instance_swap_properties_carry_overrides_by_name() {
    let mut t = T::new();
    let (a, _, a_label) = t.main_at("IconA", 0.0, "#111111");
    let (b, _, b_label) = t.main_at("IconB", 200.0, "#222222");
    let page = s(t.page());
    let card = t.run("frame.create", json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Card"}))[0];
    let nested = t.run("instance.create", json!({"component": s(a), "parent": s(card), "x": 10, "y": 10}))[0];
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    t.run(
        "component.addProperty",
        json!({"id": s(card), "name": "Icon", "type": "instanceSwap", "defaultValue": s(a)}),
    );
    let key = t.defs(card).into_keys().next().unwrap();
    t.run("component.bindProperty", json!({"layer": s(nested), "field": "mainComponent", "key": key}));
    let ci = t.run("instance.create", json!({"component": s(card), "x": 400, "y": 300}))[0];
    t.run("text.setContent", json!({"id": s(t.layer_of(ci, &[nested, a_label])), "characters": "Kept"}));
    t.run("instance.setProperties", json!({"id": s(ci), "properties": {"Icon": s(b)}}));
    assert_eq!(t.chars(t.layer_of(ci, &[nested, b_label])), "Kept");
    assert_eq!(t.overrides(ci)[&format!("{nested};{b_label}")], vec!["text.characters"]);
    // And back: the default shows A's label with the text carried again.
    t.run("instance.setProperties", json!({"id": s(ci), "properties": {"Icon": null}}));
    assert_eq!(t.chars(t.layer_of(ci, &[nested, a_label])), "Kept");
}

/// L2: switching to a variant without the slot keeps the slot's content, beside the instance.
#[test]
fn slot_content_survives_a_switch_to_a_variant_without_the_slot() {
    let mut t = T::new();
    let (with, ..) = t.main_at("Kind=Slot", 0.0, "#111111");
    let (without, ..) = t.main_at("Kind=Plain", 200.0, "#222222");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(with), s(without)], "name": "Card"}))[0];
    let frame = t.run("frame.create", json!({"parent": s(with), "x": 0, "y": 0, "w": 60, "h": 30, "name": "Body"}))[0];
    t.run("component.convertToSlot", json!({"ids": [s(frame)]}));
    let i = t.run("instance.create", json!({"component": s(set), "x": 0, "y": 300}))[0];
    let slot = t.layer_of(i, &[frame]);
    let content = t.rect(slot, 5.0, 5.0, 10.0, 10.0);
    let at = t.bounds(content);
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"Kind": "Plain"}}));
    let n = t.doc.get(content).expect("the content is kept");
    assert_eq!(n.parent, t.doc.get(i).unwrap().parent);
    assert_eq!(t.bounds(content), at, "where it showed");
}

/// L3: only siblings combine as variants (Figma); components in different frames are refused.
#[test]
fn combine_as_variants_needs_one_parent() {
    let mut t = T::new();
    let (a, ..) = t.main_at("A", 0.0, "#111111");
    let page = s(t.page());
    let frame = t.run("frame.create", json!({"parent": page, "x": 500, "y": 0, "w": 300, "h": 300}))[0];
    let r = t.rect(frame, 10.0, 10.0, 20.0, 20.0);
    let b = t.run("component.create", json!({"ids": [s(r)]}))[0];
    assert_eq!(t.err("componentSet.combineAsVariants", json!({"ids": [s(a), s(b)]})), "invalid_args");
}

/// L4: restoring a deleted main brings back its properties (from what its layers are wired to).
#[test]
fn restoring_a_main_restores_its_properties() {
    let mut t = T::new();
    let (main, _, label) = t.main_at("Button", 0.0, "#111111");
    t.run("component.addProperty", json!({"id": s(main), "name": "Label", "type": "text", "defaultValue": "Go"}));
    t.run("component.bindProperty", json!({"layer": s(label), "field": "characters", "key": "Label"}));
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"Label": "Pay"}}));
    let before = t.defs(main);
    t.run("node.delete", json!({"ids": [s(main)]}));
    t.run("component.restore", json!({"id": s(i)}));
    let after = t.defs(main);
    assert_eq!(after.keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>());
    let def = after.values().next().unwrap();
    assert_eq!(def.kind, vangogh_schema::ComponentPropertyType::Text);
    assert_eq!(t.chars(t.layer_of(i, &[label])), "Pay", "the instance keeps its value");
}

/// L6: renaming every variant's property (Size=… → Scale=…) renames the property: the old one,
/// which no variant has any more, goes.
#[test]
fn renaming_variants_drops_a_property_none_has() {
    let mut t = T::new();
    let (a, ..) = t.main_at("Size=Sm", 0.0, "#111111");
    let (b, ..) = t.main_at("Size=Lg", 200.0, "#222222");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(a), s(b)]}))[0];
    t.run("node.rename", json!({"id": s(a), "name": "Scale=Sm"}));
    assert!(t.defs(set).contains_key("Size"), "Lg still has it");
    t.run("node.rename", json!({"id": s(b), "name": "Scale=Lg"}));
    let defs = t.defs(set);
    assert_eq!(defs.keys().collect::<Vec<_>>(), vec!["Scale"]);
    assert_eq!(defs["Scale"].variant_options, vec!["Sm", "Lg"]);
}

/// L5: setting a mode on a frame over many instances resolves their bound layers and doesn't
/// rebuild each instance too: what it resolved must be what a rebuild gives (check_instances).
/// (400 instances in debug: 84 ms → 57 ms.)
#[test]
fn a_mode_over_many_instances_only_resolves_them() {
    let mut t = T::new();
    let (main, bg, _) = t.button();
    let col = t.run("variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark"]}))[0];
    let modes = t.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.clone();
    let v = t.run(
        "variable.create",
        json!({"collection": s(col), "name": "bg", "type": "color",
               "values": {s(modes[0].mode_id): "#FFFFFF", s(modes[1].mode_id): "#000000"}}),
    )[0];
    t.run("variable.bind", json!({"ids": [s(bg)], "path": "fills.0.color", "variable": s(v)}));
    let page = s(t.page());
    let screen = t.run("frame.create", json!({"parent": page, "x": 0, "y": 200, "w": 2000, "h": 2000}))[0];
    let n = 400;
    for k in 0..n {
        t.reg
            .exec(
                &mut t.doc,
                &mut t.ids,
                vangogh_doc::Actor::System,
                "instance.create",
                json!({"component": s(main), "parent": s(screen), "x": (k % 20) * 100, "y": (k / 20) * 50}),
            )
            .unwrap();
    }
    t.run("node.setMode", json!({"ids": [s(screen)], "collection": s(col), "mode": s(modes[1].mode_id)}));
    // (T::run checked every instance holds what a rebuild gives, and undo/redo.)
    t.doc.check_resolved().unwrap();
    let copy = t.doc.subtree(screen).into_iter().find(|d| t.doc.get(*d).unwrap().instance_source.is_some()).unwrap();
    assert_eq!(t.hex(copy), "#000000");
}

// --- Libraries (gaps the P5.1i worker found) ----------------------------------------------------

/// A main's place in the file isn't what a library offers: moving it publishes nothing new.
#[test]
fn moving_a_main_does_not_change_its_library_hash() {
    let mut t = T::new();
    let d = ds(&mut t);
    let hash = |t: &T, key: NodeId| {
        crate::library::items(&t.doc).published.into_iter().find(|(id, _)| *id == key).unwrap().1.hash
    };
    let before = hash(&t, d.card);
    t.run("node.translate", json!({"ids": [s(d.card)], "dx": 300, "dy": 40}));
    t.run("node.setLocked", json!({"ids": [s(d.card)], "value": true}));
    assert_eq!(hash(&t, d.card), before);
    t.run("node.setFill", json!({"ids": [s(d.card)], "color": "#00FF00"}));
    assert_ne!(hash(&t, d.card), before, "what instances show is a change");
}

/// Hidden items (`.`/`_` names, Hide when publishing on mains, sets and styles, hidden variables)
/// aren't in the library snapshot every caller publishes; `items` says why.
#[test]
fn snapshot_leaves_hidden_items_out() {
    let mut t = T::new();
    let d = ds(&mut t);
    let (base, ..) = t.main_at(".Base", 600.0, "#333333");
    let style = t.run(
        "style.create",
        json!({"type": "fill", "name": "Ink", "paints": [{"type": "solid", "color": {"r": 0, "g": 0, "b": 1, "a": 1}}]}),
    )[0];
    t.run("library.setHidden", json!({"ids": [s(d.set), s(style)], "hidden": true}));
    assert_eq!(t.err("library.setHidden", json!({"ids": [s(d.primary)], "hidden": true})), "invalid_args");
    let (_, items) = crate::library::snapshot(&t.doc).unwrap();
    let keys: Vec<String> = items.iter().map(|i| i.key.clone()).collect();
    assert_eq!(keys, vec![s(d.card)], "only the card is published");
    let hidden = crate::library::items(&t.doc).hidden;
    let why: Vec<(String, &str)> = hidden.iter().map(|(i, r)| (i.key.clone(), *r)).collect();
    assert!(why.contains(&(s(base), "its name starts with . or _")));
    assert!(why.contains(&(s(d.set), "hidden from publishing")));
    assert!(why.contains(&(s(style), "hidden from publishing")));
    t.run("library.setHidden", json!({"ids": [s(d.set)], "hidden": false}));
    assert_eq!(crate::library::snapshot(&t.doc).unwrap().1.len(), 2);
}

/// Published components say where they are: page ▸ top-level frame (Figma's Assets folders).
#[test]
fn published_components_record_page_and_frame() {
    let mut t = T::new();
    let page = s(t.page());
    let frame =
        t.run("frame.create", json!({"parent": page, "x": 0, "y": 0, "w": 400, "h": 400, "name": "Buttons"}))[0];
    let r = t.rect(frame, 10.0, 10.0, 20.0, 20.0);
    let inner = t.run("component.create", json!({"ids": [s(r)]}))[0];
    let (top, ..) = t.main_at("Top", 600.0, "#111111");
    let items = crate::library::items(&t.doc).published;
    let of = |id: NodeId| items.iter().find(|(i, _)| *i == id).unwrap().1.clone();
    assert_eq!((of(inner).page.as_deref(), of(inner).frame.as_deref()), (Some("Page 1"), Some("Buttons")));
    assert_eq!((of(top).page.as_deref(), of(top).frame), (Some("Page 1"), None));
}

/// instance.swap takes `from` like instance.create: swapping to a library component it copies
/// in, one undo step (Assets ⌥-drop).
#[test]
fn swap_to_a_library_component_in_one_step() {
    let mut lib = T::new();
    let d = ds(&mut lib);
    let mut app = T::new();
    let (local, _, label) = app.main_at("Local", 0.0, "#111111");
    let i = app.run("instance.create", json!({"component": s(local), "x": 0, "y": 200}))[0];
    app.run("text.setContent", json!({"id": s(app.layer_of(i, &[label])), "characters": "Kept"}));
    let from = json!({"file": "lib", "version": "1", "definitions": published(&lib, &[d.set])});
    app.run("instance.swap", json!({"id": s(i), "component": s(d.secondary), "from": from}));
    let main = vangogh_doc::library_id("lib", d.secondary);
    assert_eq!(app.doc.main_component(i), Some(main));
    let label2 = app.doc.children(main).iter().copied().find(|c| app.doc.get(*c).unwrap().name == "Label").unwrap();
    assert_eq!(app.chars(app.layer_of(i, &[label2])), "Kept", "overrides carry by name");
}

/// Swap library (Figma, research § 11): components (variants included), styles and variables
/// matched by name; overrides carried; "None found" stays linked; one undo step (T::run).
#[test]
fn swap_library_matches_by_name() {
    // Two libraries with the same names, other looks; A also has a "Legacy" B lacks.
    let make = |ink: &str, extra: bool| {
        let mut lib = T::new();
        let d = ds(&mut lib);
        let style = lib.run(
            "style.create",
            json!({"type": "fill", "name": "Ink", "paints": [{"type": "solid", "color": vangogh_schema::Color::from_hex(ink).unwrap()}]}),
        )[0];
        let col = lib.run("variable.createCollection", json!({"name": "Theme"}))[0];
        let var =
            lib.run("variable.create", json!({"collection": s(col), "name": "bg", "type": "color", "value": ink}))[0];
        let legacy = extra.then(|| lib.main_at("Legacy", 900.0, "#999999").0);
        (lib, d, style, var, legacy)
    };
    let (a, da, a_style, a_var, legacy) = make("#FF0000", true);
    let (b, db, b_style, b_var, _) = make("#0000FF", false);
    let legacy = legacy.unwrap();
    let mut app = T::new();
    let defs = |t: &T, d: &Ds, more: &[NodeId]| published(t, &[&[d.set][..], more].concat());
    app.run(
        "library.import",
        json!({"file": "A", "version": "1", "definitions": defs(&a, &da, &[a_style, a_var, legacy])}),
    );
    let ida = |id: NodeId| vangogh_doc::library_id("A", id);
    let idb = |id: NodeId| vangogh_doc::library_id("B", id);
    let i = app.run("instance.create", json!({"component": s(ida(da.secondary)), "x": 0, "y": 0}))[0];
    let a_label2 =
        app.doc.children(ida(da.secondary)).iter().copied().find(|c| app.doc.get(*c).unwrap().name == "Label").unwrap();
    app.run("text.setContent", json!({"id": s(app.layer_of(i, &[a_label2])), "characters": "Kept"}));
    let old = app.run("instance.create", json!({"component": s(ida(legacy)), "x": 0, "y": 200}))[0];
    let r = app.rect(app.page(), 400.0, 0.0, 20.0, 20.0);
    app.run("style.apply", json!({"ids": [s(r)], "style": s(ida(a_style))}));
    let r2 = app.rect(app.page(), 450.0, 0.0, 20.0, 20.0);
    app.run("variable.bind", json!({"ids": [s(r2)], "path": "fills.0.color", "variable": s(ida(a_var))}));

    let plan = crate::library_swap::swap_plan(&app.doc, "A", &defs(&b, &db, &[b_style, b_var]));
    let none: Vec<&str> = plan.iter().filter(|p| p.to.is_none()).map(|p| p.name.as_str()).collect();
    assert_eq!(none, vec!["Legacy"]);
    let args = json!({"from": "A", "name": "Library B", "to": {"file": "B", "version": "3", "definitions": defs(&b, &db, &[b_style, b_var])}});
    let warnings = {
        let mut ctx = crate::CommandCtx::new(&app.doc, &mut app.ids, vangogh_doc::Actor::System);
        app.reg.plan(&mut ctx, "library.swap", args.clone()).unwrap().warnings
    };
    assert_eq!(warnings, vec!["None found: Legacy"]);
    app.run("library.swap", args);
    assert_eq!(app.doc.main_component(i), Some(idb(db.secondary)), "the variant matched by set and name");
    let b_label2 =
        app.doc.children(idb(db.secondary)).iter().copied().find(|c| app.doc.get(*c).unwrap().name == "Label").unwrap();
    assert_eq!(app.chars(app.layer_of(i, &[b_label2])), "Kept", "overrides carried");
    assert_eq!(app.doc.main_component(old), Some(ida(legacy)), "None found stays linked");
    assert_eq!(app.doc.get(r).unwrap().styles.as_ref().unwrap().fill, Some(idb(b_style)));
    assert_eq!(app.hex(r), "#0000FF");
    assert_eq!(app.doc.get(r2).unwrap().bound_variables.as_ref().unwrap()["fills.0.color"], idb(b_var));
    assert_eq!(app.hex(r2), "#0000FF");
    let libs = app.doc.get(vangogh_schema::ROOT_ID).unwrap().document.clone().unwrap().libraries;
    assert!(libs.iter().any(|l| l.file_key == "B" && l.name == "Library B"));
}

/// Replace fonts reaching a main's text: its instances follow the main with no override of their
/// own (no "Reset changes"), and keep following it; a font an instance overrides is replaced in
/// that override.
#[test]
fn replacing_fonts_instances_inherit_makes_no_overrides() {
    let mut t = T::new();
    let (main, _, label) = t.button();
    t.run("text.setStyle", json!({"ids": [s(label)], "fontFamily": "Old Sans"}));
    t.run("text.setRangeStyle", json!({"id": s(label), "start": 0, "end": 2, "fontFamily": "Old Serif"}));
    let a = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    let b = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 300}))[0];
    let b_label = t.copy_of(b, &[label]);
    t.run("text.setStyle", json!({"ids": [s(b_label)], "fontFamily": "Old Mono"}));
    let b_overrides = t.overrides(b);
    assert!(b_overrides[&s(label)].contains(&"text.fontFamily".to_string()));

    let swap = [("Old Sans", "New Sans"), ("Old Serif", "New Serif"), ("Old Mono", "New Mono")];
    let fonts: Vec<_> = swap.iter().map(|(f, to)| json!({"from": f, "to": to})).collect();
    t.run("text.replaceFonts", json!({"fonts": fonts}));
    let text = |t: &T, id: NodeId| t.doc.get(id).unwrap().text.clone().unwrap();
    let a_label = t.copy_of(a, &[label]);
    assert!(t.overrides(a).is_empty(), "{:?}", t.overrides(a));
    assert_eq!(text(&t, a_label), text(&t, label));
    assert_eq!(text(&t, label).font_family, "New Sans");
    assert_eq!(text(&t, label).runs[0].style.font_family.as_deref(), Some("New Serif"));
    assert_eq!(t.overrides(b), b_overrides, "b's own font stays its override");
    assert_eq!(text(&t, b_label).font_family, "New Mono");
    // They keep following the main.
    t.run("text.setStyle", json!({"ids": [s(label)], "fontFamily": "Later"}));
    assert_eq!(text(&t, a_label).font_family, "Later");
}

/// A Button main whose label starts with two blue characters (`wired`: with a text property), the label, and an
/// instance of the main.
fn blue_start(t: &mut T, wired: bool) -> (NodeId, NodeId, NodeId) {
    let (main, _, label) = t.button();
    let blue = json!([{"type": "solid", "color": {"r": 0, "g": 0, "b": 1, "a": 1}}]);
    t.run("text.setRangeStyle", json!({"id": s(label), "start": 0, "end": 2, "fills": blue}));
    if wired {
        t.run(
            "component.addProperty",
            json!({"id": s(main), "name": "Label", "type": "text", "defaultValue": "Button"}),
        );
        t.run("component.bindProperty", json!({"layer": s(label), "field": "characters", "key": "Label"}));
    }
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 200}))[0];
    (main, label, i)
}

/// The color of the first styled part of a text.
fn part(t: &T, id: NodeId) -> String {
    let text = t.doc.get(id).unwrap().text.as_ref().unwrap();
    text.runs[0].style.fills.as_ref().unwrap()[0].representative_color().to_hex()
}

/// Replace color reaching a main's text: its instances follow the color of its parts with no override, which would
/// hold their wording too; an instance recolored on its own keeps the change as its override.
#[test]
fn recoloring_text_parts_instances_inherit_makes_no_overrides() {
    let mut t = T::new();
    let (main, label, i) = blue_start(&mut t, false);
    let copy = t.copy_of(i, &[label]);
    t.run("node.replaceColor", json!({"ids": [s(main), s(i)], "from": "#0000FF", "to": "#00AA00"}));
    assert!(t.overrides(i).is_empty(), "{:?}", t.overrides(i));
    assert_eq!([part(&t, label), part(&t, copy)], ["#00AA00", "#00AA00"]);
    t.run("text.setContent", json!({"id": s(label), "characters": "Buttons"}));
    assert_eq!(t.chars(copy), "Buttons", "it keeps following the main");

    t.run("node.replaceColor", json!({"ids": [s(i)], "from": "#00AA00", "to": "#FF0000"}));
    assert_eq!(t.overrides(i)[&s(label)], vec!["text.characters"]);
    assert_eq!([part(&t, label), part(&t, copy)], ["#00AA00", "#FF0000"]);
}

/// A text property gives an instance's text its main's parts: their color can't change in the instance, and
/// Replace color finds nothing there instead of reporting a change that the instance pass takes back.
#[test]
fn recoloring_parts_of_a_wired_text_works_only_in_its_main() {
    let mut t = T::new();
    let (main, label, i) = blue_start(&mut t, true);
    let copy = t.copy_of(i, &[label]);
    assert_eq!(t.err("node.replaceColor", json!({"ids": [s(i)], "from": "#0000FF", "to": "#00AA00"})), "no_match");
    t.run("node.replaceColor", json!({"ids": [s(main), s(i)], "from": "#0000FF", "to": "#00AA00"}));
    assert_eq!([part(&t, label), part(&t, copy)], ["#00AA00", "#00AA00"]);
    let data = t.doc.get(i).unwrap().instance.as_ref().unwrap();
    assert!(data.overrides.is_empty() && data.component_properties.is_empty(), "{data:?}");
}

/// Content a consumer put in the slot of a nested instance of a library main stays across
/// `library.update` (Figma: filled slot content stays while the slot exists), in one undo step
/// (`T::run` checks it undoes and redoes exactly).
#[test]
fn slot_content_in_a_nested_library_instance_survives_library_update() {
    let mut lib = T::new();
    let (inner, inner_bg, _) = lib.main_at("Inner", 0.0, "#111111");
    let body =
        lib.run("frame.create", json!({"parent": s(inner), "x": 0, "y": 0, "w": 60, "h": 30, "name": "Body"}))[0];
    lib.run("component.convertToSlot", json!({"ids": [s(body)]}));
    let page = s(lib.page());
    let outer =
        lib.run("frame.create", json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Outer"}))[0];
    let nested = lib.run("instance.create", json!({"component": s(inner), "parent": s(outer), "x": 10, "y": 10}))[0];
    let outer = lib.run("component.create", json!({"ids": [s(outer)]}))[0];

    let mut app = T::new();
    app.run("library.import", json!({"file": "lib", "version": "1", "definitions": published(&lib, &[outer])}));
    let id = |n: NodeId| vangogh_doc::library_id("lib", n);
    let oi = app.run("instance.create", json!({"component": s(id(outer)), "x": 0, "y": 0}))[0];
    let slot = app.layer_of(oi, &[id(nested), id(body)]);
    let content = app.rect(slot, 5.0, 5.0, 10.0, 10.0);
    let overrides = app.overrides(oi);

    // v2: the inner main's background and the slot frame change; the outer gains a layer.
    lib.run("node.setFill", json!({"ids": [s(inner_bg)], "color": "#00AA00"}));
    lib.run("node.setFill", json!({"ids": [s(body)], "color": "#0000FF"}));
    let dot = lib.rect(outer, 200.0, 10.0, 6.0, 6.0);
    app.run("library.update", json!({"file": "lib", "version": "2", "definitions": published(&lib, &[outer])}));
    assert_eq!(app.hex(app.layer_of(oi, &[id(nested), id(inner_bg)])), "#00AA00", "the update reached the instance");
    app.layer_of(oi, &[id(dot)]);
    let slot = app.layer_of(oi, &[id(nested), id(body)]);
    assert_eq!(app.hex(slot), "#0000FF");
    assert_eq!(app.doc.get(content).map(|n| n.parent), Some(Some(slot)), "the content stays in the slot");
    assert_eq!(app.overrides(oi), overrides);
}

// --- Review 4 (core regressions of the fixes above) -------------------------------------------

fn sizing(t: &T, id: NodeId) -> (vangogh_schema::Sizing, vangogh_schema::Sizing) {
    let l = t.doc.get(id).unwrap().layout.unwrap_or_default();
    (l.sizing_h, l.sizing_v)
}

/// Review 4 #1: pushToMain carries the instance's own resizing to its main (Fixed on an instance
/// of a hugging main); Fill, which a main outside auto layout can't take, stays the instance's.
#[test]
fn push_to_main_carries_the_instances_resizing() {
    use vangogh_schema::Sizing::{Fill, Fixed, Hug};
    let mut t = T::new();
    let (main, ..) = t.button();
    t.run("autoLayout.add", json!({"ids": [s(main)]}));
    assert_eq!(sizing(&t, main), (Hug, Hug), "auto layout hugs");
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 300}))[0];
    t.run("node.setLayout", json!({"ids": [s(i)], "sizingH": "fixed"}));
    assert!(t.overrides(i)[""].contains(&"layout.sizingH".to_string()));
    t.run("instance.pushToMain", json!({"id": s(i)}));
    assert_eq!(sizing(&t, main), (Fixed, Hug), "the main is fixed now");
    assert!(t.overrides(i).is_empty());
    assert_eq!(sizing(&t, i), (Fixed, Hug));

    let page = s(t.page());
    let row = t.run("frame.create", json!({"parent": page, "x": 0, "y": 500, "w": 600, "h": 100}))[0];
    t.run("autoLayout.add", json!({"ids": [s(row)]}));
    let j = t.run("instance.create", json!({"component": s(main), "parent": s(row)}))[0];
    t.run("node.setLayout", json!({"ids": [s(j)], "sizingH": "fill"}));
    assert_eq!(t.err("instance.pushToMain", json!({"id": s(j)})), "no_match", "only Fill, which the main can't take");
    t.run("node.setLayout", json!({"ids": [s(j)], "sizingV": "fixed"}));
    t.run("instance.pushToMain", json!({"id": s(j)}));
    assert_eq!(sizing(&t, main), (Fixed, Fixed));
    assert_eq!(t.overrides(j)[""], vec!["layout.sizingH"]);
    assert_eq!(sizing(&t, j), (Fill, Fixed), "the instance still fills its row");
}

/// Review 4 #5: a main whose only change is its resizing reaches its instances (the delta of
/// look properties skipped the main's own `layout`).
#[test]
fn a_main_resizing_change_reaches_its_instances() {
    use vangogh_schema::Sizing::{Fixed, Hug};
    let mut t = T::new();
    let (main, ..) = t.button();
    t.run("autoLayout.add", json!({"ids": [s(main)]}));
    assert_eq!(sizing(&t, main), (Hug, Hug), "auto layout hugs");
    let i = t.run("instance.create", json!({"component": s(main), "x": 0, "y": 300}))[0];
    assert_eq!(sizing(&t, i), (Hug, Hug));
    t.run("node.setLayout", json!({"ids": [s(main)], "sizingH": "fixed"}));
    assert_eq!(sizing(&t, i), (Fixed, Hug), "the instance follows its main's resizing");
}

/// Review 4 #6: a mode switch that resizes a bound frame inside an instance places that frame's
/// constraint-pinned layers (Card ▸ Body width bound to size/card, Compact 300 / Comfy 360, a
/// right-pinned icon), as rebuilding the instance does.
#[test]
fn a_mode_switch_resizing_a_frame_in_an_instance_places_its_layers() {
    let mut t = T::new();
    let col = t.run("variable.createCollection", json!({"name": "Density", "modes": ["Compact", "Comfy"]}))[0];
    let modes = t.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.clone();
    let w = t.run(
        "variable.create",
        json!({"collection": s(col), "name": "size/card", "type": "float",
               "values": {s(modes[0].mode_id): 300, s(modes[1].mode_id): 360}}),
    )[0];
    let page = s(t.page());
    let card = t.run("frame.create", json!({"parent": page, "x": 0, "y": 0, "w": 400, "h": 100, "name": "Card"}))[0];
    let body = t.run("frame.create", json!({"parent": s(card), "x": 0, "y": 0, "w": 300, "h": 80, "name": "Body"}))[0];
    let icon = t.rect(body, 270.0, 10.0, 20.0, 20.0);
    t.run("node.setConstraints", json!({"ids": [s(icon)], "horizontal": "max"}));
    t.run("variable.bind", json!({"ids": [s(body)], "path": "size.w", "variable": s(w)}));
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    let screen = t.run("frame.create", json!({"parent": page, "x": 0, "y": 300, "w": 800, "h": 400}))[0];
    let ci = t.run("instance.create", json!({"component": s(card), "parent": s(screen), "x": 10, "y": 10}))[0];
    t.run("node.setMode", json!({"ids": [s(screen)], "collection": s(col), "mode": s(modes[1].mode_id)}));
    assert_eq!(t.doc.get(t.layer_of(ci, &[body])).unwrap().size.w, 360.0);
    let x = |t: &T, id: NodeId| t.doc.get(id).unwrap().transform.e;
    assert_eq!(x(&t, t.layer_of(ci, &[icon])), x(&t, icon) + 60.0, "the icon stays right-pinned");
}
