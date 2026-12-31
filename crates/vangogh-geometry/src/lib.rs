//! 2D geometry primitives shared by the document model, layout, hit-testing and rendering.
//!
//! Conventions: y grows downward (screen space), angles are in radians, and an [`Affine`]
//! maps a point `(x, y)` to `(a·x + c·y + e, b·x + d·y + f)` (the SVG/Canvas matrix order).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub mod path;
pub mod snap;

const EPS: f64 = 1e-9;
/// Smallest |determinant| of an invertible transform: what layers may have (`Node::validate`) and
/// what [`Affine::invert`] accepts, one number so a valid layer always inverts (H1 R23).
pub const MIN_DETERMINANT: f64 = 1e-12;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}

impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

impl Size {
    pub const fn new(w: f64, h: f64) -> Self {
        Self { w, h }
    }
}

/// Axis-aligned rectangle. `w`/`h` are never negative for rects produced by this crate.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn from_points(a: Vec2, b: Vec2) -> Self {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn center(&self) -> Vec2 {
        Vec2::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.x <= o.right() && o.x <= self.right() && self.y <= o.bottom() && o.y <= self.bottom()
    }

    /// Overlap with a nonnegative size. Shared edges have zero area.
    pub fn intersection(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
    }

    pub fn contains_rect(&self, o: &Rect) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }

    pub fn union(&self, o: &Rect) -> Rect {
        Rect::from_points(
            Vec2::new(self.x.min(o.x), self.y.min(o.y)),
            Vec2::new(self.right().max(o.right()), self.bottom().max(o.bottom())),
        )
    }

    /// Union of many rects; `None` for an empty iterator.
    pub fn union_all<I: IntoIterator<Item = Rect>>(rects: I) -> Option<Rect> {
        rects.into_iter().reduce(|a, b| a.union(&b))
    }

    pub fn inflate(&self, d: f64) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
}

/// 2D affine transform in SVG/Canvas order: `[a c e; b d f; 0 0 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

/// An affine transform split into its parts (see [`Affine::decompose`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decomposed {
    pub translate: Vec2,
    /// Radians, clockwise on screen (y-down).
    pub rotation: f64,
    pub scale: Vec2,
    /// Radians.
    pub skew_x: f64,
}

impl Default for Affine {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    pub const fn translate(x: f64, y: f64) -> Self {
        Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: x, f: y }
    }

    pub const fn scale(sx: f64, sy: f64) -> Self {
        Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 }
    }

    pub fn rotate(radians: f64) -> Self {
        let (s, c) = radians.sin_cos();
        Affine { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 }
    }

    /// Matrix product `self × other` (so `other` is applied to points first).
    pub fn mul(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    pub fn determinant(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    pub fn invert(&self) -> Option<Affine> {
        let det = self.determinant();
        if det.abs() < MIN_DETERMINANT {
            return None;
        }
        let inv = 1.0 / det;
        Some(Affine {
            a: self.d * inv,
            b: -self.b * inv,
            c: -self.c * inv,
            d: self.a * inv,
            e: (self.c * self.f - self.d * self.e) * inv,
            f: (self.b * self.e - self.a * self.f) * inv,
        })
    }

    pub fn apply(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f)
    }

    pub fn translation(&self) -> Vec2 {
        Vec2::new(self.e, self.f)
    }

    pub fn with_translation(&self, t: Vec2) -> Affine {
        Affine { e: t.x, f: t.y, ..*self }
    }

    /// Rotation angle in radians (ignores skew).
    pub fn rotation(&self) -> f64 {
        self.b.atan2(self.a)
    }

    /// Rotation by `radians` (clockwise on screen, y-down) around a point.
    pub fn rotate_about(radians: f64, pivot: Vec2) -> Affine {
        Affine::translate(pivot.x, pivot.y).mul(&Affine::rotate(radians)).mul(&Affine::translate(-pivot.x, -pivot.y))
    }

    /// Split into translate · rotate · skew-x · scale (the order `compose` rebuilds), for the
    /// properties panel's X / Y / rotation readouts.
    pub fn decompose(&self) -> Decomposed {
        let sx = self.a.hypot(self.b);
        if sx < EPS {
            return Decomposed {
                translate: self.translation(),
                rotation: 0.0,
                scale: Vec2::new(0.0, 0.0),
                skew_x: 0.0,
            };
        }
        let rotation = self.b.atan2(self.a);
        let det = self.determinant();
        let sy = det / sx;
        // For R·K·S the columns' dot product is sx·k·sy, so the shear k = dot / det.
        let shear = if det.abs() < EPS { 0.0 } else { (self.a * self.c + self.b * self.d) / det };
        Decomposed { translate: self.translation(), rotation, scale: Vec2::new(sx, sy), skew_x: shear.atan() }
    }

    /// Inverse of [`Affine::decompose`].
    pub fn compose(d: &Decomposed) -> Affine {
        let skew = Affine { a: 1.0, b: 0.0, c: d.skew_x.tan(), d: 1.0, e: 0.0, f: 0.0 };
        Affine::translate(d.translate.x, d.translate.y)
            .mul(&Affine::rotate(d.rotation))
            .mul(&skew)
            .mul(&Affine::scale(d.scale.x, d.scale.y))
    }

    pub fn is_translation_only(&self) -> bool {
        (self.a - 1.0).abs() < EPS && self.b.abs() < EPS && self.c.abs() < EPS && (self.d - 1.0).abs() < EPS
    }

    /// Axis-aligned bounds of a local rect `(0, 0, size)` after this transform.
    pub fn bounds_of(&self, size: Size) -> Rect {
        let corners = [
            self.apply(Vec2::new(0.0, 0.0)),
            self.apply(Vec2::new(size.w, 0.0)),
            self.apply(Vec2::new(0.0, size.h)),
            self.apply(Vec2::new(size.w, size.h)),
        ];
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for c in corners {
            x0 = x0.min(c.x);
            y0 = y0.min(c.y);
            x1 = x1.max(c.x);
            y1 = y1.max(c.y);
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f].iter().all(|v| v.is_finite())
    }

    pub fn approx_eq(&self, o: &Affine, eps: f64) -> bool {
        [(self.a, o.a), (self.b, o.b), (self.c, o.c), (self.d, o.d), (self.e, o.e), (self.f, o.f)]
            .iter()
            .all(|(x, y)| (x - y).abs() <= eps)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decompose_round_trips_and_reads_rotation() {
        let t = Affine::translate(30.0, -5.0)
            .mul(&Affine::rotate(0.6))
            .mul(&Affine { a: 1.0, b: 0.0, c: 0.25, d: 1.0, e: 0.0, f: 0.0 })
            .mul(&Affine::scale(2.0, 0.5));
        let d = t.decompose();
        assert!((d.rotation - 0.6).abs() < 1e-9);
        assert!((d.scale.x - 2.0).abs() < 1e-9 && (d.scale.y - 0.5).abs() < 1e-9);
        assert!((d.skew_x - 0.25f64.atan()).abs() < 1e-9);
        assert!(Affine::compose(&d).approx_eq(&t, 1e-9));
        // A flip shows up as a negative y scale.
        assert!(Affine::scale(1.0, -1.0).decompose().scale.y < 0.0);
    }

    #[test]
    fn rotate_about_keeps_the_pivot() {
        let r = Affine::rotate_about(std::f64::consts::FRAC_PI_2, Vec2::new(10.0, 10.0));
        let p = r.apply(Vec2::new(10.0, 10.0));
        assert!((p.x - 10.0).abs() < 1e-9 && (p.y - 10.0).abs() < 1e-9);
        let q = r.apply(Vec2::new(20.0, 10.0)); // 90° clockwise on screen (y down)
        assert!((q.x - 10.0).abs() < 1e-9 && (q.y - 20.0).abs() < 1e-9);
    }

    use super::*;

    #[test]
    fn every_valid_transform_inverts() {
        // A layer may have |det| down to MIN_DETERMINANT; moves into or out of it invert it
        // (H1 R23: scale(1e-5) was valid but "degenerate").
        let tiny = Affine::scale(1e-5, 1e-5);
        assert!(tiny.determinant().abs() >= MIN_DETERMINANT);
        let inv = tiny.invert().expect("a valid transform inverts");
        assert!(tiny.mul(&inv).approx_eq(&Affine::IDENTITY, 1e-9));
        assert!(Affine::scale(1e-7, 1e-7).invert().is_none(), "below the minimum: not a layer's transform");
    }

    #[test]
    fn translate_then_invert_round_trips() {
        let t = Affine::translate(10.0, -4.0).mul(&Affine::rotate(0.7)).mul(&Affine::scale(2.0, 3.0));
        let inv = t.invert().unwrap();
        let p = Vec2::new(3.5, -8.25);
        let q = inv.apply(t.apply(p));
        assert!((p.x - q.x).abs() < 1e-9 && (p.y - q.y).abs() < 1e-9);
        assert!(t.mul(&inv).approx_eq(&Affine::IDENTITY, 1e-9));
    }

    #[test]
    fn mul_applies_right_operand_first() {
        let t = Affine::translate(5.0, 0.0).mul(&Affine::scale(2.0, 2.0));
        assert_eq!(t.apply(Vec2::new(1.0, 1.0)), Vec2::new(7.0, 2.0));
    }

    #[test]
    fn rotated_bounds() {
        let t = Affine::rotate(std::f64::consts::FRAC_PI_2);
        let b = t.bounds_of(Size::new(10.0, 20.0));
        assert!((b.w - 20.0).abs() < 1e-9 && (b.h - 10.0).abs() < 1e-9);
        assert!((b.x + 20.0).abs() < 1e-9);
    }

    #[test]
    fn singular_has_no_inverse() {
        assert!(Affine::scale(0.0, 1.0).invert().is_none());
    }

    #[test]
    fn rect_ops() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert!(a.intersects(&b));
        assert_eq!(a.intersection(&b), Rect::new(5., 5., 5., 5.));
        assert_eq!(a.intersection(&Rect::new(0., 10., 8., 3.)).h, 0.);
        assert_eq!(a.intersection(&Rect::new(12., 10., 8., 3.)).w, 0.);
        assert_eq!(a.union(&b), Rect::new(0.0, 0.0, 15.0, 15.0));
        assert!(!a.contains_rect(&b));
        assert!(a.contains(Vec2::new(10.0, 10.0)));
        assert_eq!(Rect::union_all(Vec::<Rect>::new()), None);
    }
}
