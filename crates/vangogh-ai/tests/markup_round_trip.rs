//! The outline and markup speak one design-system vocabulary (P5 5.11): a screen built from the
//! reference design system with `<Instance …>`, `{variable}` bindings and `style=` reads back
//! as the same markup, and applying that outline changes nothing.

use serde_json::json;
use vangogh_ai::outline::outline;
use vangogh_ai::reference_ds::reference_ds;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_schema::{NodeId, NodeKind};

fn apply(doc: &mut Doc, ids: &mut IdGen, markup: &str) -> Result<Vec<NodeId>, String> {
    let reg = Registry::standard();
    reg.exec(doc, ids, Actor::System, "markup.apply", json!({ "markup": markup }))
        .map(|(_, sel)| sel.unwrap_or_default())
        .map_err(|e| format!("{}: {}", e.code, e.message))
}

#[test]
fn an_outline_preserves_rounding_ties_and_accepts_precise_edits() {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(7, &doc);
    let frame = apply(
        &mut doc,
        &mut ids,
        r#"<Frame x=-47.125 y=47.125 w=201.125 h=117.125 layout="horizontal" wrap gap=7.125 crossGap=9.625>
             <Rect w=40 h=20/><Rect w=40 h=20/>
           </Frame>"#,
    )
    .unwrap()[0];
    let before = doc.document().clone();
    let text = outline(&doc, frame, None);
    assert!(text.contains("x=-47.13 y=47.13") && text.contains("x=47.13 y=0"), "{text}");
    let echo = apply(&mut doc, &mut ids, &text);
    assert!(echo.as_ref().is_err_and(|e| e.starts_with("no_op")), "{echo:?}\n{text}");
    assert_eq!(doc.document(), &before);

    let precise = format!(r#"<Frame id="{frame}" x=-47.124 y=47.126 w=201.124 h=117.126/>"#);
    apply(&mut doc, &mut ids, &precise).unwrap();
    let n = doc.get(frame).unwrap();
    assert_eq!((n.transform.e, n.transform.f, n.size.w, n.size.h), (-47.124, 47.126, 201.124, 117.126));
    assert!(apply(&mut doc, &mut ids, &precise).unwrap_err().starts_with("no_op"));
}

#[test]
fn a_design_system_screen_reads_back_as_markup_that_changes_nothing() {
    let mut doc = reference_ds().unwrap();
    let mut ids = IdGen::for_session(7, &doc);
    let screen = apply(
        &mut doc,
        &mut ids,
        r#"<Screen device="phone" layout="vertical" padding="{space/stack/xl} {space/inset/lg}" gap="{space/stack/md}" fill="{color/bg/canvas}">
             <Text style="text/heading-2" fill="{color/text/primary}">Sign in</Text>
             <Instance component="TextField" Label="Email" w="fill"/>
             <Instance component="Button" Kind="primary" Label="Continue" w="fill"/>
             <Instance component="Button" Kind="ghost" Label="Create an account"/>
           </Screen>"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let s = screen[0];
    let kinds: Vec<NodeKind> = doc.children(s).iter().map(|c| doc.get(*c).unwrap().kind).collect();
    assert_eq!(kinds, [NodeKind::Text, NodeKind::Instance, NodeKind::Instance, NodeKind::Instance]);
    let text = outline(&doc, s, None);
    for want in [
        r#"component="Button""#,
        r#"Kind="primary""#,
        r#"Label="Continue""#,
        r#"style="text/heading-2""#,
        r#"fill="{color/bg/canvas}""#,
    ] {
        assert!(text.contains(want), "outline lacks {want}:\n{text}");
    }
    let before = doc.document().clone();
    let echo = apply(&mut doc, &mut ids, &text);
    assert!(echo.as_ref().is_err_and(|e| e.starts_with("no_op")), "{echo:?}\n{text}");
    assert_eq!(doc.document(), &before);
    // An edit through the outline's vocabulary: a variant and a label.
    let continue_id = doc.children(s)[2];
    apply(&mut doc, &mut ids, &format!(r#"<Instance id="{continue_id}" Kind="secondary" Label="Next"/>"#)).unwrap();
    let again = outline(&doc, s, None);
    assert!(again.contains(r#"Label="Next""#) && !again.contains(r#"Kind="primary""#), "{again}");
}
