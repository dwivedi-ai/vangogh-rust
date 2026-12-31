//! Text layers (docs/09). Natively, rich text is laid out with Skia's paragraph module
//! (SkParagraph: HarfBuzz shaping, ICU line breaking, bidi, font fallback): one paragraph object
//! per text paragraph so lists, first-line indents and paragraph spacing work like the web
//! editor's HTML text (`apps/web/src/editor/text/richTextHtml.ts`), which follows the same rules:
//!
//! - line height: px, or Auto = 1.2 × the font size of each run; a strut of the layer's base
//!   style keeps the minimum line height (CSS's root inline box). Leading splits evenly. Auto line
//!   boxes are whole pixels (Figma's boxes: Geist/Inter 16 → 19); every line is laid out like the
//!   browser lays it out (30.6 px lines stay 30.6 px apart, baselines as Blink rounds them; see
//!   [`Para`]).
//! - auto width: the widest line's exact advance, rounded up to 1/64 px (Chrome's layout unit),
//!   not to a whole pixel, so hugging text doesn't grow.
//! - paragraphs stack with `paragraphSpacing` between them; each starts a new line. An empty
//!   paragraph is one empty line.
//! - lists: content indented `(indent + 1) × LIST_INDENT_EM` em of the base size, the marker
//!   right-aligned `LIST_GAP_EM` em before the content, in the paragraph's first character's style;
//!   bullets alternate • and – by level (glyphs Geist has).
//! - truncation: an ellipsis on the last line that fits `maxLines` or the box height.
//!
//! The browser engine (WASM) uses the same paragraph module (Skia built with `textlayout`). It has
//! no system fonts: Geist is built in, and the page hands it the files of the families a document
//! uses and of the fallback families for scripts and emoji, from the local server (P3.6b, D22;
//! `fonts::register`). Until a family arrives, its text draws in Geist.

use vangogh_schema::{TextCase, TextData, TextStyle};

/// Line height when the text has none ("Auto"), as a multiple of the font size (web: `AUTO_LINE_HEIGHT`).
pub const AUTO_LINE_HEIGHT: f32 = 1.2;

/// TrueType (not WOFF2): the browser build's FreeType reads only plain font files (see fonts/README.md).
pub(crate) static BUNDLED_FONT: &[u8] = include_bytes!("../fonts/Geist-Variable.ttf");

/// The family every missing font falls back to (web: `fontStack`).
use vangogh_schema::text::BUNDLED_FONT_FAMILY as FALLBACK_FAMILY;

// List markers, indentation and letter case are the text model's (shared with the code exports).
pub use vangogh_schema::text::{LIST_BULLETS, LIST_GAP_EM, LIST_INDENT_EM, ROMAN_MARKERS, apply_case, list_markers};

pub use rich::*;

mod rich {
    use super::*;
    use skia_safe::font_arguments::{VariationPosition, variation_position::Coordinate};
    use skia_safe::textlayout::{
        FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, PlaceholderAlignment, PlaceholderStyle,
        RectHeightStyle, RectWidthStyle, StrutStyle, TextAlign as SkAlign, TextBaseline,
        TextDecoration as SkDecoration, TextDecorationStyle as SkDecorationStyle, TextStyle as SkTextStyle,
        TypefaceFontProvider,
    };
    use skia_safe::{Canvas, Color, Data, FontArguments, FontStyle, FourByteTag, Paint, font_style};
    use std::cell::RefCell;
    use vangogh_schema::text::ResolvedStyle;
    use vangogh_schema::text::paragraph_starts;
    use vangogh_schema::{
        Paint as SchemaPaint, TextAlign, TextAlignV, TextDecoration, TextDecorationStyle, TextLength, TextResize,
        VerticalTrim,
    };

    /// The font collection and the fallback families, for one font generation.
    struct Fonts {
        generation: u64,
        collection: FontCollection,
        /// Skia's asset manager looks up aliases case-sensitively.
        assets: std::collections::HashMap<String, String>,
        /// Registered fallback families with the script (language tag) they're for.
        fallbacks: Vec<(String, String)>,
        /// Geist's and the registered fallbacks' faces, by family (for [`uncovered`]).
        faces: std::collections::HashMap<String, Vec<skia_safe::Typeface>>,
    }

    thread_local! {
        static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
    }

    /// The fonts of the current generation (rebuilt when fonts are installed, removed or
    /// registered: `fonts::invalidate`).
    fn with_fonts<T>(f: impl FnOnce(&Fonts) -> T) -> T {
        let generation = crate::fonts::generation();
        FONTS.with(|cell| {
            let mut cell = cell.borrow_mut();
            if cell.as_ref().is_none_or(|c| c.generation != generation) {
                *cell = Some(build_fonts(generation));
            }
            f(cell.as_ref().expect("built above"))
        })
    }

    /// Geist (embedded) first, then the registered fonts, then (natively) the system's.
    fn build_fonts(generation: u64) -> Fonts {
        INSTALLED.with(|m| m.borrow_mut().clear());
        let mgr = crate::fonts::font_mgr();
        let mut assets = std::collections::HashMap::new();
        let mut provider = TypefaceFontProvider::new();
        let mut faces: std::collections::HashMap<String, Vec<skia_safe::Typeface>> = Default::default();
        if let Some(tf) = mgr.new_from_data(Data::new_copy(BUNDLED_FONT), None) {
            assets.insert(FALLBACK_FAMILY.to_ascii_lowercase(), FALLBACK_FAMILY.to_string());
            provider.register_typeface(tf.clone(), Some(FALLBACK_FAMILY));
            faces.entry(FALLBACK_FAMILY.to_string()).or_default().push(tf);
        }
        let mut fallbacks: Vec<(String, String)> = vec![];
        for r in crate::fonts::registered() {
            // Keep the complete shipped family consistent, even when a
            // managed file advertises its name under another style.
            if r.family.eq_ignore_ascii_case(FALLBACK_FAMILY) {
                continue;
            }
            let Some(tf) = mgr.new_from_data(Data::new_copy(&r.data), Some(r.index)) else { continue };
            let alias = assets.entry(r.family.to_ascii_lowercase()).or_insert_with(|| r.family.clone());
            provider.register_typeface(tf.clone(), Some(alias.as_str()));
            if let Some(script) = r.fallback {
                faces.entry(r.family.clone()).or_default().push(tf);
                let entry = (script, r.family.clone());
                if !fallbacks.contains(&entry) {
                    fallbacks.push(entry);
                }
            }
        }
        let mut collection = FontCollection::new();
        collection.set_asset_font_manager(Some(provider.into()));
        collection.set_default_font_manager(mgr, FALLBACK_FAMILY);
        Fonts { generation, collection, assets, fallbacks, faces }
    }

    pub fn font_collection() -> FontCollection {
        with_fonts(|f| f.collection.clone())
    }

    fn primary_stack(family: &str) -> Vec<String> {
        if family.eq_ignore_ascii_case(FALLBACK_FAMILY) {
            return vec![FALLBACK_FAMILY.to_owned()];
        }
        let name = with_fonts(|f| {
            if f.assets.len() > 1
                && let Some(asset) = f.assets.get(&family.to_ascii_lowercase())
            {
                return asset.clone();
            }
            family.to_owned()
        });
        vec![name, FALLBACK_FAMILY.to_owned()]
    }

    /// A run's font stack: its family, then Geist (every missing font's stand-in), then the
    /// registered fallbacks for characters without a script.
    fn font_stack(family: &str) -> Vec<String> {
        let mut out = primary_stack(family);
        let mut fallbacks: Vec<String> = with_fonts(|f| {
            f.fallbacks.iter().filter(|(s, fb)| s == "und" && fb != family).map(|(_, fb)| fb.clone()).collect()
        });
        fallbacks.sort();
        out.extend(fallbacks);
        out
    }

    thread_local! {
        /// Installed faces by family, for counting what fallback families cover.
        static INSTALLED: RefCell<std::collections::HashMap<String, Option<skia_safe::Typeface>>> = Default::default();
    }

    /// The stack of a piece of text in one script (`locale`): its family, Geist, then the fallback
    /// families for the characters Geist lacks — the registered ones for that script (browser
    /// engine) and then the platform's choices ([`crate::fonts::fallback_family`]; native), each
    /// group with the one that covers most of the piece first (a CJK comma comes from the CJK font
    /// around it), then by name. Both renderers order the same families the same way, so they draw
    /// alike.
    fn piece_stack(family: &str, piece: &str, locale: Option<&str>) -> Vec<String> {
        let script = locale.unwrap_or("und");
        let (lacking, mut fallbacks): (Vec<char>, Vec<(String, Vec<skia_safe::Typeface>)>) = with_fonts(|f| {
            let in_geist = |c: char| {
                f.faces.get(FALLBACK_FAMILY).is_some_and(|g| g.iter().any(|tf| tf.unichar_to_glyph(c as i32) != 0))
            };
            let lacking = piece
                .chars()
                .filter(|c| !c.is_whitespace() && !c.is_control() && !crate::fonts::joins_script(*c) && !in_geist(*c))
                .collect();
            let registered = f
                .fallbacks
                .iter()
                .filter(|(s, fb)| s == script && fb != family)
                .map(|(_, fb)| (fb.clone(), f.faces.get(fb).cloned().unwrap_or_default()))
                .collect();
            (lacking, registered)
        });
        let mut platform: Vec<(String, Vec<skia_safe::Typeface>)> = vec![];
        for c in &lacking {
            let Some(name) = crate::fonts::fallback_family(locale, *c) else { continue };
            if name == family || fallbacks.iter().chain(&platform).any(|(f, _)| *f == name) {
                continue;
            }
            let face = INSTALLED.with(|m| {
                m.borrow_mut()
                    .entry(name.clone())
                    .or_insert_with(|| crate::fonts::font_mgr().match_family_style(&name, FontStyle::normal()))
                    .clone()
            });
            platform.push((name, face.into_iter().collect()));
        }
        let covered = |faces: &[skia_safe::Typeface]| {
            lacking.iter().filter(|c| faces.iter().any(|tf| tf.unichar_to_glyph(**c as i32) != 0)).count()
        };
        let by_coverage = |(a, fa): &(String, Vec<skia_safe::Typeface>),
                           (b, fb): &(String, Vec<skia_safe::Typeface>)| {
            covered(fb).cmp(&covered(fa)).then_with(|| a.cmp(b))
        };
        // The registered fallbacks first: a font registered for the script wins over whatever the
        // machine has installed, so text with registered fonts measures the same everywhere.
        fallbacks.sort_by(by_coverage);
        platform.sort_by(by_coverage);
        let mut out = primary_stack(family);
        out.extend(fallbacks.into_iter().chain(platform).map(|(name, _)| name));
        out
    }

    /// The characters of `text` that neither Geist nor the registered fallback fonts for their
    /// script have (spaces and controls aside): what the browser engine, which has no system fonts
    /// to fall back to, asks the server about (P3.6b).
    pub fn uncovered(text: &str) -> Vec<char> {
        uncovered_by(text, true)
    }

    /// The browser is replacing the server's font catalog. Ask for fallbacks
    /// while the previous generation is still drawing the page.
    pub fn uncovered_builtin(text: &str) -> Vec<char> {
        uncovered_by(text, false)
    }

    fn uncovered_by(text: &str, include_fallbacks: bool) -> Vec<char> {
        with_fonts(|f| {
            let has = |family: &str, c: char| {
                f.faces.get(family).is_some_and(|tfs| tfs.iter().any(|tf| tf.unichar_to_glyph(c as i32) != 0))
            };
            let mut out: Vec<char> = text
                .chars()
                .filter(|c| !c.is_whitespace() && !c.is_control() && !crate::fonts::joins_script(*c))
                .filter(|c| {
                    let script = crate::fonts::script_locale(*c).unwrap_or("und");
                    !(has(FALLBACK_FAMILY, *c)
                        || include_fallbacks && f.fallbacks.iter().any(|(s, fb)| s == script && has(fb, *c)))
                })
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        })
    }

    /// `text` cut where its script changes, each piece with its language tag (`None`: Latin and
    /// the like). Neutral characters (spaces, punctuation, digits) stay with the piece they're in.
    pub(crate) fn script_runs(text: &str) -> Vec<(&str, Option<&'static str>)> {
        let mut out: Vec<(&str, Option<&'static str>)> = vec![];
        let (mut start, mut current) = (0, None);
        for (i, c) in text.char_indices() {
            let script = crate::fonts::script_locale(c);
            if script.is_none() || script == current || crate::fonts::joins_script(c) {
                continue;
            }
            if i > start {
                out.push((&text[start..i], current));
            }
            (start, current) = (i, script);
        }
        if start < text.len() || out.is_empty() {
            out.push((&text[start..], current));
        }
        out
    }

    /// Paint for a run's fills (`None` = the layer's fills); `None` result = invisible text.
    pub type PaintFor<'a> = dyn Fn(Option<&[SchemaPaint]>) -> Option<Paint> + 'a;

    /// Variable axes: weight, then the style's other axes (CAT.5), then each other axis of the
    /// family's face at the font's default. A system font can come as one of its named instances
    /// (fontconfig lists a variable font's "Medium", "Bold" …), whose own values would otherwise
    /// stay: DM Sans's Medium has optical size 14, its default 9, so the optical size would
    /// change with the weight.
    fn axes(r: &ResolvedStyle) -> Vec<Coordinate> {
        let mut coords = set_axes(r);
        let face = find_faces(&font_stack(r.font_family), r, &coords).into_iter().next();
        for a in face.and_then(|f| f.variation_design_parameters()).unwrap_or_default() {
            if !coords.iter().any(|c| c.axis == a.tag) {
                coords.push(Coordinate { axis: a.tag, value: a.def });
            }
        }
        coords
    }

    /// The axes the style sets: weight, then its other axes.
    fn set_axes(r: &ResolvedStyle) -> Vec<Coordinate> {
        let tag = |t: &str| {
            let b: Vec<char> = t.chars().collect();
            FourByteTag::from_chars(b[0], b[1], b[2], b[3])
        };
        std::iter::once(Coordinate { axis: tag("wght"), value: r.font_weight.clamp(1, 1000) as f32 })
            .chain(
                r.variations
                    .iter()
                    .filter(|(t, _)| t.len() == 4)
                    .map(|(t, v)| Coordinate { axis: tag(t), value: *v as f32 }),
            )
            .collect()
    }

    fn find_faces(families: &[String], r: &ResolvedStyle, coords: &[Coordinate]) -> Vec<skia_safe::Typeface> {
        let args = FontArguments::new().set_variation_design_position(VariationPosition { coordinates: coords });
        let args = skia_safe::textlayout::FontArguments::from(args);
        font_collection().find_typefaces_with_font_arguments(families, font_style(r.font_weight, r.italic), &args)
    }

    fn font_style(weight: u16, italic: bool) -> FontStyle {
        let slant = if italic { font_style::Slant::Italic } else { font_style::Slant::Upright };
        FontStyle::new(font_style::Weight::from(weight as i32), font_style::Width::NORMAL, slant)
    }

    /// Same matching order and variation coordinates as the paragraph builder.
    pub(crate) fn resolve_face(r: &ResolvedStyle) -> Option<skia_safe::Typeface> {
        resolve_stack(r, &font_stack(r.font_family)).into_iter().next()
    }

    fn resolve_stack(r: &ResolvedStyle, families: &[String]) -> Vec<skia_safe::Typeface> {
        find_faces(families, r, &axes(r))
    }

    pub(crate) fn asset_family(family: &str) -> bool {
        with_fonts(|f| f.assets.contains_key(&family.to_ascii_lowercase()))
    }

    pub(super) fn face_metrics(r: &ResolvedStyle) -> Option<skia_safe::FontMetrics> {
        Some(skia_safe::Font::from_typeface(resolve_face(r)?, r.font_size as f32).metrics().1)
    }

    /// The decoration thickness a style draws with when it sets none: the font's (SkParagraph's
    /// rule: its underline thickness, else a 14th of the size).
    fn default_thickness(r: &ResolvedStyle) -> f32 {
        face_metrics(r).and_then(|m| m.underline_thickness()).filter(|t| *t > 0.0).unwrap_or(r.font_size as f32 / 14.0)
    }

    /// A run's line box: the set line height, else Auto's, 1.2 × the size rounded to a whole
    /// pixel (docs/02 D14), the line height the code exports write.
    fn line_height_px(t: &TextData, size: f64) -> f64 {
        t.line_height_px(size).unwrap_or_else(|| (size * AUTO_LINE_HEIGHT as f64).round())
    }

    /// Chrome's layout unit (px): auto widths round up to it.
    const LAYOUT_UNIT: f64 = 1.0 / 64.0;

    fn sk_style(t: &TextData, s: Option<&TextStyle>, paint_for: &PaintFor) -> SkTextStyle {
        let r = t.resolve(s);
        let mut st = SkTextStyle::new();
        st.set_font_families(&font_stack(r.font_family));
        st.set_font_size(r.font_size as f32);
        st.set_font_style(font_style(r.font_weight, r.italic));
        let coords = axes(&r);
        let args = FontArguments::new().set_variation_design_position(VariationPosition { coordinates: &coords });
        st.set_font_arguments(&args);
        // CSS line boxes: line-height px on the block (inherited as px); a percentage or Auto is a
        // multiple of each run's own size (Figma: % of the character's font size).
        let lh = match t.line_height {
            Some(TextLength::Px(px)) => px / r.font_size,
            Some(TextLength::Percent(p)) => p / 100.0,
            None => line_height_px(t, r.font_size) / r.font_size,
        };
        st.set_height(lh as f32);
        st.set_height_override(true);
        st.set_half_leading(true);
        st.set_letter_spacing(r.letter_spacing as f32);
        for (tag, v) in &r.features {
            st.add_font_feature(tag, *v as i32);
        }
        if r.case == TextCase::SmallCaps {
            st.add_font_feature("smcp", 1);
        }
        let paint = paint_for(r.fills);
        let color = paint.as_ref().map(|p| p.color()).unwrap_or(Color::TRANSPARENT);
        match paint {
            Some(p) => {
                st.set_foreground_paint(&p);
            }
            None => {
                st.set_color(Color::TRANSPARENT);
            }
        }
        match r.decoration {
            TextDecoration::None => {}
            TextDecoration::Underline | TextDecoration::Strikethrough => {
                st.set_decoration_type(if r.decoration == TextDecoration::Underline {
                    SkDecoration::UNDERLINE
                } else {
                    SkDecoration::LINE_THROUGH
                });
                st.set_decoration_color(color);
                st.set_decoration_style(match r.decoration_style {
                    TextDecorationStyle::Solid => SkDecorationStyle::Solid,
                    TextDecorationStyle::Dotted => SkDecorationStyle::Dotted,
                    TextDecorationStyle::Wavy => SkDecorationStyle::Wavy,
                });
                if let Some(px) = r.decoration_thickness {
                    st.set_decoration_thickness_multiplier(px as f32 / default_thickness(&r));
                }
            }
        }
        st
    }

    /// An underline at a set offset (SkParagraph places underlines itself): drawn by
    /// [`TextLayout::paint`] under the characters of `range` (UTF-16, in the paragraph).
    #[derive(Clone)]
    pub(crate) struct Underline {
        range: std::ops::Range<usize>,
        /// Below the baseline, to the line's top edge (CSS `text-underline-offset`).
        offset: f32,
        thickness: f32,
        style: TextDecorationStyle,
        color: Color,
    }

    /// Draw `u` under its characters in `para` (painted at `origin`).
    fn draw_underline(canvas: &Canvas, para: &Para, origin: (f32, f32), u: &Underline) {
        let lines = para.lines();
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_color(u.color);
        p.set_style(skia_safe::PaintStyle::Stroke);
        p.set_stroke_width(u.thickness);
        if u.style == TextDecorationStyle::Dotted {
            p.set_stroke_cap(skia_safe::PaintCap::Round);
            if let Some(e) = skia_safe::PathEffect::dash(&[0.0, u.thickness * 2.0], 0.0) {
                p.set_path_effect(e);
            }
        }
        for rect in para.rects(u.range.clone()) {
            let mid = (rect.top + rect.bottom) / 2.0;
            let Some(line) = lines.iter().find(|l| (l.baseline - l.ascent..=l.baseline + l.descent).contains(&mid))
            else {
                continue;
            };
            let y = origin.1 + line.baseline + u.offset + u.thickness / 2.0;
            let (x0, x1) = (origin.0 + rect.left, origin.0 + rect.right);
            let mut path = skia_safe::PathBuilder::new();
            path.move_to((x0, y));
            if u.style == TextDecorationStyle::Wavy {
                // Quarter waves of a thickness-sized amplitude.
                let step = (u.thickness * 2.0).max(1.5);
                let mut x = x0;
                let mut up = true;
                while x < x1 {
                    let nx = (x + step).min(x1);
                    let dy = if up { -u.thickness * 1.5 } else { u.thickness * 1.5 };
                    path.quad_to(((x + nx) / 2.0, y + dy), (nx, y));
                    x = nx;
                    up = !up;
                }
            } else {
                path.line_to((x1, y));
            }
            canvas.draw_path(&path.detach(), &p);
        }
    }

    fn paragraph_align(t: &TextData) -> SkAlign {
        match t.align {
            TextAlign::Left => SkAlign::Left,
            TextAlign::Center => SkAlign::Center,
            TextAlign::Right => SkAlign::Right,
            TextAlign::Justify => SkAlign::Justify,
        }
    }

    fn paragraph_style(t: &TextData, max_lines: Option<usize>, ellipsis: bool) -> ParagraphStyle {
        let mut ps = ParagraphStyle::new();
        ps.set_text_align(paragraph_align(t));
        // The layer's base style is the strut: the minimum line box, like CSS's root inline box.
        let mut strut = StrutStyle::new();
        strut.set_font_families(&primary_stack(&t.font_family));
        strut.set_font_size(t.font_size as f32);
        strut.set_height((line_height_px(t, t.font_size) / t.font_size) as f32);
        strut.set_height_override(true);
        strut.set_half_leading(true);
        strut.set_strut_enabled(true);
        ps.set_strut_style(strut);
        ps.set_max_lines(max_lines);
        if ellipsis {
            ps.set_ellipsis("…");
        }
        ps.set_apply_rounding_hack(false);
        ps.set_fake_missing_font_styles(true);
        ps.set_letter_spacing_by_css_spec(true);
        ps.set_replace_tab_characters(true);
        ps
    }

    /// A line of a [`Para`] (px, from the paragraph's top).
    struct Line {
        baseline: f32,
        ascent: f32,
        descent: f32,
    }

    /// An inline box's font metrics (px) and line height, for [`Para`]'s exact lines.
    #[derive(Clone, Copy)]
    pub(crate) struct Strut {
        ascent: f64,
        descent: f64,
        line_height: f64,
    }

    impl Strut {
        /// How far the box reaches above and below the baseline, as Blink lays it out
        /// (`FontHeight::AddLeading`): the font's rounded ascent plus half the leading floored to
        /// a whole pixel above, the rest of the line height (in 1/64 px layout units) below.
        fn extent(&self) -> (f64, f64) {
            let (a, d) = (self.ascent.round(), self.descent.round());
            let lh = (self.line_height * 64.0).round() / 64.0;
            let above = a + ((lh - a - d) / 2.0).floor();
            (above, lh - above)
        }
    }

    /// Where a line of an exact [`Para`] goes.
    struct Moved {
        /// SkParagraph's top of the line's box (paragraph px).
        top: f32,
        /// How far its box moves down, and its glyphs.
        dy: f32,
        glyph_dy: f32,
        /// Its baseline once moved.
        baseline: f32,
    }

    /// An SkParagraph whose lines sit at exact positions. SkParagraph rounds every line box to a
    /// whole pixel (`InternalLineMetrics::height`) and draws each baseline on a whole pixel of the
    /// paragraph's own space (`TextLine` rounds it), after centring the font in the unrounded
    /// line: a set line height of 30.6 px would become 31 px, a paragraph would drift away from
    /// the browser's lines, a layer at a fractional position would have its baselines rounded
    /// twice, and even a whole-pixel line can put its baseline a pixel below the browser's (Geist
    /// 30 in 36 px: 29 vs 28). With `exact`, each line keeps its height (in Chrome's 1/64 px layout unit)
    /// and its exact baseline, which the device rounds as the browser does: measured that way,
    /// and drawn one band per line (the paragraph clipped between the midpoints of its baselines
    /// and moved by that line's offset). Shaping and line breaking stay SkParagraph's.
    pub(crate) struct Para {
        p: Paragraph,
        /// Exact lines, with the strut's line box (CSS's root inline box).
        exact: Option<Strut>,
        /// SkParagraph centers or right-aligns the lines (it then places them itself).
        aligned: bool,
        /// Per line, when exact (else empty).
        moved: Vec<Moved>,
        /// Per line, how far its glyphs move right (see [`Para::unshift`]; empty when none move).
        dx: Vec<f32>,
        height: f32,
    }

    impl Para {
        fn new(p: Paragraph, exact: Option<Strut>, align: SkAlign) -> Para {
            let aligned = matches!(align, SkAlign::Center | SkAlign::Right);
            Para { p, exact, aligned, moved: vec![], dx: vec![], height: 0.0 }
        }
        fn layout(&mut self, width: f32) {
            self.p.layout(width);
            self.moved.clear();
            self.unshift();
            self.height = self.p.height();
            let Some(strut) = self.exact else { return };
            // SkParagraph's line top is the sum of the rounded heights before it, and its glyphs
            // sit on the rounded `top + ascent` (`LineMetrics::baseline` adds its share of the
            // rounding on top). The exact line is the browser's: every inline box on it — the
            // strut and each run — reaches [`Strut::extent`] above and below the baseline, and
            // the line spans the highest and the lowest.
            let (mut skia_top, mut top) = (0.0f64, 0.0f64);
            for l in self.p.get_line_metrics() {
                let (mut above, mut below) = strut.extent();
                for (_, m) in l.get_style_metrics(l.start_index..l.end_index.max(l.start_index + 1)) {
                    let size = m.text_style.font_size() as f64;
                    let run = Strut {
                        ascent: -m.font_metrics.ascent as f64,
                        descent: m.font_metrics.descent as f64,
                        line_height: m.text_style.height() as f64 * size,
                    };
                    let (a, b) = run.extent();
                    (above, below) = (above.max(a), below.max(b));
                }
                let drawn = (skia_top + l.ascent + 0.5).floor();
                let baseline = top + above;
                // Its box (`get_rects_for_range`) starts at the baseline less the ascent.
                let boxed = l.baseline - l.ascent;
                self.moved.push(Moved {
                    top: boxed as f32,
                    dy: (top - boxed) as f32,
                    glyph_dy: (baseline - drawn) as f32,
                    baseline: baseline as f32,
                });
                skia_top += (l.ascent + l.descent).round();
                top += above + below;
            }
            if !self.moved.is_empty() {
                self.height = top as f32;
            }
        }
        /// SkParagraph moves each line it doesn't center or right-align by half the letter
        /// spacing of its first letter (`TextLine`'s constructor: "the fix for flutter. Must be
        /// removed"), so a line with no room left over moves too. The browser starts the line at
        /// its edge and spaces after each letter, as the code exports do: those lines move back.
        /// Skia's line starts at x 0, so what it moved is the line's `left`.
        fn unshift(&mut self) {
            let width = self.p.max_width() as f64;
            self.dx = self
                .p
                .get_line_metrics()
                .iter()
                .map(|l| if self.aligned && width - l.width > 0.0 { 0.0 } else { -l.left as f32 })
                .collect();
            if self.dx.iter().all(|d| *d == 0.0) {
                self.dx.clear();
            }
        }
        /// How far line `i`'s glyphs move right.
        fn dx(&self, i: usize) -> f32 {
            self.dx.get(i).copied().unwrap_or(0.0)
        }
        /// The line SkParagraph's `y` (paragraph px, before moving) is on.
        fn line_at(&self, y: f32) -> usize {
            let tops = self.p.get_line_metrics();
            tops.iter().rposition(|l| (l.baseline - l.ascent) as f32 <= y).unwrap_or(0)
        }
        /// How far the box of the line around SkParagraph's `y` moves.
        fn dy_at(&self, y: f32) -> f32 {
            self.moved.iter().rev().find(|m| m.top <= y).or(self.moved.first()).map_or(0.0, |m| m.dy)
        }
        fn height(&self) -> f32 {
            self.height
        }
        fn max_width(&self) -> f32 {
            self.p.max_width()
        }
        fn max_intrinsic_width(&self) -> f32 {
            self.p.max_intrinsic_width()
        }
        fn alphabetic_baseline(&self) -> f32 {
            self.moved.first().map_or_else(|| self.p.alphabetic_baseline(), |m| m.baseline)
        }
        fn line_number(&self) -> usize {
            self.p.line_number()
        }
        fn did_exceed_max_lines(&self) -> bool {
            self.p.did_exceed_max_lines()
        }
        fn lines(&self) -> Vec<Line> {
            self.p
                .get_line_metrics()
                .iter()
                .enumerate()
                .map(|(i, l)| Line {
                    baseline: self.moved.get(i).map_or(l.baseline as f32, |m| m.baseline),
                    ascent: l.ascent as f32,
                    descent: l.descent as f32,
                })
                .collect()
        }
        /// Boxes of the characters `range` (UTF-16, in the paragraph), one per line.
        fn rects(&self, range: std::ops::Range<usize>) -> Vec<skia_safe::Rect> {
            self.p
                .get_rects_for_range(range, RectHeightStyle::Max, RectWidthStyle::Tight)
                .iter()
                .map(|b| {
                    let y = (b.rect.top + b.rect.bottom) / 2.0;
                    b.rect.with_offset((self.dx(self.line_at(y)), self.dy_at(y)))
                })
                .collect()
        }
        /// Where line `i`'s glyphs go from SkParagraph's place (its `visit` and `paint`).
        fn glyph_offset(&self, i: usize) -> (f32, f32) {
            (self.dx(i), self.moved.get(i).map_or(0.0, |m| m.glyph_dy))
        }
        /// Every line drawn where it goes. Lines that move apart are drawn one band each: the
        /// paragraph clipped between the midpoints of the line's baselines and moved by that
        /// line's offset.
        fn paint(&self, canvas: &Canvas, at: (f32, f32)) {
            let lines = self.lines();
            let first = self.glyph_offset(0);
            if (0..lines.len()).all(|i| self.glyph_offset(i) == first) {
                self.p.paint(canvas, (at.0 + first.0, at.1 + first.1));
                return;
            }
            let mid = |j: usize| (lines[j].baseline + lines[j + 1].baseline) / 2.0;
            for i in 0..lines.len() {
                let top = if i == 0 { -1.0e7 } else { mid(i - 1) };
                let bottom = if i + 1 == lines.len() { 1.0e7 } else { mid(i) };
                canvas.save();
                canvas.translate(at);
                canvas.clip_rect(skia_safe::Rect::new(-1.0e7, top, 1.0e7, bottom), None, false);
                self.p.paint(canvas, self.glyph_offset(i));
                canvas.restore();
            }
        }
    }

    /// One laid-out text paragraph and where it sits in the layer's box.
    pub(crate) struct Laid {
        index: usize,
        /// Its characters in the text (UTF-16 offsets, without the `\n`), and how many characters
        /// the paragraph has before them (the first-line indent's placeholder).
        range: (usize, usize),
        lead: usize,
        pub(crate) para: Para,
        x: f32,
        y: f32,
        marker: Option<Para>,
        underlines: Vec<Underline>,
    }

    /// A text layer laid out in its box.
    pub struct TextLayout {
        /// Content size (auto width: the widest line; trimmed: `vertical_trim`).
        pub width: f32,
        pub height: f32,
        pub(crate) paragraphs: Vec<Laid>,
        /// What vertical trim cuts above the first line (the paragraphs move up by it).
        pub trim_top: f32,
    }

    struct Source<'a> {
        t: &'a TextData,
        /// The base style's inline box, when the line height is set (exact lines).
        strut: Option<Strut>,
        /// UTF-16 start of each paragraph and its end (excluding the `\n`).
        ranges: Vec<(usize, usize)>,
        markers: Vec<Option<String>>,
        step: f64,
        /// Runs and the gaps between them, in order.
        spans: Vec<vangogh_schema::text::Span<'a>>,
        /// Byte offset of each UTF-16 offset (`u32::MAX` inside a surrogate pair), plus the end.
        bytes: Vec<u32>,
    }

    impl<'a> Source<'a> {
        /// Paragraph `i` in at most `lines` lines `w` wide, clamped the browser's way
        /// (`-webkit-line-clamp`, what the code exports write): the lines wrap as usual and the
        /// last one ends with "…", losing characters only when that doesn't fit. SkParagraph's own
        /// ellipsis fills the last line with characters first ("two s…" where the browser shows
        /// "two…"), so it's left for that case only. `true` when the paragraph was cut.
        fn clamp(&self, i: usize, lines: usize, w: f32, paint_for: &PaintFor) -> (Para, Vec<Underline>, bool) {
            let (mut p, underlines) = self.build(i, Some(lines), false, None, "", paint_for);
            p.layout(w);
            if !p.did_exceed_max_lines() {
                return (p, underlines, false);
            }
            let end = p.p.get_line_metrics().get(lines.saturating_sub(1)).map_or(0, |l| l.end_excluding_whitespaces);
            let (mut p, underlines) = self.build(i, Some(lines), true, Some(end), "\u{2026}", paint_for);
            p.layout(w);
            (p, underlines, true)
        }

        fn new(t: &'a TextData) -> Self {
            let starts = paragraph_starts(&t.characters);
            let len = t.len16();
            let ranges =
                starts.iter().enumerate().map(|(i, &s)| (s, starts.get(i + 1).map(|n| n - 1).unwrap_or(len))).collect();
            // Computed once: building each paragraph used to rescan every span and the string
            // (quadratic for long lists; H1 R4).
            let mut bytes = Vec::with_capacity(len + 1);
            for (b, c) in t.characters.char_indices() {
                bytes.push(b as u32);
                if c.len_utf16() == 2 {
                    bytes.push(u32::MAX);
                }
            }
            bytes.push(t.characters.len() as u32);
            // Every line is placed as the browser places it (Auto lines too: SkParagraph would
            // centre the font in 1.2 × the size before rounding, a pixel off Chrome at some sizes).
            let strut = face_metrics(&t.resolve(None)).map(|m| Strut {
                ascent: -m.ascent as f64,
                descent: m.descent as f64,
                line_height: line_height_px(t, t.font_size),
            });
            Source {
                t,
                strut,
                ranges,
                markers: list_markers(t),
                step: t.font_size * LIST_INDENT_EM,
                spans: t.spans(),
                bytes,
            }
        }

        fn byte(&self, i16: usize) -> Option<usize> {
            self.bytes.get(i16).copied().filter(|b| *b != u32::MAX).map(|b| b as usize)
        }

        /// Characters paragraph `i` has before its text: the first-line indent's placeholder.
        fn lead(&self, i: usize) -> usize {
            usize::from(self.markers[i].is_none() && self.t.paragraph_indent > 0.0)
        }

        /// Left offset of paragraph `i`'s content.
        fn left(&self, i: usize) -> f64 {
            if self.markers[i].is_some() { (self.t.paragraph(i).indent as f64 + 1.0) * self.step } else { 0.0 }
        }

        // Glyph clusters refer to the transformed UTF-8 text fed to Skia.
        // Case expansion can change both its length and byte offsets.
        fn styled_text(&self, i: usize) -> impl Iterator<Item = (Option<&'a TextStyle>, String)> + '_ {
            let (start, end) = self.ranges[i];
            let mut prev = None;
            let first = self.spans.partition_point(|sp| sp.end <= start);
            self.spans[first..].iter().take_while(move |sp| sp.start < end).filter_map(move |sp| {
                let raw = self.t.characters.get(self.byte(sp.start.max(start))?..self.byte(sp.end.min(end))?)?;
                let case = sp.style.and_then(|s| s.case).unwrap_or(self.t.case);
                let text = apply_case(raw, case, prev);
                prev = raw.chars().last();
                Some((sp.style, text))
            })
        }

        /// Paragraph `i` as SkParagraph lays it out: at most `max_lines` lines (with its own
        /// `ellipsis`), its text up to `cut` (UTF-16, as SkParagraph counts it: the placeholder
        /// included), then `extra`.
        fn build(
            &self,
            i: usize,
            max_lines: Option<usize>,
            ellipsis: bool,
            cut: Option<usize>,
            extra: &str,
            paint_for: &PaintFor,
        ) -> (Para, Vec<Underline>) {
            let t = self.t;
            let start = self.ranges[i].0;
            let mut b = ParagraphBuilder::new(&paragraph_style(t, max_lines, ellipsis), font_collection());
            // Empty paragraphs take the style typing there would use.
            let base = sk_style(t, t.style_for_insert(start), paint_for);
            b.push_style(&base);
            // UTF-16 position in the paragraph's text, and underlines drawn at a set offset.
            let mut at16 = 0;
            let mut underlines: Vec<Underline> = vec![];
            if self.lead(i) > 0 {
                at16 += 1; // the placeholder's U+FFFC
                b.add_placeholder(&PlaceholderStyle::new(
                    t.paragraph_indent as f32,
                    0.0,
                    PlaceholderAlignment::Baseline,
                    TextBaseline::Alphabetic,
                    0.0,
                ));
            }
            'runs: for (run, text) in self.styled_text(i) {
                let r = t.resolve(run);
                let style = sk_style(t, run, paint_for);
                // An underline at a set offset is drawn by `paint` (CAT.4): SkParagraph can't place one.
                let manual = r.decoration == TextDecoration::Underline && r.decoration_offset.is_some();
                for (piece, locale) in script_runs(&text) {
                    let piece = match cut {
                        Some(c) if at16 >= c => break 'runs,
                        Some(c) => vangogh_schema::text::slice16(piece, 0, c - at16),
                        None => piece,
                    };
                    let families = piece_stack(r.font_family, piece, locale);
                    if locale.is_none() && families == font_stack(r.font_family) && !manual {
                        b.push_style(&style);
                    } else {
                        let mut st = style.clone();
                        if let Some(locale) = locale {
                            st.set_locale(locale);
                        }
                        st.set_font_families(&families);
                        if manual {
                            st.set_decoration_type(SkDecoration::NO_DECORATION);
                        }
                        b.push_style(&st);
                    }
                    b.add_text(piece);
                    b.pop();
                    let len = vangogh_schema::text::len16(piece);
                    if manual {
                        underlines.push(Underline {
                            range: at16..at16 + len,
                            offset: r.decoration_offset.unwrap_or_default() as f32,
                            thickness: r.decoration_thickness.map_or_else(|| default_thickness(&r), |t| t as f32),
                            style: r.decoration_style,
                            color: paint_for(r.fills).map_or(Color::TRANSPARENT, |p| p.color()),
                        });
                    }
                    at16 += len;
                }
            }
            if !extra.is_empty() {
                b.add_text(extra);
            }
            (Para::new(b.build(), self.strut, paragraph_align(t)), underlines)
        }

        fn marker(&self, i: usize, paint_for: &PaintFor) -> Option<Para> {
            let text = self.markers[i].as_ref()?;
            let t = self.t;
            let mut ps = paragraph_style(t, None, false);
            ps.set_text_align(SkAlign::Right);
            let mut b = ParagraphBuilder::new(&ps, font_collection());
            // The first character's style, without its underline or strikethrough: browsers,
            // code exports and the text editor don't draw them on a list marker.
            let mut st = sk_style(t, t.run_at(self.ranges[i].0), paint_for);
            st.set_decoration_type(SkDecoration::NO_DECORATION);
            b.push_style(&st);
            b.add_text(text);
            // Placed like its line (the browser gives the marker the line's box), so their
            // baselines round alike.
            let mut p = Para::new(b.build(), self.strut, SkAlign::Right);
            p.layout((self.left(i) - t.font_size * LIST_GAP_EM).max(1.0) as f32);
            Some(p)
        }
    }

    const UNBOUNDED: f32 = 1.0e6;

    /// Lay out `t` in a box `box_w` × `box_h` (the layer's size; ignored as it applies: auto-width
    /// text takes its natural width, auto-height text its natural height).
    pub fn layout(t: &TextData, box_w: f32, box_h: f32, paint_for: &PaintFor) -> TextLayout {
        let src = Source::new(t);
        let n = src.ranges.len();
        let auto_w = t.resize == TextResize::AutoWidth;
        // Auto width: measure every paragraph unbounded; the widest sets the box (its exact
        // advance up to Chrome's layout unit: rounding to whole pixels would widen hugging rows).
        let width = if auto_w {
            let widest = (0..n)
                .map(|i| {
                    let (mut p, _) = src.build(i, None, false, None, "", paint_for);
                    p.layout(UNBOUNDED);
                    p.max_intrinsic_width() as f64 + src.left(i)
                })
                .fold(0.0f64, f64::max);
            ((widest / LAYOUT_UNIT).ceil() * LAYOUT_UNIT) as f32
        } else {
            box_w
        };
        let height_limit = (t.truncate && t.resize == TextResize::Fixed).then_some(box_h);
        let mut lines_left = if t.truncate { t.max_lines.map(|m| m as usize) } else { None };
        let mut out: Vec<Laid> = vec![];
        let mut y = 0.0f32;
        for i in 0..n {
            if lines_left == Some(0) {
                ellipsize_last(&src, &mut out, paint_for);
                break;
            }
            let x = src.left(i) as f32;
            let w = (width - x).max(1.0);
            let (para, underlines, cut) = match lines_left {
                Some(lines) => src.clamp(i, lines, w, paint_for),
                None => {
                    let (mut p, underlines) = src.build(i, None, false, None, "", paint_for);
                    p.layout(w);
                    (p, underlines, false)
                }
            };
            if let Some(limit) = height_limit {
                // How many of this paragraph's lines fit in the box?
                let metrics = para.lines();
                let fit = metrics.iter().take_while(|m| y + m.baseline + m.descent <= limit + 0.5).count();
                if fit == 0 && i > 0 {
                    ellipsize_last(&src, &mut out, paint_for);
                    break;
                }
                if fit < metrics.len() {
                    let (p, underlines, _) = src.clamp(i, fit.max(1), w, paint_for);
                    let marker = src.marker(i, paint_for);
                    out.push(Laid {
                        index: i,
                        range: src.ranges[i],
                        lead: src.lead(i),
                        para: p,
                        x,
                        y,
                        marker,
                        underlines,
                    });
                    y += out.last().unwrap().para.height();
                    break;
                }
            }
            if let Some(left) = &mut lines_left {
                *left = left.saturating_sub(para.line_number());
            }
            let marker = src.marker(i, paint_for);
            let h = para.height();
            out.push(Laid { index: i, range: src.ranges[i], lead: src.lead(i), para, x, y, marker, underlines });
            y += h;
            if i + 1 < n {
                y += t.paragraph_spacing as f32;
            }
            if cut {
                break;
            }
        }
        let trim_top = if t.vertical_trim == VerticalTrim::CapHeight { trim(t, &out, &mut y) } else { 0.0 };
        TextLayout { width, height: y, paragraphs: out, trim_top }
    }

    /// Vertical trim to cap height (P3.6d): the height from the first line's cap height to the last
    /// line's baseline; returns what's cut above the first line.
    fn trim(t: &TextData, out: &[Laid], height: &mut f32) -> f32 {
        let (Some(first), Some(last)) = (out.first(), out.last()) else { return 0.0 };
        let Some(first_line) = first.para.lines().into_iter().next() else { return 0.0 };
        let Some(last_line) = last.para.lines().into_iter().last() else { return 0.0 };
        let r = t.resolve(t.run_at(0));
        let cap = face_metrics(&r).map_or(0.0, |m| m.cap_height).max(0.0) as f64;
        let top = (first.y as f64 + first_line.baseline as f64 - cap).max(0.0);
        let bottom = last.y as f64 + last_line.baseline as f64;
        *height = (bottom - top).max(0.0) as f32;
        top as f32
    }

    /// The next paragraph doesn't fit at all: end the last shown one with an ellipsis.
    fn ellipsize_last(src: &Source, out: &mut [Laid], paint_for: &PaintFor) {
        let Some(last) = out.last_mut() else { return };
        let i = last.index;
        let lines = last.para.line_number().max(1);
        let w = last.para.max_width();
        let (mut p, underlines) = src.build(i, Some(lines), true, None, "\u{2026}", paint_for);
        p.layout(w);
        last.para = p;
        last.underlines = underlines;
    }

    impl TextLayout {
        /// Where the paragraphs sit vertically in a box `box_h` tall (fixed-size text aligns in it;
        /// vertical trim moves them up).
        fn offset_y(&self, t: &TextData, box_h: f32) -> f32 {
            let dy = if t.resize == TextResize::Fixed {
                match t.align_v {
                    TextAlignV::Top => 0.0,
                    TextAlignV::Middle => (box_h - self.height) / 2.0,
                    TextAlignV::Bottom => box_h - self.height,
                }
            } else {
                0.0
            };
            dy - self.trim_top
        }

        /// Draw in the layer's local box (`box_h` for vertical alignment of fixed-size text).
        pub fn paint(&self, canvas: &Canvas, t: &TextData, box_h: f32) {
            let dy = self.offset_y(t, box_h);
            for l in &self.paragraphs {
                l.para.paint(canvas, (l.x, l.y + dy));
                for u in &l.underlines {
                    draw_underline(canvas, &l.para, (l.x, l.y + dy), u);
                }
                if let Some(m) = &l.marker {
                    // Baselines line up with the content's first line.
                    m.paint(canvas, (0.0, l.para.marker_y(m, l.y + dy)));
                }
            }
        }
    }

    impl TextLayout {
        /// How many lines it shows, over all its paragraphs (what truncated text is cut to).
        pub fn line_count(&self) -> usize {
            self.paragraphs.iter().map(|l| l.para.line_number()).sum()
        }

        /// Boxes of the characters `start..end` (UTF-16 offsets in the text) as drawn in a box
        /// `box_h` tall, one per line they're on (Find & replace highlights them).
        pub fn range_rects(&self, t: &TextData, box_h: f32, start: usize, end: usize) -> Vec<skia_safe::Rect> {
            let dy = self.offset_y(t, box_h);
            let mut out = vec![];
            for l in &self.paragraphs {
                let (s, e) = (start.max(l.range.0), end.min(l.range.1));
                if s >= e {
                    continue;
                }
                let r = s - l.range.0 + l.lead..e - l.range.0 + l.lead;
                out.extend(l.para.rects(r).into_iter().map(|b| b.with_offset((l.x, l.y + dy))));
            }
            out
        }

        /// The first line's baseline as drawn in a box `box_h` tall, from its top.
        pub fn first_baseline(&self, t: &TextData, box_h: f32) -> Option<f32> {
            let l = self.paragraphs.first()?;
            Some(l.y + self.offset_y(t, box_h) + l.para.alphabetic_baseline())
        }
    }

    impl Para {
        fn marker_y(&self, marker: &Para, y: f32) -> f32 {
            y + self.alphabetic_baseline() - marker.alphabetic_baseline()
        }
    }

    mod ink;

    /// The box a text layer needs: auto width → (natural width, height); auto height → (`width`,
    /// height); fixed → its own size is kept by the caller.
    pub fn measure(t: &TextData, width: f64) -> (f64, f64) {
        let black = |_: Option<&[SchemaPaint]>| {
            let mut p = Paint::default();
            p.set_color(Color::BLACK);
            Some(p)
        };
        let l = layout(t, width as f32, f32::MAX, &black);
        let w = if t.resize == TextResize::AutoWidth { l.width as f64 } else { width };
        (w.max(1.0), (l.height as f64).max(1.0))
    }

    /// How many lines a text layer `width × height` shows, truncation included: what code
    /// exports clamp it to (CSS `line-clamp`, `lineLimit`, `maxLines`).
    pub fn lines(t: &TextData, width: f64, height: f64) -> usize {
        let black = |_: Option<&[SchemaPaint]>| {
            let mut p = Paint::default();
            p.set_color(Color::BLACK);
            Some(p)
        };
        layout(t, width as f32, height as f32, &black).line_count()
    }

    /// [`measure`] plus the first and last baselines (from the box top), for auto layout's
    /// baseline alignment. `width = None` lays the text out at its natural width (auto width);
    /// `Some(w)` wraps it at `w` (auto height).
    pub fn metrics(t: &TextData, width: Option<f64>) -> (f64, f64, Option<f64>, Option<f64>) {
        let black = |_: Option<&[SchemaPaint]>| {
            let mut p = Paint::default();
            p.set_color(Color::BLACK);
            Some(p)
        };
        let mut wrapped;
        let t = match width {
            Some(_) if t.resize == TextResize::AutoWidth => {
                wrapped = t.clone();
                wrapped.resize = TextResize::AutoHeight;
                &wrapped
            }
            None if t.resize != TextResize::AutoWidth => {
                wrapped = t.clone();
                wrapped.resize = TextResize::AutoWidth;
                &wrapped
            }
            _ => t,
        };
        let w = width.unwrap_or(0.0);
        let l = layout(t, w as f32, f32::MAX, &black);
        let first = l.paragraphs.first().map(|p| (p.y + p.para.alphabetic_baseline() - l.trim_top) as f64);
        let last = l.paragraphs.last().and_then(|p| {
            let m = p.para.lines();
            m.last().map(|m| (p.y + m.baseline - l.trim_top) as f64)
        });
        let w = if t.resize == TextResize::AutoWidth { l.width as f64 } else { w };
        (w.max(1.0), (l.height as f64).max(1.0), first, last)
    }

    pub use ink::{GlyphRange, GlyphRun, TextInk};

    pub(crate) fn sample(t: &TextData) -> crate::fonts::Coverage {
        layout(t, f32::MAX, f32::MAX, &|_| Some(Paint::default())).inspect(t, f32::MAX, None, None).coverage
    }

    #[cfg(test)]
    mod markers {
        use super::*;
        use vangogh_schema::{ListKind, TextLength};

        #[test]
        fn a_marker_sits_on_its_lines_baseline() {
            // As the browser places it (the marker's box placed like the line's), Auto or set.
            let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
            for size in [14.0, 26.0, 30.0] {
                for line_height in [None, Some(TextLength::Px(size * 1.5))] {
                    let mut d = TextData {
                        characters: "first item".into(),
                        font_size: size,
                        line_height,
                        ..TextData::default()
                    };
                    d.set_paragraphs(0, 0, |p| p.list = Some(ListKind::Bullet)).unwrap();
                    let l = layout(&d, 300.0, 0.0, &black);
                    let p = &l.paragraphs[0];
                    let m = p.marker.as_ref().unwrap();
                    assert_eq!(m.alphabetic_baseline(), p.para.alphabetic_baseline(), "{size} px, {line_height:?}");
                }
            }
        }

        #[test]
        fn a_marker_keeps_no_underline_or_strikethrough() {
            // As browsers, code exports and the text editor draw it: the first character's look
            // without its lines.
            let black = |_: Option<&[vangogh_schema::Paint]>| {
                let mut p = skia_safe::Paint::default();
                p.set_color(Color::BLACK);
                Some(p)
            };
            for decoration in [vangogh_schema::TextDecoration::Underline, vangogh_schema::TextDecoration::Strikethrough]
            {
                let mut d = TextData {
                    characters: "item text here".into(),
                    font_size: 20.0,
                    decoration,
                    ..TextData::default()
                };
                d.set_paragraphs(0, 0, |p| p.list = Some(ListKind::Ordered)).unwrap();
                let l = layout(&d, 300.0, 60.0, &black);
                let mut surface = skia_safe::surfaces::raster_n32_premul((300, 60)).unwrap();
                surface.canvas().clear(Color::WHITE);
                l.paint(surface.canvas(), &d, 60.0);
                let image = surface.image_snapshot();
                let info = image.image_info();
                let mut px = vec![0u8; 300 * 60 * 4];
                assert!(image.read_pixels(info, &mut px, 300 * 4, (0, 0), skia_safe::image::CachingHint::Allow));
                // The marker's column ("1." is about 10 px wide): a row of dark pixels there is a line.
                let left = (d.font_size * LIST_INDENT_EM - d.font_size * LIST_GAP_EM) as usize;
                let dark = |x: usize, y: usize| px[(y * 300 + x) * 4 + 1] < 128;
                let lined = (0..60).any(|y| (0..left).filter(|&x| dark(x, y)).count() > 6);
                assert!(!lined, "{decoration:?} on the marker");
                // The item's own text keeps its line.
                let text = (0..60).any(|y| (left + 20..left + 60).filter(|&x| dark(x, y)).count() > 36);
                assert!(text, "{decoration:?} on the item");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::{ListKind, ParagraphStyle, TextAlign, TextLength, TextResize};

    #[test]
    fn text_is_cut_where_its_script_changes() {
        assert_eq!(script_runs("Hello world"), vec![("Hello world", None)]);
        // Spaces and punctuation stay with the script around them.
        assert_eq!(script_runs("Hi مرحبا, ok"), vec![("Hi ", None), ("مرحبا, ok", Some("ar"))]);
        assert_eq!(script_runs("שלום 你好"), vec![("שלום ", Some("he")), ("你好", Some("zh"))]);
        // A family emoji (joiners) and a skin tone stay one piece.
        assert_eq!(
            script_runs("a👨\u{200D}👩\u{200D}👧👍🏽"),
            vec![("a", None), ("👨\u{200D}👩\u{200D}👧👍🏽", Some("und-Zsye"))]
        );
        assert_eq!(script_runs(""), vec![("", None)]);
        assert_eq!(crate::fonts::script_locale('ক'), Some("bn"));
        assert_eq!(crate::fonts::script_locale('é'), None);
    }

    fn t(s: &str) -> TextData {
        TextData { characters: s.into(), ..TextData::default() }
    }

    #[test]
    fn measures_geist_like_the_browser() {
        // Geist 16 px "Hello": ~37.6 px in Chrome; line box round(1.2 × 16) = 19 px (like Figma).
        let (w, h) = measure(&t("Hello"), 0.0);
        assert!((36.0..=40.0).contains(&w), "{w}");
        assert_eq!(h, 19.0);
        // Two lines (and an empty last paragraph is a line too).
        assert_eq!(measure(&t("a\nb"), 0.0).1, 38.0);
        assert_eq!(measure(&t("a\n"), 0.0).1, 38.0);
        // Bold runs are wider.
        let mut b = t("Hello");
        b.set_range_style(0, 5, &TextStyle { font_weight: Some(800), ..Default::default() }).unwrap();
        assert!(measure(&b, 0.0).0 > w);
        // Px line height.
        let mut lh = t("a\nb\nc");
        lh.line_height = Some(TextLength::Px(30.0));
        assert_eq!(measure(&lh, 0.0).1, 90.0);
    }

    #[test]
    fn percent_lengths_follow_each_runs_size() {
        // 150% of 16 px = 24 px lines.
        let mut d = t("a\nb");
        d.line_height = Some(TextLength::Percent(150.0));
        assert_eq!(measure(&d, 0.0).1, 48.0);
        // A 32 px run gets a 48 px line (a px line height would stay 24).
        d.set_range_style(0, 1, &TextStyle { font_size: Some(32.0), ..Default::default() }).unwrap();
        assert_eq!(measure(&d, 0.0).1, 48.0 + 24.0);
        // With px the 32 px run's box stays 24 px (it only shifts against the strut's, as in CSS).
        let mut px = d.clone();
        px.line_height = Some(TextLength::Px(24.0));
        assert!(measure(&px, 0.0).1 < 72.0 - 12.0, "{}", measure(&px, 0.0).1);
        // Letter spacing in % is em/100 of the font size: 10% of 16 px = 1.6 px per character.
        let plain = measure(&t("Hello"), 0.0).0;
        let mut ls = t("Hello");
        ls.letter_spacing = TextLength::Percent(10.0);
        let mut ls_px = t("Hello");
        ls_px.letter_spacing = TextLength::Px(1.6);
        let (w, w_px) = (measure(&ls, 0.0).0, measure(&ls_px, 0.0).0);
        assert!((w - w_px).abs() < 0.01 && w > plain + 7.0, "{plain} → {w} (px: {w_px})");
    }

    #[test]
    fn wraps_auto_height_text_and_spaces_paragraphs() {
        let mut d = t("The quick brown fox jumps over the lazy dog");
        d.resize = TextResize::AutoHeight;
        let (w, h) = measure(&d, 80.0);
        assert_eq!(w, 80.0);
        assert!(h >= 19.0 * 4.0 && h % 19.0 == 0.0, "{h}");
        let mut p = t("one\ntwo");
        p.paragraph_spacing = 10.0;
        assert_eq!(measure(&p, 0.0).1, 48.0);
    }

    #[test]
    fn lists_indent_and_number() {
        let mut d = t("a\nb\nc\nd\ne");
        d.set_paragraphs(0, 9, |p| p.list = Some(ListKind::Ordered)).unwrap();
        d.set_paragraphs(2, 5, |p| p.indent = 1).unwrap();
        let m: Vec<_> = list_markers(&d).into_iter().map(|m| m.unwrap_or_default()).collect();
        assert_eq!(m, ["1.", "a.", "b.", "2.", "3."]);
        d.paragraphs[2] = ParagraphStyle::default();
        let m: Vec<_> = list_markers(&d).into_iter().map(|m| m.unwrap_or_default()).collect();
        assert_eq!(m, ["1.", "a.", "", "1.", "2."], "a plain paragraph restarts numbering");
        let plain = measure(&t("a"), 0.0).0;
        let mut bullet = t("a");
        bullet.set_paragraphs(0, 0, |p| p.list = Some(ListKind::Bullet)).unwrap();
        let w = measure(&bullet, 0.0).0;
        assert!((w - plain - 24.0).abs() <= 1.0, "content indented 1.5em: {plain} → {w}");
    }

    #[test]
    fn letter_spaced_lines_start_at_the_edge_like_the_browser() {
        let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
        let left = |d: &TextData, w: f32| -> Vec<f32> {
            layout(d, w, 0.0, &black).range_rects(d, 0.0, 0, d.len16()).iter().map(|r| r.left).collect()
        };
        let mut d = t("Wide letters and tall lines here");
        d.resize = TextResize::AutoHeight;
        let plain = left(&d, 100.0);
        // SkParagraph alone starts each line half the spacing in (1.6 px / 2).
        d.letter_spacing = TextLength::Percent(10.0);
        let spaced = left(&d, 100.0);
        assert!(spaced.len() > 1, "{spaced:?}");
        for (i, (a, b)) in plain.iter().zip(&spaced).enumerate() {
            assert!((a - b).abs() < 0.01, "line {i}: {a} without spacing, {b} with");
        }
        // A centered line with room left over sits by its width (the spacing after each letter
        // included), as SkParagraph places it.
        let mut c = t("Hi");
        c.letter_spacing = TextLength::Percent(10.0);
        let w = measure(&c, 0.0).0 as f32;
        c.align = TextAlign::Center;
        c.resize = TextResize::Fixed;
        assert!((left(&c, 100.0)[0] - (100.0 - w) / 2.0).abs() < 0.01);
    }

    #[test]
    fn truncation_keeps_whole_words_then_the_ellipsis_like_the_browser() {
        let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
        let right = |d: &TextData, h: f32| {
            let l = layout(d, 80.0, h, &black);
            l.range_rects(d, h, 0, d.len16()).iter().map(|r| r.right).fold(0.0f32, f32::max)
        };
        let whole = measure(&t("aaa\u{2026}"), 0.0).0 as f32;
        // The second word fits a line of its own, not after the first.
        let word = "bbbbbbb";
        let (alone, after) = (measure(&t(word), 0.0).0, measure(&t(&format!("aaa {word}")), 0.0).0);
        assert!(alone < 80.0 && after > 80.0, "{alone} {after}");
        // `-webkit-line-clamp`: "aaa…", where SkParagraph alone fills the line ("aaa bbbb…").
        let mut d = t(&format!("aaa {word} ccc"));
        d.resize = TextResize::AutoHeight;
        d.truncate = true;
        d.max_lines = Some(1);
        assert!((right(&d, 0.0) - whole).abs() < 0.5, "{} vs {whole}", right(&d, 0.0));
        // A box one line tall (19 px lines) clamps the same way.
        d.max_lines = None;
        d.resize = TextResize::Fixed;
        assert!((right(&d, 25.0) - whole).abs() < 0.5, "{} vs {whole}", right(&d, 25.0));
    }

    #[test]
    fn truncates_by_max_lines_and_box_height() {
        let mut d = t("one two three four five six seven eight nine ten");
        d.resize = TextResize::AutoHeight;
        d.truncate = true;
        d.max_lines = Some(2);
        assert_eq!(measure(&d, 60.0).1, 38.0);
        // Fixed box: as many lines as fit.
        d.max_lines = None;
        d.resize = TextResize::Fixed;
        let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
        let l = layout(&d, 60.0, 45.0, &black);
        assert_eq!(l.height, 38.0);
        // Paragraph boundaries count too.
        let mut p = t("one\ntwo\nthree");
        p.truncate = true;
        p.max_lines = Some(2);
        assert_eq!(measure(&p, 0.0).1, 38.0);
    }

    #[test]
    fn set_line_heights_are_laid_out_exactly() {
        let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
        // 30.6 px lines stay 30.6 px apart (SkParagraph alone makes them 31 px).
        let mut d = t("one two three four five six seven eight nine ten eleven twelve");
        d.resize = TextResize::AutoHeight;
        d.line_height = Some(TextLength::Px(30.6));
        let l = layout(&d, 60.0, 0.0, &black);
        let tops: Vec<f32> = l.range_rects(&d, 0.0, 0, d.len16()).iter().map(|r| r.top).collect();
        assert!(tops.len() >= 5, "{tops:?}");
        // In Chrome's layout unit, like the browser: 30.6 px → 1958/64 = 30.59375 px.
        let unit_lh = (30.6f32 * 64.0).round() / 64.0;
        for (i, top) in tops.iter().enumerate() {
            assert!((top - i as f32 * unit_lh).abs() < 0.01, "line {i} at {top}: {tops:?}");
        }
        let (_, h) = measure(&d, 60.0);
        assert_eq!(h, tops.len() as f64 * unit_lh as f64);
        // Paragraphs too, and a percentage of each run's size: 150% of 15 px = 22.5 px.
        let mut p = t("a\nb\nc");
        p.font_size = 15.0;
        p.line_height = Some(TextLength::Percent(150.0));
        assert_eq!(measure(&p, 0.0).1, 67.5);
        // The baseline is where it is at 1:1 (the line box only stops being rounded).
        let mut whole = t("Hello");
        whole.line_height = Some(TextLength::Px(30.0));
        let mut auto_units = whole.clone();
        auto_units.line_height = None;
        // Only the lines move: glyphs are shaped at their size either way (same advances).
        assert_eq!(measure(&whole, 0.0).0, measure(&auto_units, 0.0).0);
        let base = |t: &TextData| layout(t, 0.0, 0.0, &black).first_baseline(t, 0.0).unwrap();
        // The browser's baseline: the font's rounded ascent plus half the leading floored (Geist
        // 16: ascent 15.04, descent 3.68 → 15 + floor((30 - 15 - 4) / 2) = 20).
        let m = rich::face_metrics(&whole.resolve(None)).unwrap();
        let (a, d): (f32, f32) = ((-m.ascent).round(), m.descent.round());
        assert_eq!(base(&whole), a + ((30.0 - a - d) / 2.0).floor(), "{a} {d}");
    }

    #[test]
    fn auto_lines_sit_where_the_browser_puts_them() {
        // Auto is a line box of round(1.2 × size) (D14), placed like any set line height: the
        // rounded ascent plus half the leading, floored. Centred in the unrounded 1.2 × size first,
        // the baseline fell 1 px below Chrome's at, e.g., Geist 26, 30 and 32.
        let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
        for size in 10..=48 {
            let mut auto = t("Hello");
            auto.font_size = f64::from(size);
            let line = (f64::from(size) * 1.2).round();
            let mut set = auto.clone();
            set.line_height = Some(TextLength::Px(line));
            let base = |t: &TextData| layout(t, 0.0, 0.0, &black).first_baseline(t, 0.0).unwrap();
            let m = rich::face_metrics(&auto.resolve(None)).unwrap();
            let (a, d): (f32, f32) = ((-m.ascent).round(), m.descent.round());
            assert_eq!(base(&auto), a + ((line as f32 - a - d) / 2.0).floor(), "{size} px");
            assert_eq!(base(&auto), base(&set), "{size} px");
            assert_eq!(measure(&auto, 0.0).1, line, "{size} px");
        }
    }

    #[test]
    fn auto_width_is_the_exact_advance() {
        let black = |_: Option<&[vangogh_schema::Paint]>| Some(skia_safe::Paint::default());
        let mut hairs = 0;
        for s in [
            "Hello",
            "Ship faster with vanGogh",
            "i",
            "About",
            "Projects",
            "Current focus",
            "Writing",
            "Contact",
            "Notes",
        ] {
            let (w, _) = measure(&t(s), 0.0);
            // Chrome's layout unit, not a whole pixel.
            assert_eq!((w * 64.0).fract(), 0.0, "{s}: {w}");
            let mut wrapped = t(s);
            wrapped.resize = TextResize::AutoHeight;
            let exact = layout(&wrapped, 1.0e6, 0.0, &black).range_rects(&wrapped, 0.0, 0, s.len())[0].right as f64;
            assert!(w >= exact && w - exact < 1.0 / 64.0, "{s}: {w} vs {exact}");
            // Wrapping at its own width keeps one line (hugging text doesn't wrap).
            assert_eq!(measure(&wrapped, w).1, 19.0, "{s}");
            // A box a hair narrower (another engine's width: SkParagraph lets a line overflow by
            // what's under its box's next 1/100 px) keeps one line, with or without a set line
            // height.
            let hair = (exact * 100.0).floor() / 100.0 + 0.0005;
            if exact - hair > 0.001 {
                hairs += 1;
                assert_eq!(measure(&wrapped, hair).1, 19.0, "{s} at {hair}");
                wrapped.line_height = Some(TextLength::Px(24.0));
                assert_eq!(measure(&wrapped, hair).1, 24.0, "{s} at {hair}");
            }
        }
        assert!(hairs >= 2, "{hairs} boxes a hair narrower");
        assert!(measure(&t("Hello"), 0.0).0.fract() != 0.0);
    }

    #[test]
    fn letter_case() {
        assert_eq!(apply_case("hello wORLD it's", TextCase::Title, None), "Hello WORLD It's");
        assert_eq!(apply_case("llo", TextCase::Title, Some('e')), "llo");
        assert_eq!(apply_case("straße", TextCase::Upper, None), "STRASSE");
    }
}
