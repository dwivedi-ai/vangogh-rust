//! Per-rule tests: each rule fires where it should (positive) and stays quiet where it shouldn't
//! (negative). Every test also checks that the fixes it got are valid commands.

use crate::common;

use common::*;
use serde_json::json;
use vangogh_doc::Doc;
use vangogh_lint::*;
use vangogh_schema::{
    Affine, Color, Device, GradientKind, NodeId, NodeKind, Paint, Role, Semantics, TextRun, TextStyle,
};

/// Give `id` a role and label (the document's semantics).
fn sem(b: &mut B, id: NodeId, role: Role, label: Option<&str>) {
    b.n(id).semantics =
        Some(Box::new(Semantics { role: Some(role), label: label.map(Into::into), ..Default::default() }));
}

const IMG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Findings of `rule` with fixes checked against the registry.
fn check(doc: &Doc, rule: &str, provider: &dyn Provider) -> Vec<Finding> {
    let f = only(doc, rule, provider);
    assert_fixes_valid(doc, &f);
    f
}

fn ids(f: &[Finding]) -> Vec<NodeId> {
    f.iter().map(|f| f.node_id).collect()
}

fn phone() -> (B, NodeId) {
    let mut b = B::new();
    let s = b.screen("Screen", 390.0, 844.0, Device::Phone);
    (b, s)
}

mod contrast {
    use super::*;
    const R: &str = "contrast/text";

    #[test]
    fn light_gray_on_white_fails_and_the_fix_passes() {
        let (mut b, s) = phone();
        let t = b.text(s, "Muted", 20.0, 20.0, 60.0, 20.0, 16.0, "#AAAAAA");
        let ok = b.text(s, "Body", 20.0, 60.0, 60.0, 20.0, 16.0, "#333333");
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].severity, Severity::Error);
        assert_eq!(f[0].data["ratio"], 2.32);
        apply_fix(&mut doc, &f[0]);
        assert!(check(&doc, R, &()).is_empty());
        let _ = ok;
    }

    #[test]
    fn reverse_z_uses_the_paint_behind_the_text_but_keeps_findings_in_document_order() {
        let (mut b, s) = phone();
        let title = b.text(s, "Title", 10.0, 10.0, 60.0, 20.0, 16.0, "#000000");
        let card = b.add(s, NodeKind::Frame, "Card", 0.0, 40.0, 80.0, 80.0);
        b.n(card).auto_layout = Some(vangogh_schema::AutoLayout { reverse_z: true, ..Default::default() });
        let body = b.text(card, "Body", 10.0, 10.0, 60.0, 20.0, 16.0, "#000000");
        let note = b.text(card, "Note", 10.0, 50.0, 60.0, 20.0, 16.0, "#000000");
        b.rect(s, "Panel", 0.0, 0.0, 80.0, 120.0, "#000000");
        b.n(s).auto_layout = Some(Default::default());
        assert!(check(&b.build(), R, &()).is_empty());
        b.n(s).auto_layout.as_mut().unwrap().reverse_z = true;
        assert_eq!(ids(&check(&b.build(), R, &())), [title, body, note]);
    }

    #[test]
    fn a_mask_clips_its_stack_without_becoming_the_text_background() {
        use vangogh_schema::MaskType;

        let (mut b, s) = phone();
        b.n(s).auto_layout = Some(vangogh_schema::AutoLayout { reverse_z: true, ..Default::default() });
        let card = b.group(s, "Card", 0.0, 0.0, 160.0, 60.0);
        let t = b.text(card, "Hello", 12.0, 12.0, 68.0, 24.0, 20.0, "#FFFFFF");
        let m = b.rect(s, "Window", 0.0, 0.0, 160.0, 60.0, "#000000");
        for kind in [MaskType::Alpha, MaskType::Vector] {
            b.n(m).mask = Some(kind);
            let findings = check(&b.build(), R, &());
            assert_eq!(ids(&findings), [t]);
            assert_eq!(findings[0].data["ratio"], 1.0);
        }
        b.n(m).mask = Some(MaskType::Alpha);
        b.n(m).opacity = 0.3;
        let findings = check(&b.build(), R, &());
        assert_eq!(findings[0].severity, Severity::Info);
        assert_eq!(findings[0].data["reason"], "mask");
        assert!(findings[0].fix.is_none());
        b.n(m).visible = false;
        assert_eq!(check(&b.build(), R, &())[0].data["ratio"], 1.0);
    }

    #[test]
    fn partial_mask_behind_text_cannot_certify_contrast() {
        let (mut b, s) = phone();
        let badge = b.group(s, "Badge", 0.0, 0.0, 160.0, 60.0);
        let mask = b.rect(badge, "Left half", 0.0, 0.0, 80.0, 60.0, "#000000");
        b.n(mask).mask = Some(vangogh_schema::MaskType::Alpha);
        b.rect(badge, "Dark", 0.0, 0.0, 160.0, 60.0, "#000000");
        let t = b.text(s, "Hello", 12.0, 12.0, 130.0, 24.0, 20.0, "#FFFFFF");
        let findings = check(&b.build(), R, &());
        assert_eq!(ids(&findings), [t]);
        assert_eq!(findings[0].data["reason"], "mask");
        b.n(mask).visible = false;
        assert!(check(&b.build(), R, &()).is_empty());
    }

    #[test]
    fn components_are_backgrounds_like_frames() {
        // Dark text on a dark main component: its fill is what the text sits on (instances
        // take the same path: both are frame-like).
        let (mut b, s) = phone();
        let c = b.add(s, NodeKind::Component, "Card", 0.0, 0.0, 200.0, 100.0);
        b.n(c).component = Some(Default::default());
        b.fill(c, "#222222");
        let t = b.text(c, "Title", 20.0, 20.0, 60.0, 20.0, 16.0, "#333333");
        assert_eq!(ids(&check(&b.build(), R, &())), [t]);
    }

    /// A Button set on a dark canvas (#1E1E1E), one variant per `(name, fill)` (`None` = no fill),
    /// each with a label colored `label`, after the layers `more` adds (their ids); the doc, the
    /// variants by name and those ids.
    fn button_set(
        variants: &[(&str, Option<Paint>)],
        label: &str,
        more: impl FnOnce(&mut B) -> Vec<NodeId>,
    ) -> (Doc, Vec<(String, NodeId)>, Vec<NodeId>) {
        let mut b = B::new();
        let extra = more(&mut b);
        let p = b.page();
        b.n(p).page.as_mut().unwrap().background = Some(hex("#1E1E1E"));
        let mut frames = vec![];
        for (k, (name, fill)) in variants.iter().enumerate() {
            let f = b.frame(p, name, 0.0, k as f64 * 60.0, 120.0, 40.0);
            b.n(f).fills = fill.iter().cloned().collect();
            b.text(f, "Save", 16.0, 10.0, 60.0, 20.0, 16.0, label);
            frames.push(f);
        }
        let mut doc = b.build();
        let mains = exec(&mut doc, "component.createMultiple", json!({ "ids": frames }));
        let set = exec(&mut doc, "componentSet.combineAsVariants", json!({ "ids": mains, "name": "Button" }))[0];
        let named = doc.children(set).iter().map(|c| (doc.get(*c).unwrap().name.clone(), *c)).collect();
        (doc, named, extra)
    }

    fn label_of(doc: &Doc, parent: NodeId) -> NodeId {
        *doc.children(parent).iter().find(|c| doc.get(**c).unwrap().kind == NodeKind::Text).unwrap()
    }

    fn variant(named: &[(String, NodeId)], name: &str) -> NodeId {
        named.iter().find(|(n, _)| n == name).unwrap().1
    }

    /// WCAG 1.4.3 exempts inactive components: a disabled variant's text, and its instances',
    /// isn't checked; the same text in any other state, or merely named or colored "disabled",
    /// is.
    #[test]
    fn disabled_controls_are_exempt() {
        let white = Some(Paint::solid(Color::WHITE));
        let (mut doc, named, extra) = button_set(
            &[("State=default", white.clone()), ("State=disabled", white.clone()), ("State=hover", white)],
            "#AAAAAA",
            |b| {
                let p = b.page();
                let screen = b.frame(p, "Screen", 400.0, 0.0, 390.0, 300.0);
                b.fill(screen, "#FFFFFF");
                let named_disabled = b.frame(screen, "Disabled", 20.0, 140.0, 120.0, 40.0);
                vec![screen, b.text(named_disabled, "Later", 8.0, 8.0, 60.0, 20.0, 16.0, "#AAAAAA")]
            },
        );
        let (screen, gray) = (extra[0], extra[1]);
        let (default, disabled) = (variant(&named, "State=default"), variant(&named, "State=disabled"));
        let off =
            exec(&mut doc, "instance.create", json!({ "component": disabled, "parent": screen, "x": 20, "y": 20 }))[0];
        let on =
            exec(&mut doc, "instance.create", json!({ "component": default, "parent": screen, "x": 20, "y": 80 }))[0];
        let mut got = ids(&check(&doc, R, &()));
        got.sort();
        let mut want =
            vec![label_of(&doc, default), label_of(&doc, variant(&named, "State=hover")), label_of(&doc, on), gray];
        want.sort();
        assert_eq!(got, want);
        let _ = off;
    }

    /// A main component's backdrop is its own fills, never the canvas under it: an opaque main is
    /// checked on its fill, a see-through one (a 12 % hover wash) can't be verified there, and
    /// its instances are checked against what is really under them.
    #[test]
    fn mains_are_their_own_backdrop_and_instances_their_placement() {
        let wash = Paint::Solid { color: hex("#6E56CF"), opacity: 0.12, visible: true };
        let (mut doc, named, extra) = button_set(
            &[
                ("State=default", Some(Paint::solid(hex("#EEEEEE")))),
                ("State=hover", Some(wash)),
                ("State=ghost", None),
            ],
            "#111111",
            |b| {
                let p = b.page();
                let light = b.frame(p, "Light", 400.0, 0.0, 300.0, 200.0);
                b.fill(light, "#FFFFFF");
                let dark = b.frame(p, "Dark", 800.0, 0.0, 300.0, 200.0);
                b.fill(dark, "#1E1E1E");
                vec![light, dark]
            },
        );
        let (light, dark) = (extra[0], extra[1]);
        let (default, hover, ghost) =
            (variant(&named, "State=default"), variant(&named, "State=hover"), variant(&named, "State=ghost"));
        // Dark text on the canvas color would fail; on the mains it is fine or unknown.
        let f = check(&doc, R, &());
        let mut infos: Vec<NodeId> =
            f.iter().filter(|f| f.data["reason"] == "seeThroughMain").map(|f| f.node_id).collect();
        infos.sort();
        assert_eq!(infos, [label_of(&doc, hover), label_of(&doc, ghost)]);
        assert!(f.iter().all(|f| f.severity == Severity::Info && f.data["verifiable"] == false), "{f:#?}");
        assert_eq!(
            f[0].data["backgroundNode"],
            json!(if f[0].node_id == label_of(&doc, hover) { hover } else { ghost }.to_string())
        );
        assert!(f[0].message.contains("see-through"), "{}", f[0].message);
        let _ = default;
        // Instances: on a light screen dark text passes; on a dark one it fails, composited.
        let mut placed = vec![];
        for (frame, main) in [(light, hover), (light, ghost), (dark, hover), (dark, ghost)] {
            placed.push(
                exec(
                    &mut doc,
                    "instance.create",
                    json!({ "component": main, "parent": frame, "x": 20, "y": 20 + 60 * (placed.len() % 2) }),
                )[0],
            );
        }
        let errors: Vec<Finding> = check(&doc, R, &()).into_iter().filter(|f| f.severity == Severity::Error).collect();
        let mut got = ids(&errors);
        got.sort();
        let mut want = vec![label_of(&doc, placed[2]), label_of(&doc, placed[3])];
        want.sort();
        assert_eq!(got, want);
        let on_wash = errors.iter().find(|f| f.node_id == label_of(&doc, placed[2])).unwrap();
        // #6E56CF at 12 % over #1E1E1E.
        assert_eq!(on_wash.data["background"], "#282533");
    }

    /// The main's own layers are its backdrop, but not a frame or the page it sits in.
    #[test]
    fn a_main_inside_a_frame_ignores_the_frame() {
        let (mut b, s) = phone();
        b.fill(s, "#FFFFFF");
        let c = b.add(s, NodeKind::Component, "Chip", 0.0, 0.0, 200.0, 100.0);
        b.n(c).component = Some(Default::default());
        let bg = b.rect(c, "Bg", 0.0, 0.0, 200.0, 100.0, "#222222");
        let t = b.text(c, "Tag", 20.0, 20.0, 60.0, 20.0, 16.0, "#333333");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].severity, Severity::Error);
        assert_eq!(f[0].data["backgroundLayers"], json!([bg.to_string()]));
        b.n(bg).visible = false;
        let f = check(&b.build(), R, &());
        assert_eq!((f.len(), f[0].data["reason"].as_str()), (1, Some("seeThroughMain")));
    }

    #[test]
    fn large_and_bold_text_use_the_large_threshold() {
        // #949494 on white is 3.03:1: enough for large text only.
        let (mut b, s) = phone();
        let big = b.text(s, "Big", 0.0, 0.0, 60.0, 30.0, 24.0, "#949494");
        let small = b.text(s, "Small", 0.0, 40.0, 60.0, 20.0, 18.0, "#949494");
        let bold = b.text(s, "Bold", 0.0, 80.0, 60.0, 20.0, 19.0, "#949494");
        b.n(bold).text.as_mut().unwrap().font_weight = 700;
        let bold18 = b.text(s, "Bold 18", 0.0, 120.0, 60.0, 20.0, 18.0, "#949494");
        b.n(bold18).text.as_mut().unwrap().font_weight = 700;
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [small, bold18]);
        assert_eq!(f[0].data["required"], 4.5);
        let _ = big;
        // AAA thresholds through config.
        let cfg = Config::from_json(r#"{"contrast": {"normal": 7, "large": 4.5}}"#).unwrap();
        let all = lint(&b.build(), None, &cfg, &());
        assert_eq!(all.iter().filter(|f| f.rule == R).count(), 4);
    }

    #[test]
    fn layer_opacity_lightens_text() {
        let (mut b, s) = phone();
        let t = b.text(s, "Faded", 0.0, 0.0, 60.0, 20.0, 16.0, "#000000");
        b.n(t).opacity = 0.3;
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["effectiveColor"], "#B2B2B2");
        // Ancestor opacity counts too.
        let (mut b, s) = phone();
        let g = b.frame(s, "Card", 0.0, 0.0, 200.0, 100.0);
        b.n(g).opacity = 0.3;
        b.text(g, "Faded", 10.0, 10.0, 60.0, 20.0, 16.0, "#000000");
        assert_eq!(check(&b.build(), R, &()).len(), 1);
    }

    #[test]
    fn filled_shapes_are_backdrops_that_cant_be_verified() {
        // White text on a dark badge drawn as a vector, boolean group, polygon or star: the
        // outline isn't hit-tested, so it can't be verified — never a confident 1:1 error whose
        // fix would make the text gray on dark.
        for kind in [NodeKind::Vector, NodeKind::BooleanOp, NodeKind::Polygon, NodeKind::Star] {
            let (mut b, s) = phone();
            let badge = b.add(s, kind, "Badge", 10.0, 10.0, 200.0, 60.0);
            b.fill(badge, "#0B3D91");
            let t = b.text(s, "Get started", 20.0, 20.0, 80.0, 20.0, 16.0, "#FFFFFF");
            let f = check(&b.build(), R, &());
            assert_eq!(ids(&f), [t], "{kind:?}");
            assert_eq!((f[0].severity, f[0].data["reason"].clone()), (Severity::Info, json!("shape")), "{kind:?}");
        }
        // A boolean group's operands are its one shape: they aren't backdrops of their own.
        let (mut b, s) = phone();
        let union = b.add(s, NodeKind::BooleanOp, "Badge", 10.0, 10.0, 200.0, 60.0);
        b.rect(union, "Part", 0.0, 0.0, 200.0, 60.0, "#FFFFFF");
        let f = check(&b.build(), R, &());
        assert!(f.is_empty(), "{f:?}");
    }

    #[test]
    fn text_clipped_out_of_view_is_not_judged() {
        // A dark band that clips its items: the one past its edge is drawn nowhere (on the white
        // screen it would be white on white).
        let (mut b, s) = phone();
        let band = b.frame(s, "Band", 0.0, 0.0, 200.0, 40.0);
        b.fill(band, "#111111");
        b.n(band).clips_content = true;
        let seen = b.text(band, "Shown", 10.0, 10.0, 60.0, 20.0, 16.0, "#111111");
        b.text(band, "Past the edge", 260.0, 10.0, 90.0, 20.0, 16.0, "#FFFFFF");
        assert_eq!(ids(&check(&b.build(), R, &())), [seen]);
    }

    #[test]
    fn only_the_part_a_clip_shows_is_judged() {
        // A poster bleeds its headline past its edge onto the page. Only the poster shows behind
        // the visible part; the page behind the clipped part is never seen with the text.
        let mut b = B::new();
        let p = b.page();
        b.n(p).page.as_mut().unwrap().background = Some(hex("#1E1E1E"));
        let poster = b.frame(p, "Poster", 0.0, 0.0, 400.0, 300.0);
        b.fill(poster, "#FF3B1F");
        b.n(poster).clips_content = true;
        let bleed = b.text(poster, "LOW", -60.0, 40.0, 240.0, 120.0, 96.0, "#1B0B3A");
        assert!(check(&b.build(), R, &()).is_empty());
        // Unclipped, the page shows behind part of it.
        b.n(poster).clips_content = false;
        let f = only(&b.build(), R, &());
        assert_eq!(ids(&f), [bleed]);
        assert!(f[0].message.contains("backgrounds that differ"), "{}", f[0].message);
    }

    #[test]
    fn a_section_is_a_backdrop() {
        // A dark section on the page, an unfilled frame in it: white text reads on the section.
        let mut b = B::new();
        let p = b.page();
        let sec = b.add(p, NodeKind::Section, "Dark", 0.0, 0.0, 400.0, 300.0);
        b.fill(sec, "#111111");
        let f = b.frame(sec, "Card", 20.0, 20.0, 300.0, 200.0);
        b.text(f, "On dark", 20.0, 20.0, 80.0, 20.0, 16.0, "#FFFFFF");
        assert!(check(&b.build(), R, &()).is_empty());
    }

    #[test]
    fn group_opacity_fades_the_group_as_a_whole() {
        // Black screen, a white card at 50 % opacity, black text on the card: the card and its
        // text fade together, so the text (#000000) shows on #808080 at 5.3:1 and passes. Fading
        // each of them by the card's opacity on its own would give #404040 on #808080 (2.6:1).
        let (mut b, s) = phone();
        b.fill(s, "#000000");
        let card = b.frame(s, "Card", 0.0, 0.0, 300.0, 100.0);
        b.fill(card, "#FFFFFF");
        b.n(card).opacity = 0.5;
        let t = b.text(card, "Title", 10.0, 10.0, 60.0, 20.0, 16.0, "#000000");
        assert!(check(&b.build(), R, &()).is_empty());
        // Gray text on the same card fails against the card's shown color, with a fix that passes
        // once applied (a fix that judged the text faded twice would claim no color can pass).
        b.n(t).fills = vec![Paint::solid(hex("#555555"))];
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["background"], "#808080");
        assert!(f[0].fix.as_ref().is_some_and(|x| x.available), "{:?}", f[0].fix);
        apply_fix(&mut doc, &f[0]);
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn covering_siblings_and_ancestors_form_the_background() {
        // White text on a dark card passes; the screen's white doesn't matter.
        let (mut b, s) = phone();
        b.rect(s, "Card", 10.0, 10.0, 300.0, 100.0, "#111827");
        let t = b.text(s, "On dark", 20.0, 20.0, 80.0, 20.0, 16.0, "#FFFFFF");
        assert!(check(&b.build(), R, &()).is_empty());
        // A card that covers only part of the text doesn't count: the text is on white.
        b.n(t).transform = Affine::translate(250.0, 20.0);
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["background"], "#FFFFFF");
        assert_eq!((f[0].severity, f[0].data["backgroundVaries"].clone()), (Severity::Info, json!(true)));
        // A shape drawn above the text doesn't count either.
        let (mut b, s) = phone();
        let t = b.text(s, "Under", 20.0, 20.0, 80.0, 20.0, 16.0, "#FFFFFF");
        b.rect(s, "Card", 10.0, 10.0, 300.0, 100.0, "#111827");
        assert_eq!(ids(&check(&b.build(), R, &())), [t]);
        // Hidden shapes don't count.
        let (mut b, s) = phone();
        let card = b.rect(s, "Card", 10.0, 10.0, 300.0, 100.0, "#111827");
        b.n(card).visible = false;
        let t = b.text(s, "On dark", 20.0, 20.0, 80.0, 20.0, 16.0, "#FFFFFF");
        assert_eq!(ids(&check(&b.build(), R, &())), [t]);
    }

    #[test]
    fn rounded_corners_and_ellipses_cover_only_their_shape() {
        let (mut b, s) = phone();
        let card = b.rect(s, "Pill", 0.0, 0.0, 200.0, 40.0, "#111827");
        b.n(card).corner_radius = 20.0;
        let corner = b.text(s, "Corner", 0.0, 0.0, 30.0, 12.0, 12.0, "#FFFFFF");
        let middle = b.text(s, "Middle", 60.0, 10.0, 60.0, 20.0, 12.0, "#FFFFFF");
        let dot = b.add(s, NodeKind::Ellipse, "Dot", 0.0, 100.0, 100.0, 100.0);
        b.fill(dot, "#111827");
        let in_dot = b.text(s, "In", 35.0, 140.0, 30.0, 20.0, 12.0, "#FFFFFF");
        let dot_corner = b.text(s, "Out", 0.0, 100.0, 20.0, 15.0, 12.0, "#FFFFFF");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [corner, dot_corner]);
        // Partly on the pill: the part on white fails, a hint. The dot's corner text is wholly
        // outside the ellipse (every sample is on white): an error.
        assert_eq!((f[0].severity, f[0].data["backgroundVaries"].clone()), (Severity::Info, json!(true)));
        assert_eq!(f[1].severity, Severity::Error);
        let _ = (middle, in_dot);
    }

    #[test]
    fn translucent_layers_blend() {
        // 50% black over white is #808080; black text on it is 5.3:1, #555 is 2.3:1.
        let (mut b, s) = phone();
        let scrim = b.rect(s, "Scrim", 0.0, 0.0, 390.0, 844.0, "#000000");
        b.n(scrim).fills = vec![Paint::Solid { color: Color::BLACK, opacity: 0.5, visible: true }];
        b.text(s, "Black", 10.0, 10.0, 60.0, 20.0, 16.0, "#000000");
        let gray = b.text(s, "Gray", 10.0, 40.0, 60.0, 20.0, 16.0, "#555555");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [gray]);
        assert_eq!(f[0].data["background"], "#808080");
        assert_eq!(f[0].data["backgroundLayers"], json!([scrim.to_string(), s.to_string()]));
    }

    #[test]
    fn images_blend_modes_and_gradient_text_are_reported_as_unverifiable() {
        let (mut b, s) = phone();
        let photo = b.rect(s, "Photo", 0.0, 300.0, 390.0, 200.0, "#000000");
        b.n(photo).fills = vec![Paint::image(IMG, 800, 600)];
        let on_image = b.text(s, "Caption", 20.0, 320.0, 60.0, 20.0, 16.0, "#FFFFFF");
        let gradient_text = b.text(s, "Fancy", 20.0, 600.0, 60.0, 20.0, 16.0, "#FFFFFF");
        b.n(gradient_text).fills = vec![Paint::gradient(GradientKind::Linear, Color::BLACK)];
        // An image under part of the text isn't guessed either.
        let half = b.rect(s, "Thumb", 0.0, 700.0, 100.0, 60.0, "#000000");
        b.n(half).fills = vec![Paint::image(IMG, 100, 60)];
        let straddling = b.text(s, "Beside the thumbnail", 60.0, 710.0, 120.0, 20.0, 16.0, "#111111");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [on_image, gradient_text, straddling]);
        assert!(f.iter().all(|f| f.severity == Severity::Info && f.fix.is_none() && f.data["verifiable"] == false));
        assert_eq!(f[0].data["reason"], "image");
        assert_eq!(f[0].data["backgroundNode"], photo.to_string());
        assert_eq!(f[1].data["reason"], "gradient");
        assert_eq!(f[2].data["backgroundNode"], half.to_string());
        assert!(f[0].message.contains("Can't verify"), "{}", f[0].message);
        // A severity override doesn't turn "can't verify" notes into errors.
        let cfg = Config::from_json(r#"{"rules": {"contrast/text": "error"}}"#).unwrap();
        assert!(lint(&b.build(), None, &cfg, &()).iter().all(|f| f.severity == Severity::Info));
        // A solid layer between the image and the text makes it checkable again.
        let (mut b, s) = phone();
        let photo = b.rect(s, "Photo", 0.0, 0.0, 390.0, 200.0, "#000000");
        b.n(photo).fills = vec![Paint::image(IMG, 800, 600)];
        b.rect(s, "Card", 10.0, 10.0, 200.0, 100.0, "#FFFFFF");
        let t = b.text(s, "Title", 20.0, 20.0, 60.0, 20.0, 16.0, "#FFFFFF");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].severity, Severity::Error);
    }

    #[test]
    fn rich_text_ranges_are_checked_and_fixed_per_range() {
        let (mut b, s) = phone();
        let t = b.text(s, "Total: 12 items", 10.0, 10.0, 120.0, 20.0, 16.0, "#111111");
        let light = TextStyle { fills: Some(vec![Paint::solid(hex("#BBBBBB"))]), ..TextStyle::default() };
        b.n(t).text.as_mut().unwrap().runs = vec![TextRun { start: 7, end: 9, style: light }];
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["range"], json!({ "start": 7, "end": 9 }));
        assert!(f[0].message.starts_with("Part of “Total: 12 items” (“12”)"), "{}", f[0].message);
        let fix = f[0].fix.as_ref().unwrap();
        assert_eq!(fix.command, "text.setRangeStyle");
        apply_fix(&mut doc, &f[0]);
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn text_on_the_page_uses_the_page_background() {
        let mut b = B::new();
        let p = b.page();
        b.n(p).page.as_mut().unwrap().background = Some(hex("#1E1E1E"));
        let t = b.text(p, "Note", 0.0, 0.0, 60.0, 20.0, 16.0, "#444444");
        let ok = b.text(p, "Readable", 0.0, 40.0, 60.0, 20.0, 16.0, "#DDDDDD");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [t]);
        assert!(f[0].message.contains("or lighter"), "{}", f[0].message);
        let _ = ok;
    }

    #[test]
    fn unreachable_target_gives_an_unavailable_fix() {
        let (mut b, s) = phone();
        let t = b.text(s, "Ghost", 0.0, 0.0, 60.0, 20.0, 16.0, "#AAAAAA");
        b.n(t).opacity = 0.2;
        let f = check(&b.build(), R, &());
        let fix = f[0].fix.as_ref().unwrap();
        assert!(!fix.available && fix.reason.as_deref().unwrap().contains("20% layer opacity"));
        assert_eq!(f[0].data["suggestedColor"], serde_json::Value::Null);
    }

    #[test]
    fn empty_and_invisible_text_is_skipped() {
        let (mut b, s) = phone();
        b.text(s, "   ", 0.0, 0.0, 60.0, 20.0, 16.0, "#EEEEEE");
        let hidden = b.text(s, "Hidden", 0.0, 40.0, 60.0, 20.0, 16.0, "#EEEEEE");
        b.n(hidden).visible = false;
        let none = b.text(s, "No fill", 0.0, 80.0, 60.0, 20.0, 16.0, "#EEEEEE");
        b.n(none).fills.clear();
        assert!(check(&b.build(), R, &()).is_empty());
    }
}

mod tap_target {
    use super::*;
    const R: &str = "accessibility/tap-target";

    #[test]
    fn small_named_and_button_shaped_targets_on_phones() {
        let (mut b, s) = phone();
        let close = b.frame(s, "Close button", 10.0, 10.0, 24.0, 24.0);
        let chip = b.frame(s, "Chip", 10.0, 100.0, 60.0, 28.0);
        b.fill(chip, "#EEEEEE");
        b.text(chip, "Filter", 8.0, 6.0, 44.0, 16.0, 12.0, "#111111");
        let big = b.frame(s, "Primary button", 10.0, 200.0, 200.0, 48.0);
        let label = b.text(s, "Terms link", 10.0, 300.0, 80.0, 16.0, 12.0, "#2563EB");
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [close, chip]);
        assert_eq!(f[0].data["detectedBy"], "name");
        assert_eq!(f[1].data["detectedBy"], "shape");
        assert_eq!(f[1].data["height"], 28.0);
        let _ = (big, label);
        for x in &f {
            apply_fix(&mut doc, x);
        }
        assert!(check(&doc, R, &()).is_empty());
        // The chip grew around its center; its label kept its place on the page.
        assert_eq!(doc.world_bounds(chip).unwrap(), vangogh_geometry::Rect::new(10.0, 92.0, 60.0, 44.0));
    }

    #[test]
    fn only_on_touch_screens() {
        let mut b = B::new();
        let d = b.screen("Desktop", 1440.0, 900.0, Device::Desktop);
        b.frame(d, "Close button", 10.0, 10.0, 24.0, 24.0);
        let c = b.screen("Custom", 1000.0, 900.0, Device::Custom);
        b.frame(c, "Close button", 10.0, 10.0, 24.0, 24.0);
        // A custom screen as narrow as a phone counts as a phone.
        let narrow = b.screen("Narrow", 375.0, 812.0, Device::Custom);
        let x = b.frame(narrow, "Close button", 10.0, 10.0, 24.0, 24.0);
        // A phone screen resized to 800 wide shows as custom (H1 D4): no phone rules.
        let resized = b.screen("Resized", 800.0, 852.0, Device::Phone);
        b.n(resized).screen.as_mut().unwrap().preset_id = Some("iphone-16".into());
        b.frame(resized, "Close button", 10.0, 10.0, 24.0, 24.0);
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [x]);
        // Configurable size and devices.
        let cfg = Config::from_json(r#"{"tapTarget": {"minSize": 24}}"#).unwrap();
        assert!(lint(&b.build(), None, &cfg, &()).iter().all(|f| f.rule != R));
        let cfg = Config::from_json(r#"{"tapTarget": {"devices": ["desktop"], "phoneMaxWidth": 0}}"#).unwrap();
        assert_eq!(lint(&b.build(), None, &cfg, &()).iter().filter(|f| f.rule == R).count(), 1);
    }

    #[test]
    fn parts_of_a_target_and_containers_are_not_targets() {
        let (mut b, s) = phone();
        let btn = b.frame(s, "Button", 10.0, 10.0, 30.0, 30.0);
        b.rect(btn, "Button bg", 0.0, 0.0, 30.0, 30.0, "#2563EB");
        b.frame(btn, "Inner button", 5.0, 5.0, 20.0, 20.0);
        b.frame(s, "Tab bar", 0.0, 800.0, 390.0, 20.0);
        b.frame(s, "Table", 0.0, 500.0, 30.0, 30.0);
        // Badges and tags look like small buttons but only inform.
        for (k, (name, h)) in [("New badge", 28.0), ("Status", 28.0), ("Frame 4", 18.0)].into_iter().enumerate() {
            let tag = b.frame(s, name, 100.0, 300.0 + k as f64 * 40.0, 48.0, h);
            b.fill(tag, "#DCFCE7");
            b.text(tag, "New", 8.0, 2.0, 30.0, 14.0, 12.0, "#14532D");
        }
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [btn]);
    }

    #[test]
    fn semantics_decide_when_present() {
        let (mut b, s) = phone();
        let icon = b.rect(s, "Gear", 10.0, 10.0, 20.0, 20.0, "#333333");
        let tab = b.frame(s, "Tab", 10.0, 100.0, 20.0, 20.0);
        let plain = b.build();
        sem(&mut b, icon, Role::Button, Some("Settings"));
        sem(&mut b, tab, Role::Heading, None);
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [icon]);
        assert_eq!(f[0].data["detectedBy"], "role");
        // Component names count too: an instance of IconButton/Small, and the main itself.
        let mut doc = plain;
        let main = exec(&mut doc, "component.create", json!({ "ids": [icon], "name": "IconButton/Small" }))[0];
        let inst = exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 10, "y": 200 }))[0];
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [main, tab, inst]);
        assert_eq!(f[0].data["detectedBy"], "component");
        assert_eq!(f[2].data["detectedBy"], "component");
    }

    #[test]
    fn groups_and_rotated_targets_get_no_fix() {
        let (mut b, s) = phone();
        let g = b.group(s, "Link group item", 10.0, 10.0, 30.0, 20.0);
        b.n(g).name = "Help link".into();
        b.rect(g, "Underline", 0.0, 19.0, 30.0, 1.0, "#2563EB");
        let r = b.frame(s, "Close button", 100.0, 10.0, 24.0, 24.0);
        b.n(r).transform = Affine::rotate(0.5).mul(&Affine::translate(100.0, 10.0));
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [g, r]);
        assert!(f.iter().all(|f| f.fix.is_none()));
    }
}

mod missing_semantics {
    use super::*;
    const R: &str = "accessibility/missing-semantics";

    #[test]
    fn runs_only_with_semantics_data() {
        let (mut b, s) = phone();
        b.frame(s, "Submit button", 10.0, 10.0, 200.0, 48.0);
        assert!(check(&b.build(), R, &()).is_empty());
    }

    #[test]
    fn interactive_without_role_and_roles_without_names() {
        let (mut b, s) = phone();
        let submit = b.frame(s, "Submit button", 10.0, 10.0, 200.0, 48.0);
        b.text(submit, "Submit", 80.0, 14.0, 40.0, 20.0, 16.0, "#FFFFFF");
        let photo = b.rect(s, "Team photo", 10.0, 100.0, 200.0, 100.0, "#888888");
        let icon_btn = b.frame(s, "Rectangle 4", 10.0, 300.0, 48.0, 48.0);
        let labelled = b.frame(s, "Share", 10.0, 400.0, 48.0, 48.0);
        let titled = b.frame(s, "Next", 10.0, 500.0, 120.0, 48.0);
        b.text(titled, "Next", 10.0, 10.0, 40.0, 20.0, 16.0, "#111111");
        let heading = b.text(s, "Welcome", 10.0, 600.0, 80.0, 30.0, 24.0, "#111111");
        sem(&mut b, heading, Role::Heading, None);
        sem(&mut b, photo, Role::Image, None);
        sem(&mut b, icon_btn, Role::Button, Some("  "));
        sem(&mut b, labelled, Role::Button, Some("Share"));
        sem(&mut b, titled, Role::Button, None);
        let doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [submit, photo, icon_btn]);
        assert_eq!(f[0].data["problem"], "noRole");
        let fix = f[0].fix.as_ref().unwrap();
        assert_eq!((fix.command.as_str(), fix.available), ("node.setProperties", true));
        // The role only: its visible text names it (a label copied from the text would go stale
        // when the text changes, WCAG 2.5.3).
        assert_eq!(fix.args, json!({ "ids": [submit], "properties": { "semantics": { "role": "button" } } }));
        assert_eq!(f[1].data["problem"], "noName");
        assert!(f[1].message.contains("alt text"), "{}", f[1].message);
        assert_eq!(
            f[1].fix.as_ref().unwrap().args["properties"]["semantics"],
            json!({ "role": "image", "alt": "Team photo" })
        );
        // A default name is no label suggestion.
        assert!(f[2].fix.is_none());
        // The fixes resolve their findings.
        for k in [0, 1] {
            let mut fixed = doc.clone();
            apply_fix(&mut fixed, &f[k]);
            assert!(check(&fixed, R, &()).iter().all(|g| g.node_id != f[k].node_id));
        }
        // Alt text names an image.
        let mut b2 = B::new();
        let s2 = b2.screen("S", 390.0, 844.0, Device::Phone);
        let photo2 = b2.rect(s2, "Hero", 0.0, 0.0, 100.0, 100.0, "#888888");
        b2.n(photo2).semantics =
            Some(Box::new(Semantics { role: Some(Role::Image), alt: Some("A beach".into()), ..Default::default() }));
        assert!(check(&b2.build(), R, &()).is_empty());
    }
}

mod spacing {
    mod stack;
    use super::*;
    const R: &str = "consistency/off-scale-spacing";

    #[test]
    fn snapping_wrapped_minima_preserves_distribution() {
        let (b, s) = phone();
        let mut doc = b.build();
        let mark = r#"<Frame w=100 h=120 layout="horizontal" wrap gap=11 crossGap=11 mainAlign="spaceBetween" wrapAlign="spaceBetween">
            <Rect w=40 h=20/><Rect w=40 h=20/><Rect w=40 h=20/><Rect w=40 h=20/>
        </Frame>"#;
        let id = exec(&mut doc, "markup.apply", json!({"parent":s,"markup":mark}))[0];
        let findings = check(&doc, R, &());
        assert_eq!(ids(&findings), [id]);
        apply_fix(&mut doc, &findings[0]);
        let al = doc.get(id).unwrap().auto_layout.as_ref().unwrap();
        assert_eq!((al.gap, al.cross_gap), (12., 12.));
        let last = doc.get(doc.children(id)[3]).unwrap();
        assert_eq!((last.transform.e, last.transform.f), (60., 100.));
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn grid_fix_only_sends_the_off_scale_axis() {
        let (b, s) = phone();
        let mut doc = b.build();
        let mark =
            r#"<Frame w=300 h=120 layout="grid" columns=8 rows=2 columnGap=11 rowGap=8><Rect w=20 h=20/></Frame>"#;
        let id = exec(&mut doc, "markup.apply", json!({"parent":s,"markup":mark}))[0];
        let findings = check(&doc, R, &());
        assert_eq!(ids(&findings), [id]);
        assert_eq!(findings[0].fix.as_ref().unwrap().args, json!({"ids":[id],"columnGap":12.0}));
        exec(&mut doc, "autoLayout.set", json!({"ids":[id],"columns":3,"rowGap":16}));
        apply_fix(&mut doc, &findings[0]);
        let grid = doc.get(id).unwrap().auto_layout.as_ref().unwrap().grid.as_ref().unwrap();
        assert_eq!((grid.columns.len(), grid.column_gap, grid.row_gap), (3, 12., 16.));
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn horizontal_rows_and_fix() {
        let (mut b, s) = phone();
        let row = b.frame(s, "Chips", 10.0, 10.0, 300.0, 32.0);
        b.rect(row, "A", 0.0, 0.0, 60.0, 32.0, "#EEEEEE");
        let second = b.rect(row, "B", 66.0, 0.0, 60.0, 32.0, "#EEEEEE");
        b.rect(row, "C", 134.0, 0.0, 60.0, 32.0, "#EEEEEE");
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [second]);
        assert_eq!(f[0].data["axis"], "horizontal");
        assert_eq!(f[0].data["suggested"], 8.0);
        assert_eq!(f[0].fix.as_ref().unwrap().args["gaps"][0]["from"], 6.0);
        assert_eq!(f[0].fix.as_ref().unwrap().args["gaps"][0]["to"], 8.0);
        apply_fix(&mut doc, &f[0]);
        assert_eq!(doc.get(second).unwrap().transform.e, 68.);
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn loose_layouts_are_not_stacks() {
        let (mut b, s) = phone();
        // Not aligned on any edge or center.
        let a = b.frame(s, "Loose", 0.0, 0.0, 390.0, 400.0);
        b.rect(a, "A", 0.0, 0.0, 50.0, 30.0, "#EEEEEE");
        b.rect(a, "B", 37.0, 43.0, 80.0, 30.0, "#EEEEEE");
        b.rect(a, "C", 5.0, 87.0, 20.0, 30.0, "#EEEEEE");
        // Only two items.
        let two = b.frame(s, "Two", 0.0, 400.0, 390.0, 200.0);
        b.rect(two, "A", 0.0, 0.0, 50.0, 30.0, "#EEEEEE");
        b.rect(two, "B", 0.0, 43.0, 50.0, 30.0, "#EEEEEE");
        // Overlapping.
        let over = b.frame(s, "Overlap", 0.0, 600.0, 390.0, 200.0);
        b.rect(over, "A", 0.0, 0.0, 50.0, 30.0, "#EEEEEE");
        b.rect(over, "B", 0.0, 25.0, 50.0, 30.0, "#EEEEEE");
        b.rect(over, "C", 0.0, 63.0, 50.0, 30.0, "#EEEEEE");
        // On scale, and a big section gap that isn't checked.
        let fine = b.frame(s, "Fine", 0.0, 0.0, 390.0, 400.0);
        b.rect(fine, "A", 0.0, 0.0, 50.0, 30.0, "#EEEEEE");
        b.rect(fine, "B", 0.0, 46.0, 50.0, 30.0, "#EEEEEE");
        b.rect(fine, "C", 0.0, 179.0, 50.0, 30.0, "#EEEEEE");
        // Screens side by side on a page aren't a stack.
        for k in 1..3 {
            let next = b.screen("Next", 390.0, 844.0, Device::Phone);
            b.n(next).transform = Affine::translate(k as f64 * 413.0, 0.0);
        }
        assert!(check(&b.build(), R, &()).is_empty());
    }

    #[test]
    fn the_documents_auto_layout() {
        use vangogh_schema::{AutoLayout as DocAutoLayout, LayoutMode as DocMode, MainAlign, Padding};
        let (mut b, s) = phone();
        let list = b.frame(s, "List", 0.0, 0.0, 390.0, 400.0);
        let spread = b.frame(s, "Spread", 0.0, 400.0, 390.0, 60.0);
        for f in [list, spread] {
            b.rect(f, "A", 0.0, 0.0, 50.0, 30.0, "#EEEEEE");
            b.rect(f, "B", 0.0, 43.0, 50.0, 30.0, "#EEEEEE");
        }
        let padding = Padding { top: 16.0, right: 16.0, bottom: 16.0, left: 10.0 };
        b.n(list).auto_layout =
            Some(DocAutoLayout { mode: DocMode::Vertical, gap: 13.0, padding, ..Default::default() });
        // "Auto" spacing ignores the gap (no wrap): nothing to check.
        let auto = DocAutoLayout {
            mode: DocMode::Horizontal,
            gap: 13.0,
            main_align: MainAlign::SpaceBetween,
            ..Default::default()
        };
        b.n(spread).auto_layout = Some(auto);
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [list]);
        assert!(f[0].message.contains("gap 13 px (use 12 or 16)") && f[0].message.contains("padding left 10 px"));
        let fix = f[0].fix.as_ref().unwrap();
        assert_eq!((fix.command.as_str(), fix.available), ("autoLayout.set", true));
        assert_eq!(fix.args, json!({ "ids": [list], "gap": 12.0, "padding": [16.0, 16.0, 16.0, 12.0] }));
        // Values bound to variables are the system's, whatever they are (variables offered
        // everywhere don't make a spacing scale).
        let mut bound = doc.clone();
        let (col, _) = collection(&mut bound, "Numbers", &["Value"]);
        let odd = variable(&mut bound, col, "odd", json!(13), &[]);
        let ten = variable(&mut bound, col, "ten", json!(10), &[]);
        bind(&mut bound, &[list], "autoLayout.gap", odd);
        bind(&mut bound, &[list], "autoLayout.padding.left", ten);
        assert!(check(&bound, R, &()).is_empty());
        apply_fix(&mut doc, &f[0]);
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn spacing_tokens_replace_the_default_scale() {
        let (mut b, s) = phone();
        let col = b.frame(s, "Col", 0.0, 0.0, 390.0, 400.0);
        b.rect(col, "A", 0.0, 0.0, 50.0, 30.0, "#EEEEEE");
        b.rect(col, "B", 0.0, 36.0, 50.0, 30.0, "#EEEEEE");
        let c = b.rect(col, "C", 0.0, 74.0, 50.0, 30.0, "#EEEEEE");
        let mut doc = b.build();
        let (vars, _) = collection(&mut doc, "Space", &["Value"]);
        variable(&mut doc, vars, "space/1", json!(6), &["gap"]);
        variable(&mut doc, vars, "space/2", json!(12), &["gap"]);
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [c]);
        assert!(f[0].message.contains("the spacing variables (use 6 or 12)"), "{}", f[0].message);
    }
}

mod type_scale {
    use super::*;
    const R: &str = "consistency/type-scale";

    /// A poster with display type and optical spacing declares no scale, so neither scale rule
    /// prescribes one; its own font-size and gap variables, or a project scale, do.
    #[test]
    fn an_undeclared_design_has_no_scale_to_miss() {
        let mut b = B::new();
        let poster = b.frame(b.page(), "Poster", 0.0, 0.0, 1080.0, 1350.0);
        let mut stack = vec![];
        for (i, size) in [330.0, 34.0, 11.0].into_iter().enumerate() {
            stack.push(b.text(
                poster,
                "Line",
                40.0,
                40.0 + 380.0 * i as f64 + 18.0 * i as f64,
                600.0,
                380.0,
                size,
                "#111111",
            ));
        }
        let doc = b.build();
        let undeclared = lint(&doc, None, &Config::default(), &());
        assert!(undeclared.iter().all(|f| f.rule != R && f.rule != "consistency/off-scale-spacing"), "{undeclared:#?}");
        let declared: Vec<_> = lint(&doc, None, &crate::common::scales(), &()).into_iter().map(|f| f.rule).collect();
        assert!(declared.iter().any(|r| r == R) && declared.iter().any(|r| r == "consistency/off-scale-spacing"));
        let mut tokens = doc.clone();
        let (col, _) = collection(&mut tokens, "Type", &["Value"]);
        variable(&mut tokens, col, "type/display", json!(320), &["fontSize"]);
        let sized: Vec<_> = lint(&tokens, None, &Config::default(), &()).into_iter().filter(|f| f.rule == R).collect();
        assert_eq!(sized.len(), 3, "{sized:#?}");
        let _ = stack;
    }

    #[test]
    fn off_scale_sizes_and_fixes() {
        let (mut b, s) = phone();
        let odd = b.text(s, "Odd", 0.0, 0.0, 60.0, 20.0, 15.0, "#111111");
        let ok = b.text(s, "Ok", 0.0, 40.0, 60.0, 20.0, 16.0, "#111111");
        let rich = b.text(s, "Price 99", 0.0, 80.0, 60.0, 20.0, 16.0, "#111111");
        b.n(rich).text.as_mut().unwrap().runs =
            vec![TextRun { start: 6, end: 8, style: TextStyle { font_size: Some(17.0), ..TextStyle::default() } }];
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [odd, rich]);
        assert_eq!(f[0].fix.as_ref().unwrap().args, json!({ "ids": [odd], "fontSize": 16.0 }));
        assert_eq!(f[1].fix.as_ref().unwrap().command, "text.setRangeStyle");
        assert_eq!(f[1].data["ranges"], json!([{ "start": 6, "end": 8 }]));
        for x in &f {
            apply_fix(&mut doc, x);
        }
        assert!(check(&doc, R, &()).is_empty());
        let _ = ok;
    }

    #[test]
    fn tokens_bindings_and_screen_size_count() {
        let (mut b, s) = phone();
        let t = b.text(s, "Fifteen", 0.0, 0.0, 60.0, 20.0, 15.0, "#111111");
        let doc = b.build();
        assert_eq!(ids(&check(&doc, R, &())), [t]);
        // A font-size variable makes the scale.
        let mut tokens = doc.clone();
        let (col, _) = collection(&mut tokens, "Type", &["Value"]);
        variable(&mut tokens, col, "type/body", json!(15), &["fontSize"]);
        assert!(check(&tokens, R, &()).is_empty());
        // A bound size is the system's.
        let mut bound = doc.clone();
        let (col, _) = collection(&mut bound, "Numbers", &["Value"]);
        let v = variable(&mut bound, col, "fifteen", json!(15), &[]);
        bind(&mut bound, &[t], "text.fontSize", v);
        assert!(check(&bound, R, &()).is_empty());
        // The scale is the one in the layer's modes: Site's body is 17.
        let (mut b, s) = phone();
        let vangogh = b.text(s, "vanGogh", 0.0, 0.0, 60.0, 20.0, 17.0, "#111111");
        let site_frame = b.frame(s, "Site", 0.0, 100.0, 200.0, 100.0);
        let site = b.text(site_frame, "Site", 0.0, 0.0, 60.0, 20.0, 17.0, "#111111");
        let mut doc = b.build();
        let (col, modes) = collection(&mut doc, "Brand", &["vanGogh", "Site"]);
        let var = variable(&mut doc, col, "type/body", json!(15), &["fontSize"]);
        exec(&mut doc, "variable.setValue", json!({ "id": var, "mode": modes[1], "value": 17 }));
        exec(&mut doc, "node.setMode", json!({ "ids": [site_frame], "collection": col, "mode": modes[1] }));
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [vangogh]);
        assert!(f[0].message.contains("the font-size variables"), "{}", f[0].message);
        let _ = site;

        let (mut b, s) = phone();
        for (k, size) in [10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 32.0].into_iter().enumerate() {
            b.text(s, "Size", 0.0, k as f64 * 50.0, 60.0, 40.0, size, "#111111");
        }
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [s]);
        assert_eq!(f[0].severity, Severity::Info);
        assert_eq!(f[0].data["sizes"].as_array().unwrap().len(), 7);
    }
}

mod unbound_color {
    use super::*;
    const R: &str = "consistency/unbound-color";

    /// Color variables: action/primary (fills), text/primary (everywhere), bg (bound to the screen).
    fn tokens(doc: &mut Doc, screen: NodeId) -> (NodeId, NodeId) {
        let (col, _) = collection(doc, "Theme", &["Light"]);
        let primary = variable(doc, col, "color/action/primary", json!("#2563EB"), &["allFills"]);
        let text = variable(doc, col, "color/text/primary", json!("#111827"), &[]);
        let bg = variable(doc, col, "color/bg", json!("#FFFFFF"), &["frameFill"]);
        bind(doc, &[screen], "fills.0.color", bg);
        (primary, text)
    }

    #[test]
    fn exact_and_near_matches() {
        let (mut b, s) = phone();
        let exact = b.rect(s, "Primary", 0.0, 0.0, 100.0, 40.0, "#2563EB");
        let near = b.rect(s, "Almost", 0.0, 50.0, 100.0, 40.0, "#2463EA");
        let far = b.rect(s, "Other", 0.0, 100.0, 100.0, 40.0, "#F59E0B");
        let stroke = b.rect(s, "Outlined", 0.0, 150.0, 100.0, 40.0, "#F59E0B");
        b.n(stroke).strokes = vec![Paint::solid(hex("#111827"))];
        b.n(stroke).stroke_weight = 1.0;
        let plain = b.build();
        // Files without color variables are quiet.
        assert!(check(&plain, R, &()).is_empty());
        let mut doc = plain;
        let (primary, _) = tokens(&mut doc, s);
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [exact, near, stroke]);
        let bind_fix = f[0].fix.as_ref().unwrap();
        assert_eq!((bind_fix.command.as_str(), bind_fix.available), ("variable.bind", true));
        assert_eq!(bind_fix.args, json!({ "ids": [exact], "path": "fills.0.color", "variable": primary }));
        assert_eq!(f[0].data["variables"], json!(["color/action/primary"]));
        assert_eq!(f[1].data["exact"], false);
        assert_eq!(f[1].fix.as_ref().unwrap().command, "node.setPaints");
        assert_eq!(f[2].data["property"], "strokes.0.color");
        // Binding resolves it.
        let mut fixed = doc.clone();
        apply_fix(&mut fixed, &f[0]);
        assert!(!ids(&check(&fixed, R, &())).contains(&exact));
        // Snapping the near miss turns it into an exact match that only needs binding.
        apply_fix(&mut doc, &f[1]);
        let f = check(&doc, R, &());
        assert_eq!(f[1].node_id, near);
        assert_eq!(f[1].data["exact"], true);
        let _ = far;
    }

    #[test]
    fn scopes_modes_ambiguity_styles_and_instances() {
        let (mut b, s) = phone();
        let card = b.rect(s, "Card", 0.0, 0.0, 100.0, 40.0, "#FFFFFF");
        let label = b.text(s, "Label", 0.0, 50.0, 100.0, 20.0, 16.0, "#FFFFFF");
        let dark = b.frame(s, "Dark", 0.0, 100.0, 200.0, 200.0);
        let dark_card = b.rect(dark, "Dark card", 0.0, 0.0, 100.0, 40.0, "#18181B");
        let light_in_dark = b.rect(dark, "Stale", 0.0, 50.0, 100.0, 40.0, "#FFFFFF");
        let styled = b.rect(s, "Styled", 0.0, 400.0, 100.0, 40.0, "#18181B");
        let mut doc = b.build();
        let (col, modes) = collection(&mut doc, "Theme", &["Light", "Dark"]);
        // Two surfaces share white in Light; a text-only white; only Dark's surface is #18181B.
        let surface = variable(&mut doc, col, "color/bg/surface", json!("#FFFFFF"), &["frameFill", "shapeFill"]);
        exec(&mut doc, "variable.setValue", json!({ "id": surface, "mode": modes[1], "value": "#18181B" }));
        let raised = variable(&mut doc, col, "color/bg/raised", json!("#FFFFFF"), &["frameFill", "shapeFill"]);
        exec(&mut doc, "variable.setValue", json!({ "id": raised, "mode": modes[1], "value": "#27272A" }));
        let on = variable(&mut doc, col, "color/text/on-accent", json!("#FFFFFF"), &["textFill"]);
        exec(&mut doc, "node.setMode", json!({ "ids": [dark], "collection": col, "mode": modes[1] }));
        exec(&mut doc, "style.create", json!({ "from": styled, "type": "fill", "name": "Ink" }));
        let f = check(&doc, R, &());
        // White in Dark is no variable's value there; the styled fill is the system's.
        assert_eq!(ids(&f), [s, card, label, dark_card]);
        // Ambiguous: listed, no fix.
        assert_eq!(f[1].data["variables"], json!(["color/bg/surface", "color/bg/raised"]));
        assert!(f[1].fix.is_none() && f[1].message.contains("color/bg/surface or color/bg/raised"), "{}", f[1].message);
        // Scopes: text fill takes only the text variable.
        assert_eq!(f[2].fix.as_ref().unwrap().args["variable"], json!(on));
        // Modes: in Dark, #18181B is the surface; white is nothing there.
        assert_eq!(f[3].fix.as_ref().unwrap().args["variable"], json!(surface));
        let _ = light_in_dark;
        // An instance's layers are the main's: bound there, not in each instance.
        let mut doc2 = doc.clone();
        // (A rectangle becomes a component around it: the fill stays the rectangle's.)
        let main = exec(&mut doc2, "component.create", json!({ "ids": [card] }))[0];
        exec(&mut doc2, "instance.create", json!({ "component": main, "parent": s, "x": 0, "y": 600 }));
        let f2 = check(&doc2, R, &());
        assert_eq!(f2.len(), f.len(), "{f2:#?}");
        assert!(ids(&f2).contains(&card), "{f2:#?}");
        assert!(f2.iter().all(|x| doc2.get(x.node_id).unwrap().instance_source.is_none()));
    }

    #[test]
    fn text_run_colors() {
        let (mut b, s) = phone();
        let t = b.text(s, "Hello world", 0.0, 0.0, 100.0, 20.0, 16.0, "#000000");
        let style = TextStyle { fills: Some(vec![Paint::solid(hex("#2564EB"))]), ..TextStyle::default() };
        b.n(t).text.as_mut().unwrap().runs = vec![TextRun { start: 6, end: 11, style }];
        let mut doc = b.build();
        tokens(&mut doc, s);
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["property"], "text.runs.0.style.fills.0.color");
        assert_eq!(f[0].fix.as_ref().unwrap().command, "text.setRangeStyle");
        // An exact range color can't be bound: said, no fix.
        apply_fix(&mut doc, &f[0]);
        let f = check(&doc, R, &());
        assert_eq!(f[0].data["exact"], true);
        assert!(f[0].fix.is_none() && f[0].message.contains("ranges can't be bound"), "{}", f[0].message);
    }
}

mod unbound_spacing {
    use super::*;
    const R: &str = "consistency/unbound-spacing";

    #[test]
    fn binding_matching_minima_preserves_the_distribution_and_checks_for_stale_alignment() {
        let (b, s) = phone();
        let mut doc = b.build();
        let (col, _) = collection(&mut doc, "Spacing", &["Default"]);
        variable(&mut doc, col, "gutter", json!(11), &["gap"]);
        let mark = r#"<Frame layout="horizontal" w=100 h=120 wrap gap=11 crossGap=11 mainAlign="spaceBetween" wrapAlign="spaceBetween">
             <Rect w=40 h=20/><Rect w=40 h=20/><Rect w=40 h=20/><Rect w=40 h=20/>
        </Frame>"#;
        let id = exec(&mut doc, "markup.apply", json!({"parent":s,"markup":mark}))[0];
        let findings = check(&doc, R, &());
        assert_eq!(ids(&findings), [id, id]);
        for f in &findings {
            let fix = f.fix.as_ref().unwrap();
            assert_eq!(fix.args["expectedMinimum"], json!({"mode":"horizontal","gap":11.,"token":11.}));
            assert!(fix.args.get("asMinimum").is_none());
            apply_fix(&mut doc, f);
        }
        assert!(only_default(&doc, R).is_empty());
        let last = doc.get(doc.children(id)[3]).unwrap();
        assert_eq!((last.transform.e, last.transform.f), (60., 100.));
        exec(&mut doc, "autoLayout.set", json!({"ids":[id],"wrap":false}));
        for f in &findings {
            let fix = f.fix.as_ref().unwrap();
            assert!(try_exec(&mut doc, &fix.command, fix.args.clone()).is_err());
        }
    }

    #[test]
    fn gaps_padding_and_radii_equal_to_a_variable() {
        use vangogh_schema::{AutoLayout, LayoutMode, Padding};
        let (mut b, s) = phone();
        let list = b.frame(s, "List", 0.0, 0.0, 390.0, 400.0);
        b.n(list).auto_layout = Some(AutoLayout {
            mode: LayoutMode::Vertical,
            gap: 8.0,
            padding: Padding { top: 16.0, right: 0.0, bottom: 16.0, left: 12.0 },
            ..Default::default()
        });
        let chip = b.rect(s, "Chip", 0.0, 500.0, 80.0, 32.0, "#EEEEEE");
        b.n(chip).corner_radius = 4.0;
        let plain = b.build();
        assert!(check(&plain, R, &()).is_empty(), "no number variables, nothing to bind");
        let mut doc = plain;
        let (col, modes) = collection(&mut doc, "Space", &["Compact", "Comfy"]);
        let inset = variable(&mut doc, col, "space/inset", json!(16), &["gap"]);
        let stack = variable(&mut doc, col, "space/stack", json!(8), &["gap"]);
        let tight = variable(&mut doc, col, "space/tight", json!(8), &[]);
        let radius = variable(&mut doc, col, "radius/control", json!(4), &["cornerRadius"]);
        exec(&mut doc, "variable.setValue", json!({ "id": inset, "mode": modes[1], "value": 24 }));
        let f = check(&doc, R, &());
        let props: Vec<(NodeId, &str)> = f.iter().map(|f| (f.node_id, f.data["property"].as_str().unwrap())).collect();
        // Zero isn't reported; 12 is no variable's value.
        assert_eq!(
            props,
            [
                (list, "autoLayout.gap"),
                (list, "autoLayout.padding.top"),
                (list, "autoLayout.padding.bottom"),
                (chip, "cornerRadius")
            ]
        );
        // The gap-scoped variable wins over one offered everywhere.
        assert_eq!(
            f[0].fix.as_ref().unwrap().args,
            json!({ "ids": [list], "path": "autoLayout.gap", "variable": stack })
        );
        assert_eq!(f[1].fix.as_ref().unwrap().args["variable"], json!(inset));
        assert_eq!(f[3].fix.as_ref().unwrap().args["variable"], json!(radius));
        let _ = tight;
        // In the Comfy mode, 16 isn't space/inset's value.
        exec(&mut doc, "node.setMode", json!({ "ids": [s], "collection": col, "mode": modes[1] }));
        let f = check(&doc, R, &());
        assert!(f.iter().all(|f| f.data["property"] != "autoLayout.padding.top"), "{f:#?}");
        // Binding resolves them.
        exec(&mut doc, "node.setMode", json!({ "ids": [s], "collection": col, "mode": null }));
        for f in check(&doc, R, &()) {
            apply_fix(&mut doc, &f);
        }
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn two_variables_with_the_value_are_listed_not_guessed() {
        let (mut b, s) = phone();
        let chip = b.rect(s, "Chip", 0.0, 0.0, 80.0, 32.0, "#EEEEEE");
        b.n(chip).corner_radius = 8.0;
        let mut doc = b.build();
        let (col, _) = collection(&mut doc, "Radius", &["Value"]);
        variable(&mut doc, col, "radius/card", json!(8), &["cornerRadius"]);
        variable(&mut doc, col, "radius/control", json!(8), &["cornerRadius"]);
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [chip]);
        assert!(f[0].fix.is_none());
        assert!(f[0].message.contains("radius/card or radius/control"), "{}", f[0].message);
    }
}

mod missing_alt {
    use super::*;
    const R: &str = "accessibility/missing-alt";

    #[test]
    fn images_need_alt_text_once_the_file_has_semantics() {
        let (mut b, s) = phone();
        let photo = b.rect(s, "Team photo", 0.0, 0.0, 200.0, 120.0, "#888888");
        b.n(photo).fills = vec![Paint::image(IMG, 800, 480)];
        let unnamed = b.add(s, NodeKind::Ellipse, "Ellipse 3", 0.0, 200.0, 40.0, 40.0);
        b.n(unnamed).fills = vec![Paint::image(IMG, 80, 80)];
        // A frame with content on its picture uses it as a background.
        let hero = b.frame(s, "Hero", 0.0, 300.0, 390.0, 200.0);
        b.n(hero).fills = vec![Paint::image(IMG, 1200, 600)];
        b.text(hero, "Welcome", 16.0, 16.0, 100.0, 30.0, 24.0, "#FFFFFF");
        let deco = b.rect(s, "Texture", 0.0, 600.0, 390.0, 40.0, "#888888");
        b.n(deco).fills = vec![Paint::image(IMG, 64, 64)];
        assert!(check(&b.build(), R, &()).is_empty(), "no semantics in the file yet");
        b.n(deco).semantics = Some(Box::new(Semantics { role: Some(Role::Presentation), ..Default::default() }));
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [photo, unnamed]);
        assert_eq!(
            f[0].fix.as_ref().unwrap().args["properties"]["semantics"],
            json!({ "role": "image", "alt": "Team photo" })
        );
        assert!(f[1].fix.is_none(), "a default name is no alt text");
        apply_fix(&mut doc, &f[0]);
        assert_eq!(ids(&check(&doc, R, &())), [unnamed]);
        assert!(only(&doc, "accessibility/missing-semantics", &()).is_empty());
    }
}

mod components {
    use super::*;

    /// A Card component (frame + title + body text), and the screen it sits on.
    fn card() -> (Doc, NodeId, NodeId) {
        let (mut b, s) = phone();
        let p = b.page();
        let card = b.frame(p, "Card", 500.0, 0.0, 200.0, 100.0);
        b.fill(card, "#FFFFFF");
        let head = b.frame(card, "Head", 0.0, 0.0, 200.0, 40.0);
        b.text(head, "Title", 8.0, 8.0, 100.0, 20.0, 16.0, "#111111");
        b.text(card, "Body", 8.0, 50.0, 100.0, 20.0, 14.0, "#111111");
        let mut doc = b.build();
        let main = exec(&mut doc, "component.create", json!({ "ids": [card] }))[0];
        (doc, main, s)
    }

    /// A main's spacing is reported on the main, once: not on each instance (unless one overrides
    /// it), and no spacing (padding 0) is never off the scale.
    #[test]
    fn spacing_belongs_to_the_main_and_zero_is_on_the_scale() {
        let (mut b, s) = phone();
        let p = b.page();
        let card = b.frame(p, "Card", 500.0, 0.0, 200.0, 100.0);
        b.text(card, "Title", 8.0, 8.0, 100.0, 20.0, 16.0, "#111111");
        let mut doc = b.build();
        exec(
            &mut doc,
            "autoLayout.add",
            json!({ "ids": [card], "mode": "vertical", "gap": 13, "padding": [0, 16, 0, 16] }),
        );
        let main = exec(&mut doc, "component.create", json!({ "ids": [card] }))[0];
        let a = exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 0, "y": 0 }))[0];
        exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 0, "y": 200 }));
        let f = check(&doc, "consistency/off-scale-spacing", &());
        assert_eq!(ids(&f), [main], "{f:#?}");
        assert!(f[0].message.contains("gap 13 px") && !f[0].message.contains("padding"), "{}", f[0].message);
        // An instance that overrides its own spacing answers for it.
        exec(&mut doc, "autoLayout.set", json!({ "ids": [a], "gap": 10 }));
        let f = check(&doc, "consistency/off-scale-spacing", &());
        assert_eq!(ids(&f).len(), 2, "{f:#?}");
        assert!(f.iter().any(|x| x.node_id == a), "{f:#?}");
        // A set's variants, stacked 20 px apart (Figma's default), aren't a layout.
        let set = exec(&mut doc, "componentSet.combineAsVariants", json!({ "ids": [main] }));
        for _ in 0..2 {
            exec(&mut doc, "variant.add", json!({ "id": set[0] }));
        }
        let f = check(&doc, "consistency/off-scale-spacing", &());
        // Each variant answers for its own gap; the instance that overrides, for its own; no stack.
        assert_eq!(f.len(), 4, "{f:#?}");
        assert!(f.iter().any(|x| x.node_id == a) && f.iter().all(|x| !x.message.contains("between")), "{f:#?}");
    }

    #[test]
    fn detached_instances_are_copies_of_a_main() {
        let (mut doc, main, s) = card();
        let a = exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 0, "y": 0 }))[0];
        let b = exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 0, "y": 200 }))[0];
        // Override a text, then detach one: still a copy of Card (text matches by kind).
        let title = doc.find(a, |n| n.name == "Title")[0];
        exec(&mut doc, "text.setContent", json!({ "id": title, "characters": "Renamed" }));
        let detached = exec(&mut doc, "instance.detach", json!({ "ids": [a] }))[0];
        let from = doc.get(detached).unwrap().detached_from.clone().unwrap();
        assert_eq!(from.component_id, main, "detaching records where the frame came from");
        // Built by hand to look like Card (same name and layers): not detached from anything.
        let look = exec(
            &mut doc,
            "frame.create",
            json!({ "parent": s, "x": 0, "y": 400, "w": 200, "h": 100, "name": "Card" }),
        )[0];
        let head = exec(
            &mut doc,
            "frame.create",
            json!({ "parent": look, "x": 0, "y": 0, "w": 200, "h": 40, "name": "Head" }),
        )[0];
        exec(&mut doc, "text.create", json!({ "parent": head, "x": 8, "y": 8, "characters": "Title" }));
        exec(&mut doc, "text.create", json!({ "parent": look, "x": 8, "y": 50, "characters": "Body" }));
        let f = check(&doc, "consistency/detached-instance", &());
        assert_eq!(ids(&f), [detached], "{f:#?}");
        assert_eq!(f[0].data["component"], json!(main));
        let m = ds_metrics(&doc, Some(&[s]));
        assert_eq!((m.detached, m.detached_layers.clone()), (1, vec![detached]));
        // Renamed or copied it still is; reshaped into its own thing it isn't.
        exec(&mut doc, "node.rename", json!({ "id": detached, "name": "Promo" }));
        let copy = exec(&mut doc, "node.duplicate", json!({ "ids": [detached], "dx": 300 }))[0];
        assert_eq!(ids(&check(&doc, "consistency/detached-instance", &())), [detached, copy]);
        exec(&mut doc, "shape.createRectangle", json!({ "parent": copy, "x": 0, "y": 0, "w": 10, "h": 10 }));
        assert_eq!(ids(&check(&doc, "consistency/detached-instance", &())), [detached]);
        let _ = b;
    }

    #[test]
    fn a_local_component_named_like_a_library_one() {
        let (mut b, _) = phone();
        let p = b.page();
        let lib = b.add(p, NodeKind::Component, "Button", 0.0, 1000.0, 80.0, 32.0);
        b.n(lib).library = Some(Box::new(vangogh_schema::LibraryRef {
            file_key: "ds".into(),
            key: "button".into(),
            version: "3".into(),
        }));
        let local = b.add(p, NodeKind::Component, "Button", 0.0, 1100.0, 80.0, 32.0);
        b.add(p, NodeKind::Component, "Badge", 0.0, 1200.0, 80.0, 32.0);
        let f = check(&b.build(), "consistency/duplicate-component", &());
        assert_eq!(ids(&f), [local]);
        assert_eq!(f[0].data["library"], "ds");
    }
}

mod rtl_alignment {
    use super::*;
    const R: &str = "structure/rtl-alignment";

    #[test]
    fn left_aligned_text_where_lines_start_at_the_right() {
        use vangogh_schema::{LayoutDirection, TextAlign, TextResize};
        let (mut b, s) = phone();
        let rtl = b.frame(s, "Arabic", 0.0, 0.0, 390.0, 400.0);
        b.n(rtl).layout_direction = Some(LayoutDirection::Rtl);
        let inner = b.frame(rtl, "Card", 0.0, 0.0, 390.0, 200.0);
        let para = b.text(inner, "Terms of use", 0.0, 0.0, 300.0, 40.0, 14.0, "#111111");
        b.n(para).text.as_mut().unwrap().resize = TextResize::AutoHeight;
        // One line that hugs its text: alignment can't show.
        b.text(inner, "Hi", 0.0, 50.0, 20.0, 20.0, 14.0, "#111111");
        let right = b.text(inner, "Right", 0.0, 80.0, 300.0, 20.0, 14.0, "#111111");
        b.n(right).text.as_mut().unwrap().resize = TextResize::Fixed;
        b.n(right).text.as_mut().unwrap().align = TextAlign::Right;
        // Arabic text left-aligned in a left-to-right layout: a note.
        let arabic = b.text(s, "مرحبا بكم في التطبيق", 0.0, 500.0, 300.0, 40.0, 14.0, "#111111");
        b.n(arabic).text.as_mut().unwrap().resize = TextResize::AutoHeight;
        let english = b.text(s, "Welcome to the app", 0.0, 600.0, 300.0, 40.0, 14.0, "#111111");
        b.n(english).text.as_mut().unwrap().resize = TextResize::AutoHeight;
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [para, arabic]);
        assert_eq!((f[0].severity, f[1].severity), (Severity::Warning, Severity::Info));
        assert_eq!(f[0].data["direction"], "rtl");
        for x in &f {
            apply_fix(&mut doc, x);
        }
        assert!(check(&doc, R, &()).is_empty());
    }
}

mod text_overflow {
    use super::*;
    const R: &str = "structure/text-overflow";

    #[test]
    fn text_cut_off_by_a_clipping_frame() {
        let (mut b, s) = phone();
        let card = b.frame(s, "Card", 10.0, 10.0, 200.0, 100.0);
        b.n(card).clips_content = true;
        let long = b.text(card, "A very long title that overflows", 10.0, 10.0, 230.0, 20.0, 16.0, "#111111");
        let fits = b.text(card, "Fits", 10.0, 40.0, 40.0, 20.0, 16.0, "#111111");
        let gone = b.text(card, "Gone", 300.0, 10.0, 40.0, 20.0, 16.0, "#111111");
        let open = b.frame(s, "Open", 10.0, 200.0, 100.0, 100.0);
        b.text(open, "Not clipped by its frame", 10.0, 10.0, 200.0, 20.0, 16.0, "#111111");
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [long, gone]);
        assert_eq!(f[0].data["overflow"], json!({ "right": 40.0 }));
        assert_eq!(f[0].data["clippedBy"], card.to_string());
        assert!(f[0].message.contains("40 px on the right"), "{}", f[0].message);
        assert_eq!(f[1].data["hidden"], true);
        let _ = fits;
    }

    #[test]
    fn auto_layout_padding_shrinks_the_content_box() {
        let (mut b, s) = phone();
        let card = b.frame(s, "Card", 0.0, 0.0, 200.0, 100.0);
        b.n(card).clips_content = true;
        let t = b.text(card, "Label", 4.0, 40.0, 100.0, 20.0, 16.0, "#111111");
        assert!(check(&b.build(), R, &()).is_empty());
        let padding = vangogh_schema::Padding::all(16.0);
        b.n(card).auto_layout = Some(vangogh_schema::AutoLayout { padding, ..Default::default() });
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["overflow"], json!({ "left": 12.0 }));
    }
}

mod off_pixel {
    use super::*;
    const R: &str = "structure/off-pixel";

    #[test]
    fn fractional_positions_and_sizes_with_fixes() {
        let (mut b, s) = phone();
        let pos = b.rect(s, "Pos", 10.5, 20.0, 100.0, 40.0, "#EEEEEE");
        let size = b.rect(s, "Size", 10.0, 80.0, 99.5, 40.0, "#EEEEEE");
        let both = b.frame(s, "Both", 10.25, 140.0, 100.0, 40.4);
        b.rect(both, "Child", 4.0, 4.0, 10.0, 10.0, "#EEEEEE");
        let fixed = b.text(s, "Fixed", 10.0, 200.0, 60.3, 20.0, 16.0, "#111111");
        b.n(fixed).text.as_mut().unwrap().resize = vangogh_schema::TextResize::Fixed;
        // Not reported: auto-sized text, rotated layers, lines, integers, layers off screens.
        b.text(s, "Auto", 10.0, 240.0, 61.37, 19.2, 16.0, "#111111");
        let rot = b.rect(s, "Rotated", 0.0, 0.0, 10.0, 10.0, "#EEEEEE");
        b.n(rot).transform = Affine::rotate(0.3).mul(&Affine::translate(3.3, 4.4));
        b.add(s, NodeKind::Line, "Rule", 0.5, 300.5, 100.0, 0.0);
        b.rect(s, "Whole", 10.0, 400.0, 100.0, 40.0, "#EEEEEE");
        let p = b.page();
        b.rect(p, "Loose", 0.5, 1000.5, 10.5, 10.5, "#EEEEEE");
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [pos, size, both, fixed]);
        let cmds: Vec<&str> = f.iter().map(|f| f.fix.as_ref().unwrap().command.as_str()).collect();
        assert_eq!(cmds, ["node.setPosition", "node.resize", "node.setGeometry", "node.resize"]);
        assert_eq!(f[0].fix.as_ref().unwrap().args, json!({ "id": pos, "x": 11.0, "y": 20.0 }));
        assert!(f.iter().all(|f| f.severity == Severity::Info));
        for x in &f {
            apply_fix(&mut doc, x);
        }
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn screens_report_size_but_not_canvas_position() {
        let mut b = B::new();
        let s = b.screen("Screen", 390.5, 844.0, Device::Phone);
        b.n(s).transform = Affine::translate(100.5, 0.25);
        let f = check(&b.build(), R, &());
        assert_eq!(ids(&f), [s]);
        assert_eq!(f[0].fix.as_ref().unwrap().command, "node.resize");
    }

    #[test]
    fn auto_layout_places_its_flow_children() {
        use vangogh_schema::{AutoLayout as DocAutoLayout, LayoutItem, LayoutMode as DocMode, Sizing as DocSizing};
        let (mut b, s) = phone();
        let row = b.frame(s, "Row", 0.0, 0.0, 353.0, 40.0);
        b.n(row).auto_layout = Some(DocAutoLayout { mode: DocMode::Horizontal, ..Default::default() });
        // Centered by the layout at a half pixel, and filling at a fraction: the layout's doing.
        b.rect(row, "Centered", 151.5, 0.0, 50.0, 40.0, "#EEEEEE");
        let fill = b.rect(row, "Fill", 0.0, 0.0, 100.5, 40.0, "#EEEEEE");
        b.n(fill).layout = Some(LayoutItem { sizing_h: DocSizing::Fill, ..Default::default() });
        // A fixed size and an absolutely positioned layer are still the designer's.
        let fixed = b.rect(row, "Fixed", 0.0, 0.0, 40.5, 40.0, "#EEEEEE");
        let abs = b.rect(row, "Badge", 300.5, 2.0, 10.0, 10.0, "#EEEEEE");
        b.n(abs).layout = Some(LayoutItem { absolute: true, ..Default::default() });
        let doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [fixed, abs]);
        assert_eq!(f[0].fix.as_ref().unwrap().command, "node.resize");
        assert_eq!(f[1].fix.as_ref().unwrap().command, "node.setPosition");
    }
}

mod empty_or_hidden {
    use super::*;
    const R: &str = "structure/empty-or-hidden";

    #[test]
    fn layers_that_draw_nothing() {
        let (mut b, s) = phone();
        let hidden = b.frame(s, "Old header", 0.0, 0.0, 100.0, 40.0);
        b.n(hidden).visible = false;
        b.rect(hidden, "Inside hidden", 0.0, 0.0, 10.0, 10.0, "#EEEEEE");
        let clear = b.rect(s, "Clear", 0.0, 50.0, 10.0, 10.0, "#EEEEEE");
        b.n(clear).opacity = 0.0;
        let empty_frame = b.frame(s, "Wrapper", 0.0, 100.0, 50.0, 50.0);
        let filled_frame = b.frame(s, "Swatch", 0.0, 160.0, 50.0, 50.0);
        b.fill(filled_frame, "#FF0000");
        b.frame(s, "Spacer", 0.0, 220.0, 50.0, 8.0);
        let empty_group = b.group(s, "Icons", 0.0, 240.0, 10.0, 10.0);
        let empty_text = b.text(s, " ", 0.0, 260.0, 10.0, 20.0, 16.0, "#111111");
        let no_paint = b.add(s, NodeKind::Ellipse, "Ring", 0.0, 300.0, 20.0, 20.0);
        let stroked = b.add(s, NodeKind::Ellipse, "Outline ring", 0.0, 330.0, 20.0, 20.0);
        b.n(stroked).strokes = vec![Paint::solid(Color::BLACK)];
        b.n(stroked).stroke_weight = 1.0;
        // An empty frame that is a control is a hit area, not clutter.
        b.frame(s, "Close button", 300.0, 0.0, 44.0, 44.0);
        // Off-screen layers and the screen itself are fine.
        let p = b.page();
        let loose = b.frame(p, "Scratch", 500.0, 0.0, 10.0, 10.0);
        b.n(loose).visible = false;
        let mut doc = b.build();
        let f = check(&doc, R, &());
        assert_eq!(ids(&f), [hidden, clear, empty_frame, empty_group, empty_text, no_paint]);
        let problems: Vec<&str> = f.iter().map(|f| f.data["problem"].as_str().unwrap()).collect();
        assert_eq!(problems, ["hidden", "transparent", "empty", "empty", "emptyText", "noPaint"]);
        // Deleting them leaves a clean screen.
        for x in &f {
            apply_fix(&mut doc, x);
        }
        assert!(check(&doc, R, &()).is_empty());
    }

    #[test]
    fn instances_hide_layers_on_purpose() {
        let (mut b, s) = phone();
        let inst = b.frame(s, "Checkbox", 0.0, 0.0, 20.0, 20.0);
        b.fill(inst, "#FFFFFF");
        let check_mark = b.rect(inst, "Check", 2.0, 2.0, 16.0, 16.0, "#2563EB");
        b.n(check_mark).visible = false;
        let mut doc = b.build();
        assert_eq!(ids(&check(&doc, R, &())), [check_mark]);
        // As a component: its main's hidden layer is reported once, not in every instance.
        let main = exec(&mut doc, "component.create", json!({ "ids": [inst] }))[0];
        let copy = exec(&mut doc, "instance.create", json!({ "component": main, "parent": s, "x": 100, "y": 0 }))[0];
        assert_eq!(doc.children(copy).len(), 1);
        assert_eq!(ids(&check(&doc, R, &())), [check_mark]);
    }
}

mod default_names {
    use super::*;
    const R: &str = "naming/default-names";

    #[test]
    fn suggests_names_from_content() {
        let (mut b, s) = phone();
        let card = b.frame(s, "Frame 3", 10.0, 10.0, 300.0, 200.0);
        b.rect(card, "Rectangle 1", 0.0, 0.0, 300.0, 200.0, "#FFFFFF");
        b.text(card, "Plans", 10.0, 10.0, 60.0, 30.0, 24.0, "#111111");
        b.text(card, "Pick one", 10.0, 50.0, 60.0, 20.0, 14.0, "#111111");
        let avatar = b.add(s, NodeKind::Ellipse, "Ellipse 2", 10.0, 300.0, 40.0, 40.0);
        b.n(avatar).fills = vec![Paint::image(IMG, 80, 80)];
        let icon = b.frame(s, "Frame 9", 10.0, 400.0, 24.0, 24.0);
        b.add(icon, NodeKind::Rectangle, "Rectangle 5", 2.0, 2.0, 20.0, 20.0);
        let blob = b.rect(s, "Rectangle 7", 100.0, 500.0, 40.0, 30.0, "#EEEEEE");
        b.frame(s, "Card", 10.0, 600.0, 10.0, 10.0);
        let doc = b.build();
        let f = check(&doc, R, &());
        let got: Vec<(NodeId, Option<&str>)> = f.iter().map(|f| (f.node_id, f.data["suggested"].as_str())).collect();
        let bg = NodeId::new(1, card.counter + 1);
        assert_eq!(
            got,
            [(card, Some("Plans")), (bg, Some("Background")), (avatar, Some("Avatar")), (icon, None), (blob, None)]
        );
        assert!(f[3].fix.is_none() && f[4].fix.is_none());
    }

    #[test]
    fn tool_names_count_only_for_their_tools_kind() {
        // "Arrow" is what the arrow tool names a line; a text "→" named Arrow was named by hand.
        let (mut b, s) = phone();
        let glyph = b.text(s, "→", 10.0, 10.0, 20.0, 20.0, 14.0, "#111111");
        b.n(glyph).name = "Arrow".into();
        let line = b.add(s, NodeKind::Line, "Arrow 2", 10.0, 100.0, 100.0, 0.0);
        assert_eq!(ids(&check(&b.build(), R, &())), [line]);
    }
}

mod engine {
    use super::*;

    #[test]
    fn lists_rules_with_effective_settings() {
        let cfg =
            Config::from_json(r#"{"rules": {"naming/default-names": "off", "contrast/text": "warning"}}"#).unwrap();
        let rules = Linter::standard().rules(&cfg);
        let listed: Vec<&str> = rules.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(listed, RULE_IDS);
        assert_eq!(rules.len(), 21);
        let contrast = &rules[0];
        assert_eq!((contrast.default_severity, contrast.severity), (Severity::Error, Severity::Warning));
        assert_eq!(contrast.options["contrast"]["normal"], 4.5);
        assert!(!rules.iter().find(|r| r.id == "naming/default-names").unwrap().enabled);
        for r in &rules {
            assert!(r.description.len() > 120, "{} needs a fuller description", r.id);
            let (group, name) = r.id.split_once('/').unwrap();
            assert!(!group.is_empty() && !name.is_empty() && !name.contains('/'));
        }
    }

    struct Shouty;
    impl Rule for Shouty {
        fn meta(&self) -> RuleMeta {
            RuleMeta {
                id: "custom/shouty",
                title: "Shouty names",
                description: "Names in all caps.",
                severity: Severity::Info,
                category: Category::Naming,
            }
        }
        fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
            for n in cx.nodes() {
                if n.node.name.len() > 1 && n.node.name == n.node.name.to_uppercase() {
                    out.push(Issue::new(n.id(), "shouty", json!({})));
                }
            }
        }
    }

    #[test]
    fn custom_rules_and_scope_filtering() {
        let (mut b, s) = phone();
        let a = b.frame(s, "LOUD", 0.0, 0.0, 10.0, 10.0);
        let c = b.frame(s, "QUIET?", 0.0, 0.0, 10.0, 10.0);
        let mut l = Linter::empty();
        l.register(Box::new(Shouty));
        let doc = b.build();
        let r = l.run(&doc, Some(&[a]), &Config::default(), &());
        assert_eq!(ids(&r.findings), [a]);
        assert_eq!(r.summary.by_category[&Category::Naming], 1);
        assert_eq!(ids(&l.run(&doc, None, &Config::default(), &()).findings), [a, c]);
    }

    #[test]
    #[should_panic(expected = "registered twice")]
    fn duplicate_rule_ids_panic() {
        let mut l = Linter::standard();
        l.register(Box::new(rules::TextContrast));
    }
}

/// A design-system file's own structure is not a design: documentation frames named after their
/// component, a set's arrangement of its variants, layers its variants or properties hide.
mod design_system_file {
    use super::*;

    /// A documentation frame "Tooltip" on the page holding a set of two variants (`Placement`),
    /// each a filled box with one short label, arranged by an off-scale, unbound auto layout; the
    /// doc, the frame, the set and the variants.
    fn tooltip_doc() -> (Doc, NodeId, NodeId, Vec<NodeId>) {
        let mut b = B::new();
        let p = b.page();
        let docs = b.frame(p, "Tooltip", 0.0, 0.0, 600.0, 300.0);
        b.text(docs, "C13 · Tooltip", 0.0, 0.0, 200.0, 30.0, 20.0, "#111111");
        let mut doc = b.build();
        let mut variants = vec![];
        for (k, place) in ["top", "bottom"].into_iter().enumerate() {
            let markup = format!(
                "<Frame name=\"Placement={place}\" x={} y=60 w=120 h=32 fill=\"#222222\" radius=4><Text name=\"Tip\" x=8 y=8 size=12 fill=\"#FFFFFF\">Pause the band</Text><Text name=\"Shortcut\" x=100 y=8 size=12 fill=\"#FFFFFF\" hidden>⌘K</Text></Frame>",
                k * 150
            );
            let f = exec(&mut doc, "markup.apply", json!({ "parent": docs, "markup": markup }))[0];
            variants.push(exec(&mut doc, "component.create", json!({ "ids": [f] }))[0]);
        }
        let set = exec(&mut doc, "componentSet.combineAsVariants", json!({ "ids": variants, "name": "Tooltip" }))[0];
        exec(
            &mut doc,
            "autoLayout.add",
            json!({ "ids": [set], "mode": "horizontal", "gap": 37, "padding": [24, 24, 24, 24] }),
        );
        let (col, _) = collection(&mut doc, "Brand", &["Value"]);
        variable(&mut doc, col, "space/lg", json!(24), &["gap"]);
        let semantics = json!({ "semantics": { "role": "heading", "level": 2 } });
        let title = *doc.children(docs).first().unwrap();
        exec(&mut doc, "node.setProperties", json!({ "ids": [title], "properties": semantics }));
        (doc, docs, set, variants)
    }

    #[test]
    fn a_documentation_frame_and_informing_variants_are_not_controls() {
        let (doc, ..) = tooltip_doc();
        let f = check(&doc, "accessibility/missing-semantics", &());
        assert!(f.is_empty(), "{f:#?}");
    }

    #[test]
    fn a_sets_arrangement_is_chrome() {
        let (doc, _, set, _) = tooltip_doc();
        for rule in ["consistency/off-scale-spacing", "consistency/unbound-spacing"] {
            let f = check(&doc, rule, &());
            assert!(f.iter().all(|f| f.node_id != set), "{rule}: {f:#?}");
        }
    }

    #[test]
    fn variants_hide_layers_by_design() {
        let (doc, _, _, variants) = tooltip_doc();
        let f = check(&doc, "structure/empty-or-hidden", &());
        assert!(f.is_empty(), "{f:#?}");
        let _ = variants;
    }

    #[test]
    fn boxes_in_a_figure_are_parts_of_a_picture() {
        // A diagram drawn in a figure (role image): its labelled boxes aren't buttons.
        let (mut b, s) = phone();
        let fig = b.frame(s, "Figure", 10.0, 10.0, 300.0, 200.0);
        sem(&mut b, fig, Role::Image, Some("The transformer stack"));
        let node = b.frame(fig, "Node", 20.0, 20.0, 160.0, 36.0);
        b.fill(node, "#EEEEEE");
        b.text(node, "Final LayerNorm", 10.0, 8.0, 120.0, 20.0, 13.0, "#111111");
        assert!(check(&b.build(), "accessibility/missing-semantics", &()).is_empty());
    }

    #[test]
    fn a_rule_above_a_block_is_not_a_button_outline() {
        // A block with a top border holding one line of text (an email under a rail's rule).
        let (mut b, s) = phone();
        let block = b.frame(s, "Email", 10.0, 10.0, 220.0, 40.0);
        b.n(block).strokes = vec![Paint::solid(Color::BLACK)];
        b.n(block).stroke_weight = 1.0;
        b.n(block).stroke_style = Some(vangogh_schema::StrokeStyle {
            weights: Some(vangogh_schema::StrokeWeights { top: 1.0, right: 0.0, bottom: 0.0, left: 0.0 }),
            ..Default::default()
        });
        b.text(block, "me@example.com", 0.0, 12.0, 200.0, 20.0, 13.0, "#111111");
        let heading = b.text(s, "Contact", 10.0, 100.0, 100.0, 30.0, 24.0, "#111111");
        sem(&mut b, heading, Role::Heading, None);
        let doc = b.build();
        assert!(check(&doc, "accessibility/missing-semantics", &()).is_empty());
        // Outlined on every side, it is button-shaped.
        let mut b2 = B::new();
        let s2 = b2.screen("S", 390.0, 844.0, Device::Phone);
        let boxed = b2.frame(s2, "Email", 10.0, 10.0, 220.0, 40.0);
        b2.n(boxed).strokes = vec![Paint::solid(Color::BLACK)];
        b2.n(boxed).stroke_weight = 1.0;
        b2.text(boxed, "me@example.com", 10.0, 12.0, 200.0, 20.0, 13.0, "#111111");
        let h2 = b2.text(s2, "Contact", 10.0, 100.0, 100.0, 30.0, 24.0, "#111111");
        sem(&mut b2, h2, Role::Heading, None);
        assert_eq!(ids(&check(&b2.build(), "accessibility/missing-semantics", &())), [boxed]);
    }
}
