//! How wide a font's running text is: the average advance per character, in em, which turns a
//! text box's width into characters per line (`reading/measure`).
//!
//! vangogh-lint does no I/O and has no font files, so this is an approximation with a known error:
//! - **Measured families** (the table): the mean advance width over a fixed English sample
//!   paragraph (letters, spaces, punctuation and a few digits at their natural frequency), read
//!   from each font's `hmtx` at weight 400, without kerning (kerning narrows Latin text by about
//!   1–2 %). Bold runs about 3–7 % wider (Inter +2.9 %, Merriweather +2.8 %, Geist +6.7 %, Noto
//!   Sans +6.2 % at 700), so weights ≥ 600 get +5 %.
//! - **Other families**: [`DEFAULT_ADVANCE`], from the top of the measured range of text faces
//!   (0.40–0.50 em) so the estimate errs toward fewer characters per line, i.e. toward silence.
//!   Condensed display faces (Instrument Serif 0.335) are much narrower: the integration can
//!   pass real metrics through [`crate::Provider::average_advance`] (the renderer has the fonts).
//!
//! Calibration: Merriweather 17 px in a 688 px column gives 688 / (17 × 0.477) ≈ 85 characters
//! per line here; ankit-site's rendered post column, measured in Chrome, is ≈ 82
//! (docs/research/design-skill-and-research-mode.md §A5): within 4 %.

/// Average advance (em) of families not in the table.
pub const DEFAULT_ADVANCE: f64 = 0.48;

/// Measured average advances (em, weight 400), by lowercase family name.
const MEASURED: &[(&str, f64)] = &[
    ("geist", 0.465),
    ("inter", 0.474),
    ("merriweather", 0.477),
    ("source serif 4", 0.444),
    ("source serif pro", 0.444),
    ("roboto", 0.442),
    ("open sans", 0.466),
    ("lato", 0.429),
    ("noto sans", 0.471),
    ("noto serif", 0.475),
    ("ibm plex sans", 0.447),
    ("poppins", 0.499),
    ("instrument serif", 0.335),
    // Metric-compatible pairs: Liberation Sans = Arial (≈ Helvetica), Liberation Serif = Times.
    ("arial", 0.443),
    ("helvetica", 0.443),
    ("helvetica neue", 0.443),
    ("liberation sans", 0.443),
    ("times new roman", 0.398),
    ("times", 0.398),
    ("liberation serif", 0.398),
];

/// Where an advance came from (reported in findings as evidence).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvanceSource {
    /// The provider measured the real font.
    Provider,
    /// The built-in table of measured families.
    Table,
    /// [`DEFAULT_ADVANCE`]: the family is unknown here.
    Default,
}

impl AdvanceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            AdvanceSource::Provider => "provider",
            AdvanceSource::Table => "table",
            AdvanceSource::Default => "default",
        }
    }
}

/// The built-in estimate of the average advance (em) of `family` at `weight`.
pub fn builtin_advance(family: &str, weight: u16) -> (f64, AdvanceSource) {
    let name = family.trim().to_ascii_lowercase();
    match MEASURED.iter().find(|(f, _)| *f == name) {
        Some((_, em)) => (if weight >= 600 { em * 1.05 } else { *em }, AdvanceSource::Table),
        None => (DEFAULT_ADVANCE, AdvanceSource::Default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_families_case_insensitive_and_bolder_is_wider() {
        assert_eq!(builtin_advance("Inter", 400), (0.474, AdvanceSource::Table));
        assert_eq!(builtin_advance(" merriweather ", 400).1, AdvanceSource::Table);
        assert!(builtin_advance("Inter", 700).0 > 0.474);
        assert_eq!(builtin_advance("Comic Neue", 400), (DEFAULT_ADVANCE, AdvanceSource::Default));
        // The default sits at the wide end of text faces: unknown fonts err toward fewer characters.
        assert!(MEASURED.iter().filter(|(f, _)| *f != "poppins").all(|(_, em)| *em <= DEFAULT_ADVANCE));
    }
}
