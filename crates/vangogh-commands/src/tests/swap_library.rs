//! Swap library, second review (5.X): variants match by their property values in any order (#6);
//! what swapped instances carry over refers to the new library (#2); instance-swap values,
//! defaults, preferred values and nested swaps follow too (#5). Each test failed before its fix.

use super::T;
use serde_json::{Value, json};
use vangogh_schema::{ComponentPropertyValue, NodeId};

fn s(id: NodeId) -> String {
    id.to_string()
}

/// A library: a Button set (two variants named `lg` / `sm`), Heart and Star icons, a fill style
/// "Ink" and a Theme collection (`modes`: its extra modes, in order) with a colour "bg" — all in `ink`.
struct Lib {
    t: T,
    lg: NodeId,
    lg_bg: NodeId,
    lg_label: NodeId,
    sm: NodeId,
    set: NodeId,
    heart: NodeId,
    star: NodeId,
    style: NodeId,
    col: NodeId,
    var: NodeId,
}

fn lib(ink: &str, lg: &str, sm: &str, modes: &[&str]) -> Lib {
    let mut t = T::new();
    let (lg, lg_bg, lg_label) = t.main_at(lg, 0.0, ink);
    let (sm, ..) = t.main_at(sm, 200.0, ink);
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(lg), s(sm)], "name": "Button"}))[0];
    let heart = t.main_at("Heart", 400.0, ink).0;
    let star = t.main_at("Star", 600.0, ink).0;
    let paints = json!([{"type": "solid", "color": vangogh_schema::Color::from_hex(ink).unwrap()}]);
    let style = t.run("style.create", json!({"type": "fill", "name": "Ink", "paints": paints}))[0];
    let col = t.run("variable.createCollection", json!({"name": "Theme"}))[0];
    for m in modes {
        t.run("variable.addMode", json!({"collection": s(col), "name": m}));
    }
    let var = t.run("variable.create", json!({"collection": s(col), "name": "bg", "type": "color", "value": ink}))[0];
    Lib { t, lg, lg_bg, lg_label, sm, set, heart, star, style, col, var }
}

impl Lib {
    /// Everything it publishes, as the server hands it on.
    fn definitions(&self) -> Vec<vangogh_schema::Node> {
        self.t.doc.definitions_of(&[self.set, self.heart, self.star, self.style, self.var])
    }

    fn mode(&self, name: &str) -> vangogh_schema::ModeId {
        let c = self.t.doc.get(self.col).unwrap().variable_collection.clone().unwrap();
        c.modes.iter().find(|m| m.name == name).unwrap().mode_id
    }
}

/// An app with library A imported (file "A").
fn app(a: &Lib) -> T {
    let mut app = T::new();
    app.run("library.import", json!({"file": "A", "version": "1", "definitions": a.definitions()}));
    app
}

fn swap_args(b: &Lib) -> Value {
    json!({"from": "A", "name": "B", "to": {"file": "B", "version": "1", "definitions": b.definitions()}})
}

fn ida(id: NodeId) -> NodeId {
    vangogh_doc::library_id("A", id)
}

fn idb(id: NodeId) -> NodeId {
    vangogh_doc::library_id("B", id)
}

/// #6: "Size=Lg, State=On" is "State=On, Size=Lg" — the same variant, whatever the order.
#[test]
fn variants_match_by_their_values_in_any_order() {
    let a = lib("#FF0000", "Size=Lg, State=On", "Size=Sm, State=On", &[]);
    let b = lib("#0000FF", "State=On, Size=Lg", "State=On,Size=Sm", &[]);
    let mut app = app(&a);
    let i = app.run("instance.create", json!({"component": s(ida(a.lg)), "x": 0, "y": 0}))[0];
    let plan = crate::library_swap::swap_plan(&app.doc, "A", &b.definitions());
    assert!(plan.iter().all(|p| p.to.is_some()), "{plan:?}");
    app.run("library.swap", swap_args(&b));
    assert_eq!(app.doc.main_component(i), Some(idb(b.lg)));
    let _ = (a.sm, b.sm);
}

/// #2: overrides a swapped instance carries — a style, a bound variable, a mode — point at the
/// new library's matches, not the old one's.
#[test]
fn what_a_swapped_instance_carries_refers_to_the_new_library() {
    let a = lib("#FF0000", "Size=Lg", "Size=Sm", &["Dark"]);
    // B's Dark is another mode id (it comes after Sepia).
    let b = lib("#0000FF", "Size=Lg", "Size=Sm", &["Sepia", "Dark"]);
    let mut app = app(&a);
    let i = app.run("instance.create", json!({"component": s(ida(a.lg)), "x": 0, "y": 0}))[0];
    let bg = app.layer_of(i, &[ida(a.lg_bg)]);
    let label = app.layer_of(i, &[ida(a.lg_label)]);
    app.run("style.apply", json!({"ids": [s(bg)], "style": s(ida(a.style))}));
    app.run("variable.bind", json!({"ids": [s(label)], "path": "fills.0.color", "variable": s(ida(a.var))}));
    app.run("node.setMode", json!({"ids": [s(bg)], "collection": s(ida(a.col)), "mode": s(a.mode("Dark"))}));
    app.run("library.swap", swap_args(&b));
    assert_eq!(app.doc.main_component(i), Some(idb(b.lg)));
    let bg = app.doc.get(app.layer_of(i, &[idb(b.lg_bg)])).unwrap().clone();
    assert_eq!(bg.styles.as_ref().unwrap().fill, Some(idb(b.style)), "the carried style is B's");
    assert_eq!(app.hex(bg.id), "#0000FF");
    let modes = bg.explicit_variable_modes.clone().unwrap();
    assert_eq!(modes.into_iter().collect::<Vec<_>>(), [(idb(b.col), b.mode("Dark"))], "B's Dark");
    let label = app.doc.get(app.layer_of(i, &[idb(b.lg_label)])).unwrap().clone();
    assert_eq!(label.bound_variables.unwrap()["fills.0.color"], idb(b.var), "the carried binding is B's");
}

/// The file already has the new library's collection at an older version: a layer in a mode that
/// copy doesn't have yet is Auto, as with a mode that has no namesake.
#[test]
fn a_mode_the_files_older_copy_lacks_is_auto() {
    let a = lib("#FF0000", "Size=Lg", "Size=Sm", &["Dark"]);
    let mut b = lib("#0000FF", "Size=Lg", "Size=Sm", &[]);
    let mut app = app(&a);
    app.run("library.import", json!({"file": "B", "version": "1", "definitions": b.definitions()}));
    b.t.run("variable.addMode", json!({"collection": s(b.col), "name": "Dark"}));
    let i = app.run("instance.create", json!({"component": s(ida(a.lg)), "x": 0, "y": 0}))[0];
    app.run("node.setMode", json!({"ids": [s(i)], "collection": s(ida(a.col)), "mode": s(a.mode("Dark"))}));
    app.run("library.swap", swap_args(&b));
    assert_eq!(app.doc.main_component(i), Some(idb(b.lg)));
    assert_eq!(app.doc.get(i).unwrap().explicit_variable_modes, None);
}

/// #5: every reference to an old main follows — an instance-swap property's default and
/// preferred values on a main of the file, a value set on an instance, a nested instance swapped
/// by an override — and what has no match stays, listed as "None found".
#[test]
fn instance_swap_values_defaults_and_nested_swaps_follow() {
    let a = lib("#FF0000", "Size=Lg", "Size=Sm", &[]);
    let b = lib("#0000FF", "Size=Lg", "Size=Sm", &[]);
    let mut app = app(&a);
    let page = s(app.page());
    let card =
        app.run("frame.create", json!({"parent": page, "x": 0, "y": 300, "w": 300, "h": 100, "name": "Card"}))[0];
    let icon = app.run("instance.create", json!({"component": s(ida(a.heart)), "parent": s(card), "x": 0, "y": 0}))[0];
    let badge =
        app.run("instance.create", json!({"component": s(ida(a.heart)), "parent": s(card), "x": 50, "y": 0}))[0];
    let card = app.run("component.create", json!({"ids": [s(card)]}))[0];
    let preferred = json!([{"type": "component", "key": s(ida(a.star))}]);
    app.run(
        "component.addProperty",
        json!({"id": s(card), "name": "Icon", "type": "instanceSwap", "defaultValue": s(ida(a.heart)), "preferredValues": preferred}),
    );
    let key = app.defs(card).into_keys().next().unwrap();
    app.run("component.bindProperty", json!({"layer": s(icon), "field": "mainComponent", "key": key}));
    // One Card shows Star by its property; another had its badge swapped to Star by hand.
    let valued = app.run("instance.create", json!({"component": s(card), "x": 400, "y": 300}))[0];
    app.run("instance.setProperties", json!({"id": s(valued), "properties": {"Icon": s(ida(a.star))}}));
    let swapped = app.run("instance.create", json!({"component": s(card), "x": 800, "y": 300}))[0];
    app.run("instance.swap", json!({"id": s(app.layer_of(swapped, &[badge])), "component": s(ida(a.star))}));
    let plain = app.run("instance.create", json!({"component": s(card), "x": 1200, "y": 300}))[0];

    app.run("library.swap", swap_args(&b));
    let def = app.defs(card)[&key].clone();
    assert_eq!(def.default_value, Some(ComponentPropertyValue::String(s(idb(b.heart)))), "the default");
    assert_eq!(def.preferred_values[0].key, s(idb(b.star)), "preferred values");
    let props = app.doc.get(valued).unwrap().instance.as_ref().unwrap().component_properties.clone();
    assert_eq!(props[&key], ComponentPropertyValue::String(s(idb(b.star))), "the value set on an instance");
    assert_eq!(app.doc.main_component(app.layer_of(valued, &[icon])), Some(idb(b.star)));
    assert_eq!(app.doc.main_component(app.layer_of(plain, &[icon])), Some(idb(b.heart)), "the main's own");
    assert_eq!(app.doc.main_component(app.layer_of(swapped, &[badge])), Some(idb(b.star)), "a nested swap");
    assert_eq!(app.doc.main_component(app.layer_of(plain, &[badge])), Some(idb(b.heart)));
}
