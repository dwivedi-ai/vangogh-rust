//! `component.reorderProperties`: variant properties reorder among themselves by rewriting the
//! variants' names; the others by `propertyOrder` (ids, so renames keep the place); a variant
//! property can't go below the others. `T::run` checks undo/redo.

use super::T;
use serde_json::json;
use vangogh_schema::NodeId;

fn s(id: NodeId) -> String {
    id.to_string()
}

fn main(t: &mut T, name: &str, x: f64) -> NodeId {
    let page = s(t.page());
    let f = t.run("frame.create", json!({"parent": page, "x": x, "y": 0, "w": 80, "h": 40, "name": name}))[0];
    t.run("component.create", json!({"ids": [s(f)]}))[0]
}

fn keys(t: &T, id: NodeId) -> Vec<String> {
    t.doc.get(id).unwrap().component.as_ref().unwrap().component_property_definitions.keys().cloned().collect()
}

fn key(t: &T, id: NodeId, name: &str) -> String {
    keys(t, id).into_iter().find(|k| k.starts_with(&format!("{name}#"))).unwrap()
}

fn order(t: &T, id: NodeId) -> Vec<String> {
    t.doc.get(id).unwrap().component.as_ref().unwrap().property_order.clone()
}

#[test]
fn variant_properties_reorder_by_renaming_the_variants() {
    let mut t = T::new();
    let a = main(&mut t, "Size=Sm, State=On", 0.0);
    let b = main(&mut t, "Size=Lg, State=Off", 100.0);
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(a), s(b)]}))[0];
    t.run("component.addProperty", json!({"id": s(set), "name": "Label", "type": "text", "defaultValue": "Go"}));
    let label = key(&t, set, "Label");

    t.run("component.reorderProperties", json!({"id": s(set), "keys": ["State", "Size", label]}));
    assert_eq!(t.doc.get(a).unwrap().name, "State=On, Size=Sm");
    assert_eq!(t.doc.get(b).unwrap().name, "State=Off, Size=Lg");
    // A variant (not its set) names the same properties.
    t.run("component.reorderProperties", json!({"id": s(a), "keys": ["Size", "State", label]}));
    assert_eq!(t.doc.get(a).unwrap().name, "Size=Sm, State=On");

    assert_eq!(
        t.err("component.reorderProperties", json!({"id": s(set), "keys": ["Size", label, "State"]})),
        "invalid_args"
    );
    assert_eq!(t.err("component.reorderProperties", json!({"id": s(set), "keys": ["Size", "State"]})), "invalid_args");
    assert_eq!(
        t.err("component.reorderProperties", json!({"id": s(set), "keys": ["Size", "Size", label]})),
        "invalid_args"
    );
    assert_eq!(t.err("component.reorderProperties", json!({"id": s(set), "keys": ["Size", "State", label]})), "no_op");
}

#[test]
fn other_properties_keep_their_place_through_renames() {
    let mut t = T::new();
    let m = main(&mut t, "Chip", 0.0);
    for (name, ty, v) in
        [("Label", "text", json!("Hi")), ("Icon", "boolean", json!(true)), ("Count", "text", json!("1"))]
    {
        t.run("component.addProperty", json!({"id": s(m), "name": name, "type": ty, "defaultValue": v}));
    }
    let (label, icon, count) = (key(&t, m, "Label"), key(&t, m, "Icon"), key(&t, m, "Count"));
    let id = |k: &str| k.split_once('#').unwrap().1.to_string();
    // Creation order is the panel order until someone moves one.
    assert_eq!(t.err("component.reorderProperties", json!({"id": s(m), "keys": [label, icon, count]})), "no_op");
    t.run("component.reorderProperties", json!({"id": s(m), "keys": [count, label, icon]}));
    assert_eq!(order(&t, m), [id(&count), id(&label), id(&icon)]);
    // A renamed property keeps its place (the order holds ids).
    t.run("component.editProperty", json!({"id": s(m), "key": label, "name": "Text"}));
    let text = key(&t, m, "Text");
    assert_eq!(t.err("component.reorderProperties", json!({"id": s(m), "keys": [count, text, icon]})), "no_op");
    // A deleted property's id is dropped by the next reorder.
    t.run("component.removeProperty", json!({"id": s(m), "key": count}));
    t.run("component.reorderProperties", json!({"id": s(m), "keys": [icon, text]}));
    assert_eq!(order(&t, m), [id(&icon), id(&text)]);
    let f = t.run("frame.create", json!({"x": 0, "y": 200, "w": 10, "h": 10}))[0];
    assert_eq!(t.err("component.reorderProperties", json!({"id": s(f), "keys": []})), "invalid_args");
}
