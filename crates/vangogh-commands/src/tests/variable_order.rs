//! `variable.reorderModes` and `variable.reorder`: the left-most mode is the default (Auto layers
//! follow it); variables keep their values and bindings when they move. `T::run` checks undo/redo.

use super::T;
use serde_json::json;
use vangogh_schema::{NodeId, Paint};

fn s(id: NodeId) -> String {
    id.to_string()
}

fn modes(t: &T, col: NodeId) -> Vec<NodeId> {
    t.doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect()
}

fn names(t: &T, col: NodeId) -> Vec<String> {
    t.doc.children(col).iter().map(|v| t.doc.get(*v).unwrap().name.clone()).collect()
}

fn fill(t: &T, id: NodeId) -> String {
    match &t.doc.get(id).unwrap().fills[0] {
        Paint::Solid { color, .. } => color.to_hex(),
        p => panic!("{p:?}"),
    }
}

#[test]
fn reordering_modes_moves_the_default_with_the_first_column() {
    let mut t = T::new();
    let c = t.run("variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark", "Dim"]}))[0];
    let [light, dark, dim] = modes(&t, c)[..] else { panic!() };
    let v = t.run(
        "variable.create",
        json!({"collection": s(c), "name": "bg", "type": "color",
               "values": {s(light): "#FFFFFF", s(dark): "#000000", s(dim): "#333333"}}),
    )[0];
    let f = t.run("frame.create", json!({"x": 0, "y": 0, "w": 10, "h": 10, "fill": "#808080"}))[0];
    t.run("variable.bind", json!({"ids": [s(f)], "path": "fills.0.color", "variable": s(v)}));
    assert_eq!(fill(&t, f), "#FFFFFF");

    // Moving a column that isn't first keeps the default.
    t.run("variable.reorderModes", json!({"collection": s(c), "modes": [s(light), s(dim), s(dark)]}));
    assert_eq!(modes(&t, c), [light, dim, dark]);
    assert_eq!(t.doc.get(c).unwrap().variable_collection.as_ref().unwrap().default_mode_id, light);
    assert_eq!(fill(&t, f), "#FFFFFF");

    // A new first column is the default; the Auto frame follows it in the same step.
    t.run("variable.reorderModes", json!({"collection": s(c), "modes": [s(dark), s(light), s(dim)]}));
    assert_eq!(t.doc.get(c).unwrap().variable_collection.as_ref().unwrap().default_mode_id, dark);
    assert_eq!(fill(&t, f), "#000000");

    // Same order = nothing to do; a list that isn't a permutation is refused.
    assert_eq!(
        t.err("variable.reorderModes", json!({"collection": s(c), "modes": [s(dark), s(light), s(dim)]})),
        "no_op"
    );
    for bad in [json!([s(dark), s(light)]), json!([s(dark), s(dark), s(dim)]), json!([s(dark), s(light), s(f)])] {
        assert_eq!(t.err("variable.reorderModes", json!({"collection": s(c), "modes": bad})), "invalid_args");
    }
    assert_eq!(t.err("variable.reorderModes", json!({"collection": s(f), "modes": []})), "invalid_args");
}

#[test]
fn reordering_variables_keeps_their_values_and_bindings() {
    let mut t = T::new();
    let c = t.run("variable.createCollection", json!({"name": "Space"}))[0];
    let mk = |t: &mut T, name: &str, n: f64| {
        t.run("variable.create", json!({"collection": s(c), "name": name, "type": "float", "value": n}))[0]
    };
    let a = mk(&mut t, "a", 1.0);
    let b = mk(&mut t, "b", 2.0);
    let d = mk(&mut t, "d", 4.0);
    let f = t.run("frame.create", json!({"x": 0, "y": 0, "w": 10, "h": 10}))[0];
    t.run("variable.bind", json!({"ids": [s(f)], "path": "cornerRadius", "variable": s(d)}));

    t.run("variable.reorder", json!({"id": s(d), "position": 0}));
    assert_eq!(names(&t, c), ["d", "a", "b"]);
    t.run("variable.reorder", json!({"id": s(a), "position": 2}));
    assert_eq!(names(&t, c), ["d", "b", "a"]);
    t.run("variable.reorder", json!({"id": s(d), "position": 99}));
    assert_eq!(names(&t, c), ["b", "a", "d"]);
    assert_eq!(t.doc.get(f).unwrap().corner_radius, 4.0);
    assert_eq!(t.doc.get(f).unwrap().bound_variables.as_ref().unwrap()["cornerRadius"], d);

    assert_eq!(t.err("variable.reorder", json!({"id": s(b), "position": 0})), "no_op");
    assert_eq!(t.err("variable.reorder", json!({"id": s(c), "position": 0})), "invalid_args");
}
