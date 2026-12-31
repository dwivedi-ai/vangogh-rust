//! The public API: lowering semantics, errors, determinism, tokens per target, escaping, and the
//! TypeScript declarations of the IR.

use crate::common;

use common::{B, PAGE, hex};
use vangogh_codegen::*;
use vangogh_layout::{Align, AutoLayout, Axes, Gap, LayoutMode, Sides, Sizing};
use vangogh_schema::{Color, Document, Effect, FractionalIndex, Node, NodeId, NodeKind, Paint, ROOT_ID, TextLength};

fn ir(f: &common::Fixture) -> IrDocument {
    lower(&f.doc, f.root, &f.provider).unwrap()
}

fn find<'a>(n: &'a IrNode, name: &str) -> &'a IrNode {
    let mut hit = None;
    n.walk(&mut |c| {
        if hit.is_none() && c.name == name {
            hit = Some(c);
        }
    });
    hit.unwrap_or_else(|| panic!("no node {name:?}"))
}

#[test]
fn errors_name_the_problem() {
    let f = common::login();
    assert_eq!(
        lower(&f.doc, NodeId::new(9, 9), &NoProvider).unwrap_err(),
        CodegenError::NodeNotFound(NodeId::new(9, 9))
    );
    assert!(matches!(lower(&f.doc, PAGE, &NoProvider), Err(CodegenError::NotRenderable { kind: NodeKind::Page, .. })));
    assert!(matches!(
        lower(&f.doc, ROOT_ID, &NoProvider),
        Err(CodegenError::NotRenderable { kind: NodeKind::Document, .. })
    ));
    assert_eq!("swift".parse::<Target>().unwrap_err(), CodegenError::UnknownTarget("swift".into()));
    for t in Target::ALL {
        assert_eq!(t.name().parse::<Target>().unwrap(), t);
        assert_eq!(serde_json::to_value(t).unwrap(), t.name());
    }
    assert_eq!("CSS".parse::<Target>().unwrap(), Target::Html);
}

#[test]
fn too_deep_trees_are_rejected_not_overflowed() {
    let mut b = B::new();
    let mut parent = b.frame(PAGE, "0", 0.0, 0.0, 10.0, 10.0, None);
    let root = parent;
    let mut at_limit = root;
    for i in 0..(MAX_DEPTH + 5) {
        parent = b.add(parent, NodeKind::Group, &i.to_string(), 0.0, 0.0, 10.0, 10.0);
        if i + 1 == MAX_DEPTH {
            at_limit = parent;
        }
    }
    assert!(matches!(lower(&b.doc, root, &NoProvider), Err(CodegenError::TooDeep(_))));
    // MAX_DEPTH levels lower and emit fine, even on a test thread's small stack (debug build).
    let mut doc = b.doc.clone();
    doc.nodes.retain(|_, n| n.kind != NodeKind::Group || n.name.parse::<usize>().is_ok_and(|i| i < MAX_DEPTH));
    let _ = at_limit;
    let d = lower(&doc, root, &NoProvider).unwrap();
    assert_eq!(d.root.len(), MAX_DEPTH + 1);
    for t in Target::ALL {
        assert!(!emit(&d, t, &Options::default()).is_empty());
    }
}

#[test]
fn screens_become_roots_at_the_origin() {
    let f = common::login();
    let d = ir(&f);
    assert_eq!(d.format, IR_FORMAT);
    assert_eq!(d.root.layout.position, IrPosition::Root);
    assert_eq!(d.root.layout.bounds, IrRect { x: 0.0, y: 0.0, width: 393.0, height: 852.0 });
    assert_eq!(d.root.kind, IrKind::Box);
    assert!(d.root.notes.iter().any(|n| n.code == IrNoteCode::AbsoluteLayout), "absolute layouts carry the hint");
    let heading = find(&d.root, "Welcome back");
    assert_eq!(heading.kind, IrKind::Text);
    assert_eq!(heading.layout.position, IrPosition::Absolute);
    assert_eq!((heading.layout.bounds.x, heading.layout.bounds.y), (24.0, 96.0));
    assert_eq!(heading.layout.sizing, IrAxes::splat(IrSizing::Hug), "auto-width text hugs");
    let ts = heading.style.text.as_ref().unwrap();
    assert_eq!((ts.font_weight, ts.font_size.value(), ts.font_family.as_str()), (600, 28.0, "Geist"));
    // A subtree can be lowered too (any layer).
    let field = find(&d.root, "Email field").source;
    let sub = lower(&f.doc, field, &NoProvider).unwrap();
    assert_eq!(sub.root.layout.bounds.x, 0.0);
    assert_eq!(sub.root.children.len(), 1);
    // The IR round-trips through JSON.
    let json = serde_json::to_string(&d).unwrap();
    assert_eq!(serde_json::from_str::<IrDocument>(&json).unwrap(), d);
}

#[test]
fn auto_layout_from_the_provider_is_lowered_and_laid_out() {
    let f = common::card();
    let d = ir(&f);
    assert_eq!(d.root.kind, IrKind::Stack);
    let al = d.root.layout.auto_layout.as_ref().unwrap();
    assert_eq!((al.mode, al.padding.top.value()), (IrLayoutMode::Vertical, 24.0));
    assert!(matches!(&al.gap, IrGap::Fixed { value } if value.value() == 16.0));
    // Hug height = padding + children + gaps (160 + 30 + 40 + 44 + 3 × 16 + 2 × 24).
    assert_eq!(d.root.layout.bounds.height, 24.0 + 160.0 + 16.0 + 30.0 + 16.0 + 40.0 + 16.0 + 44.0 + 24.0);
    let hero = find(&d.root, "Hero");
    assert_eq!(hero.layout.position, IrPosition::Flow);
    assert_eq!(hero.layout.sizing.x, IrSizing::Fill);
    assert_eq!(hero.layout.bounds, IrRect { x: 24.0, y: 24.0, width: 272.0, height: 160.0 });
    // The button fills the rest of the actions row: 272 − 70 (price) − 12 (gap).
    let btn = find(&d.root, "Get started");
    assert_eq!(btn.kind, IrKind::Stack);
    assert_eq!(btn.layout.bounds.width, 272.0 - 70.0 - 12.0);
    assert_eq!(btn.semantics.as_ref().unwrap().role, Some(IrRole::Button));
    // Hidden layers are skipped.
    let shapes = ir(&common::shapes());
    assert_eq!(find(&shapes.root, "Dots").children.len(), 2);
}

#[test]
fn sizing_is_normalized_to_what_it_does() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Row", 0.0, 0.0, 300.0, 50.0, None);
    b.stack(
        root,
        AutoLayout { mode: LayoutMode::Horizontal, gap: Gap::Fixed(0.0), ..AutoLayout::default() },
        Axes::splat(Sizing::Hug),
    );
    let r = b.rect(root, "Fill in a hugging row", 0.0, 0.0, 40.0, 20.0, "#000000");
    b.sizing(r, Axes::splat(Sizing::Fill));
    let free = b.frame(PAGE, "Free", 0.0, 0.0, 100.0, 100.0, None);
    let s = b.rect(free, "Fill outside auto layout", 0.0, 0.0, 10.0, 10.0, "#000000");
    b.sizing(s, Axes::splat(Sizing::Fill));
    let h = b.rect(free, "Hug shape", 0.0, 0.0, 10.0, 10.0, "#000000");
    b.sizing(h, Axes::splat(Sizing::Hug));
    let f = b.finish("sizing", root);
    let d = lower(&f.doc, root, &f.provider).unwrap();
    // Main-axis Fill in a hugging parent acts as Hug → a shape can't hug → Fixed; the cross
    // axis keeps Fill (stretch).
    assert_eq!(d.root.children[0].layout.sizing, IrAxes { x: IrSizing::Fixed, y: IrSizing::Fill });
    let d = lower(&f.doc, free, &f.provider).unwrap();
    assert_eq!(d.root.children[0].layout.sizing, IrAxes::splat(IrSizing::Fixed));
    assert_eq!(d.root.children[1].layout.sizing, IrAxes::splat(IrSizing::Fixed));
}

#[test]
fn grid_cells_resolve_like_css() {
    let mut fixture = common::grid();
    let d = ir(&fixture);
    let cells: Vec<(u32, u32, u32)> = d
        .root
        .children
        .iter()
        .map(|c| {
            let g = c.layout.grid.unwrap();
            (g.resolved_row, g.resolved_column, g.column.span)
        })
        .collect();
    // Cell 1 spans two columns; cell 4 is pinned to (row 2, column 2); the rest auto-flow.
    assert_eq!(cells, vec![(0, 0, 2), (0, 2, 1), (1, 0, 1), (2, 2, 1), (1, 1, 1), (1, 2, 1)]);

    // Only flow children consume positions. Keep CSS starts intact even when the
    // exporter's placement guard limits the origin used by native emitters.
    let children = &d.root.children;
    fixture.provider.layouts.get_mut(&children[0].source).unwrap().absolute = true;
    fixture.provider.layouts.get_mut(&children[3].source).unwrap().grid.row.start = Some(1001);
    let next = ir(&fixture);
    let children = &next.root.children;
    assert!(children[0].layout.grid.is_none());
    assert_eq!(children[1].layout.grid.unwrap().resolved_column, 0);
    let pinned = children[3].layout.grid.unwrap();
    assert_eq!((pinned.row.start, pinned.resolved_row), (Some(1001), 1000));
}

#[test]
fn tokens_reach_every_target() {
    let f = common::tokens();
    let d = ir(&f);
    let save = find(&d.root, "Save");
    assert!(
        matches!(&save.style.fills[0], IrPaint::Solid { color: StyleValue::Token { name, .. } } if name == "color/action/primary")
    );
    let o = Options::default();
    let html = emit(&d, Target::Html, &o);
    assert!(html.contains("background-color: var(--color-action-primary, #1473E6);"), "{html}");
    assert!(html.contains("gap: calc(var(--space-md, 12)*1px);"));
    assert!(html.contains("border-radius: calc(var(--radius-md, 8)*1px);"));
    let tw = emit(&d, Target::Tailwind, &o);
    assert!(tw.contains("bg-[var(--color-action-primary)]") && tw.contains("gap-[calc(var(--space-md)*1px)]"), "{tw}");
    assert!(
        tw.contains("text-[color:var(--color-text-primary)]")
            && tw.contains("text-[length:calc(var(--font-size-title)*1px)]")
    );
    let swift = emit(&d, Target::SwiftUi, &o);
    assert!(swift.contains("Color.colorActionPrimary") && swift.contains("spacing: 12 /* space/md */"), "{swift}");
    let kt = emit(&d, Target::Compose, &o);
    assert!(
        kt.contains("VanGoghTheme.colors.colorActionPrimary") && kt.contains("VanGoghTheme.colors.colorTextPrimary"),
        "{kt}"
    );
    let kt = emit(&d, Target::Compose, &Options { compose_theme: "AppTheme".into(), ..o.clone() });
    assert!(kt.contains("AppTheme.colors.colorActionPrimary"));
}

/// P3.6d: vertical trim to cap height becomes CSS `text-box` on the web.
#[test]
fn trimmed_text_uses_css_text_box() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let t = b.text(root, "Title", 10.0, 10.0, 100.0, 14.0, 20.0, 600, "#000000");
    b.set(t, |n| n.text.as_mut().unwrap().vertical_trim = vangogh_schema::VerticalTrim::CapHeight);
    let d = ir(&b.finish("trim", root));
    let html = emit(&d, Target::Html, &Options::default());
    assert!(html.contains("text-box: trim-both cap alphabetic;"), "{html}");
    let tw = emit(&d, Target::Tailwind, &Options::default());
    assert!(tw.contains("[text-box:trim-both_cap_alphabetic]"), "{tw}");
}

/// Review D9: web text always gets vanGogh's line box (never the browser's `normal`): Auto rounded
/// to whole pixels, a set height exact (vangogh-render lays it out so). `drop-shadow()` takes
/// σ = blur / 2 while `box-shadow` takes the blur radius itself.
#[test]
fn web_line_boxes_and_shadow_blur_match_vangogh() {
    let d = ir(&common::line_boxes());
    let html = emit(&d, Target::Html, &Options::default());
    for lh in ["14px", "16px", "19px", "29px", "34px", "17.5px", "20px"] {
        assert!(html.contains(&format!("line-height: {lh};")), "line-height {lh}:\n{html}");
    }
    let tw = emit(&d, Target::Tailwind, &Options::default());
    assert!(tw.contains("leading-[19px]"), "{tw}");
    let token = IrTextStyle {
        font_family: "Geist".into(),
        font_weight: 400,
        font_size: StyleValue::raw(16.0),
        line_height: Some(StyleValue::Token {
            name: "line/body".into(),
            fallback: 22.5,
            unitless: false,
            code_syntax: None,
        }),
        letter_spacing: None,
        line_height_percent: None,
        letter_spacing_percent: None,
        trim_cap_height: false,
        align: IrTextAlign::Left,
        resize: IrTextResize::AutoWidth,
        italic: false,
        decoration: None,
        case: IrTextCase::default(),
        features: Default::default(),
        variations: Default::default(),
        paragraph_spacing: 0.0,
        paragraph_indent: 0.0,
        align_v: IrTextAlignV::default(),
        max_lines: None,
    };
    assert_eq!(token.line_box(), token.line_height.clone().unwrap(), "a token-bound line height stays a token");

    let shadow = Effect::DropShadow {
        color: Color::BLACK,
        x: 0.0,
        y: 4.0,
        blur: 12.0,
        spread: 0.0,
        visible: true,
        show_shadow_behind_node: None,
    };
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let star = b.add(root, NodeKind::Star, "Star", 10.0, 10.0, 40.0, 40.0);
    b.set(star, |n| {
        n.fills = vec![Paint::solid(hex("#F5A623"))];
        n.effects = Some(vec![shadow.clone()]);
    });
    let card = b.rect(root, "Card", 80.0, 10.0, 60.0, 40.0, "#1473E6");
    b.set(card, |n| n.effects = Some(vec![shadow.clone()]));
    let html = emit(&ir(&b.finish("shadows", root)), Target::Html, &Options::default());
    // σ = blur / 2: a vector's shadow is an SVG blur, a box's a CSS blur radius.
    assert!(html.contains(r#"<feGaussianBlur in="SourceAlpha" stdDeviation="6" result="b" />"#), "{html}");
    assert!(html.contains("box-shadow: 0 4px 12px 0 #000000;"), "{html}");
}

#[test]
fn code_linked_components_are_referenced_with_their_props() {
    let d = ir(&common::tokens());
    let o = Options::default();
    let react = emit(&d, Target::React, &o);
    assert!(react.contains("import { Switch } from \"@/components/Switch\";"), "{react}");
    assert!(
        react.contains("<Switch className={styles.toggle} checked label=\"Email alerts\" size=\"md\" />"),
        "{react}"
    );
    assert!(!react.contains("knob"), "the instance's internals are not emitted");
    let swift = emit(&d, Target::SwiftUi, &o);
    assert!(swift.contains("Switch(checked: true, label: \"Email alerts\", size: .md)"), "{swift}");
    let kt = emit(&d, Target::Compose, &o);
    assert!(kt.contains("checked = true,") && kt.contains("size = \"md\","), "{kt}");
    // HTML has no component model: the instance is expanded and tagged.
    let html = emit(&d, Target::Html, &o);
    assert!(html.contains("data-component=\"Switch\"") && html.contains("class=\"knob\""));
}

#[test]
fn text_is_escaped_for_every_language() {
    let d = ir(&common::text_escapes());
    let o = Options::default();
    let html = emit(&d, Target::Html, &o);
    assert!(html.contains("&lt;script&gt;alert('x')&lt;/script&gt; &amp; &lt;/style&gt;"));
    assert!(!html.contains("<script>"), "no live markup from text");
    assert!(html.contains("aria-label=\"A &quot;quoted&quot; label &amp; more\""));
    for t in [Target::React, Target::Tailwind] {
        let s = emit(&d, t, &o);
        assert!(s.contains(r#"{"<script>alert('x')</script> & </style>"}"#), "{s}");
        assert!(s.contains(r#"{"Line one\nLine two\n  indented"}"#));
        assert!(s.contains(r#"{"Backslash \\ $dollar ${x} {braces} */ -- end"}"#));
        assert!(s.contains("Emoji 🚀✨ — ünïcödé ✓"));
    }
    let swift = emit(&d, Target::SwiftUi, &o);
    assert!(swift.contains(r#"Text(verbatim: "Quotes \"double\" & 'single'")"#));
    assert!(swift.contains(r#"Text(verbatim: "Line one\nLine two\n  indented")"#));
    assert!(swift.contains(r#""Backslash \\ $dollar ${x} {braces} */ -- end""#));
    let kt = emit(&d, Target::Compose, &o);
    assert!(kt.contains(r#""Backslash \\ \$dollar \${x} {braces} */ -- end""#), "{kt}");
    assert!(kt.contains(r#"contentDescription = "A \"quoted\" label & more""#));
}

#[test]
fn emitting_is_deterministic_and_pure() {
    for f in common::all() {
        let d = ir(&f);
        let again = ir(&f);
        assert_eq!(d, again, "{}", f.name);
        for t in Target::ALL {
            assert_eq!(emit(&d, t, &Options::default()), emit(&again, t, &Options::default()), "{} {t}", f.name);
        }
    }
}

#[test]
fn options_change_what_they_say() {
    let d = ir(&common::login());
    let o = Options {
        node_ids: true,
        pin_text_size: true,
        component_name: Some("sign-in screen".into()),
        ..Options::default()
    };
    let html = emit(&d, Target::Html, &o);
    assert!(html.contains("data-node-id=\"1:1\""));
    assert!(html.contains("width: 185px;"), "pinned text gets its designed width");
    assert!(emit(&d, Target::React, &o).contains("export default function SignInScreen()"));
    assert!(emit(&d, Target::SwiftUi, &o).contains("struct SignInScreenView: View"));
    assert!(emit(&d, Target::Compose, &o).contains("fun SignInScreen(modifier: Modifier = Modifier)"));
    let files = emit_files(&d, Target::React, &Options::default());
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["Login.tsx", "Login.module.css"]);
    let joined = emit(&d, Target::React, &Options::default());
    assert!(joined.starts_with("// file: Login.tsx\n") && joined.contains("/* file: Login.module.css */\n"));
}

#[test]
fn generate_is_lower_plus_emit() {
    let f = common::card();
    let direct = emit(&lower(&f.doc, f.root, &f.provider).unwrap(), Target::Tailwind, &Options::default());
    assert_eq!(generate_with(&f.doc, f.root, Target::Tailwind, &Options::default(), &f.provider).unwrap(), direct);
    // Without a provider the card has no auto layout.
    let plain = generate(&f.doc, f.root, Target::Html, &Options::default()).unwrap();
    assert!(!plain.contains("display: flex") && plain.contains("position: absolute"));
}

#[test]
fn names_become_valid_identifiers() {
    let mut doc = Document::new_with_page("P");
    let mut n = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(PAGE), FractionalIndex::first(), "404 — page 🚀");
    n.size = vangogh_schema::Size::new(10.0, 10.0);
    n.fills = vec![Paint::solid(hex("#123456"))];
    doc.nodes.insert(n.id, n.into());
    let o = Options::default();
    assert!(generate(&doc, NodeId::new(1, 1), Target::React, &o).unwrap().contains("function Screen404Page()"));
    assert!(generate(&doc, NodeId::new(1, 1), Target::Html, &o).unwrap().contains(".box-404-page {"));
    assert!(generate(&doc, NodeId::new(1, 1), Target::SwiftUi, &o).unwrap().contains("struct Screen404PageView"));
}

#[test]
fn ir_has_typescript_declarations() {
    use ts_rs::{Config, TS};
    let cfg = Config::new();
    let decl = IrNode::decl(&cfg);
    assert!(decl.contains("kind: IrKind") && decl.contains("children: Array<IrNode>"), "{decl}");
    assert!(StyleValue::<f64>::decl(&cfg).contains("\"type\": \"token\""));
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vangogh-codegen-ts");
    let _ = std::fs::remove_dir_all(&dir);
    IrDocument::export_all(&Config::new().with_out_dir(&dir)).unwrap();
    assert!(dir.join("IrDocument.ts").exists() && dir.join("IrPaint.ts").exists());
}

#[test]
fn reversed_stacks_keep_flow_and_reading_order_without_covering_outer_siblings() {
    let mut b = B::new();
    let outer = b.frame(PAGE, "Outer", 0.0, 0.0, 100.0, 20.0, None);
    let inner = b.frame(outer, "Inner", 0.0, 0.0, 50.0, 20.0, None);
    for (id, reverse_z) in [(outer, false), (inner, true)] {
        b.stack(
            id,
            AutoLayout { mode: LayoutMode::Horizontal, gap: Gap::Fixed(-10.0), reverse_z, ..Default::default() },
            Axes::splat(Sizing::Fixed),
        );
    }
    b.rect(inner, "Red", 0.0, 0.0, 30.0, 20.0, "#FF0000");
    b.rect(inner, "Blue", 0.0, 0.0, 30.0, 20.0, "#0000FF");
    b.rect(outer, "Green", 0.0, 0.0, 40.0, 20.0, "#00FF00");
    let doc = ir(&b.finish("stack", outer));
    for (target, high, low) in [
        (Target::Html, "z-index: 2;", "z-index: 1;"),
        (Target::React, "z-index: 2;", "z-index: 1;"),
        (Target::Tailwind, "z-[2]", "z-[1]"),
        (Target::SwiftUi, ".zIndex(2)", ".zIndex(1)"),
        (Target::Compose, ".zIndex(2f)", ".zIndex(1f)"),
    ] {
        let code = emit(&doc, target, &Options::default());
        assert!(code.split_once(high).is_some_and(|(_, rest)| rest.contains(low)), "{code}");
        if target == Target::Html {
            assert!(code.contains("isolation: isolate;"));
            assert_eq!(code.matches("z-index: 0;").count(), 2, "outer siblings occupy the same level");
            assert!(code.find("class=\"red\"").unwrap() < code.find("class=\"blue\"").unwrap());
        }
    }
}

#[test]
fn align_and_gap_details() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Row", 0.0, 0.0, 300.0, 50.0, None);
    b.stack(
        root,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            gap: Gap::Fixed(-10.0),
            cross_align: Align::Baseline,
            padding: Sides::all(4.0),
            ..AutoLayout::default()
        },
        Axes::splat(Sizing::Fixed),
    );
    b.rect(root, "A", 0.0, 0.0, 40.0, 20.0, "#000000");
    b.rect(root, "B", 0.0, 0.0, 40.0, 20.0, "#000000");
    let f = b.finish("gap", root);
    let html = generate_with(&f.doc, root, Target::Html, &Options::default(), &f.provider).unwrap();
    assert!(html.contains("align-items: baseline;"));
    assert!(!html.contains("gap:"), "negative gaps become margins: {html}");
    assert_eq!(html.matches("margin-left: -10px;").count(), 1, "only on the second item");
}

/// Layer names and text spelling "nan" / "inf" / "NaN" are text, not numbers; and non-finite
/// geometry (possible in hand-built documents that skip validation) lowers to finite boxes.
#[test]
fn nan_and_inf_are_only_ever_text() {
    let mut b = B::new();
    let root = b.frame(PAGE, "NaN", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    for (i, s) in ["nan", "inf", "NaN", "na&n Infinity"].iter().enumerate() {
        b.text(root, s, 0.0, i as f64 * 20.0, 40.0, 20.0, 14.0, 400, "#000000");
    }
    let f = b.finish("nan", root);
    let mut doc = f.doc.clone();
    // Corrupt geometry the way a bad file could.
    let bad = std::sync::Arc::make_mut(doc.nodes.values_mut().find(|n| n.name == "inf").unwrap());
    bad.size = vangogh_schema::Size::new(f64::NAN, f64::INFINITY);
    bad.transform.e = f64::NAN;
    bad.transform.a = f64::INFINITY;
    bad.opacity = f32::NAN;
    if let Some(t) = bad.text.as_mut() {
        t.font_size = f64::INFINITY;
        t.letter_spacing = TextLength::Px(f64::NAN);
    }
    let d = lower(&doc, root, &NoProvider).unwrap();
    d.root.walk(&mut |n| {
        let b = n.layout.bounds;
        assert!([b.x, b.y, b.width, b.height, n.layout.rotation].iter().all(|v| v.is_finite()), "{}: {b:?}", n.name);
    });
    for t in Target::ALL {
        let out = emit(&d, t, &Options::default());
        if let Some(bad) = non_finite_number(&out, t) {
            panic!("{t}: non-finite number {bad:?} in\n{out}");
        }
        if t != Target::Ir {
            assert!(out.contains("nan") && out.contains("NaN") && out.contains("inf"), "{t}: the text survives");
        }
    }
    assert!(emit(&d, Target::React, &Options::default()).contains("export default function NaNScreen()"));
    // The checker itself finds numbers and ignores text.
    assert!(non_finite_number("  width: NaNpx;", Target::Html).is_some());
    assert!(non_finite_number(".offset(x = NaN.dp, y = 0.dp)", Target::Compose).is_some());
    assert!(non_finite_number(".frame(width: inf)", Target::SwiftUi).is_some());
    assert!(non_finite_number("Text(verbatim: \"NaN inf\") // NaN", Target::SwiftUi).is_none());
    assert!(non_finite_number("<p>NaN</p> .frame(maxWidth: .infinity)", Target::Html).is_none());
}

/// A `NaN` / `inf` / `Infinity` in a numeric position: string literals, comments and markup text
/// are removed first, then standalone tokens (and `NaNpx`-style units) are searched.
fn non_finite_number(out: &str, t: Target) -> Option<String> {
    let mut code = String::new();
    let mut chars = out.chars().peekable();
    let markup = matches!(t, Target::Html | Target::React | Target::Tailwind);
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                while let Some(d) = chars.next() {
                    if d == '\\' {
                        chars.next();
                    } else if d == '"' {
                        break;
                    }
                }
                code.push_str("\"\"");
            }
            '/' if chars.peek() == Some(&'/') => {
                for d in chars.by_ref() {
                    if d == '\n' {
                        break;
                    }
                }
                code.push('\n');
            }
            '/' if chars.peek() == Some(&'*') => {
                let mut prev = ' ';
                for d in chars.by_ref() {
                    if prev == '*' && d == '/' {
                        break;
                    }
                    prev = d;
                }
            }
            '>' if markup => {
                code.push('>');
                for d in chars.by_ref() {
                    if d == '<' {
                        code.push('<');
                        break;
                    }
                }
            }
            c => code.push(c),
        }
    }
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for tok in ["NaN", "inf", "Infinity"] {
        for (i, _) in code.match_indices(tok) {
            let before = code[..i].chars().next_back();
            let after = code[i + tok.len()..].chars().next();
            // `styles.inf`, `.inf {`: a member / class name, not a number.
            if before == Some('.') {
                continue;
            }
            let standalone = !before.is_some_and(is_ident) && !after.is_some_and(is_ident);
            let unit = after.is_some_and(|a| a == 'p' || a == 'f') && !before.is_some_and(is_ident);
            if standalone || unit {
                return Some(code[i.saturating_sub(20)..(i + tok.len() + 10).min(code.len())].to_string());
            }
        }
    }
    None
}

#[test]
fn the_documents_auto_layout_through_the_doc_provider() {
    use vangogh_schema::{
        AutoLayout as DocAutoLayout, LayoutItem, LayoutMode as DocMode, Padding, Sizing as DocSizing,
    };
    let mut b = B::new();
    let card = b.frame(PAGE, "Card", 0.0, 0.0, 320.0, 300.0, Some("#FFFFFF"));
    b.set(card, |n| {
        let padding = Padding { top: 24.0, right: 24.0, bottom: 24.0, left: 24.0 };
        n.auto_layout = Some(DocAutoLayout { mode: DocMode::Vertical, gap: 16.0, padding, ..Default::default() });
        n.layout = Some(LayoutItem { sizing_v: DocSizing::Hug, ..Default::default() });
    });
    let hero = b.rect(card, "Hero", 24.0, 24.0, 100.0, 160.0, "#1473E6");
    b.set(hero, |n| n.layout = Some(LayoutItem { sizing_h: DocSizing::Fill, ..Default::default() }));
    b.rect(card, "Footer", 24.0, 200.0, 272.0, 44.0, "#EEEEEE");
    let f = b.finish("doc auto layout", card);

    // Without a provider the frame's auto layout is invisible: absolute boxes.
    assert_eq!(lower(&f.doc, card, &NoProvider).unwrap().root.kind, IrKind::Box);
    let d = lower(&f.doc, card, &DocProvider).unwrap();
    assert_eq!(d.root.kind, IrKind::Stack);
    let al = d.root.layout.auto_layout.as_ref().unwrap();
    assert_eq!((al.mode, al.padding.left.value()), (IrLayoutMode::Vertical, 24.0));
    assert!(matches!(&al.gap, IrGap::Fixed { value } if value.value() == 16.0));
    assert_eq!(d.root.layout.sizing.y, IrSizing::Hug);
    assert_eq!(d.root.layout.bounds.height, 24.0 + 160.0 + 16.0 + 44.0 + 24.0);
    let hero = find(&d.root, "Hero");
    assert_eq!((hero.layout.position, hero.layout.sizing.x), (IrPosition::Flow, IrSizing::Fill));
    assert_eq!(hero.layout.bounds, IrRect { x: 24.0, y: 24.0, width: 272.0, height: 160.0 });
    let html = emit(&d, Target::Html, &Options::default());
    assert!(html.contains("flex-direction: column") && html.contains("gap: 16px"), "{html}");
    assert_eq!(generate_with(&f.doc, card, Target::Html, &Options::default(), &DocProvider).unwrap(), html);
}

#[test]
fn percent_text_lengths_keep_relative_units() {
    // UF2.8: % line height stays % in CSS (vangogh-render takes it of each run's size, unrounded);
    // % letter spacing is em (1% = 0.01 em) in CSS and Compose; SwiftUI resolves.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let whole = b.text(root, "Whole", 0.0, 0.0, 100.0, 24.0, 16.0, 400, "#000000");
    b.set(whole, |n| {
        let t = n.text.as_mut().unwrap();
        t.line_height = Some(TextLength::Percent(150.0));
        t.letter_spacing = TextLength::Percent(-2.0);
    });
    let frac = b.text(root, "Frac", 0.0, 40.0, 100.0, 23.0, 15.0, 400, "#000000");
    b.set(frac, |n| n.text.as_mut().unwrap().line_height = Some(TextLength::Percent(150.0)));
    let d = ir(&b.finish("percent", root));
    let t = find(&d.root, "Whole").style.text.clone().unwrap();
    assert_eq!((t.line_height_percent, t.letter_spacing_percent), (Some(150.0), Some(-2.0)));
    assert_eq!(t.line_height, Some(StyleValue::raw(24.0)));
    assert_eq!(t.letter_spacing, Some(StyleValue::raw(-0.32)));
    let html = emit(&d, Target::Html, &Options::default());
    assert!(html.contains("line-height: 150%;") && html.contains("letter-spacing: -0.02em;"), "{html}");
    assert!(!html.contains("line-height: 22.5px") && !html.contains("line-height: 23px"), "{html}");
    assert_eq!(html.matches("line-height: 150%;").count(), 2, "{html}");
    let tw = emit(&d, Target::Tailwind, &Options::default());
    assert!(tw.contains("leading-[150%]") && tw.contains("tracking-[-0.02em]"), "{tw}");
    let kt = emit(&d, Target::Compose, &Options::default());
    assert!(kt.contains("letterSpacing = -0.02.em") && kt.contains("lineHeight = 1.5.em"), "{kt}");
    assert!(kt.contains("import androidx.compose.ui.unit.em"), "{kt}");
    let swift = emit(&d, Target::SwiftUi, &Options::default());
    assert!(swift.contains("kerning(-0.32)"), "{swift}");
}

#[test]
fn components_lower_like_frames() {
    // A main component is a frame: its corner radius and clip reach the code.
    let mut b = B::new();
    let c = b.add(PAGE, NodeKind::Component, "Card", 0.0, 0.0, 200.0, 100.0);
    b.set(c, |n| {
        n.component = Some(Default::default());
        n.corner_radius = 12.0;
        n.clips_content = true;
    });
    b.frame(c, "Body", 0.0, 0.0, 50.0, 50.0, Some("#FF0000"));
    let ir = lower(&b.doc, c, &NoProvider).unwrap();
    assert!(ir.root.style.corner_radius.is_some());
    assert!(ir.root.style.clips_content);
}
