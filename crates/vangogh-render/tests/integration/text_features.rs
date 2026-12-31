//! Type settings beyond the basics: vertical trim (P3.6d), decoration style, offset and thickness
//! (CAT.4), variable font axes (CAT.5).

use serde_json::json;
use skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_render::{ImageFormat, measure_text, render};
use vangogh_schema::{NodeId, TextData, TextDecoration, TextDecorationStyle, TextLength, VerticalTrim};

fn text(size: f64, chars: &str) -> TextData {
    TextData { characters: chars.into(), font_size: size, ..Default::default() }
}

#[test]
fn cap_height_trim_keeps_cap_height_to_baseline() {
    let mut t = text(20.0, "Hello");
    let (_, standard) = measure_text(&t, 0.0);
    t.vertical_trim = VerticalTrim::CapHeight;
    let (_, trimmed) = measure_text(&t, 0.0);
    assert_eq!(standard, 24.0, "Auto line height: 1.2 × 20");
    // Geist's cap height is 0.7 em: 14 px at 20 px.
    assert!((13.0..=15.0).contains(&trimmed), "trimmed to {trimmed}");
    // Two lines: cap height of the first to the baseline of the last.
    t.characters = "Hello\nWorld".into();
    let (_, two) = measure_text(&t, 0.0);
    assert!((two - trimmed - 24.0).abs() <= 1.0, "{two}");
}

fn design(markup: &str) -> (Doc, Vec<NodeId>) {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let (_, sel) = Registry::standard()
        .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
        .unwrap();
    (doc, sel.unwrap())
}

/// A layer's pixels: (width, height, RGBA rows).
fn pixels(markup: &str) -> (i32, i32, Vec<u8>) {
    let (doc, ids) = design(markup);
    let png = render(&doc, &ids, 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let (w, h) = (img.width(), img.height());
    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert!(img.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0), skia_safe::image::CachingHint::Allow));
    (w, h, px)
}

/// Rows with ink (any pixel darker than white) between x 0 and `w`.
fn inked_rows(w: i32, h: i32, px: &[u8]) -> Vec<i32> {
    (0..h).filter(|y| (0..w).any(|x| px[((y * w + x) * 4) as usize] < 160)).collect()
}

const FRAME: &str = r##"<Frame x=0 y=0 w=120 h=40 fill="#FFFFFF">"##;

#[test]
fn an_underline_offset_moves_it_and_thickness_and_style_change_it() {
    // "xxxx" has no descenders: below the baseline, only the underline inks.
    let base = |extra: &str| {
        pixels(&format!(
            r##"{FRAME}<Text x=4 y=4 size=20 fill="#000000" decoration="underline" {extra}>xxxx</Text></Frame>"##
        ))
    };
    let (w, h, auto) = base("");
    let (_, _, moved) = base("decorationOffset=10");
    let rows_auto = inked_rows(w, h, &auto);
    let rows_moved = inked_rows(w, h, &moved);
    // Baseline at 4 + 19 (24 px line box, Geist's ascent); the default underline sits just under it.
    let below = |rows: &[i32]| rows.iter().copied().filter(|y| *y > 24).collect::<Vec<_>>();
    let (a, m) = (below(&rows_auto), below(&rows_moved));
    assert!(!a.is_empty() && !m.is_empty(), "{a:?} {m:?}");
    assert!(m[0] >= a[0] + 6, "offset 10 moves the underline down: {a:?} → {m:?}");
    // Thicker: more inked rows below the baseline.
    let (_, _, thick) = base("decorationOffset=10 decorationThickness=4");
    assert!(below(&inked_rows(w, h, &thick)).len() >= m.len() + 2);
    // Dotted and wavy draw differently from solid (with the default placement too).
    let (_, _, solid) = base("decorationThickness=2");
    let (_, _, dotted) = base("decorationThickness=2 decorationStyle=\"dotted\"");
    let (_, _, wavy) = base("decorationThickness=2 decorationStyle=\"wavy\"");
    assert_ne!(solid, dotted);
    assert_ne!(solid, wavy);
    let schema = TextData {
        decoration: TextDecoration::Underline,
        decoration_style: TextDecorationStyle::Wavy,
        decoration_offset: Some(TextLength::Percent(10.0)),
        ..text(20.0, "x")
    };
    assert_eq!(schema.resolve(None).decoration_offset, Some(2.0), "10 % of 20 px");
}

#[test]
fn variable_axes_beyond_weight_apply() {
    // Needs a variable font with a width axis among the installed ones: registered as a family of
    // its own, so the system's static faces of the same family can't stand in.
    let wdth = skia_safe::FourByteTag::from_chars('w', 'd', 't', 'h');
    let mut stack = vangogh_render::fonts::font_dirs();
    let mut found = None;
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "ttf")
                && let Ok(bytes) = std::fs::read(&path)
                && vangogh_render::fonts::face_from(&bytes, 0)
                    .and_then(|f| f.variation_design_parameters())
                    .is_some_and(|axes| axes.iter().any(|a| a.tag == wdth))
            {
                found = Some(bytes);
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let Some(bytes) = found else {
        eprintln!("no installed variable font with a width axis; skipped");
        return;
    };
    vangogh_render::fonts::register("Axis Test", &bytes, 0, None).unwrap();
    let wide = |wdth: f64| {
        let mut t = text(20.0, "abcdef नमस्ते");
        t.font_family = "Axis Test".into();
        t.variations = Some([("wdth".to_string(), wdth)].into());
        measure_text(&t, 0.0).0
    };
    assert!(wide(62.5) < wide(100.0), "narrower at wdth 62.5 ({} vs {})", wide(62.5), wide(100.0));
}

#[test]
fn a_named_instance_draws_like_its_font_at_the_defaults() {
    // A system font can come as one of its named instances (fontconfig lists a variable font's
    // "Medium", "Bold" …). Its own value on an axis the text doesn't set (DM Sans's Medium: optical
    // size 14, the font's default 9) mustn't stay, or the drawing would change with the weight.
    // Needs an installed variable font with such an instance.
    let wght = skia_safe::FourByteTag::from_chars('w', 'g', 'h', 't');
    let instance = |bytes: &[u8]| {
        (1..=64u32)
            .map(|i| i << 16)
            .map_while(|index| Some((index, vangogh_render::fonts::face_from(bytes, index)?)))
            .find(|(_, face)| {
                let defaults = face.variation_design_parameters().unwrap_or_default();
                face.variation_design_position().unwrap_or_default().iter().any(|c| {
                    c.axis != wght && defaults.iter().any(|a| a.tag == c.axis && (a.def - c.value).abs() > 0.5)
                })
            })
    };
    let mut stack = vangogh_render::fonts::font_dirs();
    let mut found = None;
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "ttf")
                && let Ok(bytes) = std::fs::read(&path)
                && let Some((index, _)) = instance(&bytes)
            {
                found = Some((bytes, index));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let Some((bytes, index)) = found else {
        eprintln!("no installed variable font with a named instance off its defaults; skipped");
        return;
    };
    vangogh_render::fonts::register("Instance Test", &bytes, index, None).unwrap();
    vangogh_render::fonts::register("Default Test", &bytes, 0, None).unwrap();
    let width = |family: &str, weight: u16| {
        let mut t = text(20.0, "Optical sizes ago");
        t.font_family = family.into();
        t.font_weight = weight;
        measure_text(&t, 0.0).0
    };
    for weight in [400, 500, 700] {
        assert_eq!(width("Instance Test", weight), width("Default Test", weight), "weight {weight}");
    }
}

#[test]
fn range_boxes_follow_the_drawn_text() {
    // Find & replace highlights (and the e2e text checks) read these: one box per line a range is on.
    use vangogh_render::layout_text;
    let none = |_: Option<&[vangogh_schema::Paint]>| None;
    let mut t = text(20.0, "Hello world\nSecond line");
    t.paragraph_indent = 12.0;
    let l = layout_text(&t, 0.0, 0.0, &none);
    let hello = l.range_rects(&t, 0.0, 0, 5);
    let world = l.range_rects(&t, 0.0, 6, 11);
    assert_eq!((hello.len(), world.len()), (1, 1));
    assert!((hello[0].left - 12.0).abs() < 0.5, "after the first-line indent: {:?}", hello[0]);
    assert!(world[0].left > hello[0].right && (world[0].top - hello[0].top).abs() < 0.5);
    // Across the paragraph break: a box on each line (each paragraph indents its first line).
    let both = l.range_rects(&t, 0.0, 6, 18);
    assert_eq!(both.len(), 2);
    assert!(both[1].top >= hello[0].bottom - 0.5 && (both[1].left - 12.0).abs() < 0.5, "{both:?}");
    // Fixed boxes align the text vertically: everything moves down together.
    let base = l.first_baseline(&t, 0.0).unwrap();
    assert!((base - 19.0).abs() < 2.0, "the first baseline at ~0.8 em: {base}");
    t.resize = vangogh_schema::TextResize::Fixed;
    t.align_v = vangogh_schema::TextAlignV::Bottom;
    let l = layout_text(&t, 400.0, 100.0, &none);
    let moved = l.range_rects(&t, 100.0, 0, 5);
    assert!((moved[0].top - (hello[0].top + 100.0 - l.height)).abs() < 0.5, "{moved:?}");
    assert!((l.first_baseline(&t, 100.0).unwrap() - (base + 100.0 - l.height)).abs() < 0.5);
}

#[test]
fn text_with_a_set_line_height_keeps_its_gradient_across_the_box() {
    // Set line heights draw each line moved to its exact place (vangogh-render text.rs `Para`): the
    // gradient still spans the layer, red at its left and blue at its right.
    for lh in ["", " lineHeight=48", " lineHeight=30.6"] {
        let (w, h, px) = pixels(&format!(
            r##"<Text x=0 y=0 size=40{lh} fill="linear-gradient(90deg, #FF0000, #0000FF)">MMMMMM</Text>"##
        ));
        let inked: Vec<(i32, [u8; 4])> = (0..w)
            .filter_map(|x| {
                (0..h)
                    .map(|y| ((y * w + x) * 4) as usize)
                    .find(|&i| px[i + 3] > 200)
                    .map(|i| (x, [px[i], px[i + 1], px[i + 2], px[i + 3]]))
            })
            .collect();
        let (first, last) = (inked.first().unwrap(), inked.last().unwrap());
        assert!(first.1[0] > 200 && first.1[2] < 60, "{lh}: left {first:?}");
        assert!(last.1[2] > 200 && last.1[0] < 60, "{lh}: right {last:?}");
        assert!(last.0 - first.0 > w / 2, "{lh}: glyphs across the box ({first:?} … {last:?} of {w})");
    }
}

#[test]
fn lines_with_a_fractional_line_height_draw_where_the_browser_puts_them() {
    // 30.6 px lines: the tenth line starts 275.4 px below the first (SkParagraph alone: 279 px).
    let (w, h, px) = pixels(
        r##"<Text x=0 y=0 w=12 size=16 lineHeight=30.6 resize="autoHeight" fill="#000000">x x x x x x x x x x</Text>"##,
    );
    let rows: Vec<i32> = (0..h).filter(|y| (0..w).any(|x| px[((y * w + x) * 4 + 3) as usize] > 100)).collect();
    // The first inked row of each line.
    let starts: Vec<i32> =
        rows.iter().enumerate().filter(|(i, y)| *i == 0 || rows[i - 1] + 1 < **y).map(|(_, y)| *y).collect();
    assert_eq!(starts.len(), 10, "{rows:?}");
    for (i, y) in starts.iter().enumerate() {
        let want = starts[0] as f64 + i as f64 * 30.6;
        assert!((*y as f64 - want).abs() <= 1.0, "line {i} at {y}, want {want:.1}: {starts:?}");
    }
    assert!((h as f64 - 306.0).abs() <= 1.0, "{h}");
}

#[test]
fn ink_distinguishes_fractional_overhang_from_a_cut_display_letter() {
    let serif = include_bytes!("../../../../fixtures/ds/fonts/InstrumentSerif-Regular.ttf");
    vangogh_render::fonts::register("Overhang test", serif, 0, None).unwrap();
    // At a flush left edge a 1× raster strike can reach an extra pixel
    // even when the actual contour stays within half a pixel.
    for (size, word, range) in [(20, "April", -0.5..0.0), (64, "Writing", -1.25..-1.0)] {
        let (doc, ids) = design(&format!(r#"<Text font="Overhang test" size={size}>{word}</Text>"#));
        let ink = vangogh_render::text_ink(doc.get(ids[0]).unwrap()).unwrap();
        let x = ink.bounds.unwrap().x;
        assert!(range.contains(&x), "{word}: {x}");
    }
}

#[test]
fn emitted_glyph_bounds_follow_the_pixels_even_outside_the_text_box() {
    for settings in [
        "",
        "alignV=\"middle\"",
        "alignV=\"bottom\"",
        "lineHeight=30.6",
        "truncate",
        "align=\"right\"",
        "paragraphIndent=12",
    ] {
        let markup = format!(
            r##"<Frame x=0 y=0 w=440 h=380 fill="#fff"><Text x=70 y=160 w=210 h=42 resize="fixed" size=24 {settings}>Review assigned tasks before publishing to the team.</Text></Frame>"##
        );
        let (doc, ids) = design(&markup);
        let node = doc.get(doc.children(ids[0])[0]).unwrap();
        let (w, h, px) = pixels(&markup);
        let ink = vangogh_render::text_ink(node).unwrap();
        let b = ink.bounds.unwrap();
        let ys = inked_rows(w, h, &px);
        let xs: Vec<_> = (0..w).filter(|x| (0..h).any(|y| px[((y * w + x) * 4) as usize] < 160)).collect();
        for (a, l, r) in [(&ys, b.y + 160., b.bottom() + 160.), (&xs, b.x + 70., b.right() + 70.)] {
            assert!(
                (f64::from(*a.first().unwrap()) - l).abs() <= 1.5
                    && (f64::from(*a.last().unwrap() + 1) - r).abs() <= 1.5,
                "{settings}, {b:?} vs pixels {:?} to {:?}",
                a.first(),
                a.last()
            );
        }
        assert!(std::rc::Rc::ptr_eq(&ink, &vangogh_render::text_ink(node).unwrap()));
    }
}

#[test]
fn missing_clusters_are_reported_after_case_expansion_and_skipped_after_truncation() {
    let missing = '\u{10fffe}';
    for (prefix, settings) in
        [("ﬁrst ", "case=\"upper\" paragraphIndent=12"), ("one\nTwo ", ""), ("<b>Studio</b> ", "")]
    {
        let m = format!("<Text w=130 size=16 {settings}>{prefix}{missing} abc {missing}</Text>");
        let (doc, ids) = design(&m);
        let n = doc.get(ids[0]).unwrap();
        let ink = vangogh_render::text_ink(n).unwrap();
        assert_eq!(ink.coverage.missing, ["U+10FFFE"], "{m}");
        let pixels = render(&doc, &ids, 1., ImageFormat::Png).unwrap();
        assert!(!pixels.is_empty());
        let mut truncated = n.clone();
        let t = truncated.text.as_mut().unwrap();
        t.characters = format!("Wrap this whole sentence onto the next line {missing}");
        t.runs.clear();
        t.truncate = true;
        t.max_lines = Some(1);
        let next = vangogh_render::text_ink(&truncated).unwrap();
        assert!(next.coverage.missing.is_empty(), "{:?}", next.coverage.missing);
    }
}
