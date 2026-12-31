//! The reference design system (`fixtures/ds`, D34) as a document: `fixtures/ds/reference-ds.vangogh`,
//! the file `fixtures/ds/build.vangogh-script` builds through commands (tokens imported from the
//! DTCG files, the components of `fixtures/ds/SPEC.md` § 2 with their variants, properties,
//! nested instances and every colour, size, radius and text bound to the system), with an empty
//! first page ("Page 1") where evals draw. Evals on the design system (5.12) start from it, and
//! the digest budget (5.11) is measured on it: the same file a person opens.

use serde_json::json;
use std::sync::OnceLock;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_schema::Document;

/// The page the components are on.
pub const PAGE: &str = "Components";

/// The session the evals' first page is made in (the system's own layers are the script's,
/// session 900000: a layer a case names is found before a component's layer of the same name,
/// ids sorting by session).
pub const SESSION: u32 = 7;

/// Where the reference design system is: the checkout's `fixtures/ds` (read when first needed,
/// not built into the binaries — evals and tests run from a checkout).
pub const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ds/reference-ds.vangogh");

/// A document with an empty first page ("Page 1") and the reference design system: its
/// variables and styles in `Definitions`, its components on the page [`PAGE`]. Loaded once per
/// process; each call gets its own copy. `Err` when the file can't be read (no checkout).
pub fn reference_ds() -> Result<Doc, String> {
    static BUILT: OnceLock<Result<Document, String>> = OnceLock::new();
    let document = BUILT.get_or_init(|| load().map(|d| d.document().clone())).as_ref().map_err(Clone::clone)?;
    Ok(Doc::from_document(document.clone()).expect("the reference design system loads"))
}

fn load() -> Result<Doc, String> {
    let text = std::fs::read_to_string(FILE)
        .map_err(|e| format!("the reference design system ({FILE}) can't be read: {e}"))?;
    let mut doc = vangogh_io::parse_document(&text, FILE).expect("the reference design system parses");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(SESSION, &doc);
    let mut run = |doc: &mut Doc, name: &str, args: serde_json::Value| {
        reg.exec(doc, &mut ids, Actor::System, name, args).unwrap_or_else(|e| panic!("{name}: {}", e.message)).1
    };
    let page = run(&mut doc, "page.create", json!({ "name": "Page 1" })).expect("a page")[0];
    run(&mut doc, "page.reorder", json!({ "id": page, "position": 0 }));
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::NodeKind;

    /// Prose wraps at its component's width and slots grow with what they hold: long texts in
    /// the components that carry them (and in a callout's body slot) don't overflow.
    #[test]
    fn long_texts_wrap_in_the_components() {
        let mut doc = reference_ds().unwrap();
        let mut ids = IdGen::for_session(1, &doc);
        let reg = Registry::standard();
        let long = "A session is a focused block of work with vanGogh: you set a goal, vanGogh helps you step by step, \
                    and everything is saved so you can pick it up again later.";
        let markup = format!(
            "<Screen name=\"S\" device=\"desktop\" layout=\"vertical\" gap=16 padding=24>\
             <Instance component=\"PageHeader\" LeadText=\"{long}\"/>\
             <Instance component=\"StateBlock\" Body=\"{long}\"/>\
             <Instance component=\"Dialog\" Body=\"{long}\"/>\
             <Instance component=\"EntryRow\" DescriptionText=\"{long}\"/>\
             <Instance component=\"Blockquote\" Quote=\"{long}\"/>\
             <Instance component=\"Figure\" CaptionText=\"{long}\"/>\
             <Instance name=\"Note\" component=\"Callout\"/></Screen>"
        );
        let page = doc.pages()[0];
        let (_, sel) = reg
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup, "parent": page }))
            .unwrap_or_else(|e| panic!("{}", e.message));
        let screen = sel.unwrap()[0];
        let callout = *doc.children(screen).last().unwrap();
        let body = doc
            .subtree(callout)
            .into_iter()
            .find(|id| doc.get(*id).unwrap().name == "Body")
            .expect("the callout's body slot");
        reg.exec(
            &mut doc,
            &mut ids,
            Actor::System,
            "markup.apply",
            json!({ "markup": format!("<Text style=\"text/body-small\" w=\"fill\" resize=\"autoHeight\">{long}</Text>"), "parent": body }),
        )
        .unwrap_or_else(|e| panic!("{}", e.message));
        let overflow = |doc: &Doc| {
            vangogh_lint::lint_report(doc, Some(&[screen]), &Default::default(), &crate::lint::LintProvider)
                .findings
                .into_iter()
                .filter(|f| f.rule == "structure/text-overflow")
                .collect::<Vec<_>>()
        };
        // The seven examples together exceed the desktop preset. The outer
        // screen clips the caption, callout title and body, even though
        // each individual component wraps its own copy correctly.
        let cut = overflow(&doc);
        assert_eq!(cut.len(), 3, "{cut:#?}");
        assert!(cut.iter().all(|f| f.data["clippedBy"] == screen.to_string() && f.data["hidden"] == true));
        let geometry = |doc: &Doc| doc.children(screen).iter().map(|id| doc.world_bounds(*id)).collect::<Vec<_>>();
        let boxes = geometry(&doc);
        reg.exec(
            &mut doc,
            &mut ids,
            Actor::System,
            "markup.apply",
            json!({"markup":format!(r#"<Screen id="{screen}" h=hug/>"#)}),
        )
        .unwrap();
        assert_eq!(geometry(&doc), boxes, "only the screen should grow");
        let overflow = overflow(&doc);
        assert!(overflow.is_empty(), "{overflow:#?}");
    }

    #[test]
    fn the_reference_system_builds_with_every_component() {
        let started = std::time::Instant::now();
        let doc = reference_ds().unwrap();
        eprintln!("built in {:?}", started.elapsed());
        doc.check_invariants().unwrap();
        let sets = doc.document().nodes.values().filter(|n| matches!(n.kind, NodeKind::ComponentSet)).count();
        let lone = doc
            .document()
            .nodes
            .values()
            .filter(|n| {
                n.kind == NodeKind::Component && doc.get(n.parent.unwrap()).unwrap().kind != NodeKind::ComponentSet
            })
            .count();
        // SPEC § 2's 34 components and the parts that are components of their own (Tab, Menu item,
        // Rail item, Table row, Marquee item).
        assert_eq!(sets + lone, 39);
        let names: Vec<&str> = doc.pages().iter().map(|p| doc.get(*p).unwrap().name.as_str()).collect();
        assert_eq!(names, ["Page 1", "Cover", PAGE]);
        assert!(doc.children(doc.pages()[0]).is_empty(), "evals draw on an empty first page");
    }
}
