//! Styles (5.3): create from a layer or from values, apply, edit (users follow in the same step),
//! detach (values and variables stay), raw edits detaching, styles using variables in the user's
//! modes, delete, order. `T::run` checks every command undoes and redoes exactly.

use super::T;
use serde_json::json;
use vangogh_schema::{NodeId, Paint};

fn s(id: NodeId) -> String {
    id.to_string()
}

impl T {
    fn fill_hex(&self, id: NodeId) -> String {
        match &self.doc.get(id).unwrap().fills[0] {
            Paint::Solid { color, .. } => color.to_hex(),
            p => panic!("{p:?}"),
        }
    }

    fn linked(&self, id: NodeId) -> vangogh_schema::StyleRefs {
        self.doc.get(id).unwrap().styles.as_deref().cloned().unwrap_or_default()
    }
}

#[test]
fn fill_styles_link_follow_and_detach() {
    let mut t = T::new();
    let a = t.rect(t.page(), 0.0, 0.0, 40.0, 40.0);
    let b = t.rect(t.page(), 50.0, 0.0, 40.0, 40.0);
    t.run("node.setFill", json!({"ids": [s(a)], "color": "#1473E6"}));
    // From a layer: it becomes linked.
    let brand = t.run("style.create", json!({"type": "fill", "name": "Brand/Primary", "from": s(a)}))[0];
    assert_eq!(t.linked(a).fill, Some(brand));
    assert_eq!(t.doc.get(brand).unwrap().parent, t.doc.definitions());
    t.run("style.apply", json!({"ids": [s(b)], "style": s(brand)}));
    assert_eq!(t.fill_hex(b), "#1473E6");
    // Strokes take fill styles too.
    t.run("style.apply", json!({"ids": [s(b)], "style": s(brand), "slot": "stroke"}));
    assert_eq!(t.linked(b).stroke, Some(brand));
    // Editing the style reaches every user in one step.
    let red = json!([{"type": "solid", "color": {"r": 1, "g": 0, "b": 0, "a": 1}}]);
    t.run("style.update", json!({"id": s(brand), "paints": red, "description": "Primary actions"}));
    assert_eq!((t.fill_hex(a), t.fill_hex(b)), ("#FF0000".into(), "#FF0000".into()));
    assert!(matches!(&t.doc.get(b).unwrap().strokes[0], Paint::Solid { color, .. } if color.to_hex() == "#FF0000"));
    assert_eq!(t.err("style.update", json!({"id": s(brand), "effects": []})), "invalid_args");
    // Typing a colour detaches the fill link only (Figma, research § 6 / U16).
    t.run("node.setPaints", json!({"ids": [s(b)], "list": "fills", "paints": [{"type": "solid", "color": {"r": 0, "g": 0, "b": 1, "a": 1}}]}));
    assert_eq!((t.linked(b).fill, t.linked(b).stroke), (None, Some(brand)));
    // Detach keeps the values exactly.
    t.run("style.detach", json!({"ids": [s(a)]}));
    assert!(t.doc.get(a).unwrap().styles.is_none());
    assert_eq!(t.fill_hex(a), "#FF0000");
    // Delete: users keep their values, detached.
    t.run("style.delete", json!({"ids": [s(brand)]}));
    assert!(t.doc.get(b).unwrap().styles.is_none());
    assert!(matches!(&t.doc.get(b).unwrap().strokes[0], Paint::Solid { color, .. } if color.to_hex() == "#FF0000"));
    t.doc.check_resolved().unwrap();
}

#[test]
fn text_styles_set_the_base_style() {
    let mut t = T::new();
    let a = t.run("text.create", json!({"x": 0, "y": 0, "characters": "Title", "fontSize": 32, "fontWeight": 600}))[0];
    let b = t.run("text.create", json!({"x": 0, "y": 100, "characters": "Other words", "fontSize": 12}))[0];
    let h1 = t.run("style.create", json!({"type": "text", "name": "Heading/H1", "from": s(a)}))[0];
    t.run("style.apply", json!({"ids": [s(b)], "style": s(h1)}));
    let tb = t.doc.get(b).unwrap().text.clone().unwrap();
    assert_eq!((tb.font_size, tb.font_weight, tb.characters.as_str()), (32.0, 600, "Other words"));
    // The style's edit reaches both; changing the words keeps the link, changing the size doesn't.
    let mut ts = t.doc.get(h1).unwrap().style.as_ref().unwrap().text.clone().unwrap();
    ts.font_size = 40.0;
    t.run("style.update", json!({"id": s(h1), "text": ts}));
    assert_eq!(t.doc.get(a).unwrap().text.as_ref().unwrap().font_size, 40.0);
    assert_eq!(t.doc.get(b).unwrap().text.as_ref().unwrap().font_size, 40.0);
    t.run("text.setContent", json!({"id": s(b), "characters": "Changed words"}));
    assert_eq!(t.linked(b).text, Some(h1));
    t.run("text.setStyle", json!({"ids": [s(b)], "fontSize": 20}));
    assert_eq!(t.linked(b).text, None);
    // Text styles only go on text; grid styles only on frames.
    let r = t.rect(t.page(), 0.0, 200.0, 10.0, 10.0);
    assert_eq!(t.err("style.apply", json!({"ids": [s(r)], "style": s(h1)})), "invalid_args");
    let grid = t.run(
        "style.create",
        json!({"type": "grid", "name": "Grid/12", "layoutGrids": [
        {"pattern": "columns", "count": 12, "gutter": 16, "margin": 24, "color": {"r": 1, "g": 0, "b": 0, "a": 0.1}}]}),
    )[0];
    assert_eq!(t.err("style.apply", json!({"ids": [s(r)], "style": s(grid)})), "invalid_args");
    let f = t.run("frame.create", json!({"x": 300, "y": 0, "w": 400, "h": 400}))[0];
    t.run("style.apply", json!({"ids": [s(f)], "style": s(grid)}));
    assert_eq!(t.doc.get(f).unwrap().layout_grids.as_ref().unwrap()[0].count, Some(12));
    let shadow = t.run(
        "style.create",
        json!({"type": "effect", "name": "Elevation/1", "effects": [
        {"type": "dropShadow", "color": {"r": 0, "g": 0, "b": 0, "a": 0.2}, "x": 0, "y": 2, "blur": 8}]}),
    )[0];
    t.run("style.apply", json!({"ids": [s(r), s(f)], "style": s(shadow)}));
    assert_eq!(t.doc.get(r).unwrap().effects.as_ref().unwrap().len(), 1);
    t.doc.check_resolved().unwrap();
}

#[test]
fn styles_use_variables_in_each_layers_modes() {
    let mut t = T::new();
    let brand = t.run("variable.createCollection", json!({"name": "Brand", "modes": ["vanGogh", "Site"]}))[0];
    let modes: Vec<String> = t
        .doc
        .get(brand)
        .unwrap()
        .variable_collection
        .as_ref()
        .unwrap()
        .modes
        .iter()
        .map(|m| m.mode_id.to_string())
        .collect();
    let size = t.run(
        "variable.create",
        json!({"collection": s(brand), "name": "type/body/size", "type": "float",
        "values": {&modes[0]: 16, &modes[1]: 17}}),
    )[0];
    let ink = t.run(
        "variable.create",
        json!({"collection": s(brand), "name": "ink", "type": "color",
        "values": {&modes[0]: "#111111", &modes[1]: "#222222"}}),
    )[0];
    // A text bound to the size and a fill bound to ink; styles made from them take the variables.
    let a = t.run("text.create", json!({"x": 0, "y": 0, "characters": "Body"}))[0];
    t.run("variable.bind", json!({"ids": [s(a)], "path": "text.fontSize", "variable": s(size)}));
    t.run("variable.bind", json!({"ids": [s(a)], "path": "fills.0.color", "variable": s(ink)}));
    let body = t.run("style.create", json!({"type": "text", "name": "Body", "from": s(a)}))[0];
    let ink_style = t.run("style.create", json!({"type": "fill", "name": "Ink", "from": s(a)}))[0];
    let style_vars = |t: &T, id: NodeId| t.doc.get(id).unwrap().bound_variables.clone().unwrap_or_default();
    assert_eq!(style_vars(&t, body).get("style.text.fontSize"), Some(&size));
    assert_eq!(style_vars(&t, ink_style).get("style.paints.0.color"), Some(&ink));
    assert!(t.doc.get(a).unwrap().bound_variables.is_none(), "the variables moved onto the styles");
    // A layer in a Site frame takes Site values through the styles.
    let site = t.run("frame.create", json!({"x": 300, "y": 0, "w": 300, "h": 300}))[0];
    t.run("node.setMode", json!({"ids": [s(site)], "collection": s(brand), "mode": &modes[1]}));
    let b = t.run("text.create", json!({"parent": s(site), "x": 0, "y": 0, "characters": "Site body"}))[0];
    t.run("style.apply", json!({"ids": [s(b)], "style": s(body)}));
    t.run("style.apply", json!({"ids": [s(b)], "style": s(ink_style)}));
    assert_eq!(t.doc.get(b).unwrap().text.as_ref().unwrap().font_size, 17.0);
    assert_eq!(t.fill_hex(b), "#222222");
    assert_eq!(t.doc.get(a).unwrap().text.as_ref().unwrap().font_size, 16.0);
    // The variable's edit flows through the style to its users.
    t.run("variable.setValue", json!({"id": s(size), "mode": &modes[1], "value": 18}));
    assert_eq!(t.doc.get(b).unwrap().text.as_ref().unwrap().font_size, 18.0);
    // Detaching keeps the variables on the layer; binding a variable to a styled fill detaches it.
    t.run("style.detach", json!({"ids": [s(b)], "slots": ["text"]}));
    assert_eq!(t.doc.get(b).unwrap().bound_variables.as_ref().unwrap().get("text.fontSize"), Some(&size));
    let other = t
        .run("variable.create", json!({"collection": s(brand), "name": "accent", "type": "color", "value": "#FF0000"}))
        [0];
    t.run("variable.bind", json!({"ids": [s(b)], "path": "fills.0.color", "variable": s(other)}));
    assert_eq!(t.linked(b).fill, None);
    assert_eq!(t.fill_hex(b), "#FF0000");
    t.doc.check_resolved().unwrap();
}

#[test]
fn styles_are_ordered_within_their_type_and_paste_keeps_local_links() {
    let mut t = T::new();
    let paint = |hex: &str| json!([{"type": "solid", "color": vangogh_schema::Color::from_hex(hex).unwrap()}]);
    let a = t.run("style.create", json!({"type": "fill", "name": "A", "paints": paint("#FF0000")}))[0];
    let h = t.run(
        "style.create",
        json!({"type": "text", "name": "H", "text": {"fontFamily": "Inter", "fontWeight": 400, "fontSize": 14}}),
    )[0];
    let b = t.run("style.create", json!({"type": "fill", "name": "B", "paints": paint("#00FF00")}))[0];
    let c = t.run("style.create", json!({"type": "fill", "name": "C", "paints": paint("#0000FF")}))[0];
    let fills = |t: &T| -> Vec<NodeId> {
        let defs = t.doc.definitions().unwrap();
        t.doc
            .children(defs)
            .iter()
            .copied()
            .filter(|id| {
                t.doc.get(*id).unwrap().style.as_ref().is_some_and(|s| s.style_type == vangogh_schema::StyleType::Fill)
            })
            .collect()
    };
    t.run("style.reorder", json!({"id": s(c), "position": 0}));
    assert_eq!(fills(&t), vec![c, a, b]);
    t.run("style.reorder", json!({"id": s(c), "position": 2}));
    assert_eq!(fills(&t), vec![a, b, c]);
    assert_eq!(t.err("style.reorder", json!({"id": s(c), "position": 9})), "no_op");
    t.run("style.rename", json!({"id": s(h), "name": "Heading/Small"}));
    // Pasting keeps links to this file's styles and drops others.
    let r = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    t.run("style.apply", json!({"ids": [s(r)], "style": s(a)}));
    let mut foreign = t.doc.get(r).unwrap().clone();
    let pasted = t.run("node.paste", json!({"nodes": [foreign.clone()], "parent": s(t.page()), "dx": 0, "dy": 20}))[0];
    assert_eq!(t.linked(pasted).fill, Some(a));
    foreign.styles.as_mut().unwrap().fill = Some(NodeId::new(88, 1));
    let pasted = t.run("node.paste", json!({"nodes": [foreign], "parent": s(t.page()), "dx": 0, "dy": 40}))[0];
    assert!(t.doc.get(pasted).unwrap().styles.is_none());
    assert_eq!(t.fill_hex(pasted), "#FF0000");
}
