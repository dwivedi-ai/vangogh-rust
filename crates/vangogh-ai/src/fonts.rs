//! Read-only font discovery. Face selection and sample shaping use the same
//! renderer as the canvas. Browsing names never scans all installed styles.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;
use vangogh_render::fonts;
use vangogh_schema::TextData;

/// The bundled catalog (`scripts/google-fonts-catalog.mjs` regenerates it): listed offline.
static GOOGLE_CATALOG: &str = include_str!("../assets/google-fonts.json");

#[derive(Deserialize, Serialize, Clone)]
pub struct GoogleFamily {
    pub family: String,
    pub category: String,
    /// "400", "400i", …
    pub styles: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<Value>,
}

pub fn google_catalog() -> &'static [GoogleFamily] {
    static PARSED: OnceLock<Vec<GoogleFamily>> = OnceLock::new();
    PARSED.get_or_init(|| {
        #[derive(Deserialize)]
        struct Catalog {
            families: Vec<GoogleFamily>,
        }
        serde_json::from_str::<Catalog>(GOOGLE_CATALOG).map(|c| c.families).unwrap_or_default()
    })
}

/// The renderer generation restarts at zero. A saved preview and browser
/// font cache must also distinguish a different server or restarted process.
pub fn revision() -> String {
    static PROCESS: OnceLock<String> = OnceLock::new();
    let process = PROCESS.get_or_init(|| ulid::Ulid::generate().to_string());
    format!("{process}-{}", fonts::generation())
}

const PAGE: usize = 20;
const SAMPLE: usize = 256;

pub(super) fn tool() -> crate::messages::ToolDef {
    crate::messages::ToolDef {
        name: "find_fonts".into(),
        description: "Search installed and downloadable font families by query (omit to browse installed). Continue with offset=nextOffset and generation. Or check one exact family, weight, italic and variation axes. Add sample text to see the faces drawn and missing glyphs. Never installs fonts.".into(),
        input_schema: json!({
            "type":"object","additionalProperties":false,
            "properties":{
                "query":{"type":"string"},
                "offset":{"type":"integer","minimum":0},
                "generation":{"type":"integer","minimum":0},
                "family":{"type":"string"},
                "weight":{"type":"integer","minimum":1,"maximum":1000},
                "italic":{"type":"boolean"},
                "variations":{"type":"object","additionalProperties":{"type":"number"}},
                "sample":{"type":"string","maxLength":SAMPLE}
            }
        }),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    query: Option<String>,
    offset: Option<usize>,
    generation: Option<u64>,
    family: Option<String>,
    weight: Option<u16>,
    italic: Option<bool>,
    variations: Option<BTreeMap<String, f64>>,
    sample: Option<String>,
}

pub(super) fn find(input: &Value, default: Option<&str>) -> Result<Value, String> {
    let req: Request = serde_json::from_value(input.clone()).map_err(|err| err.to_string())?;
    let generation = fonts::generation();
    if req.generation.is_some_and(|g| g != generation) {
        return Err("Fonts changed. Start a new search without offset or generation.".into());
    }
    let mut answer = if let Some(family) = req.family {
        if req.query.is_some() || req.offset.is_some() {
            return Err("Use family for an exact check or query and offset to browse.".into());
        }
        let t = TextData {
            font_family: family,
            font_weight: req.weight.unwrap_or(400),
            italic: req.italic.unwrap_or(false),
            variations: req.variations,
            ..Default::default()
        };
        exact(t, req.sample)?
    } else {
        if req.weight.is_some() || req.italic.is_some() || req.variations.is_some() || req.sample.is_some() {
            return Err("Specify family to check weight, italic, variations or sample text.".into());
        }
        let offset = req.offset.unwrap_or(0);
        if offset > 0 && req.generation.is_none() {
            return Err("Pass the generation from the previous font search with offset.".into());
        }
        browse(req.query.as_deref().unwrap_or("").trim(), offset, generation)?
    };
    if generation != fonts::generation() {
        return Err("Fonts changed during lookup. Retry with the current fonts.".into());
    }
    answer["documentDefault"] = json!(default);
    answer["fallback"] = json!(fonts::BUNDLED_FAMILY);
    Ok(answer)
}

fn browse(query: &str, offset: usize, generation: u64) -> Result<Value, String> {
    let query = query.to_lowercase();
    let mut available = fonts::family_names();
    available.retain(|name| query.is_empty() || name.to_lowercase().contains(&query));
    let mut downloadable = Vec::new();
    if !query.is_empty() {
        let installed: HashSet<_> = available.iter().map(|name| name.to_lowercase()).collect();
        for entry in google_catalog() {
            let name = entry.family.to_lowercase();
            if name.contains(&query) && !installed.contains(&name) {
                downloadable.push(&entry.family);
            }
        }
    }
    let total = available.len() + downloadable.len();
    if offset > total {
        return Err(format!("offset {offset} exceeds {total} matches"));
    }
    let end = (offset + PAGE).min(total);
    Ok(json!({
        "generation":generation,"total":total,"nextOffset":(end<total).then_some(end),
        "available": &available[offset.min(available.len())..end.min(available.len())],
        "downloadable": &downloadable[offset.saturating_sub(available.len())..end.saturating_sub(available.len())],
    }))
}

fn exact(mut t: TextData, sample: Option<String>) -> Result<Value, String> {
    t.validate().map_err(|s| s.replace("fontWeight", "weight"))?;
    let resolved = fonts::resolve(&t.resolve(None)).ok_or("No renderable face available")?;
    let catalog = google_catalog().iter().find(|g| g.family.eq_ignore_ascii_case(&t.font_family));
    let actual = fonts::Face::from_typeface(&resolved.face);
    let axes = fonts::font_axes(&resolved.face);
    let mut answer = json!({
        "requested":{"family":t.font_family,"weight":t.font_weight,"italic":t.italic},
        "available":resolved.available,"downloadable":catalog.is_some(),
        "resolved":actual, "axes":axes,
    });
    if !resolved.available {
        answer["substitution"] = json!(actual.family);
        if let Some(entry) = catalog {
            answer["download"] = json!(entry);
        }
    }
    if let Some(variations) = &t.variations {
        answer["requested"]["variations"] = json!(variations);
        let unsupported: Vec<_> = variations
            .iter()
            .filter_map(|(tag, value)| {
                (!axes.iter().any(|a| &a.tag == tag && (a.min..=a.max).contains(&(*value as f32)))).then_some(tag)
            })
            .collect();
        if !unsupported.is_empty() {
            answer["unsupportedAxes"] = json!(unsupported);
        }
    }
    if let Some(sample) = sample {
        if sample.chars().count() > SAMPLE {
            return Err(format!("sample must have at most {SAMPLE} characters"));
        }
        t.characters = sample;
        let coverage = fonts::sample(&t);
        answer["drawn"] = json!(coverage.drawn);
        answer["missing"] = json!(coverage.missing);
    }
    Ok(answer)
}

pub(crate) fn missing_resource(f: &vangogh_lint::Finding) -> bool {
    matches!(f.rule.as_str(), "typography/missing-font" | "typography/missing-glyphs")
}

/// Compact repeated substitutions without losing the layer ids for inspection.
pub(crate) fn missing_notes<'a>(findings: impl Iterator<Item = &'a vangogh_lint::Finding>) -> Vec<String> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for finding in findings.filter(|f| missing_resource(f)) {
        let data = &finding.data;
        let note = if let Some(note) = vangogh_lint::rules::MissingGlyphs::from_finding(data) {
            note
        } else {
            let family = data["missingFamily"].as_str().unwrap_or_default();
            if data["drawnFamilies"].as_array().is_some_and(|f| !f.is_empty()) {
                format!("Missing font {family:?} (layer renders with {})", data["drawnFamilies"])
            } else {
                format!("Missing font {family:?} (default fallback {})", data["resolvedFamily"])
            }
        };
        groups.entry(note).or_default().push(finding.node_id);
    }
    notices(groups.into_iter())
}

pub(crate) fn notices(groups: impl ExactSizeIterator<Item = (String, Vec<vangogh_schema::NodeId>)>) -> Vec<String> {
    let count = groups.len();
    let mut notes = Vec::new();
    for (note, ids) in groups.take(6) {
        let mut shown = ids.iter().take(32).map(ToString::to_string).collect::<Vec<_>>().join(", ");
        if ids.len() > 32 {
            shown.push_str(&format!(" and {} more", ids.len() - 32));
        }
        notes.push(format!("{note} on {shown}."));
    }
    if count > 6 {
        notes.push(format!("{} more font changes. Check the affected layers.", count - 6));
    }
    notes
}
