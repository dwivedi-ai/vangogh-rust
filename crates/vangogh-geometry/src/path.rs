//! Paths: cubic Béziers with tight bounds, plus SVG path data parsing and formatting.
//!
//! Everything is reduced to four elements — move, line, cubic, close — so consumers (vector
//! networks, renderers, importers) handle one shape of data. Quadratics become cubics exactly and
//! elliptical arcs become cubics (≤ 90° per piece, error well under 0.1% of the radius).

use crate::{Rect, Vec2};

/// One element of a path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathEl {
    MoveTo(Vec2),
    LineTo(Vec2),
    /// Two control points, then the end point.
    CubicTo(Vec2, Vec2, Vec2),
    Close,
}

/// A cubic Bézier curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBez {
    pub p0: Vec2,
    pub p1: Vec2,
    pub p2: Vec2,
    pub p3: Vec2,
}

fn lerp(a: Vec2, b: Vec2, t: f64) -> Vec2 {
    Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// Roots in (0, 1) of a·t² + b·t + c.
fn unit_quadratic_roots(a: f64, b: f64, c: f64) -> Vec<f64> {
    const E: f64 = 1e-12;
    let mut out = vec![];
    if a.abs() < E {
        if b.abs() > E {
            out.push(-c / b);
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let s = disc.sqrt();
            out.push((-b + s) / (2.0 * a));
            out.push((-b - s) / (2.0 * a));
        }
    }
    out.retain(|t| *t > 0.0 && *t < 1.0);
    out
}

impl CubicBez {
    pub fn new(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2) -> Self {
        CubicBez { p0, p1, p2, p3 }
    }

    /// A straight segment as a cubic (controls at the thirds).
    pub fn line(a: Vec2, b: Vec2) -> Self {
        CubicBez::new(a, lerp(a, b, 1.0 / 3.0), lerp(a, b, 2.0 / 3.0), b)
    }

    pub fn eval(&self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        let (a, b, c, d) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
        Vec2::new(
            a * self.p0.x + b * self.p1.x + c * self.p2.x + d * self.p3.x,
            a * self.p0.y + b * self.p1.y + c * self.p2.y + d * self.p3.y,
        )
    }

    /// The two halves at `t` (de Casteljau).
    pub fn split(&self, t: f64) -> (CubicBez, CubicBez) {
        let ab = lerp(self.p0, self.p1, t);
        let bc = lerp(self.p1, self.p2, t);
        let cd = lerp(self.p2, self.p3, t);
        let abc = lerp(ab, bc, t);
        let bcd = lerp(bc, cd, t);
        let m = lerp(abc, bcd, t);
        (CubicBez::new(self.p0, ab, abc, m), CubicBez::new(m, bcd, cd, self.p3))
    }

    /// Tight bounding box (end points plus the curve's extrema, not the control points).
    pub fn bounds(&self) -> Rect {
        let mut pts = vec![self.p0, self.p3];
        let axis = |p0: f64, p1: f64, p2: f64, p3: f64| {
            let (a, b, c) = (p1 - p0, p2 - p1, p3 - p2);
            unit_quadratic_roots(a - 2.0 * b + c, 2.0 * (b - a), a)
        };
        for t in axis(self.p0.x, self.p1.x, self.p2.x, self.p3.x)
            .into_iter()
            .chain(axis(self.p0.y, self.p1.y, self.p2.y, self.p3.y))
        {
            pts.push(self.eval(t));
        }
        points_bounds(&pts).expect("at least two points")
    }
}

/// Bounding box of points (`None` when empty).
pub fn points_bounds(pts: &[Vec2]) -> Option<Rect> {
    let first = pts.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for p in &pts[1..] {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Tight bounds of a path (`None` when it has no points).
pub fn path_bounds(els: &[PathEl]) -> Option<Rect> {
    let mut acc: Option<Rect> = None;
    let mut cur = Vec2::ZERO;
    let add = |r: Rect, acc: &mut Option<Rect>| *acc = Some(acc.map_or(r, |a| a.union(&r)));
    for el in els {
        match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => {
                add(Rect::new(p.x, p.y, 0.0, 0.0), &mut acc);
                cur = p;
            }
            PathEl::CubicTo(c1, c2, p) => {
                add(CubicBez::new(cur, c1, c2, p).bounds(), &mut acc);
                cur = p;
            }
            PathEl::Close => {}
        }
    }
    acc
}

/// A number for path data: at most 3 decimals, no trailing zeros, never "-0".
pub fn fmt_num(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 {
        return "0".into();
    }
    let s = format!("{r:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// SVG path data for a path, with absolute commands (`M`, `L`, `C`, `Z`).
pub fn to_svg_d(els: &[PathEl]) -> String {
    let pt = |p: Vec2| format!("{} {}", fmt_num(p.x), fmt_num(p.y));
    els.iter()
        .map(|el| match *el {
            PathEl::MoveTo(p) => format!("M{}", pt(p)),
            PathEl::LineTo(p) => format!("L{}", pt(p)),
            PathEl::CubicTo(a, b, p) => format!("C{} {} {}", pt(a), pt(b), pt(p)),
            PathEl::Close => "Z".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Location in the original SVG `d` string, before any conversion to cubics.
/// Byte ranges are zero-based and half-open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub message: String,
    pub bytes: std::ops::Range<usize>,
}

impl PathError {
    fn new(bytes: std::ops::Range<usize>, message: impl Into<String>) -> Self {
        PathError { message: message.into(), bytes }
    }
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at byte {}", self.message, self.bytes.start)
    }
}

struct Lexer<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Lexer<'a> {
    fn skip_ws(&mut self) {
        let s = self.s.as_bytes();
        while self.i < s.len() && (s[self.i].is_ascii_whitespace() || s[self.i] == b',') {
            self.i += 1;
        }
    }

    fn peek_command(&mut self) -> Option<u8> {
        self.skip_ws();
        self.s.as_bytes().get(self.i).copied().filter(|c| c.is_ascii_alphabetic() && !matches!(c, b'e' | b'E'))
    }

    fn at_number(&mut self) -> bool {
        self.skip_ws();
        matches!(self.s.as_bytes().get(self.i), Some(c) if c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
    }

    /// The lexer only advances through ASCII. Report the whole code point
    /// at an invalid token, never a cast of its leading UTF-8 byte.
    fn current(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn error(&self, message: impl Into<String>) -> PathError {
        PathError::new(self.i..self.i + self.current().map_or(0, char::len_utf8), message)
    }

    fn number(&mut self) -> Result<f64, PathError> {
        self.skip_ws();
        let start = self.i;
        let s = self.s.as_bytes();
        let mut j = self.i;
        if j < s.len() && matches!(s[j], b'-' | b'+') {
            j += 1;
        }
        let mut digits = false;
        while j < s.len() && s[j].is_ascii_digit() {
            j += 1;
            digits = true;
        }
        if j < s.len() && s[j] == b'.' {
            j += 1;
            while j < s.len() && s[j].is_ascii_digit() {
                j += 1;
                digits = true;
            }
        }
        if !digits {
            return Err(self.error(match self.current() {
                Some(c) => format!("expected a number, found {c:?}"),
                None => "expected a number at the end of the path".into(),
            }));
        }
        if j < s.len() && matches!(s[j], b'e' | b'E') {
            let mut k = j + 1;
            if k < s.len() && matches!(s[k], b'-' | b'+') {
                k += 1;
            }
            if k < s.len() && s[k].is_ascii_digit() {
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                j = k;
            }
        }
        self.i = j;
        let text = &self.s[start..j];
        let v: f64 = text.parse().map_err(|_| PathError::new(start..j, "invalid number"))?;
        if !v.is_finite() {
            return Err(PathError::new(start..j, "number is out of range"));
        }
        Ok(v)
    }

    /// Arc flags may be packed without separators ("a1 1 0 011 1").
    fn flag(&mut self) -> Result<bool, PathError> {
        self.skip_ws();
        match self.s.as_bytes().get(self.i) {
            Some(b'0') => {
                self.i += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.i += 1;
                Ok(true)
            }
            _ => Err(self.error("expected an arc flag (0 or 1)")),
        }
    }
}

/// Parse SVG path data (`d`) into move/line/cubic/close elements. Supports every command
/// (M L H V C S Q T A Z, absolute and relative) and implicit repeats.
pub fn parse_svg_path(d: &str) -> Result<Vec<PathEl>, String> {
    parse_svg_path_located(d).map_err(|e| e.to_string())
}

/// Like [`parse_svg_path`], retaining the source bytes of a malformed segment.
pub fn parse_svg_path_located(d: &str) -> Result<Vec<PathEl>, PathError> {
    let mut lx = Lexer { s: d, i: 0 };
    let mut out = vec![];
    let mut cur = Vec2::ZERO;
    let mut start = Vec2::ZERO;
    // Reflection points for S/T.
    let mut last_cubic_ctrl: Option<Vec2> = None;
    let mut last_quad_ctrl: Option<Vec2> = None;
    let mut cmd: Option<u8> = None;
    loop {
        let explicit = lx.peek_command();
        // An implicit repeat starts at the new numbers, not the preceding
        // command. In particular M/m switch to L/l after the first pair.
        let segment = lx.i;
        if let Some(c) = explicit {
            lx.i += 1;
            cmd = Some(c);
        } else if lx.i >= lx.s.len() {
            break;
        } else if !lx.at_number() {
            return Err(lx.error(format!("unexpected character {:?}", lx.current().unwrap())));
        }
        let c = cmd.ok_or_else(|| lx.error("path data must start with a command (M)"))?;
        if out.is_empty() && !matches!(c, b'M' | b'm') {
            return Err(PathError::new(segment..lx.i, "path data must start with M"));
        }
        let rel = c.is_ascii_lowercase();
        let base = if rel { cur } else { Vec2::ZERO };
        let coordinate = |lx: &mut Lexer, axis: char| {
            lx.number().map_err(|error| {
                let at = error.bytes.start;
                if let Some(next) = d.as_bytes().get(at)
                    && !b"MmLlHhVvCcSsQqTtAaZz".contains(next)
                {
                    return error;
                }
                let piece = d[segment..at].trim_end_matches(|ch: char| ch.is_ascii_whitespace() || ch == ',');
                let sample: String = piece.chars().take(64).collect();
                let command = c as char;
                let message = format!("{command} is missing {axis} in segment {sample:?}");
                PathError { bytes: segment..segment + piece.len(), message }
            })
        };
        let pt = |lx: &mut Lexer| -> Result<Vec2, PathError> {
            let x = coordinate(lx, 'x')?;
            let y = coordinate(lx, 'y')?;
            Ok(Vec2::new(base.x + x, base.y + y))
        };
        let mut cubic_ctrl = None;
        let mut quad_ctrl = None;
        match c.to_ascii_uppercase() {
            b'M' => {
                cur = pt(&mut lx)?;
                start = cur;
                out.push(PathEl::MoveTo(cur));
                // Further pairs are implicit line-tos.
                cmd = Some(if rel { b'l' } else { b'L' });
            }
            b'L' => {
                cur = pt(&mut lx)?;
                out.push(PathEl::LineTo(cur));
            }
            b'H' => {
                let x = coordinate(&mut lx, 'x')?;
                cur = Vec2::new(if rel { cur.x + x } else { x }, cur.y);
                out.push(PathEl::LineTo(cur));
            }
            b'V' => {
                let y = coordinate(&mut lx, 'y')?;
                cur = Vec2::new(cur.x, if rel { cur.y + y } else { y });
                out.push(PathEl::LineTo(cur));
            }
            b'C' => {
                let c1 = pt(&mut lx)?;
                let c2 = pt(&mut lx)?;
                let p = pt(&mut lx)?;
                out.push(PathEl::CubicTo(c1, c2, p));
                cubic_ctrl = Some(c2);
                cur = p;
            }
            b'S' => {
                let c1 = last_cubic_ctrl.map_or(cur, |k| Vec2::new(2.0 * cur.x - k.x, 2.0 * cur.y - k.y));
                let c2 = pt(&mut lx)?;
                let p = pt(&mut lx)?;
                out.push(PathEl::CubicTo(c1, c2, p));
                cubic_ctrl = Some(c2);
                cur = p;
            }
            b'Q' | b'T' => {
                let q = if c.eq_ignore_ascii_case(&b'Q') {
                    pt(&mut lx)?
                } else {
                    last_quad_ctrl.map_or(cur, |k| Vec2::new(2.0 * cur.x - k.x, 2.0 * cur.y - k.y))
                };
                let p = pt(&mut lx)?;
                out.push(PathEl::CubicTo(lerp(cur, q, 2.0 / 3.0), lerp(p, q, 2.0 / 3.0), p));
                quad_ctrl = Some(q);
                cur = p;
            }
            b'A' => {
                let rx = lx.number()?;
                let ry = lx.number()?;
                let rot = lx.number()?;
                let large = lx.flag()?;
                let sweep = lx.flag()?;
                let p = pt(&mut lx)?;
                arc_to_cubics(cur, p, rx, ry, rot, large, sweep, &mut out);
                cur = p;
            }
            b'Z' => {
                out.push(PathEl::Close);
                cur = start;
                cmd = None;
            }
            other => return Err(PathError::new(segment..lx.i, format!("unknown path command {:?}", other as char))),
        }
        last_cubic_ctrl = cubic_ctrl;
        last_quad_ctrl = quad_ctrl;
        if cmd.is_none() {
            // After Z a new command must follow (numbers would be ambiguous).
            if lx.peek_command().is_none() && lx.at_number() {
                return Err(lx.error("numbers after Z need a command"));
            }
        }
    }
    Ok(out)
}

/// Append an SVG elliptical arc from `p0` to `p1` as cubics (SVG 1.1 implementation notes F.6).
#[allow(clippy::too_many_arguments)]
fn arc_to_cubics(p0: Vec2, p1: Vec2, rx: f64, ry: f64, rot_deg: f64, large: bool, sweep: bool, out: &mut Vec<PathEl>) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if (p0.x - p1.x).abs() < 1e-12 && (p0.y - p1.y).abs() < 1e-12 {
        return;
    }
    if rx < 1e-12 || ry < 1e-12 {
        out.push(PathEl::LineTo(p1));
        return;
    }
    let phi = rot_deg.to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (p0.x - p1.x) / 2.0;
    let dy = (p0.y - p1.y) / 2.0;
    // A radius this much larger than the chord bows the arc less than 1e-7 of the chord: a
    // straight line, and squaring it (below) would overflow (H1 R23).
    if rx.max(ry) > 1e7 * dx.hypot(dy) {
        out.push(PathEl::LineTo(p1));
        return;
    }
    let x1 = cos * dx + sin * dy;
    let y1 = -sin * dx + cos * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den).max(0.0).sqrt();
    if large == sweep {
        k = -k;
    }
    let cx1 = k * rx * y1 / ry;
    let cy1 = -k * ry * x1 / rx;
    let cx = cos * cx1 - sin * cy1 + (p0.x + p1.x) / 2.0;
    let cy = sin * cx1 + cos * cy1 + (p0.y + p1.y) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let ux = (x1 - cx1) / rx;
    let uy = (y1 - cy1) / ry;
    let vx = (-x1 - cx1) / rx;
    let vy = (-y1 - cy1) / ry;
    let theta1 = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    if !sweep && delta > 0.0 {
        delta -= std::f64::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f64::consts::TAU;
    }
    let n = (delta.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = delta / n as f64;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    let map = |x: f64, y: f64| Vec2::new(cos * rx * x - sin * ry * y + cx, sin * rx * x + cos * ry * y + cy);
    for i in 0..n {
        let a0 = theta1 + step * i as f64;
        let a1 = a0 + step;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let c1p = map(c0 - t * s0, s0 + t * c0);
        let c2p = map(c1 + t * s1, s1 - t * c1);
        // Land exactly on the requested end point.
        let end = if i + 1 == n { p1 } else { map(c1, s1) };
        out.push(PathEl::CubicTo(c1p, c2p, end));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn cubic_bounds_are_tight() {
        // A symmetric arch: control points at y = -40 but the curve peaks at y = -30.
        let c =
            CubicBez::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, -40.0), Vec2::new(100.0, -40.0), Vec2::new(100.0, 0.0));
        let b = c.bounds();
        assert!(close(b.x, 0.0) && close(b.w, 100.0));
        assert!(close(b.y, -30.0), "{b:?}");
        assert!(close(b.h, 30.0));
        // Straight lines: just the end points.
        let l = CubicBez::line(Vec2::new(5.0, 5.0), Vec2::new(-5.0, 15.0)).bounds();
        assert_eq!((l.x, l.y, l.w, l.h), (-5.0, 5.0, 10.0, 10.0));
    }

    #[test]
    fn split_halves_meet_on_the_curve() {
        let c =
            CubicBez::new(Vec2::new(0.0, 0.0), Vec2::new(10.0, 30.0), Vec2::new(40.0, -20.0), Vec2::new(50.0, 10.0));
        let (a, b) = c.split(0.3);
        let m = c.eval(0.3);
        assert!(close(a.p3.x, m.x) && close(b.p0.y, m.y));
        let p = a.eval(0.5);
        let q = c.eval(0.15);
        assert!(close(p.x, q.x) && close(p.y, q.y));
    }

    #[test]
    fn parses_every_command() {
        let els = parse_svg_path("M10 10 h10 v10 H10 Z m5,5 l1-1 L 0 0 c1 1 2 2 3 3 s1 1 2 2 Q0 0 3 3 t3 0").unwrap();
        assert_eq!(els[0], PathEl::MoveTo(Vec2::new(10.0, 10.0)));
        assert_eq!(els[1], PathEl::LineTo(Vec2::new(20.0, 10.0)));
        assert_eq!(els[2], PathEl::LineTo(Vec2::new(20.0, 20.0)));
        assert_eq!(els[3], PathEl::LineTo(Vec2::new(10.0, 20.0)));
        assert_eq!(els[4], PathEl::Close);
        // Relative move after Z starts from the subpath start (10, 10).
        assert_eq!(els[5], PathEl::MoveTo(Vec2::new(15.0, 15.0)));
        assert_eq!(els[6], PathEl::LineTo(Vec2::new(16.0, 14.0)));
        assert_eq!(els[7], PathEl::LineTo(Vec2::new(0.0, 0.0)));
        assert_eq!(els[8], PathEl::CubicTo(Vec2::new(1.0, 1.0), Vec2::new(2.0, 2.0), Vec2::new(3.0, 3.0)));
        // S reflects the previous control point (2,2) about (3,3) → (4,4).
        assert_eq!(els[9], PathEl::CubicTo(Vec2::new(4.0, 4.0), Vec2::new(4.0, 4.0), Vec2::new(5.0, 5.0)));
        assert!(matches!(els[10], PathEl::CubicTo(_, _, p) if p == Vec2::new(3.0, 3.0)));
        assert!(matches!(els[11], PathEl::CubicTo(_, _, p) if p == Vec2::new(6.0, 3.0)));
        assert_eq!(els.len(), 12);
    }

    #[test]
    fn implicit_line_tos_packed_numbers_and_exponents() {
        let els = parse_svg_path("M0,0 10,0 10-10.5.5 1e1").unwrap();
        assert_eq!(
            els,
            vec![
                PathEl::MoveTo(Vec2::new(0.0, 0.0)),
                PathEl::LineTo(Vec2::new(10.0, 0.0)),
                PathEl::LineTo(Vec2::new(10.0, -10.5)),
                PathEl::LineTo(Vec2::new(0.5, 10.0)),
            ]
        );
        assert_eq!(parse_svg_path("m1 1 2 2").unwrap()[1], PathEl::LineTo(Vec2::new(3.0, 3.0)));
        assert_eq!(parse_svg_path("M0 0 1E+1 1e1").unwrap()[1], PathEl::LineTo(Vec2::new(10.0, 10.0)));
        // A lone x without its y is an error.
        assert!(parse_svg_path("M0 0 10").is_err());
    }

    #[test]
    fn huge_radius_arcs_are_straight_lines() {
        // Squaring r = 1e200 overflowed to NaN coordinates (H1 R23).
        for d in ["M0 0 A1e200 1e200 0 0 1 20 0", "M0 0 A1e9 5 0 0 1 20 0"] {
            let els = parse_svg_path(d).unwrap();
            assert_eq!(els[1], PathEl::LineTo(Vec2::new(20.0, 0.0)), "{d}");
        }
        // Large but still visibly bent: a real arc.
        let els = parse_svg_path("M0 0 A1000 1000 0 0 1 20 0").unwrap();
        assert!(matches!(els[1], PathEl::CubicTo(..)) && path_bounds(&els).unwrap().h > 0.0);
    }

    #[test]
    fn arcs_become_cubics_on_the_circle() {
        // Half circle of radius 10 from (0,0) to (20,0), sweeping through y = -10 or +10.
        for (sweep, want_y) in [(true, -10.0), (false, 10.0)] {
            let d = format!("M0 0 A10 10 0 0 {} 20 0", if sweep { 1 } else { 0 });
            let els = parse_svg_path(&d).unwrap();
            assert_eq!(els.len(), 3, "two quarter arcs");
            let b = path_bounds(&els).unwrap();
            assert!((b.w - 20.0).abs() < 1e-3);
            let extreme = if want_y < 0.0 { b.y } else { b.y + b.h };
            assert!((extreme - want_y).abs() < 0.01, "{b:?}");
            assert_eq!(
                els.last().map(|e| matches!(e, PathEl::CubicTo(_, _, p) if *p == Vec2::new(20.0, 0.0))),
                Some(true)
            );
        }
        // Packed flags and a too-small radius (scaled up to fit).
        let els = parse_svg_path("M0 0a1 1 0 0120 0").unwrap();
        assert!(matches!(els.last(), Some(PathEl::CubicTo(_, _, p)) if (p.x - 20.0).abs() < 1e-9));
        // Zero radius = straight line.
        assert_eq!(parse_svg_path("M0 0 A0 5 0 0 1 5 5").unwrap()[1], PathEl::LineTo(Vec2::new(5.0, 5.0)));
    }

    #[test]
    fn rejects_bad_data() {
        for bad in ["", "L0 0", "M0", "M0 0 X1 1", "M0 0 A1 1 0 2 0 3 3", "M0 0 Z 1 1", "M 1e999 0"] {
            if bad.is_empty() {
                assert_eq!(parse_svg_path(bad).unwrap(), vec![]);
                continue;
            }
            assert!(parse_svg_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn incomplete_pairs_identify_the_current_command_and_missing_coordinate() {
        for (path, command, axis) in [
            ("M0 0 l20z", "l", "y"),
            ("M0 0 l 10 15 30 z", "l", "y"),
            ("M0 0 1 2 30", "L", "y"),
            ("m0 0 1 2 30", "l", "y"),
            ("M0 0 Q1 2 3", "Q", "y"),
            ("M0 0 C1 2 3 4 5", "C", "y"),
            ("M0 0 A5 5 0 0 1 12", "A", "y"),
            ("M0 0 Lz", "L", "x"),
        ] {
            let message = parse_svg_path(path).unwrap_err();
            assert!(message.contains(command) && message.contains(&format!("missing {axis}")), "{path}: {message}");
        }
        let message = parse_svg_path("M0 0 🛒").unwrap_err();
        assert!(message.contains("🛒") && !message.contains("ð"), "{message}");
    }

    #[test]
    fn formats_compact_path_data() {
        assert_eq!(fmt_num(1.0), "1");
        assert_eq!(fmt_num(-0.0001), "0");
        assert_eq!(fmt_num(2.5), "2.5");
        assert_eq!(fmt_num(1.23456), "1.235");
        let els = parse_svg_path("M0 0 L10 0 C10 5 5 10 0 10 Z").unwrap();
        assert_eq!(to_svg_d(&els), "M0 0 L10 0 C10 5 5 10 0 10 Z");
    }
}
