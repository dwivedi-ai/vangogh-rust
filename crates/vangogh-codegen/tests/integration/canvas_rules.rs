//! Small designs each drawing one canvas rule, written the way the canvas draws it in every
//! format: paint order for masks, outline masks, dash lists, stroke room, inner shadows over
//! children, whole-layer opacity and shadows, skew, turned layers in auto layout and at fractions
//! of a pixel, shadows under gradient text, variable fonts and the font files apps load.

use crate::common::{B, PAGE, hex};

use vangogh_codegen::*;
use vangogh_layout::{AutoLayout, Axes, Gap, LayoutMode, Sides, Sizing};
use vangogh_schema::*;

fn emit_all(b: B, root: NodeId, opts: &Options) -> impl Fn(Target) -> String + use<> {
    let f = b.finish("rules", root);
    let d = lower(&f.doc, f.root, &f.provider).unwrap();
    let opts = opts.clone();
    move |t| emit(&d, t, &opts)
}

fn row(strokes_in_layout: bool, reverse_z: bool) -> AutoLayout {
    AutoLayout {
        mode: LayoutMode::Horizontal,
        gap: Gap::Fixed(0.0),
        padding: Sides { top: 8.0, right: 8.0, bottom: 8.0, left: 8.0 },
        strokes_in_layout,
        reverse_z,
        ..AutoLayout::default()
    }
}

fn shadow(x: f64, y: f64, blur: f64, a: f32) -> Effect {
    Effect::DropShadow {
        color: Color::rgba(0.0, 0.0, 0.0, a),
        x,
        y,
        blur,
        spread: 0.0,
        visible: true,
        show_shadow_behind_node: None,
    }
}

/// `shadow(…)` with a spread, and shown behind its layer or not.
fn spread_shadow(x: f64, y: f64, blur: f64, spread: f64, a: f32, behind: bool) -> Effect {
    let Effect::DropShadow { color, visible, .. } = shadow(x, y, blur, a) else { unreachable!() };
    Effect::DropShadow { color, x, y, blur, spread, visible, show_shadow_behind_node: behind.then_some(true) }
}

fn inner_shadow() -> Effect {
    Effect::InnerShadow {
        color: Color::rgba(0.0, 0.0, 0.0, 0.25),
        x: 0.0,
        y: 2.0,
        blur: 4.0,
        spread: 0.0,
        visible: true,
    }
}

fn rule<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css.find(&format!("{selector} {{")).unwrap_or_else(|| panic!("no rule {selector} in\n{css}"));
    let rest = &css[start..];
    &rest[..rest.find('}').unwrap()]
}

#[test]
fn a_mask_shows_what_is_painted_after_it_in_a_first_on_top_stack() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let stack = b.frame(root, "Stack", 0.0, 0.0, 200.0, 100.0, None);
    b.stack(stack, row(false, true), Axes::new(Sizing::Hug, Sizing::Hug));
    // First on top: painted last to first, so the mask (second) shows the first layer only.
    b.rect(stack, "Above", 0.0, 0.0, 50.0, 50.0, "#F97316");
    let m = b.add(stack, NodeKind::Ellipse, "Disc", 0.0, 0.0, 50.0, 50.0);
    b.set(m, |n| {
        n.fills = vec![Paint::solid(hex("#000000"))];
        n.mask = Some(MaskType::Alpha);
    });
    b.layout(m, |s| s.absolute = true);
    b.rect(stack, "Below", 50.0, 0.0, 50.0, 50.0, "#6366F1");
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    assert!(rule(&html, ".above").contains("mask-image"), "{html}");
    assert!(!rule(&html, ".below").contains("mask-image"), "{html}");
    let sw = out(Target::SwiftUi);
    assert_eq!(sw.matches(".mask(alignment: .topLeading) {").count(), 1, "{sw}");
}

/// A fade from opaque black to clear, left to right.
fn fade() -> Paint {
    Paint::Gradient {
        kind: GradientKind::Linear,
        stops: vec![
            ColorStop { position: 0.0, color: hex("#000000") },
            ColorStop { position: 1.0, color: Color::rgba(0.0, 0.0, 0.0, 0.0) },
        ],
        handles: vec![Vec2::new(0.0, 0.5), Vec2::new(1.0, 0.5), Vec2::new(0.0, 1.0)],
        opacity: 1.0,
        visible: true,
    }
}

#[test]
fn the_layers_above_a_mask_show_through_it_as_one_picture() {
    // Where the fade is faint, the canvas shows the label over the photo, faint; masked one by
    // one, the photo would show through the faint label.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let m = b.add(root, NodeKind::Rectangle, "Fade", 0.0, 0.0, 200.0, 100.0);
    b.set(m, |n| {
        n.fills = vec![fade()];
        n.mask = Some(MaskType::Alpha);
    });
    b.rect(root, "Photo", 0.0, 0.0, 200.0, 100.0, "#2563EB");
    b.rect(root, "Label", 20.0, 30.0, 160.0, 40.0, "#F97316");
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    let group = rule(&html, ".root-masked");
    for d in ["position: absolute;", "inset: 0;", "pointer-events: none;", "mask-image: url("] {
        assert!(group.contains(d), "{d} in {group}");
    }
    for layer in [".photo", ".label"] {
        assert!(!rule(&html, layer).contains("mask-image"), "{html}");
        assert!(rule(&html, layer).contains("pointer-events: auto;"), "it takes clicks: {html}");
    }
    let body = &html[html.find("<body").unwrap()..];
    let open = body.find(r#"<div class="root-masked">"#).expect(&html);
    assert!(
        open < body.find(r#"class="photo""#).unwrap()
            && body.find(r#"class="label""#).unwrap() < body.rfind("</div>").unwrap()
    );
    assert!(out(Target::Tailwind).contains("pointer-events-none"), "{}", out(Target::Tailwind));
    let sw = out(Target::SwiftUi);
    assert_eq!(sw.matches(".mask(alignment: .topLeading) {").count(), 1, "one mask, on the group: {sw}");
    assert!(sw.contains("// Masked: these layers show through the mask as one picture."), "{sw}");
    let kt = out(Target::Compose);
    assert_eq!(kt.matches("blendMode = BlendMode.DstIn").count(), 1, "{kt}");
}

#[test]
fn layers_masked_one_by_one_in_auto_layout_say_where_that_shows() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let row_id = b.frame(root, "Avatars", 0.0, 0.0, 10.0, 10.0, None);
    b.stack(row_id, AutoLayout { gap: Gap::Fixed(-12.0), ..row(false, false) }, Axes::new(Sizing::Hug, Sizing::Hug));
    let m = b.add(row_id, NodeKind::Rectangle, "Fade", 0.0, 0.0, 120.0, 40.0);
    b.set(m, |n| {
        n.fills = vec![fade()];
        n.mask = Some(MaskType::Alpha);
    });
    b.layout(m, |s| s.absolute = true);
    for (i, c) in ["#2563EB", "#F97316", "#16A34A"].iter().enumerate() {
        b.rect(row_id, &format!("Avatar {i}"), 0.0, 0.0, 40.0, 40.0, c);
    }
    let note = "Each layer shown through the mask is masked on its own";
    let out = emit_all(b, root, &Options::default());
    for t in [Target::Html, Target::SwiftUi, Target::Compose] {
        assert_eq!(out(t).matches(note).count(), 1, "said once, at the first: {}", out(t));
    }
    // Side by side, they're masked alike: nothing to say.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let row_id = b.frame(root, "Avatars", 0.0, 0.0, 10.0, 10.0, None);
    b.stack(row_id, AutoLayout { gap: Gap::Fixed(8.0), ..row(false, false) }, Axes::new(Sizing::Hug, Sizing::Hug));
    let m = b.add(row_id, NodeKind::Rectangle, "Fade", 0.0, 0.0, 120.0, 40.0);
    b.set(m, |n| {
        n.fills = vec![fade()];
        n.mask = Some(MaskType::Alpha);
    });
    b.layout(m, |s| s.absolute = true);
    b.rect(row_id, "Avatar 0", 0.0, 0.0, 40.0, 40.0, "#2563EB");
    b.rect(row_id, "Avatar 1", 48.0, 0.0, 40.0, 40.0, "#F97316");
    let out = emit_all(b, root, &Options::default());
    assert!(!out(Target::Html).contains(note), "{}", out(Target::Html));
}

#[test]
fn a_luminance_mask_is_as_dark_as_it_is_faint_on_every_platform() {
    // The canvas's luma is opacity × brightness; a color matrix on its own sees the brightness of
    // a faint white as full. Over opaque black the two agree.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let m = b.add(root, NodeKind::Ellipse, "Spot", 0.0, 0.0, 80.0, 80.0);
    b.set(m, |n| {
        n.fills = vec![Paint::solid(Color::rgba(1.0, 1.0, 1.0, 0.5))];
        n.mask = Some(MaskType::Luminance);
    });
    b.rect(root, "Shown", 0.0, 0.0, 80.0, 80.0, "#F97316");
    let out = emit_all(b, root, &Options::default());
    let kt = out(Target::Compose);
    let layer = &kt[kt.find("blendMode = BlendMode.DstIn").unwrap()..];
    let filter = layer.find("colorFilter = ColorFilter.colorMatrix").expect(&kt);
    assert!(layer[filter..].find(".background(Color.Black)").is_some(), "black inside the mask's layer: {kt}");
    let sw = out(Target::SwiftUi);
    let mask = &sw[sw.find(".mask(alignment: .topLeading) {").unwrap()..];
    let black = mask.find(".background(Color.black)").expect(&sw);
    let group = mask.find(".compositingGroup()").expect(&sw);
    let luma = mask.find(".luminanceToAlpha()").expect(&sw);
    assert!(black < group && group < luma, "{sw}");
}

#[test]
fn a_mask_that_fills_its_auto_layout_keeps_its_size_as_a_mask() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let column = b.frame(root, "Column", 0.0, 0.0, 200.0, 120.0, None);
    let al = AutoLayout { mode: LayoutMode::Vertical, ..row(false, false) };
    b.stack(column, al, Axes::new(Sizing::Fixed, Sizing::Hug));
    let m = b.add(column, NodeKind::Rectangle, "Band", 0.0, 0.0, 184.0, 40.0);
    b.set(m, |n| {
        n.fills = vec![Paint::solid(hex("#000000"))];
        n.mask = Some(MaskType::Alpha);
    });
    b.sizing(m, Axes::new(Sizing::Fill, Sizing::Fixed));
    b.rect(column, "Shown", 0.0, 0.0, 184.0, 40.0, "#F97316");
    let out = emit_all(b, root, &Options::default());
    let kt = out(Target::Compose);
    let drawing = &kt[kt.find("blendMode = BlendMode.DstIn").unwrap()..];
    assert!(drawing.contains("size(184.dp, 40.dp)") && !drawing.contains("fillMaxWidth"), "{kt}");
    let sw = out(Target::SwiftUi);
    let mask = &sw[sw.find(".mask(alignment: .topLeading) {").unwrap()..];
    let frame = mask.find("frame(width: 184, height: 40)").expect(&sw);
    assert!(!mask[..frame].contains("maxWidth"), "{sw}");
}

#[test]
fn a_frames_stroke_and_clip_cover_its_floating_layers() {
    // The canvas clips a frame's layers and draws its stroke over all of them.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let card = b.frame(root, "Card", 10.0, 10.0, 120.0, 80.0, Some("#F3F4F6"));
    b.stack(card, row(false, false), Axes::new(Sizing::Fixed, Sizing::Fixed));
    b.set(card, |n| {
        n.clips_content = true;
        n.strokes = vec![Paint::solid(hex("#111827"))];
        n.stroke_weight = 2.0;
    });
    b.rect(card, "Item", 0.0, 0.0, 40.0, 40.0, "#6366F1");
    let badge = b.rect(card, "Badge", 100.0, -10.0, 30.0, 30.0, "#DC2626");
    b.layout(badge, |s| s.absolute = true);
    let sw = emit_all(b, root, &Options::default())(Target::SwiftUi);
    let card = &sw[sw.find("HStack").unwrap()..];
    let floating = card.find(".overlay(alignment: .topLeading) {").expect(&sw);
    let clip = card.find(".clipped()").expect(&sw);
    let stroke = card.find(".strokeBorder(").or_else(|| card.find(".stroke(")).expect(&sw);
    assert!(floating < clip && clip < stroke, "{sw}");
}

#[test]
fn overlapping_layers_in_auto_layout_paint_in_their_order() {
    // A dashed stroke makes the browser position the first avatar, which then paints over the
    // second; one paint level for all of them keeps the canvas's order.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let avatars = b.frame(root, "Avatars", 0.0, 0.0, 10.0, 10.0, None);
    b.stack(avatars, AutoLayout { gap: Gap::Fixed(-16.0), ..row(false, false) }, Axes::new(Sizing::Hug, Sizing::Hug));
    let first = b.add(avatars, NodeKind::Ellipse, "First", 0.0, 0.0, 56.0, 56.0);
    b.set(first, |n| {
        n.fills = vec![Paint::solid(hex("#6366F1"))];
        n.strokes = vec![Paint::solid(hex("#111827"))];
        n.stroke_weight = 3.0;
        n.stroke_style = Some(StrokeStyle { dashes: vec![6.0, 3.0], ..StrokeStyle::default() });
    });
    let second = b.add(avatars, NodeKind::Ellipse, "Second", 0.0, 0.0, 56.0, 56.0);
    b.set(second, |n| n.fills = vec![Paint::solid(hex("#F59E0B"))]);
    let html = emit_all(b, root, &Options::default())(Target::Html);
    for layer in [".first", ".second"] {
        assert!(rule(&html, layer).contains("z-index: 0;"), "{html}");
    }
    // Side by side, nothing changes.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let avatars = b.frame(root, "Avatars", 0.0, 0.0, 10.0, 10.0, None);
    b.stack(avatars, AutoLayout { gap: Gap::Fixed(8.0), ..row(false, false) }, Axes::new(Sizing::Hug, Sizing::Hug));
    b.rect(avatars, "First", 0.0, 0.0, 56.0, 56.0, "#6366F1");
    b.rect(avatars, "Second", 64.0, 0.0, 56.0, 56.0, "#F59E0B");
    let html = emit_all(b, root, &Options::default())(Target::Html);
    assert!(!html.contains("z-index"), "{html}");
}

#[test]
fn a_mask_exported_on_its_own_is_drawn() {
    let mut b = B::new();
    let m = b.add(PAGE, NodeKind::Ellipse, "Spot", 0.0, 0.0, 80.0, 80.0);
    b.set(m, |n| {
        n.fills = vec![Paint::solid(hex("#F97316"))];
        n.mask = Some(MaskType::Alpha);
    });
    let out = emit_all(b, m, &Options::default());
    assert!(!out(Target::Html).contains("visibility: hidden"), "{}", out(Target::Html));
    assert!(out(Target::Html).contains("background-color: #F97316"), "{}", out(Target::Html));
    assert!(!out(Target::SwiftUi).contains("Color.clear"), "{}", out(Target::SwiftUi));
    assert!(!out(Target::Compose).contains("Spacer("), "{}", out(Target::Compose));
}

#[test]
fn an_outline_mask_without_an_outline_masks_with_what_it_draws() {
    // The canvas fills an outline mask's shape; a group has none, so it masks with what it draws.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let group = b.add(root, NodeKind::Group, "Letters", 0.0, 0.0, 100.0, 40.0);
    b.set(group, |n| n.mask = Some(MaskType::Vector));
    b.text(group, "MASK", 0.0, 0.0, 100.0, 40.0, 32.0, 700, "#000000");
    let shape = b.add(root, NodeKind::Ellipse, "Shape", 0.0, 50.0, 40.0, 40.0);
    b.set(shape, |n| {
        // Its paint is ignored: an outline mask is its shape, opaque.
        n.fills = vec![Paint::solid(Color::rgba(1.0, 0.0, 0.0, 0.2))];
        n.mask = Some(MaskType::Vector);
    });
    b.rect(root, "Shown", 0.0, 50.0, 40.0, 40.0, "#F97316");
    let f = b.finish("rules", root);
    let d = lower(&f.doc, f.root, &f.provider).unwrap();
    let kinds: Vec<_> = d.root.children.iter().map(|c| c.mask).collect();
    assert_eq!(kinds, [Some(IrMaskKind::Alpha), Some(IrMaskKind::Vector), None]);
    let sw = emit(&d, Target::SwiftUi, &Options::default());
    assert!(sw.contains("Ellipse()\n") && sw.contains(".fill(Color.black)"), "{sw}");
    assert!(!sw.contains("opacity(0.2)"), "{sw}");
}

#[test]
fn an_odd_dash_list_repeats() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let line = b.add(root, NodeKind::Line, "Rule", 10.0, 50.0, 180.0, 0.0);
    b.set(line, |n| {
        n.strokes = vec![Paint::solid(hex("#111111"))];
        n.stroke_weight = 2.0;
        n.stroke_style = Some(StrokeStyle { dashes: vec![4.0, 2.0, 1.0], ..StrokeStyle::default() });
    });
    let out = emit_all(b, root, &Options::default());
    assert!(out(Target::Html).contains(r#"stroke-dasharray="4 2 1 4 2 1""#), "{}", out(Target::Html));
    assert!(out(Target::SwiftUi).contains("dash: [4, 2, 1, 4, 2, 1]"), "{}", out(Target::SwiftUi));
    assert!(out(Target::Compose).contains("floatArrayOf(4f, 2f, 1f, 4f, 2f, 1f)"), "{}", out(Target::Compose));
}

#[test]
fn a_dashed_stroke_in_layout_takes_room_as_padding() {
    // A frame clips at its padding box: a border holding the room would clip the stroke away.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let drop = b.frame(root, "Drop zone", 0.0, 0.0, 120.0, 60.0, Some("#F3F4F6"));
    b.set(drop, |n| {
        n.clips_content = true;
        n.strokes = vec![Paint::solid(hex("#2563EB"))];
        n.stroke_weight = 2.0;
        n.stroke_style = Some(StrokeStyle { dashes: vec![6.0, 3.0], ..StrokeStyle::default() });
    });
    b.stack(drop, row(true, false), Axes::new(Sizing::Fixed, Sizing::Fixed));
    b.rect(drop, "Item", 0.0, 0.0, 20.0, 20.0, "#DBEAFE");
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    let zone = rule(&html, ".drop-zone");
    assert!(zone.contains("padding: 10px;") && !zone.contains("border"), "{zone}");
    let svg = rule(&html, ".drop-zone-stroke");
    assert!(svg.contains("left: 0;") && svg.contains("width: 100%;"), "{svg}");
    assert!(out(Target::SwiftUi).contains(".padding(10)"), "{}", out(Target::SwiftUi));
    assert!(out(Target::Compose).contains(".padding(10.dp)"), "{}", out(Target::Compose));
}

#[test]
fn a_stroke_in_layout_pushes_neighbours_by_each_sides_own_part() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let list = b.frame(root, "List", 0.0, 0.0, 200.0, 60.0, None);
    b.stack(list, row(true, false), Axes::new(Sizing::Hug, Sizing::Hug));
    let tab = b.rect(list, "Tab", 0.0, 0.0, 40.0, 20.0, "#FFFFFF");
    b.set(tab, |n| {
        n.strokes = vec![Paint::solid(hex("#111111"))];
        n.stroke_weight = 4.0;
        n.stroke_style = Some(StrokeStyle {
            align: Some(StrokeAlign::Outside),
            weights: Some(StrokeWeights { top: 0.0, right: 0.0, bottom: 4.0, left: 0.0 }),
            ..StrokeStyle::default()
        });
    });
    b.rect(list, "Next", 0.0, 0.0, 40.0, 20.0, "#FFFFFF");
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    assert!(rule(&html, ".tab").contains("margin-bottom: 4px;"), "{html}");
    let sw = out(Target::SwiftUi);
    assert!(sw.contains(".padding(EdgeInsets(top: 0, leading: 0, bottom: 4, trailing: 0))"), "{sw}");
    let kt = out(Target::Compose);
    assert!(kt.contains(".absolutePadding(left = 0.dp, top = 0.dp, right = 0.dp, bottom = 4.dp)"), "{kt}");
}

#[test]
fn inner_shadows_draw_over_children_and_pictures() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let card = b.frame(root, "Card", 0.0, 0.0, 120.0, 80.0, Some("#FFFFFF"));
    b.set(card, |n| {
        n.corner_radius = 12.0;
        n.clips_content = true;
        n.effects = Some(vec![inner_shadow(), shadow(0.0, 4.0, 8.0, 0.2)]);
    });
    b.rect(card, "Cover", 0.0, 0.0, 120.0, 80.0, "#6366F1");
    let photo = b.add(root, NodeKind::Rectangle, "Photo", 150.0, 0.0, 96.0, 54.0);
    b.set(photo, |n| {
        n.fills = vec![Paint::image("cd".repeat(32), 1600, 900)];
        n.effects = Some(vec![inner_shadow()]);
    });
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    let card = rule(&html, ".card");
    assert!(card.contains("box-shadow: 0 4px 8px 0 rgba(0, 0, 0, 0.2);"), "the drop shadow stays: {card}");
    let over = rule(&html, ".card::after");
    for want in [
        "position: absolute;",
        "inset: 0;",
        "border-radius: inherit;",
        "box-shadow: inset 0 2px 4px 0 rgba(0, 0, 0, 0.25);",
    ] {
        assert!(over.contains(want), "{want}: {over}");
    }
    // An <img> would cover its own inset shadow.
    assert!(html.contains(r#"<div class="photo""#) && rule(&html, ".photo").contains("box-shadow: inset"), "{html}");
    let tw = out(Target::Tailwind);
    assert!(tw.contains("after:[box-shadow:inset_0_2px_4px_0_rgba(0,0,0,0.25)]"), "{tw}");
}

#[test]
fn opacity_and_shadows_apply_to_the_layer_as_a_whole() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let card = b.frame(root, "Card", 20.0, 20.0, 120.0, 80.0, Some("#FFFFFF"));
    b.set(card, |n| {
        n.opacity = 0.5;
        n.effects = Some(vec![shadow(0.0, 4.0, 8.0, 0.2), shadow(0.0, 1.0, 2.0, 0.1)]);
    });
    b.text(card, "Title", 10.0, 10.0, 100.0, 20.0, 16.0, 600, "#111111");
    let plain = b.frame(root, "Faded", 160.0, 20.0, 120.0, 80.0, Some("#FFFFFF"));
    b.set(plain, |n| {
        n.opacity = 0.5;
        n.clips_content = true;
    });
    let glass = b.rect(root, "Glass", 20.0, 120.0, 120.0, 60.0, "#FFFFFF");
    b.set(glass, |n| {
        n.fills = vec![Paint::solid(Color::rgba(1.0, 1.0, 1.0, 0.4))];
        n.effects = Some(vec![shadow(0.0, 4.0, 8.0, 0.2)]);
    });
    let out = emit_all(b, root, &Options::default());
    // SwiftUI: one shadow from the whole card, not one per part; the opacity on the whole too.
    let sw = out(Target::SwiftUi);
    let at = |m: &str| sw.find(m).unwrap_or_else(|| panic!("{m}\n{sw}"));
    assert!(at(".compositingGroup()") < at(".shadow(color: Color.black.opacity(0.2)"), "{sw}");
    assert!(sw.contains("casts each of these shadows after the first from the ones before it"), "{sw}");
    assert!(at(".shadow(color: Color.black.opacity(0.1)") < at(".opacity(0.5)"), "{sw}");
    assert!(sw.contains("This layer isn't opaque: its shadow shows under it here"), "{sw}");
    // Compose: the faded card holds its shadows (a box-sized picture would cut them off); the
    // card with nothing past its box keeps `alpha`.
    let kt = out(Target::Compose);
    assert!(kt.contains(".layer(alpha = 0.5f, reach = 16.dp)"), "{kt}");
    assert!(kt.contains("private fun Modifier.layer(alpha: Float = 1f"), "{kt}");
    assert!(kt.contains(".alpha(0.5f)"), "{kt}");
    assert!(kt.contains("its shadow is cast from its shape and shows under it here"), "{kt}");
    let html = out(Target::Html);
    assert!(html.contains("its shadow is cast from its shape here"), "{html}");
}

#[test]
fn a_skewed_layer_is_skewed_in_every_format() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let slanted = b.text(root, "Slanted", 20.0, 20.0, 120.0, 20.0, 16.0, 400, "#111111");
    // An italic made by skewing: x moves left by a quarter of the height.
    b.set(slanted, |n| n.transform = Affine { a: 1.0, b: 0.0, c: -0.25, d: 1.0, e: 20.0, f: 20.0 });
    let f = b.finish("rules", root);
    let d = lower(&f.doc, f.root, &f.provider).unwrap();
    let skew = d.root.children[0].layout.skew;
    assert!((skew - (-0.25f64).atan().to_degrees()).abs() < 1e-6, "{skew}");
    assert!(d.root.children[0].notes.iter().all(|n| !n.message.contains("skew")));
    let out = |t| emit(&d, t, &Options::default());
    let html = out(Target::Html);
    assert!(html.contains("transform: skewX(-14.04deg);") && html.contains("transform-origin: top left;"), "{html}");
    assert!(
        out(Target::SwiftUi).contains(".transformEffect(CGAffineTransform(a: 1, b: 0, c: -0.25, d: 1, tx: 0, ty: 0))")
    );
    assert!(out(Target::Compose).contains("transform(Matrix().apply { values[Matrix.SkewX] = -0.25f })"));
}

#[test]
fn variable_fonts_keep_their_axes_and_optical_size() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let label = b.text(root, "Narrow", 20.0, 20.0, 120.0, 20.0, 16.0, 550, "#111111");
    b.set(label, |n| {
        let t = n.text.as_mut().unwrap();
        t.font_family = "DM Sans".into();
        t.variations = Some([("wdth".to_string(), 80.0)].into());
    });
    let opts = Options {
        fonts: vec![FontFile {
            family: "DM Sans".into(),
            weight: [100, 1000],
            italic: false,
            stem: "DMSans-Variable".into(),
            ext: "ttf".into(),
            optical_size: Some(14.0),
            oversized_kerning: None,
        }],
        ..Options::default()
    };
    let out = emit_all(b, root, &opts);
    let sw = out(Target::SwiftUi);
    assert!(
        sw.contains(r#".font(variableFont("DM Sans", size: 16, axes: ["opsz": 14, "wdth": 80, "wght": 550]))"#),
        "{sw}"
    );
    assert!(sw.starts_with("import CoreText\nimport SwiftUI\n") && !sw.contains(".fontWeight("), "{sw}");
    assert!(!sw.contains("Variable font axes"), "{sw}");
    let kt = out(Target::Compose);
    assert!(
        kt.contains(r#"variationSettings = FontVariation.Settings(FontVariation.weight(550), FontVariation.Setting("opsz", 14f), FontVariation.Setting("wdth", 80f))"#),
        "{kt}"
    );
    assert!(!kt.contains("Variable font axes"), "{kt}");
}

#[test]
fn apps_get_only_font_files_they_can_load() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let label = b.text(root, "Web font", 20.0, 20.0, 120.0, 20.0, 16.0, 400, "#111111");
    b.set(label, |n| n.text.as_mut().unwrap().font_family = "Inter".into());
    let f = b.finish("rules", root);
    let d = lower(&f.doc, f.root, &f.provider).unwrap();
    let woff = FontFile {
        family: "Inter".into(),
        weight: [400, 400],
        italic: false,
        stem: "Inter-Regular".into(),
        ext: "woff2".into(),
        optical_size: None,
        oversized_kerning: None,
    };
    let opts = Options { fonts: vec![woff], ..Options::default() };
    let ships = |t| assets(&d, t, &opts).iter().any(|a| matches!(a.source, AssetSource::Font { .. }));
    assert!(ships(Target::Html) && ships(Target::React));
    assert!(!ships(Target::SwiftUi) && !ships(Target::Compose));
    let sw = emit(&d, Target::SwiftUi, &opts);
    assert!(sw.contains("Font \"Inter\" is not included: its file is WOFF2, which apps can't load"), "{sw}");
    assert!(!sw.contains("Fonts: add"), "{sw}");
}

#[test]
fn small_details_follow_the_canvas() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 300.0, Some("#FFFFFF"));
    let long = b.text(root, "Many lines", 10.0, 10.0, 100.0, 160.0, 14.0, 400, "#111111");
    b.set(long, |n| {
        let t = n.text.as_mut().unwrap();
        t.truncate = true;
        t.max_lines = Some(8);
    });
    let caps = b.text(root, "Small caps", 10.0, 180.0, 100.0, 20.0, 14.0, 400, "#111111");
    b.set(caps, |n| n.text.as_mut().unwrap().case = TextCase::SmallCaps);
    let tri = b.add(root, NodeKind::Polygon, "Point", 150.0, 10.0, 40.0, 40.0);
    b.set(tri, |n| {
        n.fills = vec![Paint::solid(hex("#111111"))];
        n.strokes = vec![Paint::solid(hex("#DC2626"))];
        n.stroke_weight = 2.0;
    });
    let notes = b.text(root, "One\nTwo", 10.0, 210.0, 100.0, 40.0, 14.0, 400, "#111111");
    b.set(notes, |n| {
        let t = n.text.as_mut().unwrap();
        t.paragraphs = vec![ParagraphStyle::default(), ParagraphStyle::default()];
        t.paragraph_spacing = 8.0;
        t.truncate = true;
        t.max_lines = Some(1);
    });
    let out = emit_all(b, root, &Options::default());
    assert!(out(Target::Tailwind).contains("line-clamp-[8]"), "Tailwind names 1 to 6: {}", out(Target::Tailwind));
    let html = out(Target::Html);
    assert!(rule(&html, ".root").contains("font-synthesis-small-caps: none;"), "{html}");
    let sw = out(Target::SwiftUi);
    // SwiftUI's miter limit is 10, the canvas's 4.
    assert!(sw.contains("miterLimit: 4)"), "{sw}");
    assert!(sw.contains("Truncation across paragraphs is not exported to SwiftUI."), "{sw}");
    assert_eq!(sw.matches(".lineLimit(").count(), 1, "the paragraphs aren't each limited: {sw}");
}

#[test]
fn a_cut_text_shows_the_lines_the_canvas_draws() {
    // The canvas's text layout, as the server and the CLI install it.
    vangogh_commands::Registry::standard();
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 300.0, Some("#FFFFFF"));
    // 1 px short of three 24 px line boxes: the third line's letters still fit.
    let words = "One two three four five six seven eight nine ten eleven twelve";
    let short = b.text(root, words, 10.0, 10.0, 90.0, 71.0, 16.0, 400, "#111111");
    // A first paragraph that wraps: the line height alone can't tell where the next one starts.
    let wraps =
        b.text(root, "A first paragraph that wraps\nSecond\nThird", 110.0, 10.0, 90.0, 100.0, 16.0, 400, "#111111");
    for id in [short, wraps] {
        b.set(id, |n| {
            let t = n.text.as_mut().unwrap();
            t.resize = TextResize::Fixed;
            t.truncate = true;
            t.line_height = Some(TextLength::Px(24.0));
            t.paragraph_spacing = 16.0;
        });
    }
    let f = b.finish("rules", root);
    let lines = |p: &dyn Provider| -> Vec<Option<u32>> {
        let d = lower(&f.doc, f.root, p).unwrap();
        d.root.children.iter().map(|c| c.style.text.as_ref().unwrap().max_lines).collect()
    };
    let canvas: Vec<Option<u32>> = [short, wraps]
        .iter()
        .map(|id| vangogh_doc::layout::text_lines_of(&f.doc.nodes[id]).map(|n| n as u32))
        .collect();
    assert_eq!(canvas, [Some(3), Some(3)], "what the canvas draws");
    assert_eq!(lines(&DocProvider), canvas);
    // Counting whole line boxes, one paragraph a line, shows one line fewer in both.
    assert_eq!(lines(&NoProvider), [Some(2), Some(2)]);
}

#[test]
fn a_link_inside_a_link_or_a_button_is_text() {
    // HTML puts no link inside a link or a button: the parser would close the outer one.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let card = b.frame(root, "Card", 10.0, 10.0, 200.0, 60.0, None);
    b.semantics(card, Some(IrRole::Link), None, None);
    let linked = |b: &mut B, parent: NodeId, y: f64| {
        let t = b.text(parent, "Read the terms", 10.0, y, 150.0, 20.0, 14.0, 400, "#111111");
        b.set(t, |n| {
            let style = TextStyle { link: Some("https://example.com/terms".into()), ..TextStyle::default() };
            n.text.as_mut().unwrap().runs = vec![TextRun { start: 9, end: 14, style }];
        })
    };
    linked(&mut b, card, 10.0);
    let own = linked(&mut b, root, 100.0);
    b.semantics(own, Some(IrRole::Button), None, None);
    linked(&mut b, root, 150.0);
    let out = emit_all(b, root, &Options::default());
    for t in [Target::Html, Target::React, Target::Tailwind] {
        let code = out(t);
        assert_eq!(code.matches("<a ").count(), 2, "the card and the free text's link: {code}");
        assert_eq!(code.matches("written as text: HTML puts no link inside a link or a button").count(), 2, "{code}");
    }
}

/// Turned `deg` degrees counter-clockwise, as the canvas turns a layer, at (`x`, `y`).
fn turned(deg: f64, x: f64, y: f64) -> Affine {
    let (s, c) = deg.to_radians().sin_cos();
    Affine { a: c, b: -s, c: s, d: c, e: x, f: y }
}

#[test]
fn a_turned_layer_takes_its_bounding_box_in_auto_layout() {
    // A 40 × 20 bar turned a quarter stands 20 wide and 40 tall in its row, as on the canvas.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let bars = b.frame(root, "Bars", 0.0, 0.0, 10.0, 10.0, None);
    let flat = AutoLayout { padding: Sides::default(), ..row(false, false) };
    b.stack(bars, flat, Axes::new(Sizing::Hug, Sizing::Hug));
    b.rect(bars, "Square", 0.0, 0.0, 20.0, 20.0, "#6366F1");
    let bar = b.rect(bars, "Bar", 0.0, 0.0, 40.0, 20.0, "#F97316");
    b.set(bar, |n| n.transform = turned(90.0, 0.0, 40.0));
    let f = b.finish("rules", root);
    let d = lower(&f.doc, f.root, &f.provider).unwrap();
    let row_box = d.root.children[0].layout.bounds;
    assert_eq!((row_box.width, row_box.height), (40.0, 40.0), "the row holds the turned bar's bounding box");
    let bar = &d.root.children[0].children[1].layout;
    assert_eq!((bar.bounds.x, bar.bounds.y, bar.bounds.width, bar.bounds.height), (20.0, 40.0, 40.0, 20.0));
    assert_eq!(bar.turned_room(), [40.0, -20.0, -20.0, 0.0]);
    let out = |t| emit(&d, t, &Options::default());
    let html = out(Target::Html);
    let room = rule(&html, ".bar");
    assert!(
        ["margin-top: 40px;", "margin-right: -20px;", "margin-bottom: -20px;"].iter().all(|m| room.contains(m))
            && !room.contains("margin-left"),
        "{room}"
    );
    let swift = out(Target::SwiftUi);
    let at = |s: &str, part: &str| s.find(part).unwrap_or_else(|| panic!("no {part} in\n{s}"));
    let room = ".padding(EdgeInsets(top: 40, leading: 0, bottom: -20, trailing: -20))";
    assert!(at(&swift, ".rotationEffect(.degrees(-90), anchor: .topLeading)") < at(&swift, room), "{swift}");
    let kt = out(Target::Compose);
    let room = ".room(left = 0.dp, top = 40.dp, right = -20.dp, bottom = -20.dp)";
    assert!(at(&kt, room) < at(&kt, "rotationZ = -90f") && kt.contains("private fun Modifier.room("), "{kt}");
}

#[test]
fn a_turned_layer_keeps_its_fraction_in_its_transform() {
    // Chrome lays a rotated, skewed or mirrored box at whole pixels: Blink rounds the box's offset
    // and drops the rest. The fraction moves into the box's own transform, the same sum in every
    // browser. Inside a turned box its children start again from its corner.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    let holder = b.frame(root, "Holder", 10.25, 0.0, 150.0, 80.0, None);
    let tilted = b.frame(holder, "Tilted", 0.0, 0.0, 40.0, 20.0, Some("#8B5CF6"));
    b.set(tilted, |n| n.transform = turned(30.0, 10.25, 20.375));
    let dot = b.rect(tilted, "Dot", 0.0, 0.0, 6.0, 6.0, "#111111");
    b.set(dot, |n| n.transform = turned(45.0, 5.5, 5.5));
    b.rect(holder, "Still", 3.5, 3.5, 6.0, 6.0, "#111111");
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    let tilted = rule(&html, ".tilted");
    // 10.25 + 10.25 = 20.5 is laid at 21 and 20.375 at 20: the transform moves them back.
    assert!(tilted.contains("left: 10.75px;") && tilted.contains("top: 20px;"), "{tilted}");
    assert!(tilted.contains("transform: translate(-0.5px, 0.38px) rotate(-30deg);"), "{tilted}");
    let dot = rule(&html, ".dot");
    assert!(dot.contains("left: 6px;") && dot.contains("translate(-0.5px, -0.5px) rotate(-45deg)"), "{dot}");
    let still = rule(&html, ".still");
    assert!(still.contains("left: 3.5px;") && !still.contains("transform"), "{still}");
    assert!(!out(Target::SwiftUi).contains("-0.5") && !out(Target::Compose).contains("-0.5"));
}

#[test]
fn gradient_text_keeps_its_shadow_underneath() {
    // Glyphs a gradient shows through are transparent: a text-shadow would paint over them.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let title = b.text(root, "Sunrise", 20.0, 20.0, 200.0, 40.0, 32.0, 700, "#111111");
    b.set(title, |n| {
        n.fills = vec![Paint::Gradient {
            kind: GradientKind::Linear,
            stops: vec![
                ColorStop { position: 0.0, color: hex("#F97316") },
                ColorStop { position: 1.0, color: hex("#DB2777") },
            ],
            handles: vec![Vec2::new(0.0, 0.5), Vec2::new(1.0, 0.5), Vec2::new(0.0, 1.0)],
            opacity: 1.0,
            visible: true,
        }];
        n.effects = Some(vec![Effect::DropShadow {
            color: Color::rgba(0.0, 0.0, 0.0, 0.3),
            x: 0.0,
            y: 2.0,
            blur: 4.0,
            spread: 1.0,
            visible: true,
            show_shadow_behind_node: None,
        }]);
    });
    let html = emit_all(b, root, &Options::default())(Target::Html);
    let title = rule(&html, ".sunrise");
    assert!(title.contains("background-clip: text;") && !title.contains("text-shadow"), "{title}");
    assert!(title.contains("filter: drop-shadow(0 2px 2px rgba(0, 0, 0, 0.3));"), "{title}");
    assert!(html.contains("Shadow spread is not exported on text"), "{html}");
}

#[test]
fn a_component_finds_its_pictures_next_to_it() {
    // A bundler ships a picture a module names with `new URL(…, import.meta.url)` or a CSS
    // module's `url()`; an `<img src>` string, or a Tailwind class in the app's stylesheet,
    // looks it up somewhere else.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let hero = b.frame(root, "Hero", 0.0, 0.0, 120.0, 80.0, None);
    b.set(hero, |n| n.fills = vec![Paint::image("ab".repeat(32), 1600, 900), Paint::solid(hex("#11182780"))]);
    let photo = b.add(root, NodeKind::Rectangle, "Photo", 150.0, 0.0, 96.0, 54.0);
    b.set(photo, |n| n.fills = vec![Paint::image("cd".repeat(32), 1600, 900)]);
    let mut opts = Options::default();
    opts.image_types.insert("ab".repeat(32), "png".into());
    opts.image_types.insert("cd".repeat(32), "jpg".into());
    let out = emit_all(b, root, &opts);
    let (ab, cd) = (format!("assets/{}.png", "ab".repeat(32)), format!("assets/{}.jpg", "cd".repeat(32)));

    let html = out(Target::Html);
    assert!(html.contains(&format!("src=\"{cd}\"")) && html.contains(&format!("url(\"{ab}\")")), "{html}");
    let react = out(Target::React);
    assert!(react.contains(&format!("src={{new URL(\"./{cd}\", import.meta.url).href}}")), "{react}");
    assert!(react.contains(&format!("url(\"{ab}\")")), "the CSS module's own folder: {react}");
    let tw = out(Target::Tailwind);
    assert!(tw.contains(&format!("src={{new URL(\"./{cd}\", import.meta.url).href}}")), "{tw}");
    assert!(
        tw.contains(&format!(
            "style={{{{ background: `linear-gradient(rgba(17, 24, 39, 0.502), rgba(17, 24, 39, 0.502)), url(\"${{new URL(\"./{ab}\", import.meta.url).href}}\") center / cover no-repeat` }}}}"
        )),
        "{tw}"
    );
    assert!(!tw.contains("[background:"), "no class names the picture: {tw}");

    // An absolute address is the app's own: it stays a string.
    let mut abs = opts.clone();
    abs.asset_base = "/static/".into();
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 120.0, 80.0, Some("#FFFFFF"));
    let photo = b.add(root, NodeKind::Rectangle, "Photo", 0.0, 0.0, 96.0, 54.0);
    b.set(photo, |n| n.fills = vec![Paint::image("cd".repeat(32), 1600, 900)]);
    let react = emit_all(b, root, &abs)(Target::React);
    assert!(react.contains(&format!("src={{\"/static/{}.jpg\"}}", "cd".repeat(32))), "{react}");
}

#[test]
fn a_run_with_no_paint_is_not_seen_in_every_format() {
    // A run whose fills were all removed takes its room but draws nothing, as on the canvas;
    // its list marker too (which takes the first character's style).
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 80.0, Some("#FFFFFF"));
    let t = b.text(root, "Shown hidden", 0.0, 0.0, 200.0, 20.0, 14.0, 400, "#111111");
    let list = b.text(root, "Gone", 0.0, 40.0, 200.0, 20.0, 14.0, 400, "#111111");
    b.set(t, |n| {
        let t = n.text.as_mut().unwrap();
        t.runs = vec![TextRun { start: 6, end: 12, style: TextStyle { fills: Some(vec![]), ..TextStyle::default() } }];
    });
    b.set(list, |n| {
        let t = n.text.as_mut().unwrap();
        t.runs = vec![TextRun { start: 0, end: 4, style: TextStyle { fills: Some(vec![]), ..TextStyle::default() } }];
        t.paragraphs = vec![ParagraphStyle { list: Some(ListKind::Bullet), ..ParagraphStyle::default() }];
    });
    let out = emit_all(b, root, &Options::default());
    let html = out(Target::Html);
    assert_eq!(html.matches("color: transparent;").count(), 3, "two runs and the marker: {html}");
    let swift = out(Target::SwiftUi);
    assert!(swift.contains("swiftUI.foregroundColor = .clear"), "{swift}");
    assert!(swift.contains(".foregroundStyle(.clear)"), "the marker: {swift}");
    let kt = out(Target::Compose);
    assert!(kt.matches("color = Color.Transparent").count() >= 2, "{kt}");
}

#[test]
fn a_vectors_shadows_are_cast_spread_and_cut_out_as_on_the_canvas() {
    // Each drop shadow is cast from what the vector draws, spread with the canvas's filter and
    // left out under its filled outline, unless shown behind it; a vector that fills nothing
    // cuts it by what it draws.
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let star = b.add(root, NodeKind::Star, "Star", 10.0, 10.0, 60.0, 60.0);
    b.set(star, |n| {
        n.fills = vec![Paint::solid(hex("#FACC1566"))];
        n.polygon = Some(PolygonData { point_count: 5, inner_radius: Some(0.45) });
        n.effects =
            Some(vec![spread_shadow(0.0, 4.0, 4.0, 4.0, 0.3, false), spread_shadow(0.0, 2.0, 2.0, -2.0, 0.5, true)]);
    });
    let line = b.add(root, NodeKind::Line, "Line", 100.0, 40.0, 120.0, 0.0);
    b.set(line, |n| {
        n.strokes = vec![Paint::solid(hex("#111827"))];
        n.stroke_weight = 3.0;
        n.effects = Some(vec![shadow(0.0, 3.0, 4.0, 0.4)]);
    });
    let out = emit_all(b, root, &Options::default());
    for t in [Target::Html, Target::React, Target::Tailwind] {
        let s = out(t);
        assert!(!s.contains("drop-shadow("), "no CSS filter, which chains and has no spread: {s}");
        assert!(!s.contains("spread is not exported"), "{s}");
        assert!(s.contains(r#"<feMorphology in="SourceAlpha" operator="dilate" radius="4""#), "{s}");
        assert!(s.contains(r#"<feMorphology in="SourceAlpha" operator="erode" radius="2""#), "{s}");
        // The first shadow is cut out by the outline, the one shown behind isn't; both are
        // under the star, in their order.
        let first = s.find("ds0-").unwrap();
        assert!(s[first..].contains("mask") && s.matches("url(#dc-").count() == 1, "{s}");
        // The line fills nothing: its shadow is cut by what it draws.
        assert_eq!(s.matches(r#"in2="SourceAlpha" operator="out" />"#).count(), 1, "{s}");
    }
}

#[test]
fn a_shadow_shown_behind_a_see_through_box_is_under_it() {
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 300.0, 100.0, Some("#FFFFFF"));
    let glass = b.rect(root, "Glass", 20.0, 20.0, 120.0, 55.0, "#2563EB66");
    b.set(glass, |n| n.effects = Some(vec![spread_shadow(0.0, 6.0, 10.0, 0.0, 0.67, true)]));
    let card = b.rect(root, "Card", 160.0, 20.0, 120.0, 55.0, "#2563EB66");
    b.set(card, |n| n.effects = Some(vec![shadow(0.0, 6.0, 10.0, 0.67)]));
    // A spread shadow keeps a rounded box's corner radius on the canvas: said where it differs.
    let round = b.rect(root, "Round", 20.0, 80.0, 120.0, 15.0, "#FFFFFF");
    b.set(round, |n| {
        n.corner_radius = 12.0;
        n.effects = Some(vec![spread_shadow(0.0, 6.0, 4.0, 8.0, 0.4, false)]);
    });
    let square = b.rect(root, "Square", 160.0, 80.0, 120.0, 15.0, "#FFFFFF");
    b.set(square, |n| n.effects = Some(vec![spread_shadow(0.0, 6.0, 4.0, 8.0, 0.4, false)]));
    let html = emit_all(b, root, &Options::default())(Target::Html);
    assert!(rule(&html, ".round").contains("square filter"), "{html}");
    assert!(!rule(&html, ".square").contains("square filter"), "{html}");
    let glass = rule(&html, ".glass");
    assert!(
        glass.contains("filter: drop-shadow(0 6px 5px rgba(0, 0, 0, 0.67));") && !glass.contains("box-shadow"),
        "{glass}"
    );
    // Cut out under it (the default): a box shadow, with what differs said.
    let card = rule(&html, ".card");
    assert!(card.contains("box-shadow: 0 6px 10px 0 rgba(0, 0, 0, 0.67);") && card.contains("isn't opaque"), "{card}");
}

#[test]
fn a_cut_lines_ellipsis_follows_its_word() {
    // A space kept as typed stays at the end of a wrapped line, and Chrome puts a cut line's "…"
    // after it ("eleven …"); line breaks alone need no kept spaces (`pre-line` drops them).
    let mut b = B::new();
    let root = b.frame(PAGE, "Root", 0.0, 0.0, 400.0, 100.0, Some("#FFFFFF"));
    let cut = |b: &mut B, name: &str, x: f64, s: &str| {
        let t = b.text(root, s, x, 0.0, 156.0, 71.0, 16.0, 400, "#111827");
        b.set(t, |n| {
            n.name = name.into();
            let t = n.text.as_mut().unwrap();
            t.resize = TextResize::Fixed;
            t.truncate = true;
        });
    };
    cut(&mut b, "Paras", 0.0, "One two three four five six seven eight nine ten\nSecond");
    cut(&mut b, "Spaced", 200.0, "One  two three four five six seven eight nine ten");
    let html = emit_all(b, root, &Options::default())(Target::Html);
    let paras = rule(&html, ".paras");
    assert!(paras.contains("white-space: pre-line;") && !paras.contains("\u{2026}"), "{paras}");
    let spaced = rule(&html, ".spaced");
    assert!(spaced.contains("white-space: pre-wrap;") && spaced.contains("the \u{2026} follows the space"), "{spaced}");
}
