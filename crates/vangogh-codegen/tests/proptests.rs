//! Property test: lowering and every emitter never panic on random small documents built through
//! `vangogh_doc` transactions (so every document is valid, variables, bindings and semantics
//! included), with random layout providers on top.

mod common;

use common::MapProvider;
use proptest::prelude::*;
use vangogh_codegen::{Options, Target, emit, lower, stored_style};
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_layout::{
    Align, AutoLayout, Axes, Gap, GridLine, GridPlacement, GridTracks, LayoutMode, MainAlign, Sides, Sizing, Track,
};
use vangogh_schema::*;

#[derive(Debug, Clone)]
struct Spec {
    kind: u8,
    parent: usize,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rot: f64,
    flip: bool,
    fill: u8,
    stroke: bool,
    radius: f64,
    opacity: f32,
    effects: u8,
    text: String,
    visible: bool,
    layout: u8,
    sizing: (u8, u8),
    gap: f64,
    token: bool,
}

fn spec() -> impl Strategy<Value = Spec> {
    (
        (0u8..10, any::<usize>(), -50.0f64..400.0, -50.0f64..400.0, 0.0f64..300.0, 0.0f64..300.0),
        (-360.0f64..360.0, any::<bool>(), 0u8..5, any::<bool>(), 0.0f64..80.0, 0.0f32..=1.0),
        (
            0u8..5,
            "[a-z <>&\"'{}$\\\\\n🚀]{0,16}",
            prop::bool::weighted(0.9),
            0u8..5,
            (0u8..3, 0u8..3),
            -8.0f64..24.0,
            any::<bool>(),
        ),
    )
        .prop_map(
            |(
                (kind, parent, x, y, w, h),
                (rot, flip, fill, stroke, radius, opacity),
                (effects, text, visible, layout, sizing, gap, token),
            )| Spec {
                kind,
                parent,
                x,
                y,
                w,
                h,
                rot,
                flip,
                fill,
                stroke,
                radius,
                opacity,
                effects,
                text,
                visible,
                layout,
                sizing,
                gap,
                token,
            },
        )
}

const KINDS: [NodeKind; 10] = [
    NodeKind::Frame,
    NodeKind::Frame,
    NodeKind::Group,
    NodeKind::Rectangle,
    NodeKind::Ellipse,
    NodeKind::Text,
    NodeKind::Line,
    NodeKind::Star,
    NodeKind::Vector,
    NodeKind::BooleanOp,
];

fn paint(k: u8) -> Vec<Paint> {
    match k {
        0 => vec![],
        1 => vec![Paint::solid(Color::rgba(0.1, 0.4, 0.9, 1.0))],
        2 => vec![Paint::gradient(GradientKind::Radial, Color::rgba(0.9, 0.2, 0.2, 0.8)), Paint::solid(Color::WHITE)],
        3 => vec![Paint::parse_gradient_css("conic-gradient(from 30deg, #FF0000, #00FF00, #0000FF)").unwrap()],
        _ => vec![Paint::image("c".repeat(64), 640, 480)],
    }
}

/// Figma's default drop shadow: 0, 4, blur 4, black at 25%.
fn drop_shadow() -> Effect {
    Effect::DropShadow {
        color: Color::rgba(0.0, 0.0, 0.0, 0.25),
        x: 0.0,
        y: 4.0,
        blur: 4.0,
        spread: 0.0,
        visible: true,
        show_shadow_behind_node: None,
    }
}

fn build(specs: &[Spec]) -> (Doc, Vec<NodeId>, MapProvider) {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let mut created: Vec<NodeId> = Vec::new();
    let mut provider = MapProvider::new();
    // A color and a number variable (one mode) for layers marked `token`.
    let (defs, col, mode, color, radius) = (ids.next_id(), ids.next_id(), ids.next_id(), ids.next_id(), ids.next_id());
    let mut ops = vec![];
    let mut d = Node::new(defs, NodeKind::Definitions, Some(ROOT_ID), doc.index_for_append(ROOT_ID), "Definitions");
    d.size = Size::new(0.0, 0.0);
    ops.push(Op::create(d));
    let mut c = Node::new(col, NodeKind::VariableCollection, Some(defs), FractionalIndex::first(), "Tokens");
    c.variable_collection = Some(Box::new(CollectionData {
        modes: vec![VariableMode { mode_id: mode, name: "Value".into() }],
        default_mode_id: mode,
        hidden_from_publishing: false,
    }));
    ops.push(Op::create(c));
    let mut index = FractionalIndex::first();
    for (id, name, value) in [
        (color, "color/brand", VariableValue::Color(Color::rgba(0.1, 0.4, 0.9, 1.0))),
        (radius, "radius/in", VariableValue::Float(6.0)),
    ] {
        let mut v = Node::new(id, NodeKind::Variable, Some(col), index.clone(), name);
        index = FractionalIndex::after(&index);
        let resolved_type =
            if matches!(value, VariableValue::Color(_)) { VariableType::Color } else { VariableType::Float };
        v.variable = Some(Box::new(VariableData {
            resolved_type,
            values_by_mode: [(mode, value)].into(),
            description: String::new(),
            scopes: vec![VariableScope::AllScopes],
            code_syntax: CodeSyntax { web: Some("--brand-x".into()), ..CodeSyntax::default() },
            hidden_from_publishing: false,
        }));
        ops.push(Op::create(v));
    }
    doc.apply(Transaction::new(ops, Actor::System, "tokens")).unwrap();
    for s in specs {
        let kind = KINDS[s.kind as usize % KINDS.len()];
        let parents: Vec<NodeId> = std::iter::once(page)
            .chain(created.iter().copied().filter(|p| {
                let pk = doc.get(*p).unwrap().kind;
                pk.accepts_child(kind)
            }))
            .collect();
        let parent = parents[s.parent % parents.len()];
        if !doc.get(parent).unwrap().kind.accepts_child(kind) {
            continue;
        }
        let index = doc.index_for_append(parent);
        let id = ids.next_id();
        let mut n = Node::new(id, kind, Some(parent), index, format!("Layer {}", s.text));
        n.transform = Affine::translate(s.x, s.y)
            .mul(&Affine::rotate(s.rot.to_radians()))
            .mul(&Affine::scale(if s.flip { -1.0 } else { 1.0 }, 1.0));
        n.size = Size::new(s.w, if kind == NodeKind::Line { 0.0 } else { s.h });
        n.visible = s.visible;
        n.opacity = s.opacity;
        n.corner_radius = s.radius;
        if kind != NodeKind::Group && kind != NodeKind::BooleanOp {
            n.fills = paint(s.fill);
        }
        if s.stroke && kind != NodeKind::Group {
            n.strokes = vec![Paint::solid(Color::BLACK)];
            n.stroke_weight = 2.0;
            n.stroke_style =
                Some(StrokeStyle { dashes: if s.flip { vec![3.0, 1.0] } else { vec![] }, ..StrokeStyle::default() });
        }
        n.effects = match s.effects {
            0 => None,
            1 => Some(vec![drop_shadow()]),
            2 => Some(vec![
                Effect::LayerBlur { blur: 6.0, visible: true },
                Effect::BackgroundBlur { blur: 10.0, visible: true },
            ]),
            3 => Some(vec![Effect::InnerShadow {
                color: Color::BLACK,
                x: 1.0,
                y: 1.0,
                blur: 2.0,
                spread: 1.0,
                visible: true,
            }]),
            _ => Some(vec![drop_shadow(), drop_shadow()]),
        };
        if let Some(t) = n.text.as_mut() {
            t.characters = s.text.clone();
            t.line_height = (s.gap > 0.0).then_some(TextLength::Px(s.gap + 10.0));
            t.letter_spacing = TextLength::Px(s.gap / 10.0);
            t.resize = [TextResize::AutoWidth, TextResize::AutoHeight, TextResize::Fixed][s.layout as usize % 3];
        }
        if s.token {
            let mut bound = std::collections::BTreeMap::new();
            if matches!(n.fills.first(), Some(Paint::Solid { .. })) {
                bound.insert("fills.0.color".to_string(), color);
            }
            if bindable_field(kind, "cornerRadius").is_some() {
                bound.insert("cornerRadius".to_string(), radius);
            }
            n.bound_variables = (!bound.is_empty()).then_some(bound);
            n.semantics = Some(Box::new(Semantics {
                role: Some(Role::Button),
                label: Some(s.text.clone()),
                ..Default::default()
            }));
        }
        if kind == NodeKind::Vector {
            let d = if s.flip { "M0 0 L10 0 L10 10 Z" } else { "M0 0 C5 -5 10 5 10 10 M2 2 L4 4" };
            n.vector = Some(VectorNetwork::from_path(
                &vangogh_geometry::path::parse_svg_path(d).unwrap(),
                WindingRule::Evenodd,
            ));
        }
        if doc.apply(Transaction::new(vec![Op::create(n.clone())], Actor::System, "create")).is_err() {
            continue;
        }
        created.push(id);
        // Random auto layout and child sizing on top.
        let mut st = stored_style(&n);
        let sz = |k: u8| [Sizing::Fixed, Sizing::Hug, Sizing::Fill][k as usize % 3];
        st.sizing = Axes::new(sz(s.sizing.0), sz(s.sizing.1));
        st.absolute = s.flip && s.token;
        st.grid = GridPlacement {
            column: GridLine { start: s.token.then_some(1), span: 1 + s.sizing.0 as u32 },
            row: GridLine::default(),
        };
        st.align_self = [None, Some(Align::Center), Some(Align::End), Some(Align::Baseline), None][s.layout as usize];
        st.layout = match s.layout {
            1 => Some(AutoLayout {
                mode: LayoutMode::Horizontal,
                gap: Gap::Fixed(s.gap),
                cross_align: Align::Baseline,
                ..AutoLayout::default()
            }),
            2 => Some(AutoLayout {
                mode: LayoutMode::Vertical,
                wrap: s.flip,
                gap: Gap::Auto,
                padding: Sides::all(s.gap.abs()),
                main_align: MainAlign::Center,
                strokes_in_layout: s.stroke,
                ..AutoLayout::default()
            }),
            3 => Some(AutoLayout {
                mode: LayoutMode::Grid,
                grid: GridTracks {
                    columns: vec![Track::Fr(1.0), Track::Fixed(s.gap.abs()), Track::Hug],
                    rows: vec![Track::Hug],
                    column_gap: 4.0,
                    row_gap: 2.0,
                },
                ..AutoLayout::default()
            }),
            _ => None,
        };
        provider.layouts.insert(id, st);
    }
    (doc, created, provider)
}

/// The first non-finite number in emitted code (`NaN`, `inf`, `-inf` as Rust formats them, with
/// or without a unit), if any. A number is a whole token: identifiers made from layer names may
/// spell "NaN" (`LayerNaN`, `.layerNaN,`, `layer-infpx`) and are not numbers.
fn non_finite_number(out: &str) -> Option<String> {
    let ident = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '-' | '.');
    for word in ["NaN", "inf"] {
        for (i, _) in out.match_indices(word) {
            let start = if out[..i].ends_with('-') { i - 1 } else { i };
            if out[..start].chars().next_back().is_some_and(ident) {
                continue;
            }
            let rest = &out[i + word.len()..];
            // A unit may follow. Text content is lowercase, so a whole-token `NaN` is a number;
            // `inf` is one only where code goes on (`inf)`, `inf,`…), not in quoted text.
            let unit = ["px", "f", ".dp", ".sp", "%"].into_iter().find(|u| rest.starts_with(u)).unwrap_or("");
            let next = rest[unit.len()..].chars().next();
            let ends = if word == "NaN" || !unit.is_empty() {
                !next.is_some_and(|c| c.is_alphanumeric() || c == '_')
            } else {
                next.is_some_and(|c| matches!(c, ')' | ',' | ';' | ']' | '}'))
            };
            if ends {
                return Some(out[start..i + word.len() + unit.len()].to_string());
            }
        }
    }
    None
}

#[test]
fn the_non_finite_oracle_finds_numbers_not_names() {
    // The saved regression: a layer named "Layer na>n" becomes `LayerNaN` / `.layerNaN`.
    for fine in [
        "export default LayerNaN;",
        ":where(.layerNaN, .layerNaN *)",
        ".layer-infpx {",
        "styles.layerNaN)",
        "Text(\"x inf\")",
        "infinite",
    ] {
        assert_eq!(non_finite_number(fine), None, "{fine}");
    }
    for (bad, found) in [
        ("width: NaNpx;", "NaNpx"),
        ("left: -infpx", "-infpx"),
        (".size(NaN.dp)", "NaN.dp"),
        ("x = inf;", "inf"),
        ("(NaN, 1)", "NaN"),
        ("12f, NaNf)", "NaNf"),
    ] {
        assert_eq!(non_finite_number(bad).as_deref(), Some(found), "{bad}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn lowering_and_emitting_never_panic(specs in prop::collection::vec(spec(), 1..14), use_provider in any::<bool>(), pin in any::<bool>()) {
        let (doc, created, provider) = build(&specs);
        let opts = Options { pin_text_size: pin, node_ids: pin, ..Options::default() };
        for id in created {
            let ir = if use_provider {
                lower(doc.document(), id, &provider)
            } else {
                lower(doc.document(), id, &vangogh_codegen::NoProvider)
            };
            let ir = ir.expect("valid documents always lower");
            let mut boxes = 0;
            ir.root.walk(&mut |n| {
                let b = n.layout.bounds;
                assert!([b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite()), "finite boxes");
                assert!(b.width >= 0.0 && b.height >= 0.0);
                boxes += 1;
            });
            prop_assert_eq!(boxes, ir.root.len());
            for t in Target::ALL {
                let out = emit(&ir, t, &opts);
                prop_assert!(!out.is_empty());
                let bad = non_finite_number(&out);
                prop_assert!(bad.is_none(), "{} output has a non-finite number ({:?})", t, bad);
            }
        }
    }
}
