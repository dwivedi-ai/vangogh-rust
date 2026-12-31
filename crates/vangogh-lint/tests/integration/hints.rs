//! The design-sense hints (docs/research/design-skill-and-research-mode.md §A3): reading measure,
//! invisible separators, competing primary buttons and contrast on mixed backgrounds. Each fires
//! where it should with its evidence, stays quiet on well-designed screens, can be switched off in
//! `lint.json`, and can be restricted to what a run changed.

use crate::common;

use common::*;
use serde_json::json;
use vangogh_doc::Doc;
use vangogh_lint::*;
use vangogh_schema::{Color, ColorStop, Device, Effect, GradientKind, NodeId, NodeKind, Paint, TextResize, Vec2};

const MEASURE: &str = "reading/measure";
const SEPARATOR: &str = "structure/invisible-separator";
const PRIMARY: &str = "hierarchy/primary-count";
const CONTRAST: &str = "contrast/text";
const HINTS: [&str; 3] = [MEASURE, SEPARATOR, PRIMARY];

fn ids(f: &[Finding]) -> Vec<NodeId> {
    f.iter().map(|f| f.node_id).collect()
}

fn check(doc: &Doc, rule: &str, provider: &dyn Provider) -> Vec<Finding> {
    let f = only(doc, rule, provider);
    assert_fixes_valid(doc, &f);
    f
}

/// Prose that fills many lines.
fn prose() -> String {
    "Good typography makes long passages easy to read: the measure, the size and the spacing between lines \
     work together so the eye finds the start of the next line without effort. "
        .repeat(4)
}

/// A wrapping text block (auto height) of `family` at `size` px, `w` px wide.
fn paragraph(b: &mut B, parent: NodeId, chars: &str, y: f64, w: f64, size: f64, family: &str) -> NodeId {
    let t = b.text(parent, chars, 40.0, y, w, 200.0, size, "#1F2937");
    let td = b.n(t).text.as_mut().unwrap();
    td.resize = TextResize::AutoHeight;
    td.font_family = family.into();
    t
}

fn line(b: &mut B, parent: NodeId, x: f64, y: f64, w: f64, color: &str) -> NodeId {
    let l = b.add(parent, NodeKind::Line, "Rule", x, y, w, 0.0);
    b.n(l).strokes = vec![Paint::solid(hex(color))];
    b.n(l).stroke_weight = 1.0;
    l
}

/// A filled button with a label.
fn button(b: &mut B, parent: NodeId, label: &str, x: f64, y: f64, fill: &str, text: &str) -> NodeId {
    let f = b.frame(parent, &format!("{label} button"), x, y, 160.0, 44.0);
    b.fill(f, fill);
    b.text(f, label, 16.0, 12.0, 120.0, 20.0, 14.0, text);
    f
}

/// An outlined button: no fill, a visible border.
fn outlined(b: &mut B, parent: NodeId, label: &str, x: f64, y: f64) -> NodeId {
    let f = b.frame(parent, &format!("{label} button"), x, y, 160.0, 44.0);
    b.n(f).strokes = vec![Paint::solid(hex("#2563EB"))];
    b.n(f).stroke_weight = 1.0;
    b.text(f, label, 16.0, 12.0, 120.0, 20.0, 14.0, "#2563EB");
    f
}

/// A two-stop linear gradient, top to bottom (`vertical`) or left to right.
fn gradient(from: &str, to: &str, vertical: bool) -> Paint {
    let end = if vertical { Vec2::new(0.5, 1.0) } else { Vec2::new(1.0, 0.5) };
    let start = if vertical { Vec2::new(0.5, 0.0) } else { Vec2::new(0.0, 0.5) };
    Paint::Gradient {
        kind: GradientKind::Linear,
        stops: vec![ColorStop { position: 0.0, color: hex(from) }, ColorStop { position: 1.0, color: hex(to) }],
        handles: vec![start, end, Vec2::new(0.0, 0.0)],
        opacity: 1.0,
        visible: true,
    }
}

fn desktop() -> (B, NodeId) {
    let mut b = B::new();
    let s = b.screen("Article", 1440.0, 2400.0, Device::Desktop);
    (b, s)
}

mod measure {
    use super::*;

    #[test]
    fn ankit_site_prose_column_is_a_hint_with_its_evidence() {
        // Merriweather 17 px in a 688 px column: measured ≈ 82 characters per line in Chrome.
        let (mut b, s) = desktop();
        let t = paragraph(&mut b, s, &prose(), 100.0, 688.0, 17.0, "Merriweather");
        let f = check(&b.build(), MEASURE, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].severity, Severity::Info);
        assert_eq!(f[0].category, Category::Layout);
        let d = &f[0].data;
        assert_eq!(d["charsPerLine"], 85.0);
        assert_eq!((d["averageAdvance"].clone(), d["advanceSource"].clone()), (json!(0.477), json!("table")));
        assert_eq!(d["suggestedWidth"], 535.0);
        assert_eq!(d["skillRule"], "read-measure");
        assert!(
            f[0].message.contains("about 85 characters per line") && f[0].message.contains("45–75"),
            "{}",
            f[0].message
        );
        assert!(f[0].fix.is_none());
    }

    #[test]
    fn cjk_characters_are_about_one_em_wide() {
        // Japanese at 16 px in a 600 px box: ≈ 37 characters per line, not the 78 a Latin advance
        // would claim. In a 1400 px box it is ≈ 87: a hint.
        let ja = "日本語の文章は一文字がほぼ全角の幅で表示されるので、一行に入る文字数は少なくなります。".repeat(6);
        let (mut b, s) = desktop();
        paragraph(&mut b, s, &ja, 100.0, 600.0, 16.0, "Noto Sans");
        assert!(check(&b.build(), MEASURE, &()).is_empty());
        let (mut b, s) = desktop();
        let t = paragraph(&mut b, s, &ja, 100.0, 1400.0, 16.0, "Noto Sans");
        let f = check(&b.build(), MEASURE, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].data["charsPerLine"], 88.0);
    }

    #[test]
    fn comfortable_short_and_single_line_text_is_quiet() {
        let (mut b, s) = desktop();
        // 560 px of Merriweather 17 ≈ 69 characters.
        paragraph(&mut b, s, &prose(), 100.0, 560.0, 17.0, "Merriweather");
        // A one-line caption in a wide box: its line is as long as its words.
        paragraph(&mut b, s, "Updated 3 October", 400.0, 1200.0, 14.0, "Inter");
        // Two short paragraphs separated by line breaks never wrap.
        paragraph(&mut b, s, "First line of a note.\nSecond line of the same note.", 500.0, 1200.0, 14.0, "Inter");
        // Auto-width text doesn't wrap at all.
        b.text(s, &prose(), 40.0, 700.0, 6000.0, 20.0, 16.0, "#111111");
        assert!(check(&b.build(), MEASURE, &()).is_empty());
    }

    /// A renderer that measured one family's average advance (em).
    struct Advance(&'static str, f64);

    impl Provider for Advance {
        fn average_advance(&self, family: &str, _weight: u16, _italic: bool) -> Option<f64> {
            (family == self.0).then_some(self.1)
        }
    }

    #[test]
    fn real_metrics_letter_spacing_and_unknown_fonts() {
        let (mut b, s) = desktop();
        let t = paragraph(&mut b, s, &prose(), 100.0, 688.0, 17.0, "Merriweather");
        let doc = b.build();
        // The renderer's real metrics win over the table (a wider face fits fewer characters).
        let wide = Advance("Merriweather", 0.6);
        assert!(check(&doc, MEASURE, &wide).is_empty());
        let narrow = Advance("Merriweather", 0.4);
        let f = check(&doc, MEASURE, &narrow);
        assert_eq!(
            (f[0].data["charsPerLine"].clone(), f[0].data["advanceSource"].clone()),
            (json!(101.0), json!("provider"))
        );
        // Letter spacing widens every character.
        let (mut b, s) = desktop();
        let t2 = paragraph(&mut b, s, &prose(), 100.0, 688.0, 17.0, "Merriweather");
        b.n(t2).text.as_mut().unwrap().letter_spacing = vangogh_schema::TextLength::Px(2.0);
        assert!(check(&b.build(), MEASURE, &()).is_empty());
        // Unknown families use the conservative default (0.48 em).
        let (mut b, s) = desktop();
        let t3 = paragraph(&mut b, s, &prose(), 100.0, 688.0, 17.0, "Some Custom Face");
        let f = check(&b.build(), MEASURE, &());
        assert_eq!(
            (f[0].data["charsPerLine"].clone(), f[0].data["advanceSource"].clone()),
            (json!(84.0), json!("default"))
        );
        let _ = (t, t3);
    }

    #[test]
    fn configurable_and_switchable() {
        let (mut b, s) = desktop();
        paragraph(&mut b, s, &prose(), 100.0, 688.0, 17.0, "Merriweather");
        let doc = b.build();
        let cfg = Config::from_json(r#"{"reading": {"maxCharsPerLine": 90}}"#).unwrap();
        assert!(lint(&doc, None, &cfg, &()).iter().all(|f| f.rule != MEASURE));
        let off = Config::from_json(r#"{"rules": {"reading/measure": "off"}}"#).unwrap();
        assert!(lint(&doc, None, &off, &()).iter().all(|f| f.rule != MEASURE));
    }
}

mod separator {
    use super::*;

    #[test]
    fn ghost_lines_dividers_and_borders_are_hints() {
        let (mut b, s) = desktop();
        // ankit-site's --rule #F8F8FB on paper: 1.06:1.
        let ghost = line(&mut b, s, 40.0, 100.0, 600.0, "#F8F8FB");
        let divider = b.rect(s, "Divider", 40.0, 200.0, 600.0, 1.0, "#F5F5F5"); // 1.09:1
        // A white card with a ghost border on white: its edge can't be seen at all.
        let card = b.frame(s, "Card", 40.0, 300.0, 300.0, 200.0);
        b.fill(card, "#FFFFFF");
        b.n(card).strokes = vec![Paint::solid(hex("#FAFAFA"))];
        b.n(card).stroke_weight = 1.0;
        b.text(card, "Plan", 16.0, 16.0, 80.0, 20.0, 16.0, "#111111");
        // A 4%-black hairline.
        let faint = line(&mut b, s, 40.0, 600.0, 600.0, "#000000");
        b.n(faint).strokes = vec![Paint::Solid { color: Color::BLACK, opacity: 0.04, visible: true }];
        let f = check(&b.build(), SEPARATOR, &());
        assert_eq!(ids(&f), [ghost, divider, card, faint]);
        assert!(f.iter().all(|f| f.severity == Severity::Info && f.category == Category::Structure && f.fix.is_none()));
        assert_eq!(f[0].data["ratio"], 1.06);
        assert_eq!(f[0].data["kind"], "line");
        assert_eq!(f[0].data["background"], "#FFFFFF");
        assert_eq!(f[0].data["backgroundLayers"], json!([s.to_string()]));
        assert_eq!(f[1].data["kind"], "divider");
        assert_eq!(f[2].data["kind"], "border");
        assert_eq!(f[2].data["insideRatio"], f[2].data["ratio"]);
        assert_eq!(f[0].data["skillRule"], "grp-rule");
        assert!(f[0].message.contains("1.06:1") && f[0].message.contains("can't be seen"), "{}", f[0].message);
    }

    #[test]
    fn visible_and_deliberate_lines_are_quiet() {
        let (mut b, s) = desktop();
        line(&mut b, s, 40.0, 100.0, 600.0, "#E5E7EB"); // 1.27:1
        // Tailwind gray-200 on a gray-100 card: 1.14:1, a deliberate subtle line.
        let panel = b.rect(s, "Panel", 0.0, 150.0, 800.0, 100.0, "#F3F4F6");
        let _ = panel;
        b.rect(s, "Divider", 40.0, 200.0, 600.0, 1.0, "#E5E7EB");
        // A dark section with its own divider.
        b.rect(s, "Footer", 0.0, 300.0, 1440.0, 200.0, "#111827");
        b.rect(s, "Footer divider", 40.0, 400.0, 1360.0, 1.0, "#374151");
        // A border the same color as a fill that stands out: the edge shows through the fill.
        let chip = b.frame(s, "Chip", 40.0, 600.0, 120.0, 32.0);
        b.fill(chip, "#2563EB");
        b.n(chip).strokes = vec![Paint::solid(hex("#2563EB"))];
        b.n(chip).stroke_weight = 1.0;
        // A ghost border on a card that has a shadow: the shadow draws the edge.
        let lifted = b.frame(s, "Lifted card", 40.0, 700.0, 300.0, 200.0);
        b.fill(lifted, "#FFFFFF");
        b.n(lifted).strokes = vec![Paint::solid(hex("#FAFAFA"))];
        b.n(lifted).stroke_weight = 1.0;
        b.n(lifted).effects = Some(vec![Effect::DropShadow {
            color: Color::rgba(0.0, 0.0, 0.0, 0.1),
            x: 0.0,
            y: 2.0,
            blur: 8.0,
            spread: 0.0,
            visible: true,
            show_shadow_behind_node: None,
        }]);
        // A frame without a fill whose children fill it: its border is judged against them, so not here.
        let holder = b.frame(s, "Holder", 400.0, 700.0, 300.0, 200.0);
        b.n(holder).strokes = vec![Paint::solid(hex("#FAFAFA"))];
        b.n(holder).stroke_weight = 1.0;
        b.rect(holder, "Photo backdrop", 0.0, 0.0, 300.0, 200.0, "#111827");
        // A line across a gradient isn't judged (the background under it varies).
        let hero = b.rect(s, "Hero", 0.0, 1000.0, 1440.0, 300.0, "#000000");
        b.n(hero).fills = vec![gradient("#FFFFFF", "#F0F0F0", false)];
        line(&mut b, s, 40.0, 1100.0, 600.0, "#FEFEFE");
        assert!(check(&b.build(), SEPARATOR, &()).is_empty(), "{:#?}", check(&b.build(), SEPARATOR, &()));
    }

    #[test]
    fn lines_on_filled_shapes_are_not_judged_against_what_is_under_the_shape() {
        // A white rule on a dark star burst: the burst is the backdrop (not hit-tested, so not
        // judged), never the white screen under it (1:1, "can't be seen").
        let (mut b, s) = desktop();
        let burst = b.add(s, NodeKind::Star, "Burst", 0.0, 50.0, 800.0, 200.0);
        b.fill(burst, "#111111");
        line(&mut b, s, 40.0, 150.0, 600.0, "#FFFFFF");
        assert!(check(&b.build(), SEPARATOR, &()).is_empty());
    }

    #[test]
    fn threshold_is_configurable() {
        let (mut b, s) = desktop();
        line(&mut b, s, 40.0, 100.0, 600.0, "#E5E7EB"); // 1.27:1
        let cfg = Config::from_json(r#"{"separators": {"minContrast": 1.5}}"#).unwrap();
        assert_eq!(lint(&b.build(), None, &cfg, &()).iter().filter(|f| f.rule == SEPARATOR).count(), 1);
    }
}

mod primary {
    use super::*;

    #[test]
    fn two_filled_buttons_in_one_group_compete() {
        let (mut b, s) = desktop();
        let row = b.frame(s, "Hero actions", 40.0, 100.0, 400.0, 44.0);
        let a = button(&mut b, row, "Get started", 0.0, 0.0, "#2563EB", "#FFFFFF");
        let c = button(&mut b, row, "Learn more", 180.0, 0.0, "#111827", "#FFFFFF");
        let f = check(&b.build(), PRIMARY, &());
        assert_eq!(ids(&f), [row]);
        assert_eq!((f[0].severity, f[0].category), (Severity::Info, Category::Layout));
        let d = &f[0].data;
        assert_eq!(d["count"], 2);
        assert_eq!(d["buttons"][0]["id"], a.to_string());
        assert_eq!(d["buttons"][0]["label"], "Get started");
        assert_eq!(d["buttons"][0]["ratio"], 5.17);
        assert_eq!(d["buttons"][1]["id"], c.to_string());
        assert_eq!(d["skillRule"], "act-primary");
        assert!(f[0].message.contains("“Get started” and “Learn more”"), "{}", f[0].message);
    }

    #[test]
    fn single_child_wrappers_belong_to_the_same_group() {
        let (mut b, s) = desktop();
        let row = b.frame(s, "Toolbar", 40.0, 100.0, 600.0, 60.0);
        for (i, label) in ["Export", "Share", "Publish"].into_iter().enumerate() {
            let wrap = b.frame(row, "Slot", i as f64 * 200.0, 0.0, 180.0, 60.0);
            button(&mut b, wrap, label, 0.0, 8.0, "#7C3AED", "#FFFFFF");
        }
        let f = check(&b.build(), PRIMARY, &());
        assert_eq!(ids(&f), [row]);
        assert_eq!(f[0].data["count"], 3);
    }

    #[test]
    fn one_primary_repeated_actions_and_decision_pairs_are_quiet() {
        let (mut b, s) = desktop();
        // One filled, one outlined, one quiet tinted.
        let row = b.frame(s, "Hero actions", 40.0, 100.0, 600.0, 44.0);
        button(&mut b, row, "Get started", 0.0, 0.0, "#2563EB", "#FFFFFF");
        outlined(&mut b, row, "Learn more", 180.0, 0.0);
        button(&mut b, row, "Contact", 360.0, 0.0, "#EFF6FF", "#1D4ED8");
        // Cards that each offer the same action.
        for i in 0..3 {
            let card = b.frame(s, "Plan card", 40.0 + i as f64 * 320.0, 300.0, 300.0, 200.0);
            b.fill(card, "#FFFFFF");
            button(&mut b, card, "Choose plan", 16.0, 140.0, "#2563EB", "#FFFFFF");
        }
        // The same action repeated in one list.
        let list = b.frame(s, "Rows", 40.0, 600.0, 600.0, 200.0);
        button(&mut b, list, "Retry", 0.0, 0.0, "#2563EB", "#FFFFFF");
        button(&mut b, list, "Retry", 0.0, 60.0, "#2563EB", "#FFFFFF");
        // A decision whose no weighs the same as its yes.
        let dialog = b.frame(s, "Confirm", 40.0, 900.0, 400.0, 44.0);
        button(&mut b, dialog, "Delete file", 0.0, 0.0, "#DC2626", "#FFFFFF");
        button(&mut b, dialog, "Cancel", 180.0, 0.0, "#111827", "#FFFFFF");
        // Dark mode: the secondary is a raised neutral, not a primary.
        let dark = b.frame(s, "Dark bar", 40.0, 1000.0, 600.0, 80.0);
        b.fill(dark, "#1E1E1E");
        button(&mut b, dark, "Run", 16.0, 18.0, "#1473E6", "#FFFFFF");
        button(&mut b, dark, "Stop", 200.0, 18.0, "#3E3E3E", "#E1E1E1");
        // Links and tabs aren't buttons.
        let nav = b.frame(s, "Nav", 40.0, 1200.0, 600.0, 44.0);
        for (i, name) in ["Home tab", "Docs tab"].into_iter().enumerate() {
            let t = b.frame(nav, name, i as f64 * 180.0, 0.0, 160.0, 44.0);
            b.fill(t, "#111827");
        }
        let f = check(&b.build(), PRIMARY, &());
        assert!(f.is_empty(), "{f:#?}");
    }
}

mod mixed_contrast {
    use super::*;

    #[test]
    fn text_across_two_backgrounds_is_a_hint_with_both_sides() {
        let (mut b, s) = desktop();
        let card = b.rect(s, "Dark card", 0.0, 0.0, 300.0, 200.0, "#111827");
        // White text, its left 60 % on the dark card and the rest on the white screen.
        let t = b.text(s, "Overhanging title", 120.0, 20.0, 300.0, 24.0, 16.0, "#FFFFFF");
        let doc = b.build();
        let f = check(&doc, CONTRAST, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].severity, Severity::Info);
        let d = &f[0].data;
        assert_eq!(d["backgroundVaries"], true);
        assert_eq!(d["ratio"], 1.0);
        assert_eq!(d["maxRatio"], 17.74);
        assert_eq!(d["background"], "#FFFFFF");
        assert_eq!(d["backgrounds"], json!(["#111827", "#FFFFFF"]));
        // 6 of the 16 samples across its width are off the card.
        assert_eq!((d["failingShare"].clone(), d["samples"].clone()), (json!(0.38), json!(32)));
        assert_eq!(d["backgroundLayers"], json!([card.to_string(), s.to_string()]));
        assert_eq!(d["skillRule"], "read-contrast");
        assert!(f[0].message.contains("38% of its box"), "{}", f[0].message);
        // Switched off per project; the contrast floor itself stays on.
        let cfg = Config::from_json(r#"{"contrast": {"mixedBackgrounds": false}}"#).unwrap();
        assert!(lint(&doc, None, &cfg, &()).iter().all(|f| f.rule != CONTRAST));
    }

    #[test]
    fn failing_everywhere_is_an_error_whose_fix_passes_everywhere() {
        let (mut b, s) = desktop();
        let hero = b.rect(s, "Hero", 0.0, 0.0, 1440.0, 400.0, "#000000");
        b.n(hero).fills = vec![gradient("#FFFFFF", "#E5E7EB", true)];
        let t = b.text(s, "Faint subtitle", 40.0, 100.0, 300.0, 200.0, 16.0, "#C0C4CC");
        let mut doc = b.build();
        let f = check(&doc, CONTRAST, &());
        assert_eq!(ids(&f), [t]);
        assert_eq!(f[0].severity, Severity::Error);
        assert_eq!(f[0].data["failingShare"], 1.0);
        assert!(f[0].data["backgrounds"].as_array().unwrap().len() > 3);
        apply_fix(&mut doc, &f[0]);
        assert!(check(&doc, CONTRAST, &()).is_empty());
        // Off for hints doesn't silence an error.
        let cfg = Config::from_json(r#"{"contrast": {"mixedBackgrounds": false}}"#).unwrap();
        let (mut b, s) = desktop();
        let hero = b.rect(s, "Hero", 0.0, 0.0, 1440.0, 400.0, "#000000");
        b.n(hero).fills = vec![gradient("#FFFFFF", "#E5E7EB", true)];
        b.text(s, "Faint subtitle", 40.0, 100.0, 300.0, 200.0, 16.0, "#C0C4CC");
        assert_eq!(lint(&b.build(), None, &cfg, &()).iter().filter(|f| f.rule == CONTRAST).count(), 1);
    }

    #[test]
    fn gradients_that_pass_everywhere_are_verified_not_flagged() {
        let (mut b, s) = desktop();
        let hero = b.rect(s, "Hero", 0.0, 0.0, 1440.0, 400.0, "#000000");
        b.n(hero).fills = vec![gradient("#1E3A8A", "#111827", true)];
        b.text(s, "Ship faster", 40.0, 100.0, 600.0, 60.0, 48.0, "#FFFFFF");
        // Figma's default fade (black → transparent) over white, text in its dark top part.
        let fade = b.rect(s, "Fade", 0.0, 500.0, 1440.0, 400.0, "#000000");
        b.n(fade).fills = vec![Paint::gradient(GradientKind::Linear, Color::BLACK)];
        b.text(s, "On the dark end", 40.0, 520.0, 300.0, 24.0, 16.0, "#FFFFFF");
        // A pill under part of a label, both parts readable.
        let pill = b.rect(s, "Pill", 40.0, 1000.0, 80.0, 24.0, "#DBEAFE");
        b.n(pill).corner_radius = 12.0;
        b.text(s, "New feature", 48.0, 1002.0, 160.0, 20.0, 14.0, "#1E3A8A");
        assert!(check(&b.build(), CONTRAST, &()).is_empty(), "{:#?}", check(&b.build(), CONTRAST, &()));
    }
}

mod compare {
    use super::*;

    /// Two screens: a card with text, a hero row with two primary buttons.
    fn two_screens() -> (Doc, [NodeId; 3]) {
        let mut b = B::new();
        let s1 = b.screen("One", 1440.0, 900.0, Device::Desktop);
        let card = b.rect(s1, "Card", 0.0, 0.0, 400.0, 200.0, "#1F2937");
        let text = b.text(s1, "On the card", 20.0, 20.0, 200.0, 24.0, 16.0, "#374151"); // fails on the card
        b.text(s1, "Elsewhere", 20.0, 400.0, 200.0, 24.0, 16.0, "#CCCCCC"); // fails on white
        let s2 = b.add(b.page(), NodeKind::Frame, "Two", 1600.0, 0.0, 1440.0, 900.0);
        b.fill(s2, "#FFFFFF");
        let row = b.frame(s2, "Hero actions", 40.0, 100.0, 400.0, 44.0);
        button(&mut b, row, "Get started", 0.0, 0.0, "#2563EB", "#FFFFFF");
        button(&mut b, row, "Learn more", 180.0, 0.0, "#111827", "#FFFFFF");
        (b.build(), [card, text, row])
    }

    fn rules_and_nodes(r: &Report) -> Vec<(String, NodeId)> {
        r.findings.iter().map(|f| (f.rule.clone(), f.node_id)).collect()
    }

    #[test]
    fn compare_lints_the_screens_a_change_touches_in_both_revisions() {
        let (before, [card, text, row]) = two_screens();
        let cfg = Config::default();
        // The run made the card white: the text on it now passes; the text elsewhere on that
        // screen still fails, and the other screen (the hero row) is not linted at all.
        let mut d = before.document().clone();
        let mut white = before.get(card).unwrap().clone();
        white.fills = vec![Paint::solid(Color::WHITE)];
        d.nodes.insert(card, white.into());
        let after = Doc::from_document(d).unwrap();
        let (was, now) = Linter::standard().compare(&before, &after, &[card], &cfg, &(), None);
        let on = |r: &Report, id| r.findings.iter().any(|f| f.node_id == id);
        assert!(on(&was, text) && !on(&now, text), "{:?} / {:?}", rules_and_nodes(&was), rules_and_nodes(&now));
        assert!(!on(&was, row) && !on(&now, row));
        assert_eq!(rules_and_nodes(&was).len(), rules_and_nodes(&now).len() + 1);
        // Nothing changed: nothing to lint.
        assert!(Linter::standard().compare(&before, &before, &[], &cfg, &(), None).1.findings.is_empty());
    }
}

/// Well-designed screens produce no hints at all (and no contrast findings): the hints must not
/// become noise.
mod no_noise {
    use super::*;

    fn article() -> Doc {
        let (mut b, s) = desktop();
        let nav = b.frame(s, "Nav", 0.0, 0.0, 1440.0, 64.0);
        b.fill(nav, "#FFFFFF");
        b.text(nav, "vanGogh", 40.0, 20.0, 80.0, 24.0, 18.0, "#111827");
        for (i, name) in ["Docs", "Pricing", "Blog"].into_iter().enumerate() {
            b.text(nav, name, 900.0 + i as f64 * 100.0, 22.0, 60.0, 20.0, 14.0, "#374151");
        }
        button(&mut b, nav, "Sign up", 1240.0, 10.0, "#2563EB", "#FFFFFF");
        line(&mut b, s, 0.0, 64.0, 1440.0, "#E5E7EB");
        // Hero on a dark gradient: white text passes everywhere; one primary, one outlined.
        let hero = b.rect(s, "Hero", 0.0, 64.0, 1440.0, 480.0, "#000000");
        b.n(hero).fills = vec![Paint::Gradient {
            kind: GradientKind::Linear,
            stops: vec![
                ColorStop { position: 0.0, color: hex("#1E3A8A") },
                ColorStop { position: 1.0, color: hex("#111827") },
            ],
            handles: vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)],
            opacity: 1.0,
            visible: true,
        }];
        b.text(s, "Design with your AI, not around it", 120.0, 160.0, 900.0, 64.0, 48.0, "#FFFFFF");
        let sub =
            paragraph(&mut b, s, "Every change it makes is a tracked, reviewable step.", 240.0, 640.0, 20.0, "Inter");
        b.fill(sub, "#E5E7EB");
        let actions = b.frame(s, "Hero actions", 120.0, 320.0, 400.0, 44.0);
        button(&mut b, actions, "Get started", 0.0, 0.0, "#FFFFFF", "#111827");
        let more = b.frame(actions, "Learn more button", 180.0, 0.0, 160.0, 44.0);
        b.n(more).strokes = vec![Paint::solid(hex("#FFFFFF"))];
        b.n(more).stroke_weight = 1.0;
        b.text(more, "Learn more", 16.0, 12.0, 120.0, 20.0, 14.0, "#FFFFFF");
        // The article column: 620 px of Inter 18 ≈ 73 characters; dividers that show.
        let mut y = 600.0;
        for _ in 0..3 {
            paragraph(&mut b, s, &prose(), y, 620.0, 18.0, "Inter");
            y += 240.0;
            line(&mut b, s, 40.0, y - 20.0, 640.0, "#E5E7EB");
        }
        // Pricing cards with visible borders, each with the same action.
        for i in 0..3 {
            let card = b.frame(s, "Plan card", 40.0 + i as f64 * 340.0, 1400.0, 320.0, 240.0);
            b.fill(card, "#FFFFFF");
            b.n(card).strokes = vec![Paint::solid(hex("#E5E7EB"))];
            b.n(card).stroke_weight = 1.0;
            b.text(card, "Team", 24.0, 24.0, 120.0, 28.0, 20.0, "#111827");
            b.text(card, "For small studios", 24.0, 60.0, 200.0, 20.0, 14.0, "#4B5563");
            b.rect(card, "Divider", 24.0, 100.0, 272.0, 1.0, "#E5E7EB");
            button(&mut b, card, "Choose plan", 24.0, 172.0, "#2563EB", "#FFFFFF");
        }
        // A gray panel with a subtle divider, a confirm dialog with an equal-weight pair.
        let panel = b.frame(s, "Settings panel", 40.0, 1700.0, 600.0, 300.0);
        b.fill(panel, "#F3F4F6");
        b.text(panel, "Notifications", 24.0, 24.0, 200.0, 24.0, 16.0, "#111827");
        b.rect(panel, "Divider", 24.0, 64.0, 552.0, 1.0, "#E5E7EB");
        let dialog = b.frame(panel, "Confirm", 24.0, 200.0, 400.0, 44.0);
        button(&mut b, dialog, "Discard draft", 0.0, 0.0, "#DC2626", "#FFFFFF");
        button(&mut b, dialog, "Keep editing", 180.0, 0.0, "#E5E7EB", "#111827");
        // A dark footer.
        let footer = b.frame(s, "Footer", 0.0, 2100.0, 1440.0, 300.0);
        b.fill(footer, "#111827");
        b.text(footer, "© vanGogh", 40.0, 40.0, 100.0, 20.0, 14.0, "#D1D5DB");
        b.rect(footer, "Footer divider", 40.0, 100.0, 1360.0, 1.0, "#374151");
        b.build()
    }

    #[test]
    fn a_well_designed_page_has_no_hints() {
        let doc = article();
        let f: Vec<Finding> = lint(&doc, None, &Config::default(), &())
            .into_iter()
            .filter(|f| HINTS.contains(&f.rule.as_str()) || f.rule == CONTRAST)
            .collect();
        assert!(f.is_empty(), "{f:#?}");
    }

    #[test]
    fn the_login_fixture_has_no_hints() {
        let doc =
            Doc::from_document(serde_json::from_str(include_str!("../fixtures/login-screen.json")).unwrap()).unwrap();
        assert!(run(&doc).iter().all(|f| !HINTS.contains(&f.rule.as_str())));
    }
}
