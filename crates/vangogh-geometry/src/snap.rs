//! Snapping (P0.2.4): rounding to a grid, and picking the nearest of some candidates. The Rust
//! side's rounding rules (tidy up, auto-layout inference, the off-pixel lint) go through these;
//! the editor's own snapping is the web's `doc/snapping.ts`.

/// The whole-pixel grid.
pub const PIXEL: f64 = 1.0;

/// `v` rounded to the nearest multiple of `step` (halves away from zero, like `f64::round`). A
/// `step` that isn't positive and finite leaves `v` as it is.
pub fn round_to_grid(v: f64, step: f64) -> f64 {
    if step > 0.0 && step.is_finite() { (v / step).round() * step } else { v }
}

/// Whether `v` is within `tolerance` of the grid of `step` (never, for a step that isn't
/// positive and finite).
pub fn on_grid(v: f64, step: f64, tolerance: f64) -> bool {
    step > 0.0 && step.is_finite() && (v - round_to_grid(v, step)).abs() <= tolerance
}

/// The candidate nearest to `v`, if it's at most `threshold` away (ties: the first one).
pub fn nearest_within(v: f64, candidates: impl IntoIterator<Item = f64>, threshold: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for c in candidates {
        let d = (c - v).abs();
        if d <= threshold && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((c, d));
        }
    }
    best.map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_to_any_grid() {
        assert_eq!(round_to_grid(10.4, PIXEL), 10.0);
        assert_eq!(round_to_grid(10.5, PIXEL), 11.0);
        assert_eq!(round_to_grid(-10.5, PIXEL), -11.0, "halves away from zero");
        assert_eq!(round_to_grid(13.0, 8.0), 16.0);
        assert_eq!(round_to_grid(11.9, 8.0), 8.0);
        assert_eq!(round_to_grid(0.3, 0.25), 0.25);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(round_to_grid(10.4, bad), 10.4, "step {bad}");
        }
    }

    #[test]
    fn on_grid_allows_float_noise_only() {
        assert!(on_grid(16.004, 8.0, 0.01));
        assert!(!on_grid(16.5, 8.0, 0.01));
        assert!(!on_grid(16.0, 0.0, 0.01), "no grid");
    }

    #[test]
    fn picks_the_nearest_candidate_within_reach() {
        assert_eq!(nearest_within(10.0, [4.0, 12.0, 9.0], 1.5), Some(9.0));
        assert_eq!(nearest_within(10.0, [8.0, 12.0], 2.0), Some(8.0), "a tie goes to the first");
        assert_eq!(nearest_within(10.0, [8.0, 12.0], 1.9), None);
        assert_eq!(nearest_within(10.0, [], 5.0), None);
    }
}
