//! Fix validity across every rule: one screen that trips every rule. Every fix must be a real
//! command that dry-runs against the document, and applying an available fix must resolve the
//! finding it came with.

use crate::common;

use common::*;
use serde_json::json;
use std::collections::BTreeSet;
use vangogh_doc::Doc;
use vangogh_lint::*;
use vangogh_schema::{Device, LayoutDirection, NodeId, NodeKind, Paint, TextAlign, TextResize};

/// One screen that trips every rule, with a small design system in the document: a brand color,
/// a gap variable, semantics on one frame, a component, a library copy.
fn kitchen_sink() -> Doc {
    let mut b = B::new();
    let s = b.screen("Settings", 390.0, 844.0, Device::Phone);
    b.text(s, "Muted caption", 16.0, 16.0, 100.0, 20.0, 14.0, "#BBBBBB"); // contrast
    b.frame(s, "Back button", 340.0, 16.0, 24.0, 24.0); // tap target
    let list = b.frame(s, "List", 16.0, 60.0, 358.0, 200.0); // off-scale stack
    b.rect(list, "Row A", 0.0, 0.0, 358.0, 40.0, "#F3F4F6");
    b.rect(list, "Row B", 0.0, 50.0, 358.0, 40.0, "#F3F4F6");
    b.rect(list, "Row C", 0.0, 98.0, 358.0, 40.0, "#F3F4F6");
    let odd = b.text(s, "Odd size", 16.0, 280.0, 80.0, 20.0, 15.0, "#111111"); // type scale
    b.text(s, "Missing \u{10fffe}", 160.0, 280.0, 80.0, 20.0, 16.0, "#111111");
    b.n(odd).text.as_mut().unwrap().font_family = "Unavailable".into();
    b.rect(s, "Brand bar", 16.0, 320.0, 358.0, 8.0, "#2463EA"); // unbound color (near miss)
    let card = b.frame(s, "Clipped card", 16.0, 340.0, 120.0, 40.0); // text overflow
    b.n(card).clips_content = true;
    b.text(card, "A label too long for its card", 8.0, 10.0, 180.0, 20.0, 14.0, "#111111");
    b.rect(s, "Badge", 200.5, 340.0, 40.0, 20.0, "#111111"); // off pixel
    let old = b.rect(s, "Old banner", 16.0, 400.0, 358.0, 40.0, "#111111"); // hidden
    b.n(old).visible = false;
    let named = b.frame(s, "Frame 7", 16.0, 460.0, 358.0, 80.0); // default name
    b.text(named, "Notifications", 0.0, 0.0, 120.0, 24.0, 20.0, "#111111");
    let toggle = b.frame(s, "Wifi toggle", 16.0, 560.0, 52.0, 44.0); // missing semantics
    b.fill(toggle, "#E5E7EB");
    let auto = b.frame(s, "Stack", 16.0, 620.0, 358.0, 100.0); // auto-layout spacing (and unbound padding)
    let padding = vangogh_schema::Padding::all(16.0);
    b.n(auto).auto_layout = Some(vangogh_schema::AutoLayout { gap: 10.0, padding, ..Default::default() });
    let rule = b.add(s, vangogh_schema::NodeKind::Line, "Rule", 16.0, 728.0, 358.0, 0.0); // invisible separator
    b.n(rule).strokes = vec![vangogh_schema::Paint::solid(hex("#F8F8FB"))];
    b.n(rule).stroke_weight = 1.0;
    let words = "Long lines tire the eye on the way back to the start of the next one. ".repeat(4);
    let long = b.text(s, words.trim(), 16.0, 732.0, 358.0, 48.0, 10.0, "#111111"); // reading measure
    b.n(long).text.as_mut().unwrap().resize = vangogh_schema::TextResize::AutoHeight;
    let actions = b.frame(s, "Actions", 16.0, 790.0, 358.0, 44.0); // two primary buttons
    for (x, label) in [(0.0, "Save"), (180.0, "Publish")] {
        let button = b.frame(actions, &format!("{label} button"), x, 0.0, 170.0, 44.0);
        b.fill(button, "#111827");
        b.text(button, label, 16.0, 12.0, 80.0, 20.0, 14.0, "#FFFFFF");
    }
    let photo = b.rect(s, "Team photo", 200.0, 560.0, 120.0, 80.0, "#FFFFFF"); // missing alt
    b.n(photo).fills = vec![Paint::image("a".repeat(64), 1200, 800)];
    let rtl = b.frame(s, "Arabic note", 200.0, 650.0, 160.0, 60.0); // rtl alignment
    b.n(rtl).layout_direction = Some(LayoutDirection::Rtl);
    let note = b.text(rtl, "Read the terms", 0.0, 0.0, 160.0, 40.0, 14.0, "#111111");
    b.n(note).text.as_mut().unwrap().resize = TextResize::AutoHeight;
    b.n(note).text.as_mut().unwrap().align = TextAlign::Left;
    // A library copy and a local component of the same name (duplicate), and a local one to detach.
    let page = b.page();
    let lib = b.add(page, NodeKind::Component, "Badge", 500.0, 0.0, 60.0, 24.0);
    b.n(lib).library =
        Some(Box::new(vangogh_schema::LibraryRef { file_key: "ds".into(), key: "badge".into(), version: "1".into() }));
    b.add(page, NodeKind::Component, "Badge", 500.0, 40.0, 60.0, 24.0);
    let chip = b.frame(page, "Chip", 600.0, 0.0, 80.0, 32.0);
    b.fill(chip, "#E5E7EB");
    b.text(chip, "Chip", 8.0, 8.0, 40.0, 16.0, 12.0, "#111111");
    // The shaft starts inside the card. Only the end marker is outside it.
    let connector = b.add(card, NodeKind::Line, "Connector", 96., 32., 60., 0.);
    b.n(connector).line =
        Some(vangogh_schema::LineData { end_cap: vangogh_schema::LineCap::Arrow, ..Default::default() });
    b.n(connector).strokes = vec![Paint::solid(hex("#111111"))];
    b.n(connector).stroke_weight = 2.;
    let mut doc = b.build();

    let (col, _) = collection(&mut doc, "Tokens", &["Value"]);
    variable(&mut doc, col, "color/brand", json!("#2563EB"), &["allFills"]);
    variable(&mut doc, col, "space/stack", json!(16), &["gap"]);
    exec(
        &mut doc,
        "node.setProperties",
        json!({ "ids": [named], "properties": { "semantics": { "role": "section" } } }),
    );
    let main = exec(&mut doc, "component.create", json!({ "ids": [chip] }))[0];
    let inst = exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 200, "y": 720 }))[0];
    exec(&mut doc, "instance.detach", json!({ "ids": [inst] }));
    doc
}

struct Fonts;

impl Provider for Fonts {
    fn rendered_text(&self, node: &std::sync::Arc<vangogh_schema::Node>) -> Option<provider::RenderedText> {
        node.text
            .as_ref()?
            .characters
            .contains('\u{10fffe}')
            .then(|| provider::RenderedText { missing: vec!["U+10FFFE".to_owned()], ..Default::default() })
    }

    fn resolved_family(&self, family: &str, _: u16, _: bool) -> Option<String> {
        Some(if family == "Unavailable" { "Fallback" } else { family }.into())
    }
}

#[test]
fn every_rule_fires_and_every_fix_is_a_valid_command() {
    let doc = kitchen_sink();
    let findings = lint(&doc, None, &crate::common::scales(), &Fonts);
    let rules: BTreeSet<&str> = findings.iter().map(|f| f.rule.as_str()).collect();
    assert_eq!(rules, RULE_IDS.iter().copied().collect(), "{findings:#?}");
    assert_fixes_valid(&doc, &findings);
    // Every fix is available but contrast's when no color passes (none here).
    assert!(findings.iter().filter_map(|f| f.fix.as_ref()).all(|x| x.available), "{findings:#?}");
    // The binds are real: variable.bind with registry-valid paths.
    assert!(findings.iter().any(|f| f.fix.as_ref().is_some_and(|x| x.command == "variable.bind")));
}

#[test]
fn applying_a_fix_resolves_its_finding() {
    let doc = kitchen_sink();
    let findings = lint(&doc, None, &crate::common::scales(), &Fonts);
    let mut applied = 0;
    for f in findings.iter().filter(|f| f.fix.as_ref().is_some_and(|x| x.available)) {
        let mut fixed = doc.clone();
        apply_fix(&mut fixed, f);
        fixed.check_invariants().unwrap();
        let after = lint(&fixed, None, &crate::common::scales(), &Fonts);
        // (Rules that report several properties of a layer say which in `data.property`.)
        let same: Vec<&Finding> = after
            .iter()
            .filter(|a| a.rule == f.rule && a.node_id == f.node_id && a.data.get("property") == f.data.get("property"))
            .collect();
        if f.rule == "consistency/unbound-color" {
            // A near miss snapped to the variable becomes an exact match that only needs binding.
            assert_eq!(same.len(), 1);
            assert_eq!(same[0].data["exact"], true);
        } else {
            assert!(same.is_empty(), "{} fix did not resolve: {:#?}", f.rule, same);
        }
        applied += 1;
    }
    assert!(applied >= 7, "{applied}");
}

#[test]
fn fixes_apply_in_sequence_to_a_clean_screen() {
    let mut doc = kitchen_sink();
    for _ in 0..3 {
        let findings = lint(&doc, None, &crate::common::scales(), &Fonts);
        for f in findings.iter().filter(|f| f.fix.as_ref().is_some_and(|x| x.available)) {
            // Earlier fixes may delete or move layers a later one touches; re-check before applying.
            if doc.get(f.node_id).is_some() {
                assert_fixes_valid(&doc, std::slice::from_ref(f));
                apply_fix(&mut doc, f);
            }
        }
    }
    let left: Vec<(String, NodeId)> = lint(&doc, None, &crate::common::scales(), &Fonts)
        .into_iter()
        .filter(|f| f.fix.as_ref().is_some_and(|x| x.available))
        .map(|f| (f.rule, f.node_id))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
