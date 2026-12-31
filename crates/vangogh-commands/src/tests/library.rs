//! Local libraries (P5 5.9, D31): enable, insert a library component (its definitions come along
//! once), update copied items to a newer version in one undoable step, items by key.

use super::T;
use super::markup_ds::ds;
use serde_json::{Value, json};
use vangogh_doc::library_id;
use vangogh_schema::{Node, NodeId, NodeKind, Paint};

fn s(id: NodeId) -> String {
    id.to_string()
}

/// What a library publishes for `roots` (items) at `version`: their nodes and what they use.
fn published(t: &T, roots: &[NodeId]) -> Vec<Node> {
    let mut nodes = t.doc.definitions_closure(roots);
    for r in roots {
        nodes.extend(t.doc.subtree(*r).into_iter().map(|d| t.doc.get(d).unwrap().clone()));
    }
    nodes
}

fn from(file: &str, version: &str, definitions: &[Node]) -> Value {
    json!({"file": file, "version": version, "definitions": definitions})
}

fn hex(t: &T, id: NodeId) -> String {
    match &t.doc.get(id).unwrap().fills[0] {
        Paint::Solid { color, .. } => color.to_hex(),
        p => panic!("{p:?}"),
    }
}

#[test]
fn a_library_component_is_inserted_updated_and_undone() {
    let mut lib = ds();
    let mut app = T::new();
    app.run("library.enable", json!({"file": "lib", "name": "Design system"}));
    let enabled = app.doc.get(vangogh_schema::ROOT_ID).unwrap().document.clone().unwrap().libraries;
    assert_eq!((enabled.len(), enabled[0].file_key.as_str()), (1, "lib"));
    assert_eq!(app.err("library.enable", json!({"file": "lib", "name": "Design system"})), "no_op");

    // Insert: the set, its variants and the variables they use come in once, tagged v1.
    let v1 = published(&lib.t, &[lib.set]);
    let i = app
        .run("instance.create", json!({"component": s(lib.primary), "x": 0, "y": 0, "from": from("lib", "1", &v1)}))[0];
    let main = library_id("lib", lib.primary);
    assert_eq!(app.doc.main_component(i), Some(main));
    let tag = app.doc.get(main).unwrap().library.clone().unwrap();
    assert_eq!((tag.key, tag.version), (s(lib.primary), "1".to_string()));
    let j = app.run(
        "instance.create",
        json!({"component": s(lib.secondary), "x": 0, "y": 100, "from": from("lib", "1", &v1)}),
    )[0];
    assert_eq!(app.doc.main_component(j), Some(library_id("lib", lib.secondary)));
    assert_eq!(hex(&app, i), "#1473E6");

    // The library changes and publishes v2: the update brings the copy (and its instances) along.
    lib.t.run("node.setFill", json!({"ids": [s(lib.primary)], "color": "#00AA00"}));
    lib.t.run("node.rename", json!({"id": s(lib.label), "name": "Caption"}));
    // (The library offers more than this file uses: an update brings only what the file uses.)
    let v2 = published(&lib.t, &[lib.set, lib.body]);
    app.run("library.update", json!({"file": "lib", "version": "2", "definitions": &v2}));
    assert!(app.doc.get(library_id("lib", lib.body)).is_none());
    assert_eq!(hex(&app, main), "#00AA00");
    assert_eq!(hex(&app, i), "#00AA00", "the instance follows its updated main");
    assert_eq!(app.doc.get(main).unwrap().library.clone().unwrap().version, "2");
    let label =
        app.doc.children(main).iter().copied().find(|c| app.doc.get(*c).unwrap().kind == NodeKind::Text).unwrap();
    assert_eq!(app.doc.get(label).unwrap().name, "Caption");
    assert_eq!(app.err("library.update", json!({"file": "lib", "version": "2", "definitions": &v2})), "no_op");
    // (T::run checked that the update undoes and redoes exactly, as one step.)
    app.doc.check_instances().unwrap();

    // Only some items: the key picks them.
    lib.t.run("node.setFill", json!({"ids": [s(lib.primary)], "color": "#AA0000"}));
    let v3 = published(&lib.t, &[lib.set]);
    assert_eq!(
        app.err("library.update", json!({"file": "lib", "version": "3", "definitions": &v3, "items": ["9:9"]})),
        "no_op"
    );
    app.run("library.update", json!({"file": "lib", "version": "3", "definitions": &v3, "items": [s(lib.set)]}));
    assert_eq!(hex(&app, i), "#AA0000");
    app.run("library.disable", json!({"file": "lib"}));
    assert_eq!(app.doc.main_component(i), Some(main), "disabling keeps what the file uses");
}

#[test]
fn library_variables_and_styles_update_their_users() {
    let mut lib = ds();
    let mut app = T::new();
    let v1 = published(&lib.t, &[lib.action, lib.body]);
    app.run("library.import", json!({"file": "lib", "version": "1", "definitions": &v1}));
    let (var, style) = (library_id("lib", lib.action), library_id("lib", lib.body));
    assert_eq!(app.doc.get(var).unwrap().kind, NodeKind::Variable);
    let r = app.markup(r#"<Rect w=10 h=10 fill="{color/action/primary}"/>"#)[0];
    let t = app.markup(r#"<Text style="Body">Hi</Text>"#)[0];
    assert_eq!(app.doc.get(t).unwrap().styles.as_ref().unwrap().text, Some(style));
    let light = &lib.modes[0];
    lib.t.run("variable.setValue", json!({"id": s(lib.action), "mode": light, "value": "#FF8800"}));
    let v2 = published(&lib.t, &[lib.action, lib.body]);
    app.run("library.update", json!({"file": "lib", "version": "2", "definitions": &v2}));
    assert_eq!(hex(&app, r), "#FF8800");
    app.doc.check_resolved().unwrap();
    assert_eq!(app.err("library.import", json!({"file": "lib", "version": "2", "definitions": &v2})), "no_op");
}

/// The value of variable `v` in each of its modes, as shown: colours as hex, numbers as text.
fn values(t: &T, v: NodeId) -> Vec<(String, String)> {
    let var = t.doc.get(v).unwrap().variable.clone().unwrap();
    let col = t.doc.get(t.doc.get(v).unwrap().parent.unwrap()).unwrap().variable_collection.clone().unwrap();
    assert_eq!(col.modes.len(), var.values_by_mode.len());
    let shown = |v: &vangogh_schema::VariableValue| match serde_json::to_value(v).unwrap() {
        Value::Object(o) if o.contains_key("id") => o["id"].as_str().unwrap().to_string(),
        c @ Value::Object(_) => serde_json::from_value::<vangogh_schema::Color>(c).unwrap().to_hex(),
        other => other.to_string(),
    };
    col.modes.iter().map(|m| (m.name.clone(), shown(&var.values_by_mode[&m.mode_id]))).collect()
}

fn pairs(want: &[(&str, &str)]) -> Vec<(String, String)> {
    want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn update(version: &str, definitions: &[Node], items: Option<Vec<String>>) -> Value {
    let mut args = from("lib", version, definitions);
    if let Some(items) = items {
        args["items"] = json!(items);
    }
    args
}

/// A file keeps the variables its library removed. When the library also adds or removes a mode
/// of their collection, they follow its modes (one value per mode), and the update is taken.
#[test]
fn a_variable_the_library_removed_follows_its_collections_modes() {
    let mut lib = ds();
    let mut app = T::new();
    let v1 = published(&lib.t, &[lib.action, lib.space]);
    app.run("library.import", from("lib", "1", &v1));
    let (action, space) = (library_id("lib", lib.action), library_id("lib", lib.space));

    // Version 2: no space/4 any more, and a third mode.
    let contrast = json!({"collection": s(lib.theme), "name": "Contrast"});
    lib.t.run("variable.delete", json!({"ids": [s(lib.space)]}));
    lib.t.run("variable.addMode", contrast);
    let v2 = published(&lib.t, &[lib.action]);
    app.run("library.update", update("2", &v2, None));
    assert_eq!(values(&app, action), pairs(&[("Light", "#1473E6"), ("Dark", "#5298ED"), ("Contrast", "#1473E6")]));
    assert_eq!(values(&app, space), pairs(&[("Light", "16.0"), ("Dark", "16.0"), ("Contrast", "16.0")]));

    // Version 3: the default mode is gone; a layer here set to it goes back to Auto.
    let rect = app.markup(r#"<Rect w=10 h=10 fill="{color/action/primary}"/>"#)[0];
    let theme = library_id("lib", lib.theme);
    app.run("node.setMode", json!({"ids": [s(rect)], "collection": s(theme), "mode": lib.modes[0]}));
    lib.t.run("variable.removeMode", json!({"collection": s(lib.theme), "mode": lib.modes[0]}));
    let v3 = published(&lib.t, &[lib.action]);
    app.run("library.update", update("3", &v3, None));
    assert_eq!(values(&app, space), pairs(&[("Dark", "16.0"), ("Contrast", "16.0")]));
    assert!(app.doc.get(rect).unwrap().explicit_variable_modes.is_none());
    assert_eq!(hex(&app, rect), "#5298ED");
    app.doc.check_resolved().unwrap();
}

/// Update on one item (its key): a variable, or a component that uses a collection whose modes
/// changed. The collection's modes come along; its other variables keep their values.
#[test]
fn one_item_updates_when_its_collections_modes_changed() {
    for pick in ["variable", "component"] {
        let mut lib = ds();
        lib.t
            .run("variable.bind", json!({"ids": [s(lib.primary)], "path": "fills.0.color", "variable": s(lib.action)}));
        let mut app = T::new();
        let v1 = published(&lib.t, &[lib.set, lib.action, lib.space]);
        app.run("library.import", from("lib", "1", &v1));
        let mode = json!({"collection": s(lib.theme), "name": "Contrast"});
        lib.t.run("variable.addMode", mode);
        let theme = lib.t.doc.get(lib.theme).unwrap().variable_collection.clone().unwrap();
        let contrast = theme.modes[2].mode_id;
        for (v, value) in [(lib.action, json!("#FFFFFF")), (lib.space, json!(20))] {
            lib.t.run("variable.setValue", json!({"id": s(v), "mode": s(contrast), "value": value}));
        }
        let set_mode = json!({"ids": [s(lib.label)], "collection": s(lib.theme), "mode": s(contrast)});
        lib.t.run("node.setMode", set_mode);
        let v2 = published(&lib.t, &[lib.set, lib.action, lib.space]);
        let key = if pick == "variable" { lib.action } else { lib.set };
        app.run("library.update", update("2", &v2, Some(vec![s(key)])));
        let version = |id: NodeId| app.doc.get(library_id("lib", id)).unwrap().library.clone().unwrap().version;
        assert_eq!(version(key), "2", "{pick}");
        assert_eq!(version(lib.space), "1", "{pick}: other items stay as they are");
        let three = pairs(&[("Light", "16.0"), ("Dark", "16.0"), ("Contrast", "16.0")]);
        assert_eq!(values(&app, library_id("lib", lib.space)), three, "{pick}");
        let third = if pick == "variable" { "#FFFFFF" } else { "#1473E6" };
        assert_eq!(values(&app, library_id("lib", lib.action))[2].1, third, "{pick}");
        app.doc.check_resolved().unwrap();
        // The rest follows with Update all.
        app.run("library.update", update("2", &v2, None));
        assert_eq!(values(&app, library_id("lib", lib.space))[2].1, "20.0", "{pick}");
        assert_eq!(values(&app, library_id("lib", lib.action))[2].1, "#FFFFFF", "{pick}");
    }
}

/// A newer item copied into a file that holds an older copy of its collection fits the modes the
/// file has; updating then brings the rest.
#[test]
fn a_newer_item_fits_the_modes_the_file_has() {
    let mut lib = ds();
    let mut app = T::new();
    app.run("library.import", from("lib", "1", &published(&lib.t, &[lib.action])));
    lib.t.run("variable.addMode", json!({"collection": s(lib.theme), "name": "Contrast"}));
    let theme = lib.t.doc.get(lib.theme).unwrap().variable_collection.clone().unwrap();
    let contrast = s(theme.modes[2].mode_id);
    lib.t.run("variable.setValue", json!({"id": s(lib.space), "mode": contrast, "value": 20}));
    lib.t.run("node.setMode", json!({"ids": [s(lib.label)], "collection": s(lib.theme), "mode": contrast}));
    let v2 = published(&lib.t, &[lib.set, lib.space]);
    let args = json!({"component": s(lib.primary), "x": 0, "y": 0, "from": from("lib", "2", &v2)});
    let i = app.run("instance.create", args)[0];
    let (space, label) = (library_id("lib", lib.space), library_id("lib", lib.label));
    assert_eq!(values(&app, space), pairs(&[("Light", "16.0"), ("Dark", "16.0")]));
    assert!(app.doc.get(label).unwrap().explicit_variable_modes.is_none());
    // Update on another item of the collection brings the mode, and with it what was left out of
    // the items that are at this version already.
    let v2 = published(&lib.t, &[lib.set, lib.action, lib.space]);
    app.run("library.update", update("2", &v2, Some(vec![s(lib.action)])));
    assert_eq!(values(&app, space)[2].1, "20.0");
    assert!(app.doc.get(label).unwrap().explicit_variable_modes.is_some());
    assert!(app.doc.main_component(i).is_some());

    // The other way round: the file still has a mode the library removed.
    let mut late = T::new();
    late.run("library.import", from("lib", "2", &published(&lib.t, &[lib.action])));
    lib.t.run("variable.removeMode", json!({"collection": s(lib.theme), "mode": lib.modes[1]}));
    late.run("library.import", from("lib", "3", &published(&lib.t, &[lib.space])));
    assert_eq!(values(&late, space), pairs(&[("Light", "16.0"), ("Dark", "16.0"), ("Contrast", "20.0")]));
}

/// An update brings what the new versions use, whatever they use it through: here a new variable
/// of a collection the file has, an alias of one in a collection it doesn't.
#[test]
fn an_update_brings_the_collections_new_aliases_need() {
    let mut lib = ds();
    let mut app = T::new();
    app.run("library.import", from("lib", "1", &published(&lib.t, &[lib.action])));
    let base = lib.t.run("variable.createCollection", json!({"name": "Primitives"}))[0];
    let blue = json!({"collection": s(base), "name": "blue/500", "type": "color", "value": "#0000FF"});
    let blue = lib.t.run("variable.create", blue)[0];
    let alias = json!({"type": "variableAlias", "id": s(blue)});
    let link = json!({"collection": s(lib.theme), "name": "color/link", "type": "color", "value": alias});
    let link = lib.t.run("variable.create", link)[0];
    let v2 = published(&lib.t, &[lib.action, link]);
    app.run("library.update", update("2", &v2, None));
    let (link, blue) = (library_id("lib", link), s(library_id("lib", blue)));
    assert_eq!(values(&app, link), pairs(&[("Light", &blue), ("Dark", &blue)]));
    app.doc.check_resolved().unwrap();
}

/// A newer component that nests one the file has an older copy of.
#[test]
fn a_newer_component_nests_the_older_copy_the_file_has() {
    let mut lib = T::new();
    let badge = lib.markup(r##"<Frame name="Badge" w=20 h=20 fill="#FF0000"/>"##)[0];
    let badge = lib.run("component.create", json!({"ids": [s(badge)]}))[0];
    let mut app = T::new();
    app.run("library.import", from("lib", "1", &published(&lib, &[badge])));
    lib.run("shape.createRectangle", json!({"parent": s(badge), "x": 2, "y": 2, "w": 6, "h": 6}));
    let card = lib.markup(r##"<Frame name="Card" x=100 w=200 h=100 fill="#FFFFFF"/>"##)[0];
    let card = lib.run("component.create", json!({"ids": [s(card)]}))[0];
    lib.run("instance.create", json!({"component": s(badge), "parent": s(card), "x": 4, "y": 4}));
    let v2 = published(&lib, &[badge, card]);
    let args = json!({"component": s(card), "x": 0, "y": 0, "from": from("lib", "2", &v2)});
    app.run("instance.create", args);
    app.run("library.update", update("2", &v2, None));
    assert_eq!(app.doc.children(library_id("lib", badge)).len(), 1);
}
