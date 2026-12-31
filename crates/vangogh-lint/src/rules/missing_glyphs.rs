//! An available family can still leave missing characters after fallback.

use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::index::Ctx;
use serde_json::{Value, json};

pub const ID: &str = "typography/missing-glyphs";

pub struct MissingGlyphs;

impl MissingGlyphs {
    const EXAMPLES: usize = 8;

    /// Compare complete sets in memory. Keep examples and the true total on
    /// the wire, including for an unusually long combining sequence.
    pub fn compact(data: &mut Value) {
        let Some(codes) = data.get_mut("missingGlyphs").and_then(Value::as_array_mut) else { return };
        codes.truncate(Self::EXAMPLES);
        for code in codes {
            if let Value::String(text) = code {
                Self::limit_cluster(text);
            }
        }
    }

    // A glyph cluster can contain a long sequence of combining characters.
    fn limit_cluster(cluster: &mut String) {
        if let Some((end, _)) = cluster.match_indices(' ').nth(Self::EXAMPLES - 1) {
            cluster.truncate(end);
            cluster.push('…');
        }
    }

    pub fn summary(codes: &[String]) -> String {
        Self::describe(codes.iter().map(String::as_str), codes.len())
    }

    pub fn from_finding(data: &Value) -> Option<String> {
        let codes = data.get("missingGlyphs")?.as_array()?;
        let total = data["missingCount"].as_u64().unwrap_or(codes.len() as u64) as usize;
        Some(Self::describe(codes.iter().filter_map(Value::as_str), total))
    }

    fn describe<'a>(codes: impl Iterator<Item = &'a str>, total: usize) -> String {
        let mut examples = String::from("Missing glyphs for ");
        for (i, code) in codes.take(Self::EXAMPLES).enumerate() {
            if i > 0 {
                examples.push_str(", ");
            }
            let mut cluster = code.to_owned();
            Self::limit_cluster(&mut cluster);
            examples.push_str(&cluster);
        }
        if total > Self::EXAMPLES {
            examples.push_str(&format!(" and {} more", total - Self::EXAMPLES));
        }
        examples
    }
}

impl Rule for MissingGlyphs {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Missing glyphs",
            description: "Some characters have no glyph even after font fallback. Choose a family that supports the affected characters or install the required font. Preserve the original text.",
            severity: Severity::Warning,
            category: Category::Accessibility,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for n in cx.nodes().iter().filter(|n| n.in_scope && n.visible && n.opacity > 0.0 && !n.clipped_out()) {
            let Some(t) = n.node.text.as_ref() else { continue };
            // The bundled fallback covers printable ASCII. Ordinary labels
            // need no shaping pass to check character coverage.
            if t.characters.bytes().all(|c| matches!(c, b' '..=b'~' | b'\t' | b'\n' | b'\r')) {
                continue;
            }
            let Some(ink) = cx.rendered_text(n.id()) else { continue };
            if ink.missing.is_empty() {
                out.passed(n.id());
                continue;
            }
            let data =
                json!({"missingGlyphs":ink.missing,"missingCount":ink.missing.len(),"drawnFamilies":ink.families});
            let summary = Self::summary(&ink.missing);
            out.push(Issue::new(
                n.id(),
                format!("{summary}. Install or choose a font covering these characters."),
                data,
            ));
        }
    }
}
