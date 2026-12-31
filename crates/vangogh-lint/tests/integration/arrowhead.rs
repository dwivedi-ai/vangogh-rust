//! Presence is about a particular painted endpoint. Neither the line box
//! nor the color at the tip can establish visibility.
use crate::common::{exec, only_default};
use serde_json::json;
use std::sync::Mutex;
use vangogh_doc::Doc;
use vangogh_lint::{CapSample, Config, Finding, Provider, lint};
use vangogh_schema::NodeId;

const RULE: &str = "structure/hidden-arrowhead";
const ARROW: &str =
    r##"<Line name="Flow" x1=80 y1=24 x2=80 y2=124 stroke="#1460CC" strokeWeight=3 endCap="arrow" absolute/>"##;
const BLOCK: &str = r##"<Rect name="Card" x=16 y=112 w=128 h=56 fill="#1460CC" absolute/>"##;

fn scene(attrs: &str, body: &str) -> Doc {
    let mut doc = Doc::new_with_page("Page");
    let markup = format!(r##"<Screen name="Flow" w=160 h=176 fill="#fff" {attrs}>{body}</Screen>"##);
    exec(&mut doc, "markup.apply", json!({"markup":markup,"parent":"0:1"}));
    doc
}

fn findings(body: &str) -> Vec<Finding> {
    only_default(&scene("", body), RULE)
}

fn one(body: &str, end: &str, reason: &str) {
    let results = findings(body);
    assert_eq!(results.len(), 1, "{body}: {results:?}");
    assert_eq!(results[0].data["endpoint"], end);
    assert_eq!(results[0].data["reason"], reason);
    assert!(results[0].fix.is_none());
}

#[test]
fn exact_open_head_includes_wings_and_round_stroke() {
    for arrow in [ARROW.to_owned(), ARROW.replace("absolute", r#"dash="7 5" startCap="arrow" absolute"#)] {
        one(&format!("{BLOCK}{arrow}"), "end", "samePaint");
        for block in [
            BLOCK.replace("112", "112.25"), // tip inside, back edge of a wing outside
            BLOCK.replace("112", "124"),
            BLOCK.replace("1460CC", "1462CC"),
            BLOCK.replace("absolute", "opacity=0.9"),
            BLOCK.replace("absolute", r##"stroke="#fff" strokeWeight=4"##),
            BLOCK.replace("x=16", "x=72").replace("absolute", "radius=24"),
        ] {
            assert!(findings(&format!("{block}{arrow}")).is_empty(), "{block}");
        }
    }
    let upward = ARROW.replace("y1=24", "y1=124").replace("y2=124", "y2=24").replace("endCap", "startCap");
    one(&format!("{BLOCK}{upward}"), "start", "samePaint");
    let triangle = ARROW.replace("arrow", "triangleArrow");
    one(&format!("{}{triangle}", BLOCK.replace("112", "124")), "end", "samePaint");
}

#[test]
fn paint_order_and_opacity_apply_at_their_own_level() {
    let gold = BLOCK.replace("1460CC", "FD9224");
    one(&format!("{ARROW}{gold}"), "end", "covered");
    let rev = r#"layout="horizontal" reverseZ=true"#;
    assert!(only_default(&scene(rev, &format!("{ARROW}{gold}")), RULE).is_empty());
    assert_eq!(only_default(&scene(rev, &format!("{gold}{ARROW}")), RULE)[0].data["reason"], "covered");
    for style in ["hidden", "opacity=0", "opacity=0.9", r#"blend="multiply""#] {
        assert!(findings(&format!("{ARROW}{}", gold.replace("absolute", style))).is_empty(), "{style}");
    }
    one(&format!("<Frame w=160 h=176 opacity=0.4>{BLOCK}{ARROW}</Frame>"), "end", "samePaint");
    one(&format!("{}{ARROW}", BLOCK.replace("#1460CC", "#fff #1460CC")), "end", "samePaint");
    assert!(findings(&format!("{BLOCK}{}", ARROW.replace("#1460CC", "#fff #1460CC"))).is_empty());
    one(
        &format!("{}{ARROW}", BLOCK.replace("#1460CC", "linear-gradient(90deg, #1460CC, #1460CC)")),
        "end",
        "samePaint",
    );
    assert!(
        findings(&format!("{}{ARROW}", BLOCK.replace("#1460CC", "linear-gradient(90deg, #1460CC, #fff)"))).is_empty()
    );
}

#[test]
fn clips_masks_borders_and_intervening_paint() {
    let mask = r##"<Rect w=160 h=98 fill="#fff" mask="alpha"/>"##;
    one(&format!("{mask}{ARROW}"), "end", "mask");
    assert!(findings(&format!("{ARROW}{mask}{BLOCK}")).is_empty());
    one(&format!("<Frame w=160 h=102 clip=true>{ARROW}</Frame>"), "end", "clip");
    let frame = r##"<Frame w=160 h=132 stroke="#111" strokeWeight=24>"##;
    one(&format!("{frame}{ARROW}</Frame>"), "end", "border");
    for change in ["strokeWeight=14", r#"strokeWeight=24 dash="6 6""#] {
        assert!(findings(&format!("{}{ARROW}</Frame>", frame.replace("strokeWeight=24", change))).is_empty());
    }
    let highlight = r##"<Rect x=72 y=110 w=16 h=20 fill="#fff"/>"##;
    let view = |clip| format!("{BLOCK}<Frame w=160 h=98 clip={clip}>{highlight}</Frame>{ARROW}");
    one(&view(true), "end", "samePaint");
    assert!(findings(&view(false)).is_empty());
}

#[test]
fn a_vertical_lines_footprint_extends_beyond_its_zero_width_box() {
    let mut doc = scene("", &format!(r##"{BLOCK}<Rect name="Wing" x=71 y=111 w=6 h=6 fill="#fff"/>{ARROW}"##));
    let children = doc.children(doc.children(doc.pages()[0])[0]);
    let (wing, flow) = (children[1], children[2]);
    assert!(only_default(&doc, RULE).is_empty());
    exec(&mut doc, "node.delete", json!({"ids":[wing]}));
    let cfg = Config::default();
    let scoped = lint(&doc, Some(&[flow]), &cfg, &());
    assert!(scoped.iter().any(|f| f.rule == RULE && f.node_id == flow));
    let off = Config::from_json(r#"{"rules":{"structure/hidden-arrowhead":"off"}}"#).unwrap();
    assert!(!lint(&doc, None, &off, &()).iter().any(|f| f.rule == RULE));
}

#[test]
fn the_sibling_border_paints_after_its_own_children() {
    let frame = r##"<Frame w=160 h=132 stroke="#fff" strokeWeight=24>"##;
    let blue = frame.replace("#fff", "#1460CC");
    let white = BLOCK.replace("1460CC", "FFFFFF");
    assert!(findings(&format!("{frame}{BLOCK}</Frame>{ARROW}")).is_empty());
    let dashed = frame.replace("24", r#"24 dash="4 1""#);
    assert!(findings(&format!("{dashed}{BLOCK}</Frame>{ARROW}")).is_empty());
    one(&format!("{blue}{white}</Frame>{ARROW}"), "end", "samePaint");
    one(&format!("{blue}{BLOCK}</Frame>{ARROW}{white}"), "end", "covered");
}

#[test]
fn an_exported_screen_stands_alone_inside_its_section() {
    let arrow = format!(r#"<Screen w=160 h=176>{BLOCK}{ARROW}</Screen>"#);
    let cover = BLOCK.replace("1460CC", "FFFFFF");
    let mask = BLOCK.replace("absolute", r#"mask="alpha""#);
    for (attrs, before, after) in [
        ("", "", cover.as_str()),
        ("", mask.as_str(), ""),
        ("opacity=0", "", ""),
        ("hidden", "", ""),
        (r#"blend="difference""#, "", ""),
    ] {
        let mut doc = Doc::new_with_page("Page");
        let markup = format!(r#"<Section w=256 h=256 {attrs}>{before}{arrow}{after}</Section>"#);
        exec(&mut doc, "markup.apply", json!({"markup":markup,"parent":"0:1"}));
        let result = only_default(&doc, RULE);
        assert_eq!(result.len(), 1, "{markup}: {result:?}");
        assert_eq!(result[0].data["reason"], "samePaint", "{markup}");
    }
}

#[test]
fn effects_can_carry_the_tip_back_inside_a_clip_or_mask() {
    let arrow = ARROW.replace("absolute", r##"absolute shadow="0 -32 0 0 #DD511C""##);
    for scene in [
        format!("<Frame w=160 h=102 clip=true>{arrow}</Frame>"),
        format!(r##"<Rect w=160 h=98 fill="#fff" mask="alpha"/>{arrow}"##),
    ] {
        assert!(findings(&scene).is_empty(), "{scene}");
    }
}

#[test]
fn vector_endpoints_keep_the_authored_vertex_index() {
    let bent = r##"<Vector name="Flow" x=60 y=24 d="M 0 0 L 20 20 L 20 100" fill="none" stroke="#1460CC" strokeWeight=3 endCap="arrow"/>"##;
    one(&format!("{BLOCK}{bent}"), "vertex 2", "samePaint");
    assert!(findings(&format!("{}{bent}", BLOCK.replace("#1460CC", "#fff"))).is_empty());
}

/// A host that answers every rendered end with one sample per scale and
/// records the scale of each end it was asked to render.
struct Renders {
    one: Option<CapSample>,
    two: Option<CapSample>,
    asked: Mutex<Vec<f32>>,
}

impl Provider for Renders {
    fn caps(&self, _: &Doc, ends: &[(NodeId, usize)], scale: f32) -> Vec<Option<CapSample>> {
        self.asked.lock().unwrap().extend(ends.iter().map(|_| scale));
        vec![if scale > 1. { self.two } else { self.one }; ends.len()]
    }
}

const HIDDEN: Option<CapSample> = Some(CapSample { footprint: 40, visible: 4, faint: 3 });
const SHOWN: Option<CapSample> = Some(CapSample { footprint: 40, visible: 30, faint: 0 });
/// A tenth changes clearly and a third noticeably in some renderers only.
const FAINT: Option<CapSample> = Some(CapSample { footprint: 40, visible: 4, faint: 10 });

fn rendered(body: &str, one: Option<CapSample>, two: Option<CapSample>) -> (Vec<Finding>, Vec<f32>) {
    let host = Renders { one, two, asked: Mutex::default() };
    let found =
        lint(&scene("", body), None, &Config::default(), &host).into_iter().filter(|f| f.rule == RULE).collect();
    (found, host.asked.into_inner().unwrap())
}

/// Geometry settles the hidden heads it can prove, without rendering. The
/// host renders every other end, and at 2x only those 1x did not show: a
/// different colour shows only if its pixels change clearly in every renderer.
#[test]
fn geometry_first_then_the_rendered_composition() {
    let (found, asked) = rendered(ARROW, SHOWN, HIDDEN);
    assert!(found.is_empty() && asked == [1.], "drawn last on a contrasting paint: {found:?} {asked:?}");
    let (found, asked) = rendered(&format!("{BLOCK}{ARROW}"), SHOWN, SHOWN);
    assert_eq!((found.len(), found[0].data["reason"].as_str(), asked.len()), (1, Some("samePaint"), 0));
    let gradient = BLOCK.replace("#1460CC", "linear-gradient(90deg, #1460CC, #fff)");
    let unknown = format!("{gradient}{ARROW}");
    for (one, two, scales, reason) in [
        (SHOWN, HIDDEN, vec![1.], None),
        (HIDDEN, SHOWN, vec![1., 2.], None),
        (FAINT, SHOWN, vec![1., 2.], None),
        (HIDDEN, HIDDEN, vec![1., 2.], Some("rendered")),
        (None, HIDDEN, vec![1., 2.], Some("rendered")),
        (FAINT, FAINT, vec![1., 2.], Some("faint")),
        (HIDDEN, FAINT, vec![1., 2.], Some("faint")),
        (FAINT, HIDDEN, vec![1., 2.], Some("faint")),
        (None, None, vec![1., 2.], None),
    ] {
        let (found, asked) = rendered(&unknown, one, two);
        assert_eq!((asked, found.len()), (scales, usize::from(reason.is_some())), "{one:?} {two:?}");
        if let Some(f) = found.first() {
            assert_eq!((&f.data["endpoint"], f.data["reason"].as_str()), (&json!("end"), reason));
            assert_eq!(f.message.contains("too faint"), reason == Some("faint"), "{}", f.message);
        }
    }
}

/// A connector its export does not draw has no head to lose: hidden or
/// fully transparent, itself or in a group up to its screen.
#[test]
fn a_connector_that_is_not_drawn_is_not_judged() {
    let gradient = BLOCK.replace("#1460CC", "linear-gradient(90deg, #1460CC, #fff)");
    for body in [
        ARROW.replace("absolute", "absolute opacity=0"),
        format!("<Group opacity=0>{ARROW}</Group>"),
        format!("<Group hidden>{ARROW}</Group>"),
    ] {
        let (found, asked) = rendered(&format!("{gradient}{body}"), HIDDEN, HIDDEN);
        assert!(found.is_empty() && asked.is_empty(), "{body}: {found:?} {asked:?}");
    }
    let (found, _) = rendered(&format!("{gradient}<Group opacity=0.5>{ARROW}</Group>"), HIDDEN, HIDDEN);
    assert_eq!(found.len(), 1, "a faded group still draws its connector");
}
