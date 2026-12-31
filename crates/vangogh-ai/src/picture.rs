//! The solid colours of an attached picture and where they are, read from its pixels.
//!
//! A model sees a picture, not its pixels: asked to copy a screenshot it names colours that look
//! right and are wrong. This text goes with the picture, so every agent has the values without
//! having to find the file or run anything.
//!
//! - **Fills** are colours that cover whole 3 × 3 blocks.
//! - **Lines** are straight runs of one colour, one or two pixels thin, between fills.
//! - Everything else is grouped by place. In a group the most common colour is the background, and
//!   **text** or an icon is what stands out from it most: the pixels around it are blends of the two.
//!
//! A true colour repeats: many of the pixels that stand out most share its exact value. In a photo
//! or blurred text they differ, and nothing is listed. A thin straight stroke repeats a blend, so a
//! value is only exact when a pixel lies fully inside its stroke. Any other gets the word "about".
//! A JPEG, or a picture that was resized, only has fills, and none is exact.
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Pixels are grouped in cells of this size.
const CELL: usize = 4;
/// Larger pictures aren't read: a screenshot of a long page at double size fits.
const MAX_PIXELS: usize = 24_000_000;
/// How far from the background (R + G + B) a pixel has to be to count as drawn on it.
const DRAWN: i32 = 24;
/// Fills this near each other (R + G + B) are steps of a gradient, or one colour after compression.
const STEP: i32 = 6;
const MIN_LINE: usize = 24;
const LISTED: usize = 40;
/// A see-through pixel. No colour has this value.
const CLEAR: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq)]
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// A colour drawn on a background, how many pixels show it, and whether it is exact.
type Ink = (u32, usize, bool);

struct Pixels {
    w: usize,
    h: usize,
    px: Vec<u32>,
}

fn rgb(c: u32) -> [i32; 3] {
    [(c >> 16) as i32, (c >> 8 & 255) as i32, (c & 255) as i32]
}

fn from(a: u32, b: u32) -> [i32; 3] {
    let (a, b) = (rgb(a), rgb(b));
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn apart(a: u32, b: u32) -> i32 {
    from(a, b).iter().map(|v| v.abs()).sum()
}

/// Whether `c` is a blend of `ink` and `ground`: near the line between them.
fn blend(c: u32, ink: u32, ground: u32) -> bool {
    let (line, at) = (from(ink, ground).map(f64::from), from(c, ground).map(f64::from));
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let t = dot(at, line) / dot(line, line).max(1.0);
    (0..3).all(|k| (at[k] - t * line[k]).abs() <= 6.0)
}

impl Pixels {
    fn decode(bytes: &[u8]) -> Option<Pixels> {
        use vangogh_render::skia_safe::{AlphaType, ColorSpace, ColorType, ImageInfo, image::CachingHint};
        // A WebP is decoded as soon as it is opened: the size comes first.
        let (_, w, h) = vangogh_io::image_dimensions(bytes).ok()?;
        if w as usize * h as usize > MAX_PIXELS {
            return None;
        }
        let image = vangogh_render::decode_image(bytes)?;
        let (w, h) = (image.width() as usize, image.height() as usize);
        let info =
            ImageInfo::new((w as i32, h as i32), ColorType::RGBA8888, AlphaType::Unpremul, ColorSpace::new_srgb());
        let mut px = vec![0u32; w * h];
        image.read_pixels(&info, &mut px, w * 4, (0, 0), CachingHint::Disallow).then_some(())?;
        for p in &mut px {
            let [r, g, b, a] = p.to_ne_bytes();
            *p = if a < 255 { CLEAR } else { u32::from_be_bytes([0, r, g, b]) };
        }
        Some(Pixels { w, h, px })
    }

    fn at(&self, x: usize, y: usize) -> u32 {
        self.px[y * self.w + x]
    }

    /// Colours that cover whole 3 × 3 blocks, most common first, with how many such pixels.
    fn fills(&self) -> Vec<(u32, usize)> {
        let mut counts = HashMap::new();
        for y in 1..self.h - 1 {
            for x in 1..self.w - 1 {
                let c = self.at(x, y);
                let row = |y: usize| &self.px[y * self.w + x - 1..y * self.w + x + 2];
                if c != CLEAR && [row(y - 1), row(y), row(y + 1)].iter().all(|r| r.iter().all(|&o| o == c)) {
                    *counts.entry(c).or_insert(0) += 1;
                }
            }
        }
        let mut fills: Vec<_> = counts.into_iter().filter(|&(_, n)| n >= 60).collect();
        fills.sort_by_key(|&(c, n)| (std::cmp::Reverse(n), c));
        fills
    }

    /// Whether fills meet the way a screen draws them: directly, through one blended pixel or along
    /// a line. Resizing or compressing a picture smears nearly every edge, and with it the colours of
    /// its text. Curves and letters smear some edges of any page.
    fn sharp(&self, fills: &HashSet<u32>) -> bool {
        let (mut sharp, mut smeared) = (0, 0);
        let mut scan = |along: usize, across: usize, rows: bool| {
            for a in (0..across).step_by(2) {
                let at = |i: usize| if rows { self.at(i, a) } else { self.at(a, i) };
                // The fill passed last, and where it ended.
                let mut last: Option<(u32, usize)> = None;
                let mut start = 0;
                for i in 1..=along {
                    let c = at(start);
                    if i < along && at(i) == c {
                        continue;
                    }
                    if i - start >= 4 && fills.contains(&c) {
                        if let Some((_, end)) = last.filter(|&(f, end)| apart(f, c) > STEP && start - end <= 8) {
                            let line = (end..start).all(|k| at(k) == at(end));
                            *if start - end <= 1 || line { &mut sharp } else { &mut smeared } += 1;
                        }
                        last = Some((c, i));
                    }
                    start = i;
                }
            }
        };
        scan(self.w, self.h, true);
        scan(self.h, self.w, false);
        sharp * 3 >= smeared * 2
    }

    /// Straight runs of a colour that isn't a fill, with fills on both sides, and whether the colour
    /// is exact: two pixels thin can be one between two rows, and a value between those of its sides
    /// can be the edge where they meet.
    fn lines(&self, fills: &HashSet<u32>) -> Vec<(u32, Area, bool)> {
        let mut lines = vec![];
        let mut scan = |along: usize, across: usize, rows: bool| {
            let at = |i: usize, a: usize| if rows { self.at(i, a) } else { self.at(a, i) };
            for a in 1..across - 1 {
                let mut start = 0;
                for i in 1..=along {
                    let c = at(start, a);
                    if i < along && at(i, a) == c {
                        continue;
                    }
                    let (n, middle) = (i - start, start + (i - start) / 2);
                    // The second pixel of a line two thin belongs to the first.
                    let thick = 1 + usize::from(a + 2 < across && at(middle, a + 1) == c);
                    if n >= MIN_LINE
                        && c != CLEAR
                        && !fills.contains(&c)
                        && (start..i).filter(|&i| fills.contains(&at(i, a - 1))).count() * 10 >= n * 9
                        && (start..i).filter(|&i| fills.contains(&at(i, a + thick))).count() * 10 >= n * 9
                    {
                        let (x, y, w, h) = if rows { (start, a, n, thick) } else { (a, start, thick, n) };
                        let (one, other) = (at(middle, a - 1), at(middle, a + thick));
                        let exact = thick == 1 && apart(c, one) + apart(c, other) != apart(one, other);
                        lines.push((c, Area { x, y, w, h }, exact));
                    }
                    start = i;
                }
            }
        };
        scan(self.w, self.h, true);
        scan(self.h, self.w, false);
        lines
    }

    /// What isn't a fill, grouped: cells that touch, or are at most two cells apart in a row. Each
    /// group has its place and its cells.
    fn groups(&self, fills: &HashSet<u32>) -> Vec<(Area, Vec<usize>)> {
        let (gw, gh) = (self.w.div_ceil(CELL), self.h.div_ceil(CELL));
        let mut drawn = vec![false; gw * gh];
        for (i, c) in self.px.iter().enumerate() {
            if *c != CLEAR && !fills.contains(c) {
                drawn[i / self.w / CELL * gw + i % self.w / CELL] = true;
            }
        }
        // The two cells after a drawn one belong to its group, not to its place.
        let mut open: Vec<bool> = (0..drawn.len()).map(|i| drawn[i - (i % gw).min(2)..=i].contains(&true)).collect();
        let mut groups = vec![];
        for first in 0..open.len() {
            if !std::mem::take(&mut open[first]) {
                continue;
            }
            let (mut x0, mut x1, mut y0, mut y1) = (gw, 0, gh, 0);
            let (mut cells, mut done) = (vec![first], 0);
            while let Some(&cell) = cells.get(done) {
                done += 1;
                let (x, y) = (cell % gw, cell / gw);
                (x0, y0, y1) = (x0.min(x), y0.min(y), y1.max(y));
                x1 = if drawn[cell] { x1.max(x) } else { x1 };
                for ny in y.saturating_sub(1)..=(y + 1).min(gh - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(gw - 1) {
                        if std::mem::take(&mut open[ny * gw + nx]) {
                            cells.push(ny * gw + nx);
                        }
                    }
                }
            }
            let (x, y) = (x0 * CELL, y0 * CELL);
            let (right, bottom) = (((x1 + 1) * CELL).min(self.w), ((y1 + 1) * CELL).min(self.h));
            groups.push((Area { x, y, w: right - x, h: bottom - y }, cells));
        }
        groups
    }

    /// The background of a group, and up to two colours that are drawn on it.
    fn read(&self, a: &Area, cells: &[usize], fills: &HashSet<u32>) -> Option<(u32, Vec<Ink>)> {
        let (x0, y0) = (a.x.saturating_sub(3), a.y.saturating_sub(3));
        let (x1, y1) = ((a.x + a.w + 3).min(self.w), (a.y + a.h + 3).min(self.h));
        let gw = self.w.div_ceil(CELL);
        let mine = || {
            cells.iter().flat_map(move |cell| {
                let (x, y) = (cell % gw * CELL, cell / gw * CELL);
                (y..(y + CELL).min(y1)).flat_map(move |y| (x..(x + CELL).min(x1)).map(move |x| (x, y)))
            })
        };
        let mut counts = HashMap::new();
        for c in mine().map(|(x, y)| self.at(x, y)).filter(|&c| c != CLEAR) {
            *counts.entry(c).or_insert(0) += 1;
        }
        let ground = *counts.iter().max_by_key(|&(c, n)| (n, c))?.0;
        // The pixels that stand out most: none near them is further from the background.
        let far = |x: usize, y: usize| if self.at(x, y) == CLEAR { 0 } else { apart(self.at(x, y), ground) };
        // A stroke covers a pixel fully if it goes on in one colour through both neighbours one way, and
        // reaches both the other way. Another fill next to it proves nothing.
        let inside = |x: usize, y: usize| {
            if x <= x0 || y <= y0 || x + 1 >= x1 || y + 1 >= y1 {
                return false;
            }
            let c = self.at(x, y);
            let reached = |o: u32| o == c || !(o == ground || o == CLEAR || fills.contains(&o));
            let through = |on: [u32; 2], sides: [u32; 2]| on == [c; 2] && sides.into_iter().all(reached);
            let (row, column) = ([self.at(x - 1, y), self.at(x + 1, y)], [self.at(x, y - 1), self.at(x, y + 1)]);
            through(row, column) || through(column, row)
        };
        // How many share a value, and whether one lies inside a stroke.
        let mut peaks: HashMap<u32, (usize, bool)> = HashMap::new();
        for (x, y) in mine() {
            let d = far(x, y);
            if d > DRAWN
                && (y.saturating_sub(2).max(y0)..(y + 3).min(y1))
                    .all(|ny| (x.saturating_sub(2).max(x0)..(x + 3).min(x1)).all(|nx| far(nx, ny) <= d))
            {
                let (n, exact) = peaks.entry(self.at(x, y)).or_default();
                *n += 1;
                *exact |= inside(x, y);
            }
        }
        let mut inks = vec![];
        while let Some(&furthest) = peaks.keys().max_by_key(|&&c| (apart(c, ground), c))
            && inks.len() < 4
        {
            // Rounding can put a stray pixel a step further out than the colour itself.
            let (ink, (same, exact)) = peaks
                .iter()
                .filter(|&(&c, _)| from(c, furthest).iter().all(|v| v.abs() <= 4))
                .map(|(&c, &n)| (c, n))
                .max_by_key(|&(c, (n, _))| (n, apart(c, ground), c))?;
            let mut seen = 0;
            peaks.retain(|&c, (n, _)| {
                let blended = c == furthest || blend(c, ink, ground);
                seen += if blended { *n } else { 0 };
                !blended
            });
            inks.push((ink, seen, exact, same >= 4 && same * 5 >= seen));
        }
        inks.sort_by_key(|&(c, n, ..)| (std::cmp::Reverse(n), c));
        inks.truncate(2);
        Some((ground, inks.into_iter().filter(|i| i.3).map(|(c, n, exact, _)| (c, n, exact)).collect()))
    }
}

/// The places of one row: the three largest, and how many more.
fn places(out: &mut String, areas: &mut [(usize, Area)]) {
    areas.sort_by_key(|(n, a)| (std::cmp::Reverse(*n), a.y, a.x));
    for (i, (_, a)) in areas.iter().take(3).enumerate() {
        let _ = write!(out, "{} {},{} {}×{}", if i == 0 { ":" } else { ";" }, a.x, a.y, a.w, a.h);
    }
    if areas.len() > 3 {
        let _ = write!(out, " and {} more", areas.len() - 3);
    }
    out.push('\n');
}

/// Whether the format keeps small details only roughly: text has no pixel of its colour then.
fn lossy(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"RIFF") {
        return bytes.starts_with(&[0xFF, 0xD8]);
    }
    // In a WebP a colour profile, transparency or an animation comes before the picture.
    let mut at = 12;
    while let Some(head) = bytes.get(at..at + 8) {
        if head.starts_with(b"VP8 ") {
            return true;
        }
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        // The chunks of a frame follow its own 16 bytes.
        at += if head.starts_with(b"ANMF") { 24 } else { 8 + size.next_multiple_of(2) };
    }
    false
}

/// The text that goes with an attached picture. None: it can't be read, or has no solid colours.
pub fn colours(bytes: &[u8]) -> Option<String> {
    let p = Pixels::decode(bytes)?;
    let fills = p.fills();
    let largest = &fills[..fills.len().min(1000)];
    // Small and a step from another: a gradient, a photo, or what compression leaves around a fill.
    let step = |c: u32, n: usize| {
        n * 100 < p.px.len() && largest.iter().any(|&(o, m)| o != c && m * 4 >= n && apart(o, c) <= STEP)
    };
    let listed: Vec<_> = largest.iter().filter(|&&(c, n)| !step(c, n)).take(LISTED).collect();
    if listed.is_empty() {
        return None;
    }
    let solid: HashSet<u32> = fills.iter().map(|(c, _)| *c).collect();
    let mut exact = HashSet::new();
    let mut lines: HashMap<u32, Vec<(usize, Area)>> = HashMap::new();
    let mut inks: HashMap<(u32, u32), Vec<(usize, Area)>> = HashMap::new();
    if !lossy(bytes) && p.sharp(&solid) {
        exact = solid.clone();
        for (c, a, proven) in p.lines(&solid) {
            if proven {
                exact.insert(c);
            }
            lines.entry(c).or_default().push((a.w.max(a.h), a));
        }
        for (a, cells) in p.groups(&solid) {
            let Some((ground, found)) = p.read(&a, &cells, &solid) else { continue };
            for (ink, n, proven) in found {
                if proven {
                    exact.insert(ink);
                }
                // The rounded corner of a fill isn't an icon, and a divider or a border is in the lines.
                let corner = a.w <= 12 && a.h <= 12 && solid.contains(&ink);
                let thin = a.w <= 2 * CELL || a.h <= 2 * CELL || n * 50 < a.w * a.h;
                let border = thin && lines.contains_key(&ink);
                if !corner && !border {
                    inks.entry((ink, ground)).or_default().push((n, a));
                }
            }
        }
    }

    let value = |c: u32| format!("{}#{c:06X}", if exact.contains(&c) { "" } else { "about " });
    let mut out = format!(
        "Colours read from the pixels of this picture ({} × {}). To match it, use these values and places instead of \
         estimating by eye. \"about\" marks a value that isn't proven: the pixels may show the real colour blended or \
         compressed.\nFills, by share of the picture:",
        p.w, p.h
    );
    for (i, &&(c, n)) in listed.iter().enumerate() {
        let share = n as f64 * 100.0 / p.px.len() as f64;
        let _ = write!(out, "{} {} {share:.1}%", if i == 0 { "" } else { "," }, value(c));
    }
    out.push('\n');
    let weight = |at: &[(usize, Area)]| std::cmp::Reverse(at.iter().map(|(n, _)| n).sum::<usize>());
    let mut rows: Vec<_> = inks.into_iter().collect();
    rows.sort_by_key(|(c, at)| (weight(at), *c));
    if !rows.is_empty() {
        out.push_str("Text and icons (colour on background: x,y w×h):\n");
    }
    for ((ink, ground), at) in rows.iter_mut().take(LISTED) {
        let _ = write!(out, "{} on ", value(*ink));
        let _ = if solid.contains(ground) { write!(out, "#{ground:06X}") } else { write!(out, "a picture") };
        places(&mut out, at);
    }
    let mut rows: Vec<_> = lines.into_iter().collect();
    rows.sort_by_key(|(c, at)| (weight(at), *c));
    if !rows.is_empty() {
        out.push_str("Lines (x,y w×h):\n");
    }
    for (c, at) in rows.iter_mut().take(8) {
        out.push_str(&value(*c));
        places(&mut out, at);
    }
    out.push_str("Text too thin or blurred to read a colour from isn't listed.\n");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_render::skia_safe::{
        Canvas, Color, CubicResampler, EncodedImageFormat, Paint, Path, Rect, SamplingOptions,
    };

    fn paint(c: u32, smooth: bool) -> Paint {
        let mut p = Paint::default();
        p.set_color(Color::new(0xFF00_0000 | c)).set_anti_alias(smooth);
        p
    }

    fn picture(format: EncodedImageFormat, draw: impl Fn(&Canvas)) -> Vec<u8> {
        let mut surface = vangogh_render::raster_surface((400, 300)).unwrap();
        surface.canvas().clear(Color::new(0xFFFD_FAF0));
        draw(surface.canvas());
        surface.image_snapshot().encode(None, format, 75).unwrap().as_bytes().to_vec()
    }

    /// Slanted strokes, two pixels wide at half-pixel places: like letters, mostly blends.
    fn strokes(canvas: &Canvas, x: f32, y: f32, c: u32) {
        for i in 0..8 {
            let at = x + 7.3 * i as f32;
            let stem = Path::polygon(
                &[(at, y).into(), (at + 2.0, y).into(), (at + 5.0, y + 12.0).into(), (at + 3.0, y + 12.0).into()],
                true,
                None,
                None,
            );
            canvas.draw_path(&stem, &paint(c, true));
            canvas.draw_rect(Rect::from_xywh(at, y + 4.5, 5.0, 2.0), &paint(c, true));
        }
    }

    /// An area (x, y, w, h) with a colour of its own for each pixel.
    fn dots(canvas: &Canvas, (x, y, w, h): (u32, u32, u32, u32), mut colour: impl FnMut(u32, u32) -> u32) {
        for (x, y) in (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))) {
            canvas.draw_rect(Rect::from_xywh(x as f32, y as f32, 1.0, 1.0), &paint(colour(x, y), false));
        }
    }

    #[test]
    fn the_colours_of_a_page_come_with_their_places() {
        let png = picture(EncodedImageFormat::PNG, |canvas| {
            canvas.draw_rect(Rect::from_xywh(0.0, 0.0, 400.0, 48.0), &paint(0x1F6F78, false));
            strokes(canvas, 20.0, 16.0, 0xF4EBD0);
            strokes(canvas, 344.0, 80.0, 0x1EAEDB);
            strokes(canvas, 20.0, 120.0, 0x8A8A8A);
            canvas.draw_rect(Rect::from_xywh(20.0, 160.0, 200.0, 1.0), &paint(0xCECECE, false));
        });
        let text = colours(&png).unwrap();
        assert!(text.contains("(400 × 300)"), "{text}");
        for row in [
            " #FDFAF0 ",
            " #1F6F78 ",
            "\n#F4EBD0 on #1F6F78: 20,16 ",
            "\n#1EAEDB on #FDFAF0: 344,80 56×",
            "\n#8A8A8A on #FDFAF0: 20,120 ",
            "\n#CECECE: 20,160 200×1",
        ] {
            assert!(text.contains(row), "{row} is missing:\n{text}");
        }
        assert_eq!(text.matches(" on #").count(), 3, "blends aren't listed:\n{text}");
    }

    /// A straight stroke off the pixel grid has one blend along its whole length, as often as a true colour.
    #[test]
    fn a_blend_is_not_called_exact() {
        let png = picture(EncodedImageFormat::PNG, |canvas| {
            canvas.draw_rect(Rect::from_xywh(0.0, 0.0, 400.0, 48.5), &paint(0x1F6F78, true));
            for y in [105.0, 110.0, 115.0] {
                canvas.draw_rect(Rect::from_xywh(40.0, y - 0.8, 14.0, 1.6), &paint(0x111111, true));
            }
            // What a line of one pixel between two rows leaves.
            canvas.draw_rect(Rect::from_xywh(20.0, 200.0, 200.0, 2.0), &paint(0xE6E4E0, false));
        });
        let text = colours(&png).unwrap();
        for place in [": 40,104 16×12", ": 20,200 200×2", ": 0,48 400×1"] {
            let row = text.lines().find(|row| row.contains(place));
            assert!(row.is_some_and(|row| row.starts_with("about #")), "{place}:\n{text}");
        }
    }

    #[test]
    fn a_photo_adds_no_colours() {
        // A soft sky: patches of one colour, each a step from the next.
        let sky = picture(EncodedImageFormat::PNG, |canvas| {
            dots(canvas, (0, 0, 400, 300), |x, y| (120 + x / 16) << 16 | (90 + y / 14) << 8 | (200 - (x + y) / 40));
        });
        assert_eq!(colours(&sky), None);
        let page = picture(EncodedImageFormat::PNG, |canvas| {
            let mut seed = 7u32;
            dots(canvas, (200, 100, 120, 80), |_, _| {
                seed = seed.wrapping_mul(48_271) % 0x7FFF_FFFF;
                seed & 0xFF_FFFF
            });
            strokes(canvas, 20.0, 80.0, 0x1EAEDB);
        });
        let text = colours(&page).unwrap();
        assert_eq!(text.matches(" on #").count(), 1, "{text}");
    }

    /// A JPEG's text has no pixel of the colour that was drawn, and its fills are near the real ones:
    /// they are listed as such, nothing else.
    #[test]
    fn what_the_pixels_do_not_prove_is_left_out() {
        let jpeg = picture(EncodedImageFormat::JPEG, |canvas| {
            canvas.draw_rect(Rect::from_xywh(0.0, 0.0, 400.0, 48.0), &paint(0x1F6F78, false));
            strokes(canvas, 20.0, 16.0, 0xF4EBD0);
            strokes(canvas, 20.0, 80.0, 0x1EAEDB);
        });
        let only_fills = |text: &str| {
            let marked = text.matches("about #").count();
            assert!(marked >= 2 && marked == text.matches('#').count(), "{text}");
            assert!(!text.contains(" on ") && !text.contains("Lines"), "{text}");
        };
        only_fills(&colours(&jpeg).unwrap());
        // A lossy WebP with a colour profile before its picture.
        let webp = [&b"RIFF____WEBPVP8X\x0A\0\0\0"[..], &[0; 10], b"ICCP\x63\0\0\0", &[0; 100], b"VP8 \0\0\0\0"];
        assert!(lossy(&webp.concat()) && !lossy(&webp[..4].concat()));
        assert_eq!(colours(b"not a picture"), None);
        // The same page as it comes from the screen, then made smaller.
        let page = |size: f32| {
            picture(EncodedImageFormat::PNG, move |canvas| {
                canvas.scale((size, size));
                canvas.draw_rect(Rect::from_xywh(0.0, 0.0, 400.0, 48.0), &paint(0x1F6F78, false));
                strokes(canvas, 20.0, 16.0, 0xF4EBD0);
            })
        };
        assert!(colours(&page(1.0)).unwrap().contains("#F4EBD0 on #1F6F78"));
        let whole = vangogh_render::decode_image(&page(1.0)).unwrap();
        let resized = picture(EncodedImageFormat::PNG, |canvas| {
            let options = SamplingOptions::from(CubicResampler::mitchell());
            canvas.draw_image_rect_with_sampling_options(
                &whole,
                None,
                Rect::from_wh(310.0, 232.5),
                options,
                &Paint::default(),
            );
        });
        let text = colours(&resized).unwrap();
        assert!(text.contains("about #1F6F78"), "{text}");
        only_fills(&text);
    }
}
