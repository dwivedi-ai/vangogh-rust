//! Inspect SkParagraph's painted blobs. Its paragraph cache can restore shaped
//! runs without their unresolved codepoints. A style or a run alone is also
//! insufficient evidence that any of its characters appeared in a crop.

use super::{Para, SchemaPaint, Source, TextData, TextLayout, TextStyle};
use crate::fonts::{Coverage, Face};
use skia_safe::{Contains, Matrix, Path, PathOp, Rect};
use std::collections::HashMap;

/// Positions in the shaped UTF-8 source. List markers have their own
/// paragraph. Sorting by logical position also works for right-to-left text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GlyphRange {
    pub paragraph: usize,
    pub marker: bool,
    pub first: u32,
    pub last: u32,
}

/// One continuous part of a painted text blob. A crop retains its gaps
/// so a later image can distinguish a whole label from a few letters.
#[derive(Debug, PartialEq, Eq)]
pub struct GlyphRun {
    pub range: GlyphRange,
    /// The requested name and any fallback stack used to shape this text.
    /// Empty for glyphs outside the crop.
    pub families: Vec<String>,
    /// Some ink is visible, but this image cannot attest to the whole glyph.
    pub partial: bool,
}

/// Local bounds of emitted glyphs and the faces that supplied them.
/// Empty lines, trailing spaces and the hidden suffix of a truncated
/// paragraph have no ink. Decorations and shadows are not glyphs.
#[derive(Default)]
pub struct TextInk {
    /// First horizontal line baseline in the local text box.
    pub first_baseline: Option<f32>,
    pub bounds: Option<vangogh_geometry::Rect>,
    pub coverage: Coverage,
    /// Only populated when inspecting a crop.
    pub runs: Vec<GlyphRun>,
}

impl TextInk {
    pub fn families(&self) -> Vec<String> {
        let mut families: Vec<_> = self.coverage.drawn.iter().map(|f| f.family.clone()).collect();
        families.sort_unstable();
        families.dedup();
        families
    }
}

impl TextLayout {
    pub(crate) fn inspect(
        &mut self,
        t: &TextData,
        h: f32,
        fills: Option<&[SchemaPaint]>,
        clip: Option<(Rect, Matrix)>,
    ) -> TextInk {
        let dy = self.offset_y(t, h);
        let mut visit = Inspector {
            text: t,
            source: None,
            fills,
            inspect_styles: !t.runs.is_empty() || (clip.is_some() && !t.characters.is_ascii()),
            clip,
            rects: Vec::new(),
            bounds: Rect::new_empty(),
            report: TextInk::default(),
        };
        for l in &mut self.paragraphs {
            visit.paragraph(&mut l.para, l.index, false, (l.x, l.y + dy));
            if let Some(marker) = &mut l.marker {
                let y = l.para.marker_y(marker, l.y + dy);
                visit.paragraph(marker, l.index, true, (0.0, y));
            }
        }
        let b = visit.bounds;
        let mut report = visit.report;
        if !b.is_empty() {
            report.first_baseline = self.first_baseline(t, h);
            report.bounds =
                Some(vangogh_geometry::Rect::new(b.left.into(), b.top.into(), b.width().into(), b.height().into()));
        }
        report.coverage.missing.sort_unstable();
        report.coverage.missing.dedup();
        report
    }
}

struct Inspector<'a> {
    text: &'a TextData,
    source: Option<Source<'a>>,
    /// A font sample has no layer paint or bounds.
    fills: Option<&'a [SchemaPaint]>,
    /// Only snapshots restrict glyphs to the current view.
    clip: Option<(Rect, Matrix)>,
    inspect_styles: bool,
    rects: Vec<Rect>,
    bounds: Rect,
    report: TextInk,
}

/// Work in device coordinates. Skia expands local clip bounds for
/// antialiasing. A crop wholly inside a letter's counter can still
/// intersect its tight bounds, so test the outline at cut edges only.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Outside,
    Partial,
    Whole,
}

fn clipped_ink(clip: &Rect, matrix: &Matrix, bounds: Rect, outline: impl FnOnce() -> Option<Path>) -> Ink {
    let (rect, aligned) = matrix.map_rect(bounds);
    if !clip.intersects(rect) {
        return Ink::Outside;
    }
    if clip.contains(rect) {
        return Ink::Whole;
    }
    // Cutting a single side of an axis-aligned tight box always
    // leaves the opposite extremum of the glyph inside the image.
    let cuts = [clip.left > rect.left, clip.right < rect.right, clip.top > rect.top, clip.bottom < rect.bottom];
    if aligned && cuts.into_iter().filter(|cut| *cut).count() == 1 {
        return Ink::Partial;
    }
    if let Some(path) = outline()
        && let Some(visible) = path.with_transform(matrix).op(&Path::rect(clip, None), PathOp::Intersect)
        && visible.is_empty()
    {
        return Ink::Outside;
    }
    Ink::Partial
}

/// A single request in the same transformed paragraph that Skia paints.
/// Only snapshot inspection needs to resolve the script stack.
struct Request<'a> {
    end: usize,
    style: Option<&'a TextStyle>,
    family: Option<&'a str>,
    stack: Vec<String>,
}

impl Request<'_> {
    fn dependencies(&self, text: &TextData, font: &skia_safe::Font) -> Vec<String> {
        let Some(family) = self.family else { return vec![] };
        let mut names = vec![family.to_owned()];
        let Some(base) = self.stack.iter().position(|s| s == super::FALLBACK_FAMILY) else { return names };
        let extra = &self.stack[base + 1..];
        if !extra.is_empty() {
            // Query the same cached stack and variations as shaping. A face's
            // embedded name can differ from its registered name. Count from
            // the end because Skia omits missing families from the result.
            let actual = font.typeface().unique_id();
            let later = super::resolve_stack(&text.resolve(self.style), &self.stack)
                .iter()
                .rev()
                .position(|face| face.unique_id() == actual)
                .unwrap_or(0);
            names.extend_from_slice(&extra[..extra.len().saturating_sub(later)]);
        }
        names
    }
}

impl<'a> Inspector<'a> {
    fn requests(&mut self, i: usize, marker: bool) -> Vec<Request<'a>> {
        let Some(fills) = self.fills else { return vec![] };
        let t = self.text;
        if !self.inspect_styles {
            return vec![];
        }
        let family = |run: Option<&'a TextStyle>| {
            let paints = run.and_then(|s| s.fills.as_deref()).unwrap_or(fills);
            paints
                .iter()
                .any(SchemaPaint::is_drawn)
                .then(|| run.and_then(|s| s.font_family.as_deref()).unwrap_or(&t.font_family))
        };
        let source = self.source.get_or_insert_with(|| Source::new(t));
        if marker {
            let style = t.run_at(source.ranges[i].0);
            return vec![Request { end: usize::MAX, family: family(style), style, stack: vec![] }];
        }
        let mut end = source.lead(i) * '\u{fffc}'.len_utf8();
        let mut requests = vec![];
        for (style, value) in source.styled_text(i) {
            let family = family(style);
            if self.clip.is_some()
                && !value.is_ascii()
                && let Some(name) = family
            {
                for (piece, locale) in super::script_runs(&value) {
                    end += piece.len();
                    requests.push(Request { end, style, family, stack: super::piece_stack(name, piece, locale) });
                }
            } else {
                end += value.len();
                requests.push(Request { end, style, family, stack: vec![] });
            }
        }
        requests
    }

    fn paragraph(&mut self, para: &mut Para, i: usize, marker: bool, (x, y): (f32, f32)) {
        let t = self.text;
        let styles = self.requests(i, marker);
        let base = Request {
            end: usize::MAX,
            style: None,
            stack: vec![],
            family: self.fills.is_none_or(|f| f.iter().any(SchemaPaint::is_drawn)).then_some(t.font_family.as_str()),
        };
        if styles.is_empty() && base.family.is_none() {
            return;
        }
        let first_run = self.report.runs.len();
        let mut missing = Vec::new();
        let mut font = None;
        let mut outlines = HashMap::new();
        let offsets: Vec<_> = (0..para.p.line_number()).map(|i| para.glyph_offset(i)).collect();
        para.p.visit(|line, info| {
            let Some(info) = info else { return };
            let origin = info.origin();
            let (dx, offset) = offsets.get(line).copied().unwrap_or_default();
            if self.fills.is_some() {
                if font.as_ref() != Some(info.font()) {
                    font = Some(info.font().clone());
                    outlines.clear();
                }
                self.rects.resize(info.count(), Rect::new_empty());
                info.font().get_bounds(info.glyphs(), &mut self.rects, None);
            }
            let mut drawn = false;
            let mut previous = None;
            for (k, (&glyph, &start)) in info.glyphs().iter().zip(info.utf8_starts()).enumerate() {
                let byte = start as usize;
                let style = styles.partition_point(|s| s.end <= byte);
                let request = styles.get(style).unwrap_or(&base);
                if request.family.is_none() {
                    continue;
                }
                if self.fills.is_some() {
                    let mut r = self.rects[k];
                    if r.is_empty() && glyph != 0 {
                        continue;
                    }
                    // Strike rectangles include device-pixel rounding. Measure each
                    // distinct outline once and retain the strike for bitmap glyphs.
                    r = *outlines
                        .entry(glyph)
                        .or_insert_with(|| info.font().get_path(glyph).map_or(r, |path| path.compute_tight_bounds()));
                    let p = info.positions()[k];
                    let at = (x + origin.x + p.x + dx, y + origin.y + p.y + offset);
                    let r = r.with_offset(at);
                    if let Some((clip, transform)) = &self.clip {
                        let ink =
                            clipped_ink(clip, transform, r, || info.font().get_path(glyph).map(|p| p.with_offset(at)));
                        let shown = ink != Ink::Outside;
                        let key = shown.then_some((style, ink));
                        if previous == Some(key) {
                            let range = &mut self.report.runs.last_mut().unwrap().range;
                            range.first = range.first.min(start);
                            range.last = range.last.max(start);
                        } else {
                            let families = if shown { request.dependencies(t, info.font()) } else { vec![] };
                            self.report.runs.push(GlyphRun {
                                range: GlyphRange { paragraph: i, marker, first: start, last: start },
                                families,
                                partial: ink == Ink::Partial,
                            });
                            previous = Some(key);
                        }
                        if !shown {
                            continue;
                        }
                    }
                    self.bounds.join(r);
                }
                drawn = true;
                if glyph == 0 {
                    missing.push(byte);
                }
            }
            if drawn {
                let face = Face::drawn(info.font());
                if !self.report.coverage.drawn.contains(&face) {
                    self.report.coverage.drawn.push(face);
                }
            }
        });
        let runs = &mut self.report.runs[first_run..];
        if !runs.is_empty() {
            // A cluster start is not its extent. A single ligature can
            // become several glyphs with another font. Use the next logical
            // boundary, including for RTL text and the last visible cluster.
            runs.sort_unstable_by_key(|r| r.range);
            let line = para.p.line_number().saturating_sub(1);
            let mut end = para.p.get_actual_text_range(line, false).end as u32;
            for run in runs.iter_mut().rev() {
                run.range.last = run.range.last.max(end.saturating_sub(1));
                end = run.range.first;
            }
        }
        if missing.is_empty() {
            return;
        }
        // Query only missing clusters. Byte positions index the case-transformed
        // paragraph (including the first-line placeholder), or the list marker.
        let src = self.source.get_or_insert_with(|| Source::new(t));
        let mut text = String::new();
        if marker {
            text.push_str(src.markers[i].as_deref().unwrap_or_default());
        } else {
            if src.lead(i) != 0 {
                text.push('\u{fffc}');
            }
            text.extend(src.styled_text(i).map(|(_, s)| s));
        }
        missing.dedup();
        for byte in missing {
            if let Some(cluster) = para.p.get_glyph_cluster_at(byte).and_then(|c| text.get(c.text_range)) {
                let codes = cluster.chars().map(|c| format!("U+{:04X}", c as u32)).collect::<Vec<_>>();
                self.report.coverage.missing.push(codes.join(" "));
            }
        }
    }
}
