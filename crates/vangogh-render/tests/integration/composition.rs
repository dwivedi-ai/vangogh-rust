//! Paired composition: what one layer adds to the image its export shows.
//! Isolated paint is not enough. Clips, masks, the backdrop and anything
//! drawn later decide what remains visible.

use serde_json::json;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_render::{Composition, ImageSource, NoImages, Unavailable};
use vangogh_schema::NodeId;

fn doc(markup: &str) -> (Doc, NodeId) {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let (_, sel) = Registry::standard()
        .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
        .unwrap();
    let root = sel.unwrap()[0];
    (doc, root)
}

fn shows(doc: &Doc, id: NodeId) -> Option<bool> {
    Composition::new(doc, &NoImages, None).layer(id).ok().map(|c| c.visible > 0)
}

#[test]
fn export_clips_and_masks_apply_in_paint_order() {
    for (mask, first) in [(r#""#, false), ("opacity=0", false), ("hidden", true)] {
        let (doc, root) = doc(&format!(
            r##"<Frame x=300 y=450 w=200 h=80 fill="#fff" clip>
        <Rect x=116 y=8 w=72 h=40 fill="#fff" mask="alpha" {mask}/>
        <Frame x=8 y=12 w=72 h=20 fill="#1460CC"/>
        <Frame x=124 y=12 w=50 h=20 fill="none"><Ellipse x=4 y=2 w=10 h=10 fill="#1460CC"/></Frame>
        </Frame>"##
        ));
        let ids = doc.children(root);
        assert_eq!(shows(&doc, ids[1]), Some(first), "{mask}");
        assert_eq!(shows(&doc, ids[2]), Some(mask != "opacity=0"), "{mask}");
        // A mask shapes the layers after it. It is never a subject itself.
        assert_eq!(shows(&doc, ids[0]), None);
    }
}

#[test]
fn a_clip_can_leave_nothing_of_the_paint_inside_the_box() {
    let (doc, root) = doc(r##"<Frame w=320 h=150 fill="#fff" clip>
        <Frame x=8 y=12 w=200 h=20 fill="none" clip><Rect x=-10 y=-10 w=240 h=60 fill="none" stroke="#222" strokeWeight=1/></Frame>
        <Frame x=8 y=42 w=200 h=20 fill="none" clip><Ellipse x=199 y=19 w=40 h=40 fill="#124567"/></Frame>
        <Frame x=8 y=72 w=200 h=20 fill="none" clip><Rect x=212 y=0 w=10 h=10 fill="#222" shadow="-36 0 0 0 #FF0011"/></Frame>
        <Frame x=8 y=102 w=200 h=20 fill="none" clip><Text w=400 h=20 resize="fixed" align="right">Hi</Text></Frame>
    </Frame>"##);
    let marks: Vec<_> = doc.children(root).iter().map(|id| shows(&doc, *id)).collect();
    assert_eq!(marks, [Some(false), Some(false), Some(true), Some(false)]);
}

#[test]
fn the_backdrop_and_later_paint_decide_what_remains_visible() {
    let row = |fill: &str, over: &str| {
        let (doc, root) = doc(&format!(
            r##"<Frame w=300 h=60 fill="#fff" clip><Rect x=10 y=10 w=240 h=20 fill="{fill}"/>{over}</Frame>"##
        ));
        shows(&doc, doc.children(root)[0])
    };
    let blue = "#285097";
    assert_eq!(row(blue, ""), Some(true));
    assert_eq!(row("#FFFFFF", ""), Some(false), "the backdrop's own colour");
    assert_eq!(row("#FEFEFE", ""), Some(false), "one 8-bit step is not a visible difference");
    assert_eq!(row("#F5F5F5", ""), Some(true), "a pale card is still visible");
    // Within the renderers' measured difference of the threshold, a row is
    // faint: noticeable in some renderers only, so never counted as shown.
    for (fill, faint) in [("#F7F7F7", true), ("#FAFAFA", true), ("#FBFBFB", false)] {
        let (doc, root) =
            doc(&format!(r##"<Frame w=300 h=60 fill="#fff" clip><Rect x=10 y=10 w=240 h=20 fill="{fill}"/></Frame>"##));
        let c = Composition::new(&doc, &NoImages, None).layer(doc.children(root)[0]).unwrap();
        assert_eq!((c.visible, c.faint > 0), (0, faint), "{fill}: {c:?}");
    }
    let cover = r##"<Rect x=0 y=0 w=300 h=60 fill="#fff"/>"##;
    assert_eq!(row(blue, cover), Some(false), "covered by a later layer");
    assert_eq!(row(blue, &cover.replace("w=300", "w=200")), Some(true), "only partly covered");
    assert_eq!(row(blue, &cover.replace("/>", " opacity=0.5/>")), Some(true), "seen through a translucent layer");
}

/// The person sees an uncoloured page on the editor's canvas, whatever its
/// theme. Exports keep alpha. Only a page's own colour is a known backdrop.
#[test]
fn an_uncoloured_page_shows_paint_on_any_canvas_and_a_coloured_one_judges_against_its_colour() {
    let (white, _) = doc(r##"<Rect x=10 y=10 w=40 h=20 fill="#FFFFFF"/>"##);
    assert_eq!(shows(&white, white.children(white.pages()[0])[0]), Some(true));
    let (mut doc, rect) = doc(r##"<Rect x=10 y=10 w=40 h=20 fill="#1E1E1E"/>"##);
    assert_eq!(shows(&doc, rect), Some(true));
    let page = doc.pages()[0];
    let dark = vangogh_schema::Color::from_hex("#1E1E1E").unwrap();
    doc.apply(Transaction::new(vec![Op::set(page, "page.background", dark)], Actor::System, "Background")).unwrap();
    assert_eq!(shows(&doc, rect), Some(false));
}

#[test]
fn a_restricted_reader_composes_only_what_it_may_read() {
    let (doc, root) = doc(r##"<Frame w=300 h=60 fill="#fff" clip><Frame name="Outer" w=300 h=60 fill="none">
        <Frame name="Visible" x=0 y=0 w=300 h=40 fill="none"><Rect x=10 y=10 w=240 h=20 fill="#285097"/></Frame>
        <Rect name="Cover" x=0 y=0 w=300 h=60 fill="#fff"/>
    </Frame></Frame>"##);
    let outer = doc.children(root)[0];
    let (view, cover) = (doc.children(outer)[0], doc.children(outer)[1]);
    let row = doc.children(view)[0];
    assert_eq!(shows(&doc, row), Some(false), "the whole export");
    let selection = [view];
    let restricted = Composition::new(&doc, &NoImages, Some(&selection));
    assert!(restricted.layer(row).is_ok_and(|c| c.visible > 0), "the cover is outside the view");
    assert_eq!(restricted.layer(cover), Err(Unavailable::Unreadable), "unreadable layers are never measured");
    // A reader who may also read around the view composes all it may read.
    for selection in [[view, outer], [outer, view], [view, root]] {
        let wider = Composition::new(&doc, &NoImages, Some(&selection));
        assert_eq!(wider.layer(row).map(|c| c.visible > 0), Ok(false), "{selection:?}");
    }
}

/// A mask, a layer inside one and a boolean's operand shape other paint and
/// never show their own. They are neither subjects nor heads to judge.
#[test]
fn layers_that_only_shape_others_supply_no_evidence() {
    let line = r##"<Line name="Link" x1=20 y1=50 x2=150 y2=50 stroke="#1460CC" strokeWeight=4 endCap="arrow"/>"##;
    let rect = r##"<Rect name="Row" x=10 y=10 w=200 h=20 fill="#285097"/>"##;
    let after = r##"<Rect x=0 y=0 w=240 h=100 fill="#E8813A"/>"##;
    for (name, body) in [
        ("mask", format!("{}{after}", line.replace("/>", " mask/>"))),
        ("inside a mask", format!(r#"<Group mask>{line}{rect}</Group>{after}"#)),
        ("operand", format!(r#"<Boolean op="union">{line}{rect}</Boolean>"#)),
    ] {
        let (doc, screen) = doc(&format!(r##"<Screen w=240 h=100 fill="#FFFFFF">{body}</Screen>"##));
        let named = |name: &str| doc.subtree(screen).into_iter().find(|id| doc.get(*id).unwrap().name == name).unwrap();
        let composition = Composition::new(&doc, &NoImages, None);
        assert_eq!(composition.cap(named("Link"), 1), None, "{name}");
        if name != "mask" {
            assert_eq!(composition.layer(named("Row")), Err(Unavailable::ShapesOthers), "{name}");
        }
    }
}

#[test]
fn a_missing_image_supplies_no_evidence() {
    struct Missing;
    impl ImageSource for Missing {
        fn image(&self, _: &str) -> Option<vangogh_render::skia_safe::Image> {
            None
        }
    }
    let (doc, root) =
        doc(r##"<Frame w=300 h=60 fill="#fff" clip><Rect x=10 y=10 w=240 h=20 fill="#285097"/></Frame>"##);
    let row = doc.children(root)[0];
    assert!(Composition::new(&doc, &Missing, None).layer(row).is_ok_and(|c| c.visible > 0), "no image drawn");
    let mut doc = doc;
    let mut ids = IdGen::for_session(2, &doc);
    let place = json!({"parent": root, "hash": "0".repeat(64), "width": 300, "height": 60});
    Registry::standard().exec(&mut doc, &mut ids, Actor::System, "image.place", place).unwrap();
    assert_eq!(
        Composition::new(&doc, &Missing, None).layer(row),
        Err(Unavailable::Image),
        "an unloaded image may cover it"
    );
}

/// The head's own footprint, and how much of it the final image shows.
#[test]
fn an_end_cap_shows_what_the_composition_leaves_of_it() {
    let line = r##"<Line name="Link" x1=20 y1=50 x2=150 y2=50 stroke="#1460CC" strokeWeight=4 endCap="arrow"/>"##;
    let case = |before: &str, after: &str| {
        let (doc, root) = doc(&format!(r##"<Screen w=240 h=100 fill="#FFFFFF">{before}{line}{after}</Screen>"##));
        let link = *doc.children(root).iter().find(|id| doc.get(**id).unwrap().name == "Link").unwrap();
        let at = |scale| Composition::new(&doc, &NoImages, None).at_scale(scale).cap(link, 1);
        (at(1.), at(2.))
    };
    let share = |e: Option<vangogh_render::CapEvidence>| e.map(|e| f64::from(e.visible) / f64::from(e.footprint));
    let (one, two) = case("", "");
    assert_eq!(share(one), Some(1.));
    assert!(two.unwrap().footprint > 3 * one.unwrap().footprint, "{one:?} {two:?}");
    for (name, before, after) in [
        ("same colour", r##"<Rect x=130 y=20 w=80 h=60 fill="#1460CC"/>"##, ""),
        ("covered later", "", r##"<Rect x=130 y=20 w=80 h=60 fill="#E8813A"/>"##),
        ("clipped", "", ""),
    ] {
        let (one, two) = if name == "clipped" {
            let (doc, root) = doc(&format!(
                r##"<Screen w=240 h=100 fill="#FFFFFF"><Frame w=130 h=100 clip fill="none">{line}</Frame></Screen>"##
            ));
            let link = doc.children(doc.children(root)[0])[0];
            let at = |scale| Composition::new(&doc, &NoImages, None).at_scale(scale).cap(link, 1);
            (at(1.), at(2.))
        } else {
            case(before, after)
        };
        assert_eq!((share(one), share(two)), (Some(0.), Some(0.)), "{name}");
    }
    let (veiled, _) = case("", r##"<Rect x=0 y=0 w=240 h=100 fill="#FFFFFF" opacity=0.5/>"##);
    assert_eq!(share(veiled), Some(1.), "seen through a translucent layer");
    // The head's shape does not depend on its paint's alpha: a translucent
    // stroke is judged by what it shows.
    for (stroke, shown) in [("#1460CC66", true), ("#1460CC05", false)] {
        let body = line.replace("#1460CC", stroke);
        let (doc, root) = doc(&format!(r##"<Screen w=240 h=100 fill="#FFFFFF">{body}</Screen>"##));
        let evidence = Composition::new(&doc, &NoImages, None).cap(doc.children(root)[0], 1);
        assert_eq!(evidence.map(|e| e.footprint), one.map(|e| e.footprint), "{stroke}");
        assert_eq!(share(evidence).map(|s| s >= 0.9), Some(shown), "{stroke}: {evidence:?}");
    }
    // Only a cap that is drawn can be judged.
    for body in [line.replace("/>", " hidden/>"), line.replace(r##"stroke="#1460CC""##, r#"stroke="none""#)] {
        let (doc, root) = doc(&format!(r##"<Screen w=240 h=100 fill="#FFFFFF">{body}</Screen>"##));
        let link = doc.children(root)[0];
        assert_eq!(Composition::new(&doc, &NoImages, None).cap(link, 1), None, "{body}");
        assert_eq!(Composition::new(&doc, &NoImages, None).cap(link, 0), None, "no start cap");
    }
    // A screen's export draws without the section around it.
    let (doc, section) = doc(&format!(
        r##"<Section w=300 h=140 hidden><Screen x=20 y=20 w=240 h=100 fill="#FFFFFF">{line}</Screen></Section>"##
    ));
    let link = doc.children(doc.children(section)[0])[0];
    assert_eq!(share(Composition::new(&doc, &NoImages, None).cap(link, 1)), Some(1.), "inside a hidden section");
}
