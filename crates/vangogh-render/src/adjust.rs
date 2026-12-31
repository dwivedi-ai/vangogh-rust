//! Image adjustments (P3.4b): exposure, contrast, saturation, temperature, tint, highlights and
//! shadows as one Skia colour filter — the schema's colour matrix, then its tone curve as a lookup
//! table (`vangogh_schema::ImageFilters`; the SVG canvas uses the same numbers).

use skia_safe::{ColorFilter, color_filters};
use vangogh_schema::ImageFilters;

/// The colour filter for an image paint's adjustments (`None` when they change nothing).
pub fn color_filter(f: &ImageFilters) -> Option<ColorFilter> {
    if f.is_neutral() {
        return None;
    }
    let matrix = color_filters::matrix_row_major(&f.color_matrix(), None);
    if !f.has_tone() {
        return Some(matrix);
    }
    let curve: [u8; 256] = std::array::from_fn(|i| (f.tone(i as f64 / 255.0) * 255.0).round() as u8);
    let tone = color_filters::table_argb(None, Some(&curve), Some(&curve), Some(&curve))?;
    // The matrix first, then the curve.
    tone.composed(matrix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_adjustments_add_no_filter() {
        assert!(color_filter(&ImageFilters::default()).is_none());
        assert!(color_filter(&ImageFilters { exposure: 0.5, ..Default::default() }).is_some());
        assert!(color_filter(&ImageFilters { shadows: -0.5, contrast: 0.2, ..Default::default() }).is_some());
    }
}
