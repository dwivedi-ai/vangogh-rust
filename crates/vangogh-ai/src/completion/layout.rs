//! Measure only relationships an agent names. Layout boxes are axis-aligned
//! in page space. Paint effects and child order inferred from coordinates
//! would each change the meaning of a specified gap.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use vangogh_doc::Doc;
use vangogh_geometry::Rect;
use vangogh_lint::heuristics::{has_visible_fill, has_visible_stroke};
use vangogh_render::{ImageSource, Unavailable};
use vangogh_schema::{Node, NodeId, NodeKind, Paint};

fn shown(n: &Node) -> bool {
    n.visible && n.opacity > 0. && n.mask.is_none()
}

/// Rectangular clips are cumulative. Touching an edge leaves no visible area.
/// A mask shapes other layers and is never independently visible.
fn visible_box(doc: &Doc, id: NodeId, mut area: Rect) -> Option<Rect> {
    for a in doc.ancestors(id) {
        let p = doc.get(a).filter(|p| shown(p))?;
        if p.clips_content {
            area = area.intersection(&doc.world_bounds(a)?);
            if area.w <= 0. || area.h <= 0. {
                return None;
            }
        }
    }
    Some(area)
}

fn draws(n: &Node) -> bool {
    match n.kind {
        NodeKind::Slice | NodeKind::Group => false,
        NodeKind::Line => has_visible_stroke(n),
        NodeKind::Text => n.text.as_ref().is_some_and(|t| {
            t.nonblank_spans()
                .any(|s| s.style.and_then(|r| r.fills.as_ref()).unwrap_or(&n.fills).iter().any(Paint::is_drawn))
        }),
        _ => has_visible_fill(n) || has_visible_stroke(n),
    }
}

/// A structural command may create an empty parent. Its children, when
/// measured as subjects, must supply their own paint evidence.
pub(super) fn present(doc: &Doc, id: NodeId) -> bool {
    let Some(n) = doc.get(id).filter(|n| shown(n)) else { return false };
    (n.kind.is_container() || draws(n)) && visible_box(doc, id, doc.world_bounds(id).unwrap_or_default()).is_some()
}

/// Absorb transform roundoff without snapping authored subpixel offsets.
const EPSILON: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Alignment {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
    FirstBaseline,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
#[ts(export)]
pub struct LayoutCheck {
    /// Each target supplies one independent group in document order.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub children: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub align: Option<Alignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gap_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gap_y: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Difference {
    pub target: NodeId,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub against: Option<NodeId>,
    pub property: String,
    pub expected: f64,
    pub actual: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
#[ts(export)]
pub enum WorkResult {
    Passed {
        subjects: usize,
    },
    /// Concrete differences outrank missing evidence. `unverified` names what
    /// else could not be measured, so both remain actionable.
    Failed {
        subjects: usize,
        failures: usize,
        examples: Vec<Difference>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        unverified: Option<String>,
    },
    Unverified {
        reason: String,
    },
    /// Nothing measured failed and nothing the author can change is
    /// missing, but the check needs what `layer` shows and this host could
    /// not draw it: only a person can confirm it.
    Unseen {
        layer: NodeId,
        cause: MissingEvidence,
    },
}

/// Why the pixels a check needs could not be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MissingEvidence {
    /// An image drawn with the layer could not be loaded.
    Image,
    /// This run may not read the layer.
    Unreadable,
    /// The layer could not be drawn.
    Undrawable,
}

impl MissingEvidence {
    /// Why what `layer` shows cannot be checked, as a sentence.
    pub(super) fn describe(self, layer: NodeId) -> String {
        match self {
            Self::Image => {
                format!("An image drawn with {layer} could not be loaded, so what it shows cannot be checked.")
            }
            Self::Unreadable => format!("This run cannot read {layer}, so what it shows cannot be checked."),
            Self::Undrawable => format!("{layer} could not be drawn, so what it shows cannot be checked."),
        }
    }
}

/// Why a subject cannot be measured, by who can act on it.
#[derive(Debug, Clone)]
enum Unmeasured {
    /// The author can change the design or the declaration.
    Fix(String),
    /// Only a person can look.
    Look(MissingEvidence),
}

impl Default for WorkResult {
    fn default() -> Self {
        Self::unverified("No measurement recorded.")
    }
}

impl WorkResult {
    pub(super) fn unverified(reason: impl Into<String>) -> Self {
        Self::Unverified { reason: reason.into() }
    }
}

impl Alignment {
    fn coordinate(self, doc: &Doc, id: NodeId, b: Rect) -> Option<(&'static str, f64)> {
        Some(match self {
            Self::Left => ("left", b.x),
            Self::CenterX => ("centerX", b.center().x),
            Self::Right => ("right", b.right()),
            Self::Top => ("top", b.y),
            Self::CenterY => ("centerY", b.center().y),
            Self::Bottom => ("bottom", b.bottom()),
            Self::FirstBaseline => {
                let world = doc.world_transform(id);
                if world.b.abs() > EPSILON {
                    return None;
                }
                let y = vangogh_render::text_ink(doc.get(id)?)?.first_baseline?;
                ("firstBaseline", world.d * f64::from(y) + world.f)
            }
        })
    }
}

/// One accumulator for every requirement of a work item. Each subject's
/// presence is measured once, however many requirements name it.
pub(super) struct Measurements<'a> {
    subjects: std::collections::HashSet<NodeId>,
    /// Overlapping requirements compare some pairs twice. Count each once.
    compared: std::collections::HashSet<(NodeId, Option<NodeId>, String, u64)>,
    failures: usize,
    examples: Vec<Difference>,
    unverified: Option<String>,
    /// The first subject only a person can confirm.
    unseen: Option<(NodeId, MissingEvidence)>,
    composition: vangogh_render::Composition<'a>,
    shown: std::collections::HashMap<NodeId, Result<Rect, Unmeasured>>,
}

impl<'a> Measurements<'a> {
    pub(super) fn new(doc: &'a Doc, roots: Option<&'a [NodeId]>, images: &'a dyn ImageSource) -> Self {
        Self {
            subjects: Default::default(),
            compared: Default::default(),
            failures: 0,
            examples: vec![],
            unverified: None,
            unseen: None,
            composition: vangogh_render::Composition::new(doc, images, roots),
            shown: Default::default(),
        }
    }

    /// A subject's page-space box, when it clearly adds to the rendered
    /// design: noticeably in every renderer. Layout boxes alone are
    /// satisfied by empty or hidden layers.
    fn subject(&mut self, doc: &Doc, id: NodeId) -> Result<Rect, Unmeasured> {
        use Unmeasured::{Fix, Look};
        let composition = &self.composition;
        self.shown
            .entry(id)
            .or_insert_with(|| {
                let b = doc
                    .world_bounds(id)
                    .filter(|b| b.w > 0. && b.h > 0. && [b.x, b.y, b.right(), b.bottom()].iter().all(|v| v.is_finite()))
                    .ok_or_else(|| Fix(format!("{id} has no measurable box.")))?;
                match composition.layer(id) {
                    Ok(c) if c.visible > 0 => Ok(b),
                    Ok(c) if c.faint > 0 => Err(Fix(format!(
                        "{id} is too faint to rely on: none of its pixels clearly differ from what is behind it, \
                         and renderers can disagree at this contrast. Raise its contrast with the backdrop."
                    ))),
                    Ok(_) => Err(Fix(format!(
                        "{id} adds no visible pixels to the rendered design. Check its paint against the backdrop, \
                         and any clip, mask or layer drawn over it."
                    ))),
                    Err(Unavailable::ShapesOthers) => Err(Fix(format!(
                        "{id} only shapes other layers, as a mask, a layer inside one or a boolean operand, and \
                         shows nothing of its own. Link the layers it shapes."
                    ))),
                    Err(Unavailable::Image) => Err(Look(MissingEvidence::Image)),
                    Err(Unavailable::Unreadable) => Err(Look(MissingEvidence::Unreadable)),
                    Err(Unavailable::Undrawable) => Err(Look(MissingEvidence::Undrawable)),
                }
            })
            .clone()
    }

    fn compare(&mut self, target: NodeId, against: Option<NodeId>, property: &str, expected: f64, actual: f64) {
        if (expected - actual).abs() <= EPSILON
            || !self.compared.insert((target, against, property.into(), expected.to_bits()))
        {
            return;
        }
        self.failures += 1;
        if self.examples.len() < 4 {
            self.examples.push(Difference { target, against, property: property.into(), expected, actual });
        }
    }

    fn missing(&mut self, reason: String) {
        self.unverified.get_or_insert(reason);
    }

    fn unmeasured(&mut self, id: NodeId, why: Unmeasured) {
        match why {
            Unmeasured::Fix(reason) => self.missing(reason),
            Unmeasured::Look(cause) => {
                self.unseen.get_or_insert((id, cause));
            }
        }
    }

    /// What the author can act on outranks what only a person can confirm.
    pub(super) fn result(self) -> WorkResult {
        let subjects = self.subjects.len();
        match (self.failures, self.unverified, self.unseen) {
            (0, Some(reason), _) => WorkResult::Unverified { reason },
            (0, None, Some((layer, cause))) => WorkResult::Unseen { layer, cause },
            (0, None, None) => WorkResult::Passed { subjects },
            (failures, unverified, unseen) => WorkResult::Failed {
                subjects,
                failures,
                examples: self.examples,
                unverified: unverified.or_else(|| unseen.map(|(layer, cause)| cause.describe(layer))),
            },
        }
    }
}

impl LayoutCheck {
    fn pairwise(&self) -> bool {
        self.align.is_some() || self.gap_x.is_some() || self.gap_y.is_some()
    }

    /// Apply a JSON Merge Patch (RFC 7396): a field set to null is removed and
    /// omitted fields are retained. Validate the merged requirement only.
    pub(super) fn patched(previous: Option<Self>, patch: &Value) -> Result<Option<Self>, String> {
        const FIELDS: [&str; 5] = ["children", "count", "align", "gapX", "gapY"];
        let fields = match patch {
            Value::Null => return Ok(None),
            Value::Object(fields) if !fields.is_empty() => fields,
            _ => return Err("check must be an object with at least one field, or null to remove it.".into()),
        };
        if let Some(key) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "Invalid track_work input. unknown field `{key}`, expected one of `children`, `count`, `align`, `gapX`, `gapY`"
            ));
        }
        let Ok(Value::Object(mut merged)) = serde_json::to_value(previous.unwrap_or_default()) else {
            unreachable!("a check serializes as an object")
        };
        for (key, value) in fields {
            if value.is_null() {
                merged.remove(key);
            } else {
                merged.insert(key.clone(), value.clone());
            }
        }
        let mut next: Self =
            serde_json::from_value(Value::Object(merged)).map_err(|e| format!("Invalid track_work input. {e}"))?;
        // Independent groups are opt-in. False and absent mean the same.
        next.children = next.children.filter(|&c| c);
        if next == Self::default() {
            return Ok(None);
        }
        if next.count.is_none() && !next.pairwise() {
            return Err("check needs align, gapX, gapY or count.".into());
        }
        if next.pairwise() && next.count.is_some_and(|n| n < 2) {
            return Err("Alignment and gaps need a count of at least two.".into());
        }
        Ok(Some(next))
    }

    pub(super) fn measure(
        &self,
        doc: &Doc,
        targets: &[NodeId],
        roots: Option<&[NodeId]>,
        images: &dyn ImageSource,
    ) -> WorkResult {
        let mut m = Measurements::new(doc, roots, images);
        self.measure_into(doc, targets, &mut m);
        m.result()
    }

    /// An unmeasurable group or layer never hides differences found elsewhere.
    pub(super) fn measure_into(&self, doc: &Doc, targets: &[NodeId], m: &mut Measurements<'_>) {
        if targets.is_empty() {
            return m.missing("Link the layers to measure.".into());
        }
        if self.children == Some(true) {
            for &id in targets {
                if !doc.get(id).is_some_and(|n| n.kind.is_container()) || doc.page_of(id).is_none() || !present(doc, id)
                {
                    m.missing(format!("{id} needs a visible container on a page."));
                    continue;
                }
                // Hidden layers take no part in the rendered sequence or in layout.
                let shown: Vec<_> =
                    doc.children(id).iter().copied().filter(|&c| doc.get(c).is_some_and(shown)).collect();
                self.group(doc, id, &shown, m);
            }
        } else {
            self.group(doc, targets[0], targets, m);
        }
    }

    fn group(&self, doc: &Doc, owner: NodeId, ids: &[NodeId], m: &mut Measurements<'_>) {
        if let Some(count) = self.count {
            m.compare(owner, None, "count", count as f64, ids.len() as f64);
        } else if ids.len() < 2 {
            return m.missing(format!("Need at least two layers to compare at {owner}."));
        }
        let page = doc.page_of(owner);
        let mut anchor = None;
        // Gaps are between measured neighbours only. Never bridge a layer
        // that could not be measured.
        let mut prev: Option<(NodeId, Rect)> = None;
        for &id in ids {
            if page.is_none() || doc.page_of(id) != page {
                m.missing(format!("{id} needs to be on the same page as {owner}."));
                prev = None;
                continue;
            }
            let b = match m.subject(doc, id) {
                Ok(b) => b,
                Err(why) => {
                    m.unmeasured(id, why);
                    prev = None;
                    continue;
                }
            };
            m.subjects.insert(id);
            if let Some(align) = self.align {
                match align.coordinate(doc, id, b) {
                    Some((name, coord)) => {
                        let (first, expected) = *anchor.get_or_insert((id, coord));
                        m.compare(id, Some(first), name, expected, coord);
                    }
                    None => m.missing(format!("No horizontal first text baseline on {id}.")),
                }
            }
            if let Some((against, p)) = prev {
                if let Some(gap) = self.gap_x {
                    m.compare(id, Some(against), "gapX", gap, b.x - p.right());
                }
                if let Some(gap) = self.gap_y {
                    m.compare(id, Some(against), "gapY", gap, b.y - p.bottom());
                }
            }
            prev = Some((id, b));
        }
    }
}

impl std::fmt::Display for LayoutCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = vec![];
        if self.children == Some(true) {
            parts.push("children".to_owned());
        }
        if let Some(n) = self.count {
            parts.push(format!("count {n}"));
        }
        if let Some(a) = self.align {
            parts.push(format!(
                "align {}",
                serde_json::to_value(a).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
            ));
        }
        if let Some(g) = self.gap_x {
            parts.push(format!("gapX {g}"));
        }
        if let Some(g) = self.gap_y {
            parts.push(format!("gapY {g}"));
        }
        f.write_str(&parts.join(", "))
    }
}
