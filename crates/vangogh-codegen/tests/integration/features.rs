//! What the canvas draws beyond plain CSS borders and text, written the same way in every web
//! format (the box-by-box pixel comparison with Chrome is `vangogh-cli`'s export pixel test).

use crate::common;

use vangogh_codegen::*;

fn out(t: Target) -> String {
    let f = common::canvas_features();
    let d = lower(&f.doc, f.root, &f.provider).unwrap();
    emit(&d, t, &Options::default())
}

/// The part of `s` from the element with class `class` to the next element of the same depth.
fn element<'a>(s: &'a str, open: &str) -> &'a str {
    let start = s.find(open).unwrap_or_else(|| panic!("no {open:?} in\n{s}"));
    let rest = &s[start..];
    let indent = s[..start].rsplit('\n').next().unwrap_or("");
    let end = rest.find(&format!("\n{indent}</")).map_or(rest.len(), |e| e + indent.len() + 1);
    &rest[..end]
}

fn rule<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css.find(&format!("{selector} {{")).unwrap_or_else(|| panic!("no rule {selector}"));
    let rest = &css[start..];
    &rest[..rest.find('}').unwrap()]
}

#[test]
fn dashed_strokes_are_an_svg_over_the_element() {
    let html = out(Target::Html);
    assert!(!html.contains("approximated"), "{html}");
    // Inside: the outline at double width, clipped to the shape; the dashes start where SVG's
    // rounded rect does (the renderer starts there too).
    let dashed = element(&html, r#"<div class="dashed">"#);
    for want in [
        r#"<svg class="dashed-stroke" aria-hidden="true">"#,
        r#"<clipPath id="sd-1-2">"#,
        r##"<rect width="100%" height="100%" rx="12" ry="12" fill="none" stroke="#2563EB" stroke-width="4" stroke-dasharray="6 3" clip-path="url(#sd-1-2)">"##,
    ] {
        assert!(dashed.contains(want), "{want}\n{dashed}");
    }
    let css = rule(&html, ".dashed-stroke");
    for want in ["position: absolute", "width: 100%", "overflow: visible", "pointer-events: none"] {
        assert!(css.contains(want), "{want}: {css}");
    }
    // Outside: double width with the shape masked out.
    let ring = element(&html, r#"<div class="ring">"#);
    assert!(ring.contains(r##"<ellipse cx="50%" cy="50%" rx="50%" ry="50%" fill="#000">"##), "{ring}");
    assert!(ring.contains(r#"stroke-width="4" stroke-dasharray="4 4" mask="url(#sd-1-13)""#), "{ring}");
    // Chosen sides: one line per side from its corner, the stroke ring's outside cut away.
    let sides = element(&html, r#"<div class="dashed-sides">"#);
    assert!(
        sides.contains(
            r##"<line x1="0" y1="1.5" x2="100000" y2="1.5" stroke="#16A34A" stroke-dasharray="5 5" stroke-width="3">"##
        ),
        "{sides}"
    );
    assert!(sides.contains(r#"<svg x="100%" y="100%" overflow="visible">"#), "{sides}");
    assert!(sides.contains(r##"<path d="M0 0 L10 0 A10 10 0 0 0 0 10 Z" fill="#000">"##), "corner: {sides}");
    assert_eq!(sides.matches("<line").count(), 2, "sides of weight 0 draw nothing: {sides}");

    // A photo with a dashed stroke is a box (an <img> can't hold the SVG), still an image to
    // assistive technology.
    let photo = element(&html, r#"<div class="photo" role="img" aria-label="Team photo">"#);
    assert!(photo.contains(r#"stroke-dasharray="2 2""#) && !html.contains("<img"), "{photo}");
    assert!(rule(&html, ".photo").contains(r#"background: url("assets/"#), "{html}");

    let react = out(Target::React);
    assert!(react.contains(r#"strokeWidth="4" strokeDasharray="6 3" clipPath="url(#sd-1-2)" />"#), "{react}");
    assert!(react.contains(r#"<svg className={styles.dashedStroke} aria-hidden="true">"#), "{react}");
    let tw = out(Target::Tailwind);
    assert!(
        tw.contains(r#"<svg className="absolute left-0 top-0 w-full h-full overflow-visible pointer-events-none" aria-hidden="true">"#),
        "{tw}"
    );
}

#[test]
fn strokes_on_chosen_sides_draw_over_the_content() {
    let html = out(Target::Html);
    let after = rule(&html, ".sides::after");
    for want in ["inset: 0", "border-width: 0 0 0 4px", "border-color: #111827", "border-radius: inherit"] {
        assert!(after.contains(want), "{want}: {after}");
    }
    assert!(!rule(&html, ".sides").contains("border-width"), "out of layout, the stroke takes no room");
    let react = out(Target::React);
    assert!(react.contains(".sides::after {"), "{react}");
    let tw = out(Target::Tailwind);
    assert!(
        tw.contains("after:content-[''] after:absolute after:inset-0 after:border-t-0 after:border-r-0 after:border-b-0 after:border-l-4 after:border-solid after:border-[color:#111827] after:rounded-[inherit]"),
        "{tw}"
    );
}

#[test]
fn text_keeps_its_runs_lists_and_truncation() {
    let html = out(Target::Html);
    assert!(
        html.contains(r#"<span class="bold-italic-under-span">Bold</span> <span class="bold-italic-under-span-2">italic</span> <span class="bold-italic-under-span-3">under</span>"#),
        "{html}"
    );
    assert!(rule(&html, ".bold-italic-under-span").contains("font-weight: 700"));
    assert!(rule(&html, ".bold-italic-under-span-2").contains("font-style: italic"));
    let under = rule(&html, ".bold-italic-under-span-3");
    assert!(under.contains("text-decoration-line: underline") && under.contains("text-underline-position: from-font"));
    // List markers are drawn beside the text, out of the selection.
    assert!(html.contains(r#"<span class="one-two-marker" aria-hidden="true">1.</span>One"#), "{html}");
    assert!(html.contains(r#"aria-hidden="true">2.</span>Two"#), "{html}");
    let clamp = rule(&html, ".a-sentence-long-enough-to-need-more-than-one-line-here");
    assert!(clamp.contains("-webkit-line-clamp: 1") && clamp.contains("overflow-wrap: break-word"), "{clamp}");

    let tw = out(Target::Tailwind);
    for want in [
        "<span className=\"font-bold\">Bold</span>",
        "<span className=\"italic\">italic</span>",
        "decoration-from-font",
        "line-clamp-1",
        "break-words",
    ] {
        assert!(tw.contains(want), "{want}\n{tw}");
    }
    let react = out(Target::React);
    assert!(react.contains(r#"<span className={styles.boldItalicUnderSpan}>Bold</span>{" "}"#), "{react}");
}

#[test]
fn masks_and_arrows_draw_like_the_canvas() {
    let html = out(Target::Html);
    // The mask layer isn't drawn: the layers above show through its shape, held by one box.
    assert!(!html.contains(r#"class="shape""#), "{html}");
    assert!(!rule(&html, ".shown").contains("mask-image"), "{html}");
    let at = html.find("-masked {").expect(&html);
    let selector = &html[html[..at].rfind('.').unwrap()..at + "-masked".len()];
    let group = rule(&html, selector);
    assert!(group.contains("mask-image: url(data:image/svg+xml,%3Csvg"), "{group}");
    assert!(group.contains("mask-size: 80px 80px") && group.contains("mask-repeat: no-repeat"), "{group}");
    let tw = out(Target::Tailwind);
    let class = tw.split("[mask-image:").nth(1).and_then(|s| s.split(' ').next()).unwrap();
    assert!(!class.contains(['"', '\'', '_']), "a mask class Tailwind keeps whole: {class}");
    // A line ending in an arrow: round caps, like vangogh-render.
    let arrow = element(&html, r#"<svg class="arrow""#);
    assert!(
        arrow.contains(
            r##"<path d="M0 0 L200 0" fill="none" stroke="#111111" stroke-width="2" stroke-linecap="round">"##
        ),
        "{arrow}"
    );
    assert!(arrow.contains(r#"<path d="M193 -4.2 L200 0 L193 4.2""#), "{arrow}");
}

/// The lines of `s` from the first containing `open` up to the next line at its indentation or
/// less: one view or call with its modifiers and children.
fn block<'a>(s: &'a str, open: &str) -> &'a str {
    let start = s.find(open).unwrap_or_else(|| panic!("no {open:?} in\n{s}"));
    let start = s[..start].rfind('\n').map_or(0, |i| i + 1);
    let depth = s[start..].len() - s[start..].trim_start().len();
    let mut end = s.len();
    let mut at = start + s[start..].find('\n').map_or(s.len() - start, |i| i + 1);
    while at < s.len() {
        let line = &s[at..at + s[at..].find('\n').unwrap_or(s.len() - at)];
        let d = line.len() - line.trim_start().len();
        if !line.trim().is_empty()
            && d <= depth
            && !line.trim_start().starts_with('.')
            && !line.trim_start().starts_with(')')
        {
            end = at;
            break;
        }
        at += line.len() + 1;
    }
    &s[start..end]
}

#[test]
fn swiftui_draws_what_the_canvas_draws() {
    let sw = out(Target::SwiftUi);
    for gone in ["drawn solid", "drawn inside", "Dashed strokes", "Text runs", "Masks are not"] {
        assert!(!sw.contains(gone), "{gone}\n{sw}");
    }
    // Dashes follow the canvas's outline (from the top-left corner's end, clockwise), inside
    // strokes at double width clipped to the shape.
    let dashed = block(&sw, "RoundedRectangle(cornerRadius: 12, style: .circular)");
    assert!(dashed.contains("RoundedOutline(radius: 12)\n"), "{dashed}");
    assert!(dashed.contains("style: StrokeStyle(lineWidth: 4, dash: [6, 3])"), "{dashed}");
    assert!(dashed.contains(".clipShape(RoundedOutline(radius: 12))"), "{dashed}");
    // A stroke on chosen sides is the ring between the outline and the content edge.
    assert!(sw.contains("inner: RoundedOutline(insets: [0, 0, 0, 4], radii: [CGSize(width: 4, height: 8)"), "{sw}");
    assert!(sw.contains(".fill(Color(red: 0.067, green: 0.094, blue: 0.153), style: FillStyle(eoFill: true))"), "{sw}");
    // Dashed sides: one segment per side, clipped to the outline.
    let sides = block(&sw, "Segment(");
    assert!(sides.contains("from: .topLeading, fromOffset: CGSize(width: 0, height: 1.5)"), "{sides}");
    assert_eq!(sw.matches("Segment(\n").count(), 2, "sides of weight 0 draw nothing: {sw}");
    assert!(sw.contains(".clipShape(RoundedOutline(radius: 10))"), "{sw}");
    // Outside: the stroke masked to everything around the shape; ellipses dash from the right.
    assert!(sw.contains("OvalOutline()\n"), "{sw}");
    assert!(sw.contains("Around(shape: OvalOutline(), margin: 4).fill(style: FillStyle(eoFill: true))"), "{sw}");
    // Pictures keep their stroke.
    let photo = block(&sw, "Image(\"cdcd");
    assert!(photo.contains("dash: [2, 2]"), "{photo}");
    // Styled runs are an attributed string; lists are rows with the marker before the text.
    assert!(sw.contains("Text(boldItalicUnderText())"), "{sw}");
    for want in [
        "run1.swiftUI.font = .custom(\"Geist\", size: 14).weight(.bold)",
        "run2.swiftUI.font = .custom(\"Geist\", size: 14).italic()",
        "run3.swiftUI.underlineStyle = Text.LineStyle(pattern: .solid)",
    ] {
        assert!(sw.contains(want), "{want}\n{sw}");
    }
    let list = block(&sw, "HStack(alignment: .firstTextBaseline, spacing: 7)");
    assert!(
        list.contains("Text(verbatim: \"1.\")\n") && list.contains(".frame(width: 14, alignment: .trailing)"),
        "{list}"
    );
    assert!(
        sw.contains(".lineLimit(1)") && sw.contains("// Truncated: SwiftUI may end the last line inside a word"),
        "{sw}"
    );
    // A mask shows the layers above it; an arrow's head is drawn round, as the canvas draws it.
    assert!(sw.contains(".mask(alignment: .topLeading) {\n                        Ellipse()\n                            .fill(Color.black)"), "{sw}");
    assert!(sw.contains("ArrowCapShape().stroke(Color(red: 0.067, green: 0.067, blue: 0.067), style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))"), "{sw}");
    assert!(
        sw.contains("private struct RoundedOutline: Shape") && sw.contains("private struct StrokeRing: Shape"),
        "{sw}"
    );
}

#[test]
fn compose_draws_what_the_canvas_draws() {
    let kt = out(Target::Compose);
    for gone in ["drawn solid", "drawn inside", "Dashed strokes", "Text runs", "Masks are not exported to Compose.\n"] {
        assert!(!kt.contains(gone), "{gone}\n{kt}");
    }
    // Strokes are drawn over the content, before any clip, from the canvas's outlines.
    let dashed = block(&kt, ".offset(x = 10.dp, y = 10.dp)");
    for want in [
        "val outline = roundedOutline(radius = 12f)",
        "clipPath(outline) {",
        "style = Stroke(width = 4f.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f.dp.toPx(), 3f.dp.toPx()))),",
    ] {
        assert!(dashed.contains(want), "{want}\n{dashed}");
    }
    assert!(!kt.contains(".border("), "{kt}");
    let sides = block(&kt, ".offset(x = 130.dp, y = 10.dp)");
    assert!(sides.contains("fillType = PathFillType.EvenOdd"), "{sides}");
    assert!(sides.contains("radii = floatArrayOf(4f, 8f, 8f, 8f, 8f, 8f, 4f, 8f),\n"), "{sides}");
    assert!(sides.contains("insets = floatArrayOf(0f, 0f, 0f, 4f),"), "{sides}");
    let lines = block(&kt, ".offset(x = 100.dp, y = 250.dp)");
    assert!(lines.contains("start = Offset(0f, 1.5f.dp.toPx()),\n"), "{lines}");
    assert_eq!(lines.matches("drawLine(").count(), 2, "sides of weight 0 draw nothing: {lines}");
    let ring = block(&kt, ".offset(x = 10.dp, y = 250.dp)");
    assert!(ring.contains("val outline = ovalOutline()") && ring.contains("clipOp = ClipOp.Difference"), "{ring}");
    let photo = block(&kt, "Image(\n            painter = painterResource(R.drawable.image_cdcdcdcdcdcd)");
    assert!(photo.find("drawWithContent").unwrap() < photo.find("clipToBounds").unwrap(), "{photo}");
    // Runs are an annotated string; lists are rows aligned on the baseline.
    for want in [
        "withStyle(SpanStyle(fontWeight = FontWeight.Bold)) {\n                    append(\"Bold\")",
        "withStyle(SpanStyle(fontStyle = FontStyle.Italic)) {",
        "withStyle(SpanStyle(textDecoration = TextDecoration.Underline)) {",
        "lineHeight = 17.sp,",
        "style = TextStyle(lineHeightStyle = HalfLeading),",
        "maxLines = 1,\n            overflow = TextOverflow.Ellipsis,",
    ] {
        assert!(kt.contains(want), "{want}\n{kt}");
    }
    let list = block(&kt, "Row {");
    assert!(list.contains("text = \"1.\",") && list.contains("textAlign = TextAlign.End,"), "{list}");
    assert!(list.contains(".padding(start = 7.dp)\n") && list.contains(".alignByBaseline(),"), "{list}");
    // A mask: the layers above it, then the mask drawn over them DstIn, offscreen.
    let masked = &kt[kt.find("// Masked: these layers show through the mask, the last child.").unwrap()
        ..kt.find("Canvas(").unwrap()];
    assert!(masked.find("0xFFF97316").unwrap() < masked.find("BlendMode.DstIn").unwrap(), "{masked}");
    assert!(masked.contains(".background(Color.Black, CircleShape)"), "{masked}");
    assert!(
        kt.contains("style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))"),
        "arrow head: {kt}"
    );
    for helper in [
        "private fun DrawScope.roundedOutline(radii: FloatArray",
        "private fun DrawScope.ovalOutline(): Path",
        "private val HalfLeading",
    ] {
        assert!(kt.contains(helper), "{helper}\n{kt}");
    }
}

#[test]
fn a_mask_in_auto_layout_masks_each_layer_above_it() {
    // The disc (pinned at x 30 in the row) over two 70-wide halves: each is masked in its own
    // coordinates.
    let html = out(Target::Html);
    assert!(rule(&html, ".left-half").contains("mask-position: 30px 0;"), "{html}");
    assert!(rule(&html, ".right-half").contains("mask-position: -40px 0;"), "{html}");

    let sw = out(Target::SwiftUi);
    let row = block(&sw, "HStack(alignment: .top, spacing: 0)");
    assert_eq!(row.matches(".mask(alignment: .topLeading) {").count(), 2, "{row}");
    assert!(row.contains(".offset(x: 30, y: 0)") && row.contains(".offset(x: -40, y: 0)"), "{row}");
    assert!(!row.contains("Color.clear"), "a pinned mask takes no place: {row}");

    let kt = out(Target::Compose);
    let row = block(&kt, "Row(modifier = Modifier.offset(x = 220.dp, y = 250.dp))");
    assert_eq!(row.matches("// Masked: seen through the mask, the last child.").count(), 2, "{row}");
    assert_eq!(row.matches("propagateMinConstraints = true,").count(), 2, "{row}");
    for want in [
        ".offset(x = 30.dp, y = 0.dp)\n",
        ".offset(x = -40.dp, y = 0.dp)\n",
        ".wrapContentSize(Alignment.TopStart, unbounded = true)\n",
        "blendMode = BlendMode.DstIn",
    ] {
        assert!(row.contains(want), "{want}\n{row}");
    }
    assert!(!row.contains("Spacer("), "a pinned mask takes no place: {row}");
}

#[test]
fn shadows_follow_the_layer_and_text_has_no_stroke() {
    // Text: its glyphs' shadow. The canvas draws no stroke on text, so no format does.
    let html = out(Target::Html);
    let text = rule(&html, ".shadowed");
    assert!(text.contains("text-shadow: 0 2px 4px rgba(0, 0, 0, 0.3)"), "{text}");
    assert!(!html.contains("text-stroke"), "{html}");
    // A vector: its drop shadow is an SVG filter under it, cast from what it draws and cut out
    // by its filled outline; its inner shadow an SVG filter over everything it draws.
    assert!(!rule(&html, ".badge").contains("drop-shadow"), "{html}");
    let badge = element(&html, r#"<svg class="badge""#);
    for want in [
        r#"<filter id="ds0-1-"#,
        r#"<feGaussianBlur in="SourceAlpha" stdDeviation="3" result="b" /><feOffset in="b" dx="0" dy="3" result="o" />"#,
        r##"<feFlood flood-color="#000000" flood-opacity="0.3" result="c" />"##,
        r#"<g filter="url(#ds0-1-"#,
        r#"mask="url(#dc-1-"#,
        r#"<filter id="is-1-"#,
        r#"<feComposite in="is0f" in2="SourceAlpha" operator="out" result="is0i" />"#,
        r#"<feGaussianBlur in="is0i" stdDeviation="2" result="is0b" />"#,
        r##"<feFlood flood-color="#000000" flood-opacity="0.25" result="is0c" />"##,
        r#"<feMerge><feMergeNode in="SourceGraphic" /><feMergeNode in="is0" /></feMerge>"#,
        r#"<g filter="url(#is-1-"#,
    ] {
        assert!(badge.contains(want), "{want}\n{badge}");
    }
    let react = out(Target::React);
    assert!(
        react.contains("floodColor=")
            && react.contains("colorInterpolationFilters=")
            && !react.contains("flood-color="),
        "{react}"
    );

    let sw = out(Target::SwiftUi);
    for gone in ["Inner shadows are not exported to SwiftUI", "Shadow spread is not supported"] {
        assert!(!sw.contains(gone), "{gone}\n{sw}");
    }
    let glass =
        block(&sw, "Around(shape: RoundedRectangle(cornerRadius: 10, style: .circular).inset(by: 2), margin: 9)");
    for want in [
        ".blur(radius: 1.5)",
        ".offset(x: 0, y: 1)",
        ".clipShape(RoundedRectangle(cornerRadius: 10, style: .circular))",
    ] {
        assert!(glass.contains(want), "{want}\n{glass}");
    }
    let spread = block(&sw, "RoundedRectangle(cornerRadius: 10, style: .circular).inset(by: -3)");
    assert!(spread.contains(".fill(Color.black.opacity(0.3))") && spread.contains(".offset(x: 0, y: 4)"), "{spread}");
    assert!(sw.contains("Around(shape: BadgeShape(), margin: 9)"), "a vector's inner shadow: {sw}");
    let text = block(&sw, "Text(verbatim: \"Shadowed\")");
    assert!(
        text.contains(".shadow(color: Color.black.opacity(0.3), radius: 2, x: 0, y: 2)") && !text.contains("stroke"),
        "{text}"
    );

    let kt = out(Target::Compose);
    for gone in ["Shadows on text and vectors", "Text strokes"] {
        assert!(!kt.contains(gone), "{gone}\n{kt}");
    }
    for want in [
        "import androidx.compose.ui.graphics.Shadow as TextShadow\n",
        "shadow = with(LocalDensity.current) { TextShadow(Color(0x4D000000), Offset(0f.dp.toPx(), 2f.dp.toPx()), 4f.dp.toPx()) },",
        "private val BadgeOutline = pathShape(\"M25 0 L30.902 19.098",
        ".dropShadow(BadgeOutline, Shadow(radius = 6.dp, spread = 0.dp, color = Color(0x4D000000), offset = DpOffset(0.dp, 3.dp)))",
        "private val BadgeInnerShadow = InnerShadowPainter(BadgeOutline, Shadow(radius = 4.dp,",
        "private fun pathShape(d: String, width: Float, height: Float",
    ] {
        assert!(kt.contains(want), "{want}\n{kt}");
    }
    // The drop shadow under the fill, the inner shadow drawn after the content, over it.
    let glass = block(&kt, ".offset(x = 220.dp, y = 340.dp)");
    let at = |m: &str| glass.find(m).unwrap_or_else(|| panic!("{m}\n{glass}"));
    assert!(
        at(".dropShadow(") < at(".drawWithContent {\n") && at("drawContent()") < at("with(GlassInnerShadow)"),
        "{glass}"
    );
    let rest = &kt[kt.find("with(GlassInnerShadow)").unwrap()..];
    assert!(rest.find(".background(Color.White").is_some_and(|b| b < rest.find("\n        )").unwrap()), "{rest}");
    assert!(kt.contains("private val GlassInnerShadow = InnerShadowPainter(RoundedCornerShape(10.dp), Shadow(radius = 3.dp, spread = 2.dp"), "{kt}");
    assert!(!kt.contains(".innerShadow("), "Modifier.innerShadow would draw under the fill: {kt}");
}
