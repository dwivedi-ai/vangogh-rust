//! Design-system queries and clipboard (P5 5.8): selectors by component, variant, bound variable,
//! style and detachment; "where used"; copy and paste of instances and bound layers within a file
//! and into another file (the definitions they use come along once, under their library tag).

use super::T;
use super::markup_ds::ds;
use serde_json::json;
use vangogh_doc::{Query, library_id};
use vangogh_schema::{Node, NodeId, NodeKind};

fn s(id: NodeId) -> String {
    id.to_string()
}

fn find(t: &T, selector: &str) -> Vec<NodeId> {
    t.doc.query(&Query { selector: Some(selector.into()), ..Default::default() }).unwrap()
}

/// What a copy puts on the clipboard: the layers `ids` with everything under them.
fn copied(t: &T, ids: &[NodeId]) -> Vec<Node> {
    ids.iter().flat_map(|id| t.doc.subtree(*id)).map(|d| t.doc.get(d).unwrap().clone()).collect()
}

#[test]
fn selectors_find_design_system_use() {
    let mut d = ds();
    let a = d.t.markup(r#"<Instance component="Button" x=0 y=400 Label="Save"/>"#)[0];
    let b = d.t.markup(r#"<Instance component="Button" variant="secondary" x=200 y=400/>"#)[0];
    let r = d.t.markup(r#"<Rect x=0 y=500 w=10 h=10 fill="{color/action/primary}"/>"#)[0];
    let txt = d.t.markup(r#"<Text style="Body" x=0 y=600>Body</Text>"#)[0];
    assert_eq!(find(&d.t, r#"Instance[component="Button"]"#), [a, b]);
    assert_eq!(find(&d.t, "Instance[variant.Variant=secondary]"), [b]);
    assert_eq!(find(&d.t, r#"Instance[component="Button[variant=primary]"]"#), [a]);
    assert_eq!(find(&d.t, r#"Instance[component="Card"]"#), Vec::<NodeId>::new());
    assert_eq!(find(&d.t, r#"*[bound="color/action/*"]"#), [r]);
    assert_eq!(find(&d.t, r#"Rect[bound="color/*/primary"]"#), [r]);
    // (The style was made from a sample text, which it styles too.)
    let styled = find(&d.t, r#"Text[style="Body"]"#);
    assert!(styled.len() == 2 && styled.contains(&txt), "{styled:?}");
    assert_eq!(find(&d.t, r#"ComponentSet[component="Button"]"#), [d.set]);
    // Detached frames.
    assert!(find(&d.t, "Frame:detached").is_empty());
    let f = d.t.run("instance.detach", json!({"ids": [s(b)]}))[0];
    assert_eq!(find(&d.t, "Frame:detached"), [f]);
    // Where used: a set (its variants' instances), a variable, a style; as a query filter too.
    assert_eq!(d.t.doc.where_used(d.set), [a]);
    assert_eq!(d.t.doc.where_used(d.primary), [a]);
    assert_eq!(d.t.doc.where_used(d.action), [r]);
    assert_eq!(d.t.doc.where_used(d.body), styled);
    let q = Query { uses: Some(d.action), ..Default::default() };
    assert_eq!(d.t.doc.query(&q).unwrap(), [r]);
    let q = Query { uses: Some(d.set), selector: Some("Instance".into()), ..Default::default() };
    assert_eq!(d.t.doc.query(&q).unwrap(), [a]);
    let _ = (d.space, d.secondary);
}

#[test]
fn instances_and_bound_layers_paste_within_a_file() {
    let mut d = ds();
    let a = d.t.markup(r##"<Instance component="Button" x=0 y=400 Label="Save" fill="#FF0000"/>"##)[0];
    let r = d.t.markup(r#"<Rect x=0 y=500 w=10 h=10 fill="{color/action/primary}"/>"#)[0];
    let page = d.t.page();
    let pasted = d.t.run("node.paste", json!({"nodes": copied(&d.t, &[a, r]), "parent": s(page), "dx": 400, "dy": 0}));
    let (a2, r2) = (pasted[0], pasted[1]);
    assert_eq!(
        (d.main_of(a2), d.label_of(a2), d.fill_hex(a2)),
        (d.main_of(a), "Save".to_string(), "#FF0000".to_string())
    );
    assert_eq!(d.t.doc.get(a2).unwrap().instance.as_ref().unwrap().overrides[""], vec!["fills".to_string()]);
    assert_eq!(d.t.doc.get(r2).unwrap().bound_variables.clone().unwrap()["fills.0.color"], d.action);
    // The main still reaches the copy (except what it overrides).
    d.t.run("node.setCornerRadius", json!({"ids": [s(d.primary)], "radius": 6}));
    assert_eq!(d.t.doc.get(a2).unwrap().corner_radius, 6.0);
    // A layer copied out of an instance pastes as a plain layer.
    let label = d.t.doc.subtree(a).into_iter().find(|c| d.t.doc.get(*c).unwrap().kind == NodeKind::Text).unwrap();
    let plain = d.t.run("node.paste", json!({"nodes": copied(&d.t, &[label]), "parent": s(page)}))[0];
    let n = d.t.doc.get(plain).unwrap();
    assert!(n.instance_source.is_none() && n.component_property_references.is_none());
    assert_eq!(n.text.as_ref().unwrap().characters, "Save");
}

#[test]
fn pasting_into_another_file_brings_the_definitions_once() {
    let mut src = ds();
    let a = src.t.markup(r#"<Instance component="Button" variant="secondary" x=0 y=400 Label="Save"/>"#)[0];
    let r = src.t.markup(r#"<Rect x=0 y=500 w=10 h=10 fill="{color/action/primary}"/>"#)[0];
    let t = src.t.markup(r#"<Text style="Body" x=0 y=600>Hi</Text>"#)[0];
    let ids = [a, r, t];
    let definitions = src.t.doc.definitions_closure(&ids);
    let kinds: Vec<NodeKind> =
        definitions.iter().map(|n| n.kind).filter(|k| *k != NodeKind::Frame && *k != NodeKind::Text).collect();
    assert!(kinds.starts_with(&[NodeKind::VariableCollection]), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::ComponentSet) && kinds.contains(&NodeKind::Style), "{kinds:?}");

    let mut dst = T::new();
    let page = dst.page();
    let paste = |dst: &mut T| {
        dst.run(
            "node.paste",
            json!({"nodes": copied(&src.t, &ids), "parent": s(page),
                   "from": {"file": "file-a", "definitions": &definitions}}),
        )
    };
    let pasted = paste(&mut dst);
    let (a2, r2, t2) = (pasted[0], pasted[1], pasted[2]);
    let main = dst.doc.main_component(a2).unwrap();
    assert_eq!(main, library_id("file-a", src.secondary));
    let lib = dst.doc.get(main).unwrap().library.clone().unwrap();
    assert_eq!((lib.file_key.as_str(), lib.key.clone(), lib.version.as_str()), ("file-a", s(src.secondary), "0"));
    assert_eq!(
        dst.doc.get(main).unwrap().parent.and_then(|p| dst.doc.get(p)).map(|p| p.kind),
        Some(NodeKind::ComponentSet)
    );
    let label = dst.doc.subtree(a2).into_iter().find(|c| dst.doc.get(*c).unwrap().kind == NodeKind::Text).unwrap();
    assert_eq!(dst.doc.get(label).unwrap().text.as_ref().unwrap().characters, "Save");
    let var = library_id("file-a", src.action);
    assert_eq!(dst.doc.get(r2).unwrap().bound_variables.clone().unwrap()["fills.0.color"], var);
    assert_eq!(dst.doc.get(t2).unwrap().styles.as_ref().unwrap().text, Some(library_id("file-a", src.body)));
    dst.doc.check_resolved().unwrap();
    // Again: the same definitions, not a second copy.
    let before = dst.doc.definitions().map(|d| dst.doc.subtree(d).len());
    let again = paste(&mut dst);
    assert_eq!(dst.doc.definitions().map(|d| dst.doc.subtree(d).len()), before);
    assert_eq!(dst.doc.main_component(again[0]), Some(main));
    // The copy is the file's own: it works with the source gone, and switches variants.
    dst.run("instance.setProperties", json!({"id": s(a2), "properties": {"variant": "primary"}}));
    assert_eq!(dst.doc.main_component(a2), Some(library_id("file-a", src.primary)));
    let _ = (src.set, src.label);
}
