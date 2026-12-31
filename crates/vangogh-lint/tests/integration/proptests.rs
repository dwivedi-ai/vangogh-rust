//! Property tests over random documents: the lint never panics, reports only existing in-scope
//! layers on the right page, is deterministic and sorted, and every available fix dry-runs.

use crate::common;

use common::{B, assert_fixes_valid, collection, try_exec, variable};
use proptest::prelude::*;
use serde_json::json;
use std::collections::HashMap;
use vangogh_doc::Doc;
use vangogh_lint::*;
use vangogh_schema::{
    Affine, Color, Device, GradientKind, NodeId, NodeKind, Paint, ROOT_ID, TextResize, TextRun, TextStyle,
};

const NAMES: &[&str] = &[
    "Frame 1",
    "Rectangle 12",
    "Text",
    "Close button",
    "Card",
    "Tab bar",
    "Primary btn",
    "Spacer",
    "Group 4",
    "Vector",
    "Email field",
    "Hero",
    "Toggle",
    "",
];
const TEXTS: &[&str] =
    &["Sign in", "", "  ", "Welcome back to the app", "✕", "Multi\nline text", "Prix: 12 €", "🙂 ok", LONG];
const LONG: &str = "Long passages of running text wrap across many lines, so their measure matters: the eye has \
                    to travel back to the start of each line, and the longer the line the harder that is.";
const SIZES: &[f64] = &[9.5, 12.0, 13.0, 15.0, 16.0, 17.0, 18.66, 24.0, 33.0];
const IMG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Debug, Clone)]
struct Spec {
    parent: usize,
    kind: u8,
    pos: (f64, f64),
    size: (f64, f64),
    rotate: bool,
    fill: u8,
    rgb: (u8, u8, u8),
    opacity: u8,
    visible: bool,
    clip: bool,
    radius: f64,
    name: usize,
    text: usize,
    font: usize,
    bold: bool,
    run: bool,
}

/// Colors from a small palette (token values, near misses, grays) or anything.
fn rgb() -> impl Strategy<Value = (u8, u8, u8)> {
    prop_oneof![
        prop::sample::select(vec![
            (0, 0, 0),
            (128, 128, 128),
            (127, 129, 128),
            (37, 99, 235),
            (209, 213, 219),
            (255, 255, 255)
        ]),
        any::<(u8, u8, u8)>(),
    ]
}

fn spec() -> impl Strategy<Value = Spec> {
    (
        (0usize..64, 0u8..7, (-40.0f64..400.0, -40.0f64..800.0), (0.0f64..400.0, 0.0f64..300.0), any::<bool>()),
        (0u8..6, rgb(), 0u8..5, prop::bool::weighted(0.9), any::<bool>(), 0.0f64..60.0),
        (0usize..NAMES.len(), 0usize..TEXTS.len(), 0usize..SIZES.len(), any::<bool>(), prop::bool::weighted(0.2)),
    )
        .prop_map(
            |(
                (parent, kind, pos, size, rotate),
                (fill, rgb, opacity, visible, clip, radius),
                (name, text, font, bold, run),
            )| {
                // Half the positions and sizes are whole pixels, like real designs.
                let snap = |v: f64, k: usize| if (k + name).is_multiple_of(2) { v.round() } else { v };
                Spec {
                    parent,
                    kind,
                    pos: (snap(pos.0, 0), snap(pos.1, 1)),
                    size: (snap(size.0, 0), snap(size.1, 1)),
                    rotate: rotate && kind % 3 == 0,
                    fill,
                    rgb,
                    opacity,
                    visible,
                    clip,
                    radius,
                    name,
                    text,
                    font,
                    bold,
                    run,
                }
            },
        )
}

fn paint(kind: u8, rgb: (u8, u8, u8)) -> Vec<Paint> {
    let c = Color::rgba(rgb.0 as f32 / 255.0, rgb.1 as f32 / 255.0, rgb.2 as f32 / 255.0, 1.0);
    match kind {
        0 => vec![],
        1 | 2 => vec![Paint::solid(c)],
        3 => vec![Paint::Solid { color: c, opacity: 0.5, visible: true }],
        4 => vec![Paint::gradient(GradientKind::Linear, c)],
        _ => vec![Paint::image(IMG, 64, 64)],
    }
}

fn build(screens: &[(Device, f64)], specs: &[Spec]) -> Doc {
    let mut b = B::new();
    let mut containers = vec![b.page()];
    for (k, (device, w)) in screens.iter().enumerate() {
        let s = b.screen("Screen", *w, 800.0, *device);
        b.n(s).transform = Affine::translate(k as f64 * 500.0, 0.0);
        containers.push(s);
    }
    for sp in specs {
        let parent = containers[sp.parent % containers.len()];
        let kind = [
            NodeKind::Frame,
            NodeKind::Group,
            NodeKind::Rectangle,
            NodeKind::Ellipse,
            NodeKind::Text,
            NodeKind::Line,
            NodeKind::Frame,
        ][sp.kind as usize];
        let id = if kind == NodeKind::Text {
            b.text(
                parent,
                TEXTS[sp.text],
                sp.pos.0,
                sp.pos.1,
                sp.size.0,
                sp.size.1.min(60.0),
                SIZES[sp.font],
                "#000000",
            )
        } else {
            b.add(parent, kind, NAMES[sp.name], sp.pos.0, sp.pos.1, sp.size.0, sp.size.1)
        };
        let n = b.n(id);
        if kind != NodeKind::Line {
            n.fills = paint(sp.fill, sp.rgb);
        }
        // Lines, and boxes picked by `clip`, get a stroke (separators and borders).
        if kind == NodeKind::Line || (sp.clip && kind != NodeKind::Text) {
            n.strokes = paint(sp.fill % 4 + 1, (sp.rgb.1, sp.rgb.2, sp.rgb.0));
            n.stroke_weight = 1.0;
        }
        if sp.rotate {
            n.transform = Affine::rotate(0.4).mul(&n.transform);
        }
        n.opacity = [1.0, 1.0, 0.5, 0.0, 0.25][sp.opacity as usize];
        n.visible = sp.visible;
        if kind == NodeKind::Frame {
            n.clips_content = sp.clip;
            n.corner_radius = sp.radius;
        }
        if let Some(t) = n.text.as_mut() {
            t.font_weight = if sp.bold { 700 } else { 400 };
            if sp.clip {
                t.resize = TextResize::AutoHeight;
            }
            if sp.run && t.len16() >= 2 && t.characters.is_char_boundary(1) {
                let style = TextStyle {
                    font_size: Some(SIZES[(sp.font + 1) % SIZES.len()]),
                    fills: Some(paint(1, (sp.rgb.2, sp.rgb.0, sp.rgb.1))),
                    ..TextStyle::default()
                };
                t.runs = vec![TextRun { start: 0, end: 1, style }];
            }
        }
        if matches!(kind, NodeKind::Frame | NodeKind::Group) {
            containers.push(id);
        }
    }
    b.build()
}

/// Add design-system data to a random document, by `flags`: variables (two modes, some bound, a
/// frame in the second mode), semantics, auto layout, components with instances.
fn enrich(doc: &mut Doc, flags: u8) {
    let frames: Vec<NodeId> = doc.find(ROOT_ID, |n| n.kind == NodeKind::Frame);
    if flags & 1 != 0 {
        let (col, modes) = collection(doc, "Theme", &["Light", "Dark"]);
        let a = variable(doc, col, "color/a", json!("#000000"), &[]);
        let b = variable(doc, col, "color/b", json!("#808080"), &["allFills"]);
        let _ = try_exec(doc, "variable.setValue", json!({ "id": b, "mode": modes[1], "value": "#000000" }));
        variable(doc, col, "space/1", json!(6), &["gap"]);
        variable(doc, col, "type/1", json!(16), &["fontSize"]);
        for (k, id) in frames.iter().enumerate() {
            if k % 3 == 1 {
                let _ = try_exec(doc, "variable.bind", json!({ "ids": [id], "path": "fills.0.color", "variable": a }));
            }
            if k % 5 == 2 {
                let _ = try_exec(doc, "node.setMode", json!({ "ids": [id], "collection": col, "mode": modes[1] }));
            }
        }
    }
    for (k, id) in frames.iter().enumerate() {
        if doc.get(*id).is_none() {
            continue;
        }
        if flags & 2 != 0 && k % 2 == 0 {
            let role = ["button", "image", "heading"][k % 3];
            let props = json!({ "semantics": { "role": role } });
            let _ = try_exec(doc, "node.setProperties", json!({ "ids": [id], "properties": props }));
        }
        if flags & 4 != 0 && k % 3 == 0 {
            let p = k as f64;
            let _ = try_exec(doc, "autoLayout.add", json!({ "ids": [id], "gap": p + 0.5, "padding": [p, p, p, p] }));
        }
        if flags & 8 != 0
            && k % 4 == 1
            && let Ok(main) = try_exec(doc, "component.create", json!({ "ids": [id], "name": "Button" }))
            && let Some(parent) = doc.get(main[0]).and_then(|n| n.parent)
        {
            let _ = try_exec(doc, "instance.create", json!({ "component": main[0], "parent": parent, "x": 7, "y": 9 }));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn lint_is_total_scoped_sorted_deterministic_and_fixable(
        screens in prop::collection::vec((prop::sample::select(vec![Device::Phone, Device::Tablet, Device::Desktop, Device::Custom]), 300.0f64..1200.0), 0..3),
        specs in prop::collection::vec(spec(), 0..40),
        flags in 0u8..16,
        scope_pick in prop::option::of(prop::collection::vec(0usize..64, 1..4)),
    ) {
        let mut doc = build(&screens, &specs);
        enrich(&mut doc, flags);
        let p = ();
        let all: Vec<NodeId> = doc.subtree(ROOT_ID);
        let scope: Option<Vec<NodeId>> = scope_pick.map(|v| v.iter().map(|k| all[k % all.len()]).collect());
        let report = lint_report(&doc, scope.as_deref(), &crate::common::scales(), &p);

        // Deterministic: same input, same output (also from a fresh copy of the document).
        let again = lint_report(&Doc::from_document(doc.document().clone()).unwrap(), scope.as_deref(), &crate::common::scales(), &p);
        prop_assert_eq!(&report, &again);

        let order: HashMap<NodeId, usize> = all.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let mut last = 0;
        for f in &report.findings {
            let n = doc.get(f.node_id);
            prop_assert!(n.is_some(), "{} reported a missing node", f.rule);
            prop_assert!(n.unwrap().kind.is_scene(), "{} reported a page", f.rule);
            prop_assert_eq!(Some(f.page_id), doc.page_of(f.node_id));
            if let Some(scope) = &scope {
                prop_assert!(scope.iter().any(|s| *s == f.node_id || doc.is_ancestor(*s, f.node_id) || *s == ROOT_ID),
                    "{} reported {} outside the scope", f.rule, f.node_id);
            }
            let o = order[&f.node_id];
            prop_assert!(o >= last, "findings out of document order");
            last = o;
            prop_assert!(RULE_IDS.contains(&f.rule.as_str()));
            prop_assert!(!f.message.is_empty());
        }
        prop_assert_eq!(report.summary.total, report.findings.len());
        prop_assert!(report.summary.score <= 100);
        assert_fixes_valid(&doc, &report.findings);

        // Comparing a change (here: no edit, so both sides match): the screens it touches report a
        // subset of the whole-file findings that keeps every finding on a changed layer;
        // everything changed is the whole-file run.
        let cfg = crate::common::scales();
        let whole = lint(&doc, None, &cfg, &p);
        let compare = |changed: &[NodeId]| Linter::standard().compare(&doc, &doc, changed, &cfg, &p, None);
        if let Some(changed) = &scope {
            let (was, now) = compare(changed);
            prop_assert_eq!(&was.findings, &now.findings);
            prop_assert!(now.findings.iter().all(|f| whole.contains(f)), "a compared finding the whole run lacks");
            for f in whole.iter().filter(|f| changed.contains(&f.node_id)) {
                prop_assert!(now.findings.contains(f), "{} on changed {} dropped", f.rule, f.node_id);
            }
        }
        prop_assert_eq!(compare(&all).1.findings, whole);
    }
}
