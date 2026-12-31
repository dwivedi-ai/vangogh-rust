//! Constraint resize math for children of non-auto-layout frames (docs/07 § Constraints, P4.1).
//!
//! [`apply_constraints`] is a pure function: given the parent frame before and after a resize and
//! the child's rect before, it returns the child's rect after. All rects must be in the same
//! coordinate space (e.g. the grandparent's, or the parent's own local space with the parent at
//! the origin).
//!
//! | Constraint | Position after | Size after |
//! |---|---|---|
//! | `Min` (Left/Top) | keeps the distance to the parent's start edge | unchanged |
//! | `Max` (Right/Bottom) | keeps the distance to the parent's end edge | unchanged |
//! | `MinMax` (Left & Right) | keeps the start distance | keeps the end distance too, so it stretches; floored at 0 |
//! | `Center` | keeps the offset of its center from the parent's center | unchanged |
//! | `Scale` | scales its offset from the parent's start by `new/old` | scales by `new/old` |
//!
//! A `Scale` constraint against a zero-size old parent cannot compute a ratio and behaves like
//! `Min`. Groups are transparent: children of a group are constrained to the group's nearest
//! frame ancestor, with their rects expressed in a space shared with that frame.
//!
//! Constraints apply when the user resizes a non-auto-layout frame (the command layer stores the
//! results). The layout engine also applies them continuously in two places where a frame's
//! computed size can differ from its stored size: children of a non-auto-layout frame that is
//! itself resized by auto layout (Fill, or min/max), and absolute children of auto-layout frames.
//! In both cases the reference is the stored frame size, so repeated layouts never drift.

use crate::style::{Axes, Axis, Constraint};

/// An axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left.
    pub x: f64,
    /// Top.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// A rect.
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    /// Start coordinate along `axis`.
    pub fn start(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
        }
    }

    /// Extent along `axis`.
    pub fn extent(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.width,
            Axis::Y => self.height,
        }
    }
}

/// The child's rect after its parent frame changed from `old_parent` to `new_parent`.
pub fn apply_constraints(old_parent: Rect, new_parent: Rect, child: Rect, constraints: Axes<Constraint>) -> Rect {
    let (x, width) = apply_constraint_axis(
        old_parent.x,
        old_parent.width,
        new_parent.x,
        new_parent.width,
        child.x,
        child.width,
        constraints.x,
    );
    let (y, height) = apply_constraint_axis(
        old_parent.y,
        old_parent.height,
        new_parent.y,
        new_parent.height,
        child.y,
        child.height,
        constraints.y,
    );
    Rect { x, y, width, height }
}

/// One axis of [`apply_constraints`]: parent `(start, size)` before and after, child
/// `(start, size)` before; returns the child's `(start, size)` after.
pub fn apply_constraint_axis(
    old_start: f64,
    old_size: f64,
    new_start: f64,
    new_size: f64,
    child_start: f64,
    child_size: f64,
    constraint: Constraint,
) -> (f64, f64) {
    let before = child_start - old_start; // distance to the start edge
    let after = (old_start + old_size) - (child_start + child_size); // distance to the end edge
    match constraint {
        Constraint::Min => (new_start + before, child_size),
        Constraint::Max => (new_start + new_size - after - child_size, child_size),
        Constraint::MinMax => (new_start + before, (new_size - before - after).max(0.0)),
        Constraint::Center => {
            let offset = (child_start + child_size / 2.0) - (old_start + old_size / 2.0);
            (new_start + new_size / 2.0 + offset - child_size / 2.0, child_size)
        }
        Constraint::Scale => {
            if old_size == 0.0 {
                (new_start + before, child_size)
            } else {
                let k = new_size / old_size;
                (new_start + before * k, child_size * k)
            }
        }
    }
}

/// Position of a child whose size along this axis is decided by something else (it hugs its
/// content, or min/max clamped the constrained size), anchored the way its constraint anchors
/// it: `Min`/`MinMax`/`Scale` keep the (scaled) start, `Max` keeps the end distance, `Center`
/// keeps the center offset. `stored_*` is the child's stored rect along the axis; `size` is its
/// actual size.
pub(crate) fn anchor_axis(
    old_size: f64,
    new_size: f64,
    stored_start: f64,
    stored_size: f64,
    size: f64,
    constraint: Constraint,
) -> f64 {
    match constraint {
        Constraint::Min | Constraint::MinMax => stored_start,
        Constraint::Max => new_size - (old_size - stored_start - stored_size) - size,
        Constraint::Center => {
            let offset = (stored_start + stored_size / 2.0) - old_size / 2.0;
            new_size / 2.0 + offset - size / 2.0
        }
        Constraint::Scale => {
            if old_size == 0.0 {
                stored_start
            } else {
                stored_start * (new_size / old_size)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P0: Rect = Rect::new(0.0, 0.0, 200.0, 100.0);
    const P1: Rect = Rect::new(0.0, 0.0, 300.0, 160.0);
    const C: Rect = Rect::new(20.0, 10.0, 50.0, 30.0);

    fn run(cx: Constraint, cy: Constraint) -> Rect {
        apply_constraints(P0, P1, C, Axes::new(cx, cy))
    }

    #[test]
    fn min_keeps_start_distance() {
        assert_eq!(run(Constraint::Min, Constraint::Min), Rect::new(20.0, 10.0, 50.0, 30.0));
    }

    #[test]
    fn max_keeps_end_distance() {
        // right gap 130 → x = 300 - 130 - 50; bottom gap 60 → y = 160 - 60 - 30.
        assert_eq!(run(Constraint::Max, Constraint::Max), Rect::new(120.0, 70.0, 50.0, 30.0));
    }

    #[test]
    fn min_max_stretches() {
        assert_eq!(run(Constraint::MinMax, Constraint::MinMax), Rect::new(20.0, 10.0, 150.0, 90.0));
    }

    #[test]
    fn min_max_floors_at_zero() {
        let tiny = Rect::new(0.0, 0.0, 10.0, 10.0);
        let r = apply_constraints(P0, tiny, C, Axes::splat(Constraint::MinMax));
        assert_eq!((r.width, r.height), (0.0, 0.0));
    }

    #[test]
    fn center_keeps_center_offset() {
        // child center 45 vs parent center 100 → offset -55; new center 150 → 95 - 25.
        assert_eq!(run(Constraint::Center, Constraint::Center), Rect::new(70.0, 40.0, 50.0, 30.0));
    }

    #[test]
    fn scale_scales_position_and_size() {
        let r = run(Constraint::Scale, Constraint::Scale);
        assert_eq!(r, Rect::new(30.0, 16.0, 75.0, 48.0));
    }

    #[test]
    fn scale_with_zero_old_size_acts_like_min() {
        let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
        let r = apply_constraints(zero, P1, C, Axes::splat(Constraint::Scale));
        assert_eq!(r, C);
    }

    #[test]
    fn parent_moving_translates_children() {
        let moved = Rect::new(500.0, -40.0, 200.0, 100.0);
        for c in [Constraint::Min, Constraint::Max, Constraint::MinMax, Constraint::Center, Constraint::Scale] {
            let r = apply_constraints(P0, moved, C, Axes::splat(c));
            assert_eq!(r, Rect::new(520.0, -30.0, 50.0, 30.0), "{c:?}");
        }
    }

    #[test]
    fn mixed_axes_are_independent() {
        let r = run(Constraint::Max, Constraint::Scale);
        assert_eq!(r, Rect::new(120.0, 16.0, 50.0, 48.0));
    }

    #[test]
    fn identity_resize_is_identity() {
        for c in [Constraint::Min, Constraint::Max, Constraint::MinMax, Constraint::Center, Constraint::Scale] {
            assert_eq!(apply_constraints(P0, P0, C, Axes::splat(c)), C, "{c:?}");
        }
    }

    #[test]
    fn anchor_matches_apply_for_unchanged_size() {
        for c in [Constraint::Min, Constraint::Max, Constraint::Center] {
            let (x, _) = apply_constraint_axis(0.0, 200.0, 0.0, 300.0, 20.0, 50.0, c);
            assert_eq!(anchor_axis(200.0, 300.0, 20.0, 50.0, 50.0, c), x, "{c:?}");
        }
        // A hugging child that grew from 50 to 80 keeps its end distance (130) under Max.
        assert_eq!(anchor_axis(200.0, 300.0, 20.0, 50.0, 80.0, Constraint::Max), 90.0);
        // … and its center offset under Center.
        assert_eq!(anchor_axis(200.0, 300.0, 20.0, 50.0, 80.0, Constraint::Center), 55.0);
    }
}
