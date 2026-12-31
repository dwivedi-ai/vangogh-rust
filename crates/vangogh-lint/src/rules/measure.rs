//! `reading/measure`: running text set in lines too long to read comfortably.

use super::{px, quoted, round2};
use crate::config::Config;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::fonts::{AdvanceSource, builtin_advance};
use crate::heuristics::text_name;
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{NodeKind, TextResize};

pub const ID: &str = "reading/measure";

/// The measure the hint suggests: the middle of 45–75, Bringhurst's "ideal" 66.
const TARGET_CHARS: f64 = 66.0;

pub struct Measure;

impl Rule for Measure {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Reading measure",
            description: "Long text reads best at about 45–75 characters per line (Bringhurst; 55 balanced \
                          speed and comprehension in Dyson & Haselgrove 2001, though results vary by task). A \
                          hint when wrapping text (auto height or fixed size) that fills at least two lines runs \
                          longer than 75. Characters per line = box width ÷ (font size × the font's average \
                          character width + letter spacing): an estimate, from measured widths of common fonts \
                          (0.48 em for others) or the real font when the integration supplies it. Short text in \
                          a wide box isn't flagged: its lines are as long as its words.",
            severity: Severity::Info,
            category: Category::Layout,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "reading": config.reading })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let cfg = &cx.config.reading;
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            if !n.in_scope || !n.visible || n.node.kind != NodeKind::Text {
                continue;
            }
            let Some(td) = n.node.text.as_ref() else { continue };
            if td.resize == TextResize::AutoWidth || td.font_size <= 0.0 {
                continue;
            }
            let (em, source) = match cx.provider.average_advance(&td.font_family, td.font_weight, td.italic) {
                Some(em) if em.is_finite() && em > 0.0 => (em, AdvanceSource::Provider),
                _ => builtin_advance(&td.font_family, td.font_weight),
            };
            // East Asian wide characters (CJK, kana, hangul, fullwidth forms) are about 1 em each,
            // whatever the font's Latin advance: weigh them in by their share of the text.
            let (wide, all) = td
                .characters
                .chars()
                .filter(|c| !c.is_whitespace())
                .fold((0usize, 0usize), |(w, a), c| (w + is_wide(c) as usize, a + 1));
            let em = if all == 0 { em } else { em + (1.0 - em) * wide as f64 / all as f64 };
            let char_w = td.font_size * em + td.letter_spacing_px();
            let width = n.node.size.w;
            if !(char_w > 0.0 && width.is_finite()) {
                continue;
            }
            let cpl = width / char_w;
            if cpl <= cfg.max_chars_per_line {
                continue;
            }
            // Lines a paragraph fills at this measure; shorter paragraphs are as long as their words.
            let full: usize = td.characters.split('\n').map(|p| (p.trim().chars().count() as f64 / cpl) as usize).sum();
            if full < cfg.min_full_lines {
                continue;
            }
            let Some(label) = text_name(&td.characters) else { continue };
            let suggested = (TARGET_CHARS * char_w).round();
            let message = format!(
                "{} runs about {} characters per line ({} px wide at {} px {}). Check reading comfort \
                 for this script and medium. For Latin prose, try 45–75 characters, e.g. {} px (≈ {}).",
                quoted(&label),
                cpl.round(),
                px(width),
                px(td.font_size),
                td.font_family,
                px(suggested),
                TARGET_CHARS
            );
            let data = json!({
                "charsPerLine": cpl.round(),
                "maxCharsPerLine": cfg.max_chars_per_line,
                "comfortable": [45, 75],
                "width": round2(width),
                "fontSize": td.font_size,
                "fontFamily": td.font_family,
                "averageAdvance": (em * 1000.0).round() / 1000.0,
                "advanceSource": source.as_str(),
                "letterSpacing": round2(td.letter_spacing_px()),
                "fullLines": full,
                "suggestedWidth": suggested,
                "skillRule": "read-measure",
            });
            out.push(Issue::new(n.id(), message, data));
        }
    }
}

/// An East Asian Wide or Fullwidth character (Unicode UAX #11's main blocks): about 1 em wide.
fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F          // Hangul Jamo
        | 0x2E80..=0x303E        // CJK radicals, punctuation
        | 0x3041..=0x33FF        // kana, CJK symbols
        | 0x3400..=0x4DBF        // CJK extension A
        | 0x4E00..=0x9FFF        // CJK unified ideographs
        | 0xA000..=0xA4CF        // Yi
        | 0xAC00..=0xD7A3        // Hangul syllables
        | 0xF900..=0xFAFF        // CJK compatibility ideographs
        | 0xFE30..=0xFE4F        // CJK compatibility forms
        | 0xFF00..=0xFF60        // fullwidth forms
        | 0xFFE0..=0xFFE6
        | 0x20000..=0x3FFFD) // CJK extensions B–
}
