//! Variables (5.2): collections and modes, values and aliases, binding and the stored values,
//! modes on layers, raw edits unbinding, deleting what is in use. `T::run` checks every command
//! undoes and redoes exactly.

use super::T;
use serde_json::{Value, json};
use vangogh_schema::{Color, NodeId, Paint, VariableValue};

fn s(id: NodeId) -> String {
    id.to_string()
}

impl T {
    fn collection(&mut self, name: &str, modes: &[&str]) -> (NodeId, Vec<NodeId>) {
        let c = self.run("variable.createCollection", json!({"name": name, "modes": modes}))[0];
        let ids =
            self.doc.get(c).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect();
        (c, ids)
    }

    fn var(&mut self, col: NodeId, name: &str, t: &str, values: &[Value]) -> NodeId {
        let modes = self.modes(col);
        let by_mode: serde_json::Map<String, Value> =
            modes.iter().map(|m| m.to_string()).zip(values.iter().cloned()).collect();
        self.run("variable.create", json!({"collection": s(col), "name": name, "type": t, "values": by_mode}))[0]
    }

    fn modes(&self, col: NodeId) -> Vec<NodeId> {
        self.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect()
    }

    fn fill(&self, id: NodeId) -> String {
        match &self.doc.get(id).unwrap().fills[0] {
            Paint::Solid { color, .. } => color.to_hex(),
            p => panic!("{p:?}"),
        }
    }

    fn bound(&self, id: NodeId) -> Vec<(String, NodeId)> {
        self.doc.get(id).unwrap().bound_variables.clone().unwrap_or_default().into_iter().collect()
    }
}

#[test]
fn collections_and_modes_follow_figma() {
    let mut t = T::new();
    // Defaults: "Collection" with "Mode 1"; a second one is "Collection 2".
    let c = t.run("variable.createCollection", json!({}))[0];
    let c2 = t.run("variable.createCollection", json!({}))[0];
    assert_eq!(t.doc.get(c).unwrap().name, "Collection");
    assert_eq!(t.doc.get(c2).unwrap().name, "Collection 2");
    assert_eq!(t.doc.get(c).unwrap().variable_collection.as_ref().unwrap().modes[0].name, "Mode 1");
    assert!(t.doc.pages().len() == 1, "Definitions isn't a page");

    let v = t.var(c, "space/1", "float", &[json!(4)]);
    // A new mode copies the first column's values; Duplicate copies its own and sits after it.
    t.run("variable.addMode", json!({"collection": s(c), "name": "Compact"}));
    let modes = t.modes(c);
    assert_eq!(modes.len(), 2);
    let values = &t.doc.get(v).unwrap().variable.as_ref().unwrap().values_by_mode;
    assert_eq!(values[&modes[1]], VariableValue::Float(4.0));
    t.run("variable.setValue", json!({"id": s(v), "mode": s(modes[1]), "value": 2}));
    t.run("variable.addMode", json!({"collection": s(c), "copyFrom": s(modes[1])}));
    let modes = t.modes(c);
    let data = t.doc.get(c).unwrap().variable_collection.clone().unwrap();
    assert_eq!(data.modes[2].name, "Mode 2");
    assert_eq!(t.doc.get(v).unwrap().variable.as_ref().unwrap().values_by_mode[&modes[2]], VariableValue::Float(2.0));

    t.run("variable.renameMode", json!({"collection": s(c), "mode": s(modes[0]), "name": "Comfortable"}));
    assert_eq!(
        t.err("variable.renameMode", json!({"collection": s(c), "mode": s(modes[0]), "name": "Compact"})),
        "invalid_args"
    );
    // Set as default: it becomes the first column.
    t.run("variable.setDefaultMode", json!({"collection": s(c), "mode": s(modes[1])}));
    let data = t.doc.get(c).unwrap().variable_collection.clone().unwrap();
    assert_eq!((data.default_mode_id, data.modes[0].mode_id), (modes[1], modes[1]));
    assert_eq!(t.err("variable.setDefaultMode", json!({"collection": s(c), "mode": s(modes[1])})), "no_op");

    // A frame set to a mode goes back to Auto when the mode goes; the default moves on.
    let f = t.run("frame.create", json!({"x": 0, "y": 0, "w": 100, "h": 100}))[0];
    t.run("node.setMode", json!({"ids": [s(f)], "collection": s(c), "mode": s(modes[1])}));
    t.run("variable.removeMode", json!({"collection": s(c), "mode": s(modes[1])}));
    assert!(t.doc.get(f).unwrap().explicit_variable_modes.is_none());
    let data = t.doc.get(c).unwrap().variable_collection.clone().unwrap();
    assert_eq!(data.default_mode_id, data.modes[0].mode_id);
    assert_eq!(t.doc.get(v).unwrap().variable.as_ref().unwrap().values_by_mode.len(), 2);
    t.run("variable.removeMode", json!({"collection": s(c), "mode": s(data.modes[1].mode_id)}));
    assert_eq!(
        t.err("variable.removeMode", json!({"collection": s(c), "mode": s(data.modes[0].mode_id)})),
        "forbidden"
    );

    t.run("variable.renameCollection", json!({"id": s(c), "name": "Spacing"}));
    assert_eq!(t.doc.get(c).unwrap().name, "Spacing");
}

#[test]
fn the_first_variable_makes_its_collection() {
    let mut t = T::new();
    let v = t.run("variable.create", json!({"type": "color"}))[0];
    let n = t.doc.get(v).unwrap().clone();
    assert_eq!(n.name, "Color");
    let col = t.doc.get(n.parent.unwrap()).unwrap();
    assert_eq!(col.name, "Collection");
    let data = n.variable.as_ref().unwrap();
    assert_eq!(data.values_by_mode.values().next(), Some(&VariableValue::Color(Color::WHITE)));
    let v2 = t.run("variable.create", json!({"type": "color", "value": "#1473E6"}))[0];
    assert_eq!(t.doc.get(v2).unwrap().name, "Color 2");
    assert_eq!(t.doc.get(v2).unwrap().parent, n.parent, "the first collection");
    // Names: unique in the collection, no '.', '{', '}'.
    assert_eq!(t.err("variable.rename", json!({"id": s(v2), "name": "Color"})), "invalid_reference");
    assert_eq!(t.err("variable.rename", json!({"id": s(v2), "name": "a.b"})), "invalid_args");
    t.run("variable.rename", json!({"id": s(v2), "name": "color/brand"}));
    // Values: the type's literals and same-type aliases only.
    assert_eq!(t.err("variable.setValue", json!({"id": s(v2), "value": 3})), "invalid_args");
    assert_eq!(t.err("variable.setValue", json!({"id": s(v2), "value": "#GG0000"})), "invalid_args");
    let n = t.run("variable.create", json!({"type": "float", "value": 8}))[0];
    let alias = |id: NodeId| json!({"type": "variableAlias", "id": s(id)});
    assert_eq!(t.err("variable.setValue", json!({"id": s(v2), "value": alias(n)})), "invalid_args");
    assert_eq!(t.err("variable.setValue", json!({"id": s(v2), "value": alias(v2)})), "invalid_args");
    t.run("variable.setValue", json!({"id": s(v), "value": alias(v2)}));
    // A cycle is rejected by the store.
    assert_eq!(t.err("variable.setValue", json!({"id": s(v2), "value": alias(v)})), "invalid_reference");
    // Metadata.
    t.run("variable.setScopes", json!({"ids": [s(v)], "scopes": ["frameFill", "shapeFill"]}));
    assert_eq!(t.err("variable.setScopes", json!({"ids": [s(v)], "scopes": ["gap"]})), "invalid_args");
    assert_eq!(t.err("variable.setScopes", json!({"ids": [s(v)], "scopes": ["allFills", "textFill"]})), "invalid_args");
    t.run("variable.setCodeSyntax", json!({"id": s(v), "web": "var(--bg)", "ios": "Color.bg"}));
    t.run("variable.setCodeSyntax", json!({"id": s(v), "ios": ""}));
    let cs = t.doc.get(v).unwrap().variable.as_ref().unwrap().code_syntax.clone();
    assert_eq!((cs.web.as_deref(), cs.ios), (Some("var(--bg)"), None));
    t.run("variable.setDescription", json!({"id": s(v), "description": "Page background"}));
    t.run("variable.setHidden", json!({"ids": [s(v), s(t.doc.get(v).unwrap().parent.unwrap())], "hidden": true}));
    assert!(t.doc.get(v).unwrap().variable.as_ref().unwrap().hidden_from_publishing);
}

/// A theme may turn a relation around: Light's `fill` follows `subtle`, Stone's `subtle` follows
/// `fill`. No mode leads back to where it started.
#[test]
fn variables_may_follow_each_other_in_different_modes() {
    let mut t = T::new();
    let (c, m) = t.collection("Theme", &["Light", "Stone"]);
    let (light, stone) = (s(m[0]), s(m[1]));
    let alias = |id: NodeId| json!({"type": "variableAlias", "id": s(id)});
    let subtle = t.var(c, "surface/subtle", "color", &[json!("#F5F5F5"), json!("#F5F5F5")]);
    let fill = t.var(c, "fill/2", "color", &[alias(subtle), json!("#232323")]);
    t.run("variable.setValue", json!({"id": s(subtle), "mode": stone, "value": alias(fill)}));
    let rects = t.markup(r#"<Rect w=10 h=10 fill="{surface/subtle}"/><Rect w=10 h=10 fill="{fill/2}"/>"#);
    assert_eq!([t.fill(rects[0]), t.fill(rects[1])], ["#F5F5F5", "#F5F5F5"]);
    t.run("node.setMode", json!({"ids": [s(rects[0]), s(rects[1])], "collection": s(c), "mode": stone}));
    assert_eq!([t.fill(rects[0]), t.fill(rects[1])], ["#232323", "#232323"]);
    // Within one mode it is a loop, and the message says which mode.
    let e = t.error("variable.setValue", json!({"id": s(subtle), "mode": light, "value": alias(fill)}));
    assert!(e.message.contains(r#"in mode "Light" its aliases lead back to it"#), "{}", e.message);
    // Another collection's mode is chosen on its own, so any pair of modes may meet.
    let (other, _) = t.collection("Brand", &["A", "B"]);
    let brand = t.var(other, "accent", "color", &[json!("#FF0000"), alias(subtle)]);
    assert_eq!(
        t.err("variable.setValue", json!({"id": s(subtle), "mode": light, "value": alias(brand)})),
        "invalid_reference"
    );
}

/// Only whole text layers follow variables: both ways of asking for part of one say so.
#[test]
fn a_variable_on_part_of_a_text_is_refused_with_what_to_do() {
    let mut t = T::new();
    let (c, _) = t.collection("Theme", &["Light"]);
    let muted = t.var(c, "text/muted", "color", &[json!("#888888")]);
    let e = t.markup_err(r#"<Text><span color="{text/muted}">src/</span>main.rs</Text>"#);
    assert!(e.contains("can't follow the variable {text/muted}") && e.contains("its own <Text"), "{e}");
    let text = t.markup(r##"<Text><span color="#888888">src/</span>main.rs</Text>"##)[0];
    let path = "text.runs.0.style.fills.0.color";
    let e = t.error("variable.bind", json!({"ids": [s(text)], "path": path, "variable": s(muted)}));
    assert!(e.message.contains("part of a text can't follow a variable"), "{}", e.message);
}

#[test]
fn bound_values_follow_variables_modes_and_aliases() {
    let mut t = T::new();
    // Primitives ← Brand × Theme: Theme's bg aliases Brand's primary, which differs per brand.
    let (prim, _) = t.collection("Primitives", &["Value"]);
    let blue = t.var(prim, "blue/500", "color", &[json!("#1473E6")]);
    let green = t.var(prim, "green/500", "color", &[json!("#14AE5C")]);
    let (brand, bm) = t.collection("Brand", &["vanGogh", "Site"]);
    let primary = t.var(
        brand,
        "primary",
        "color",
        &[json!({"type": "variableAlias", "id": s(blue)}), json!({"type": "variableAlias", "id": s(green)})],
    );
    let (theme, tm) = t.collection("Theme", &["Light", "Dark"]);
    let bg =
        t.var(theme, "bg/action", "color", &[json!({"type": "variableAlias", "id": s(primary)}), json!("#FFFFFF")]);
    let radius = t.var(theme, "radius", "float", &[json!(4), json!(8)]);

    let page = t.page();
    let screen = t.run("frame.create", json!({"parent": s(page), "x": 0, "y": 0, "w": 300, "h": 300}))[0];
    let r = t.rect(screen, 10.0, 10.0, 50.0, 50.0);
    let other = t.rect(page, 400.0, 0.0, 50.0, 50.0);
    for id in [r, other] {
        t.run("variable.bind", json!({"ids": [s(id)], "path": "fills.0.color", "variable": s(bg)}));
        t.run("variable.bind", json!({"ids": [s(id)], "path": "cornerRadius", "variable": s(radius)}));
    }
    assert_eq!((t.fill(r), t.doc.get(r).unwrap().corner_radius), ("#1473E6".into(), 4.0));

    // A primitive's edit reaches the layers through two aliases.
    t.run("variable.setValue", json!({"id": s(blue), "value": "#0D99FF"}));
    assert_eq!(t.fill(r), "#0D99FF");
    // Brand Site on the page: every layer on it follows; Dark on the screen: only its layers.
    t.run("node.setMode", json!({"ids": [s(page)], "collection": s(brand), "mode": s(bm[1])}));
    assert_eq!((t.fill(r), t.fill(other)), ("#14AE5C".into(), "#14AE5C".into()));
    t.run("node.setMode", json!({"ids": [s(screen)], "collection": s(theme), "mode": s(tm[1])}));
    assert_eq!((t.fill(r), t.doc.get(r).unwrap().corner_radius), ("#FFFFFF".into(), 8.0));
    assert_eq!((t.fill(other), t.doc.get(other).unwrap().corner_radius), ("#14AE5C".into(), 4.0));
    // Moving a layer into the dark screen re-resolves it; Auto again goes back.
    t.run("node.move", json!({"ids": [s(other)], "parent": s(screen)}));
    assert_eq!(t.fill(other), "#FFFFFF");
    t.run("node.setMode", json!({"ids": [s(screen)], "collection": s(theme), "mode": null}));
    assert_eq!(t.fill(other), "#14AE5C");
    // Changing the default mode moves the Auto layers.
    t.run("variable.setDefaultMode", json!({"collection": s(theme), "mode": s(tm[1])}));
    assert_eq!(t.doc.get(r).unwrap().corner_radius, 8.0);
    t.doc.check_resolved().unwrap();
}

#[test]
fn binding_checks_type_scope_and_place() {
    let mut t = T::new();
    let gap = t.run("variable.create", json!({"name": "space/2", "type": "float", "value": 8, "scopes": ["gap"]}))[0];
    let color = t.run("variable.create", json!({"name": "bg", "type": "color", "value": "#FF0000"}))[0];
    let r = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    let f = t.run("frame.create", json!({"x": 100, "y": 0, "w": 100, "h": 100}))[0];
    let bind = |id: NodeId, path: &str, var: NodeId| json!({"ids": [s(id)], "path": path, "variable": s(var)});
    assert_eq!(t.err("variable.bind", bind(r, "cornerRadius", color)), "invalid_args");
    let e = t.error("variable.bind", bind(r, "cornerRadius", gap));
    assert!(e.message.contains("scopes"), "{}", e.message);
    assert_eq!(t.err("variable.bind", bind(r, "transform.e", gap)), "invalid_args");
    assert_eq!(t.err("variable.bind", bind(r, "fills.3.color", color)), "invalid_args");
    assert_eq!(t.err("variable.bind", bind(f, "autoLayout.gap", gap)), "invalid_args", "no auto layout yet");
    t.run("autoLayout.add", json!({"ids": [s(f)]}));
    t.run("variable.bind", bind(f, "autoLayout.gap", gap));
    assert_eq!(t.doc.get(f).unwrap().auto_layout.as_ref().unwrap().gap, 8.0);
    // Unscoped fields take any variable of their type; a boolean drives visibility.
    let on = t.run("variable.create", json!({"name": "flag", "type": "boolean", "value": false}))[0];
    t.run("variable.bind", bind(r, "visible", on));
    assert!(!t.doc.get(r).unwrap().visible);
    // A bound width is fixed: the hugging frame's width stops hugging.
    let w = t.run("variable.create", json!({"name": "w", "type": "float", "value": 240}))[0];
    t.run("autoLayout.set", json!({"ids": [s(f)], "mode": "horizontal"}));
    t.run("node.setLayout", json!({"ids": [s(f)], "sizingH": "hug"}));
    t.run("variable.bind", bind(f, "size.w", w));
    assert_eq!(t.doc.get(f).unwrap().size.w, 240.0);
    assert_eq!(t.doc.get(f).unwrap().layout.as_ref().unwrap().sizing_h, vangogh_schema::Sizing::Fixed);
    // Text: content and font size.
    let txt = t.run("text.create", json!({"x": 0, "y": 300, "characters": "Hi"}))[0];
    let label = t.run("variable.create", json!({"name": "label", "type": "string", "value": "Save changes"}))[0];
    let size = t.run("variable.create", json!({"name": "type/body", "type": "float", "value": 17}))[0];
    t.run("variable.bind", bind(txt, "text.characters", label));
    t.run("variable.bind", bind(txt, "text.fontSize", size));
    let text = t.doc.get(txt).unwrap().text.clone().unwrap();
    assert_eq!((text.characters.as_str(), text.font_size), ("Save changes", 17.0));
    assert!(t.doc.get(txt).unwrap().size.w > 50.0, "auto width grew with the bound text");
    t.doc.check_resolved().unwrap();
}

#[test]
fn raw_edits_unbind_and_paint_edits_carry_bindings() {
    let mut t = T::new();
    let bg = t.run("variable.create", json!({"name": "bg", "type": "color", "value": "#FF0000"}))[0];
    let radius = t.run("variable.create", json!({"name": "radius", "type": "float", "value": 6}))[0];
    let r = t.rect(t.page(), 0.0, 0.0, 40.0, 40.0);
    t.run("variable.bind", json!({"ids": [s(r)], "path": "fills.0.color", "variable": s(bg)}));
    t.run("variable.bind", json!({"ids": [s(r)], "path": "cornerRadius", "variable": s(radius)}));
    // Typing a radius detaches it (one step) and keeps the fill's binding.
    t.run("node.setCornerRadius", json!({"ids": [s(r)], "radius": 12}));
    assert_eq!(t.bound(r), vec![("fills.0.color".into(), bg)]);
    assert_eq!(t.doc.get(r).unwrap().corner_radius, 12.0);
    // A paint added below moves the binding with its paint; the variable still drives it.
    let red = json!({"type": "solid", "color": {"r": 1, "g": 0, "b": 0, "a": 1}});
    let grey = json!({"type": "solid", "color": {"r": 0.5, "g": 0.5, "b": 0.5, "a": 1}});
    t.run("node.setPaints", json!({"ids": [s(r)], "list": "fills", "paints": [grey, red]}));
    assert_eq!(t.bound(r), vec![("fills.1.color".into(), bg)]);
    t.run("variable.setValue", json!({"id": s(bg), "value": "#00FF00"}));
    assert!(matches!(t.doc.get(r).unwrap().fills[1], Paint::Solid { color, .. } if color.to_hex() == "#00FF00"));
    // Hiding the bound paint keeps the binding; replacing its colour detaches it.
    let green = json!({"type": "solid", "color": {"r": 0, "g": 1, "b": 0, "a": 1}, "visible": false});
    t.run("node.setPaints", json!({"ids": [s(r)], "list": "fills", "paints": [grey, green]}));
    assert_eq!(t.bound(r), vec![("fills.1.color".into(), bg)]);
    t.run("node.setFill", json!({"ids": [s(r)], "color": "#123456"}));
    assert!(t.bound(r).is_empty());
    assert!(t.doc.get(r).unwrap().bound_variables.is_none());
    // An edit that writes the same value (paste properties of itself) keeps it.
    t.run("variable.bind", json!({"ids": [s(r)], "path": "cornerRadius", "variable": s(radius)}));
    t.run("node.applyStyle", json!({"ids": [s(r)], "cornerRadius": 6, "opacity": 0.5}));
    assert_eq!(t.bound(r), vec![("cornerRadius".into(), radius)]);
    t.run("variable.unbind", json!({"ids": [s(r)]}));
    assert!(t.bound(r).is_empty());
    assert_eq!(t.doc.get(r).unwrap().corner_radius, 6.0, "detaching keeps the value");
}

#[test]
fn deleting_variables_keeps_values() {
    let mut t = T::new();
    let (theme, tm) = t.collection("Theme", &["Light", "Dark"]);
    let blue = t.var(theme, "blue", "color", &[json!("#1473E6"), json!("#0D99FF")]);
    let (sem, _) = t.collection("Semantic", &["Value"]);
    let action = t.var(sem, "action", "color", &[json!({"type": "variableAlias", "id": s(blue)})]);
    let r = t.rect(t.page(), 0.0, 0.0, 40.0, 40.0);
    t.run("variable.bind", json!({"ids": [s(r)], "path": "fills.0.color", "variable": s(blue)}));
    let f = t.run("frame.create", json!({"x": 100, "y": 0, "w": 100, "h": 100}))[0];
    t.run("node.setMode", json!({"ids": [s(f)], "collection": s(theme), "mode": s(tm[1])}));
    t.run("node.move", json!({"ids": [s(r)], "parent": s(f)}));
    assert_eq!(t.fill(r), "#0D99FF");
    t.run("variable.delete", json!({"ids": [s(blue)]}));
    assert!(t.bound(r).is_empty());
    assert_eq!(t.fill(r), "#0D99FF", "the layer keeps its value");
    // The alias became the value it had (its target's default mode: another collection).
    let v = t.doc.get(action).unwrap().variable.clone().unwrap();
    assert_eq!(v.values_by_mode.values().next(), Some(&VariableValue::Color(Color::from_hex("#1473E6").unwrap())));
    // Deleting a collection: its variables, mode choices for it.
    t.run("variable.deleteCollection", json!({"id": s(theme)}));
    assert!(t.doc.get(f).unwrap().explicit_variable_modes.is_none());
    assert!(t.doc.get(theme).is_none());
}

/// Organize moving a card to a dark frame and, in the same step, a row out of that card: the row's layers take the
/// dark values too, though the row is no longer below the card when values resolve.
#[test]
fn organizing_across_modes_reaches_what_leaves_a_moved_layer() {
    let mut t = T::new();
    let (c, modes) = t.collection("Theme", &["Light", "Dark"]);
    let bg = t.var(c, "bg", "color", &[json!("#FFFFFF"), json!("#111111")]);
    let page = s(t.page());
    let frame = |t: &mut T, parent: &str, name: &str| {
        s(t.run("frame.create", json!({"parent": parent, "x": 0, "y": 0, "w": 100, "h": 100, "name": name}))[0])
    };
    let dark = frame(&mut t, &page, "Dark");
    let header = frame(&mut t, &dark, "Header");
    let card = frame(&mut t, &page, "Card");
    let row = frame(&mut t, &card, "Row");
    let r = t.rect(row.parse().unwrap(), 0.0, 0.0, 10.0, 10.0);
    t.run("node.setMode", json!({"ids": [dark], "collection": s(c), "mode": s(modes[1])}));
    t.run("variable.bind", json!({"ids": [s(r)], "path": "fills.0.color", "variable": s(bg)}));
    assert_eq!(t.fill(r), "#FFFFFF");
    t.run(
        "node.organize",
        json!({"groups": [
            {"from": page, "ids": [card], "parent": dark},
            {"from": card, "ids": [row], "parent": header},
        ]}),
    );
    assert_eq!(t.fill(r), "#111111");
    t.doc.check_resolved().unwrap();
}

#[test]
fn pasting_keeps_this_files_bindings_only() {
    let mut t = T::new();
    let bg = t.run("variable.create", json!({"name": "bg", "type": "color", "value": "#FF0000"}))[0];
    let r = t.rect(t.page(), 0.0, 0.0, 40.0, 40.0);
    t.run("variable.bind", json!({"ids": [s(r)], "path": "fills.0.color", "variable": s(bg)}));
    let copy = t.run("node.duplicate", json!({"ids": [s(r)]}))[0];
    assert_eq!(t.bound(copy), vec![("fills.0.color".into(), bg)]);
    // From another file: the binding names a variable this one doesn't have.
    let mut foreign = t.doc.get(r).unwrap().clone();
    foreign.bound_variables = Some([("fills.0.color".to_string(), NodeId::new(77, 1))].into());
    foreign.explicit_variable_modes = Some([(NodeId::new(77, 2), NodeId::new(77, 3))].into());
    let pasted = t.run("node.paste", json!({"nodes": [foreign], "parent": s(t.page()), "dx": 0, "dy": 50}))[0];
    let n = t.doc.get(pasted).unwrap();
    assert!(n.bound_variables.is_none() && n.explicit_variable_modes.is_none());
    assert_eq!(t.fill(pasted), "#FF0000", "the value stays");
}
