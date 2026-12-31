//! A declaration can precede its targets. Updates are JSON Merge Patches by
//! work ID. Only the engine supplies a measurement. A declaration can change a
//! requirement freely while the design meets it. One replaced while unmet still
//! applies at completion, so a person reviews it unless the design meets it.
use super::{Effect, LayoutCheck, WorkResult, layout::Measurements};
use crate::{RunConfig, Step, context::readable};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
};
use ts_rs::TS;
use vangogh_doc::{Doc, Op};
use vangogh_render::ImageSource;
use vangogh_schema::NodeId;

/// What a declaration asks of the final document. Prose is not measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Requirement {
    pub targets: Vec<NodeId>,
    pub check: LayoutCheck,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Commitment {
    pub id: String,
    pub expected: String,
    pub targets: Vec<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub check: Option<LayoutCheck>,
    /// The current requirement and every standing one, measured together.
    #[serde(default)]
    #[ts(optional, as = "Option<WorkResult>")]
    pub result: WorkResult,
    /// Earlier requirements that were unmet when the declaration replaced
    /// them. Completion measures them again on the final document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Requirement>>")]
    pub standing: Vec<Requirement>,
}

/// The same requirement. Independent groups are checked in any order.
fn same(a: Option<LayoutCheck>, a_targets: &[NodeId], b: Option<LayoutCheck>, b_targets: &[NodeId]) -> bool {
    a == b
        && if a.and_then(|c| c.children).is_some() {
            a_targets.len() == b_targets.len() && a_targets.iter().all(|t| b_targets.contains(t))
        } else {
            a_targets == b_targets
        }
}

impl Commitment {
    pub fn measured(&self) -> bool {
        self.check.is_some() || !self.standing.is_empty()
    }

    pub fn open(&self) -> bool {
        self.targets.is_empty() || (self.measured() && !matches!(self.result, WorkResult::Passed { .. }))
    }

    /// Open for a reason its author can act on: anything but a result only
    /// a person can confirm.
    pub fn unmet(&self) -> bool {
        self.open() && !matches!(self.result, WorkResult::Unseen { .. })
    }

    pub(super) fn invalidate(&mut self) {
        self.targets.clear();
        self.result = WorkResult::unverified("Recheck the updated design.");
    }

    /// Measuring is a read. Instances or other layers outside the write scope
    /// can be linked when readable, so an authorized edit's effect is checked.
    fn unavailable(&self, doc: &Doc, roots: Option<&[NodeId]>) -> Option<NodeId> {
        self.targets.iter().copied().find(|&id| doc.get(id).is_none() || !readable(doc, roots, id))
    }

    fn remeasure(&mut self, doc: &Doc, roots: Option<&[NodeId]>, images: &dyn ImageSource) {
        if self.unavailable(doc, roots).is_none() {
            self.result = self.measure(doc, roots, images);
        } else {
            self.invalidate();
        }
    }

    fn measure(&self, doc: &Doc, roots: Option<&[NodeId]>, images: &dyn ImageSource) -> WorkResult {
        if self.targets.is_empty() {
            return WorkResult::unverified("Link the resulting layers.");
        }
        let mut m = Measurements::new(doc, roots, images);
        if let Some(check) = self.check {
            check.measure_into(doc, &self.targets, &mut m);
        }
        for r in &self.standing {
            r.check.measure_into(doc, &r.targets, &mut m);
        }
        m.result()
    }

    /// Whether this declaration states the same requirement as `intended`.
    /// A declaration made before its targets adopts the ones linked later.
    pub(crate) fn restates(&self, intended: &Commitment) -> bool {
        self.id == intended.id
            && if intended.targets.is_empty() {
                self.check == intended.check
            } else {
                same(self.check, &self.targets, intended.check, &intended.targets)
            }
    }

    /// Requirements still in force after `next` replaces this declaration.
    /// Unmet includes unmeasurable, so hiding or removing a failing group
    /// cannot discharge it. Restating a standing requirement makes it current.
    fn standing_after(
        &self,
        next: &Commitment,
        doc: &Doc,
        roots: Option<&[NodeId]>,
        images: &dyn ImageSource,
    ) -> Vec<Requirement> {
        let mut standing = self.standing.clone();
        if let Some(check) = self.check
            && !self.targets.is_empty()
            && !same(self.check, &self.targets, next.check, &next.targets)
            && !standing.iter().any(|r| same(Some(r.check), &r.targets, self.check, &self.targets))
            && !matches!(check.measure(doc, &self.targets, roots, images), WorkResult::Passed { .. })
        {
            standing.push(Requirement { targets: self.targets.clone(), check });
        }
        standing.retain(|r| !same(Some(r.check), &r.targets, next.check, &next.targets));
        standing
    }

    /// Re-evaluate the actual selected edits before an agent accepts.
    pub fn satisfied_by(&self, doc: &Doc, images: &dyn ImageSource) -> bool {
        !self.open()
            && self.unavailable(doc, None).is_none()
            && (!self.measured() || matches!(self.measure(doc, None, images), WorkResult::Passed { .. }))
    }

    /// Keep the same compact diagnostics in tool feedback and external handoff.
    pub fn report(&self) -> String {
        let n = |x: f64| (x * 1e6).round() / 1e6;
        let mut report = match &self.result {
            WorkResult::Unverified { reason } => format!("{} · Unverified. {reason}", self.id),
            WorkResult::Unseen { layer, cause } => {
                format!(
                    "{} · Left for a person to check. {} Finish does not wait for it.",
                    self.id,
                    cause.describe(*layer)
                )
            }
            WorkResult::Passed { subjects } => {
                format!("{} · Layout passed ({subjects} {}).", self.id, if *subjects == 1 { "layer" } else { "layers" })
            }
            WorkResult::Failed { failures, examples, unverified, .. } => {
                let mut report = format!("{} · Layout failed ({failures}).", self.id);
                for ex in examples {
                    let unit = if ex.property == "count" { "" } else { " px" };
                    let _ = write!(report, "\n{} {}", ex.target, ex.property);
                    if let Some(id) = ex.against {
                        let _ = write!(report, " vs {id}");
                    }
                    let _ = write!(
                        report,
                        " is {}{unit}, expected {}{unit} ({:+}{unit}).",
                        n(ex.actual),
                        n(ex.expected),
                        n(ex.actual - ex.expected)
                    );
                }
                if let Some(reason) = unverified {
                    let _ = write!(report, "\nAlso unverified: {reason}");
                }
                report
            }
        };
        if matches!(self.result, WorkResult::Passed { .. }) {
            return report;
        }
        for r in &self.standing {
            let ids = r.targets.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
            let _ = write!(
                report,
                "\nStill required ({}; {ids}): it was unmet when the declaration replaced it. If it was mistaken, \
                 list it in remaining with why, for the person who reviews it.",
                r.check
            );
        }
        report
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    id: String,
    expected: Option<String>,
    targets: Option<Vec<String>>,
    /// A merge patch, read from the raw input to tell null from absence.
    #[serde(default)]
    #[allow(dead_code)]
    check: Option<serde::de::IgnoredAny>,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub(crate) struct WorkItems {
    items: BTreeMap<String, Commitment>,
    /// The corrected intent of each refused declaration, in order, and
    /// whether a later declaration restated it.
    refused: Vec<(Commitment, bool)>,
}

impl WorkItems {
    /// What the run had declared when its agent went on with it, measured on `doc`.
    pub(crate) fn declared(items: &[Commitment], doc: &Doc, cfg: &RunConfig) -> Self {
        let (roots, images) = (cfg.read_roots.as_deref(), cfg.images());
        let items = items.iter().cloned().map(|mut item| {
            item.remeasure(doc, roots, &images);
            (item.id.clone(), item)
        });
        WorkItems { items: items.collect(), refused: vec![] }
    }

    /// The same declarations as steps, which is where completion reads them.
    pub(crate) fn steps(&self) -> Vec<Step> {
        let step = |item: &Commitment| Step {
            effect: Effect::Work(Box::new(item.clone())),
            tool: "track_work".into(),
            input: Value::Null,
            ok: true,
            result: String::new(),
            summary: String::new(),
        };
        self.items.values().map(step).collect()
    }

    /// The declaration `input` makes, merged with the one it updates. A new
    /// declaration without prose is still a requirement; `record` refuses it.
    fn updated(&self, input: &Value) -> Result<Commitment, String> {
        let obj = input.as_object().ok_or("track_work input must be an object.")?;
        if let Some((key, _)) =
            obj.iter().find(|(k, v)| v.is_null() && matches!(k.as_str(), "id" | "expected" | "targets"))
        {
            return Err(format!("Omit {key} to retain the existing setting. Null is not supported."));
        }
        let Update { id, expected, targets, .. } =
            serde_json::from_value(input.clone()).map_err(|e| format!("Invalid track_work input. {e}"))?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
            return Err("Use letters, numbers, - or _ for a work ID.".into());
        }
        let prev = self.items.get(&id);
        let expected = expected.or_else(|| prev.map(|item| item.expected.clone())).unwrap_or_default();
        let expected = expected.trim();
        let prior = prev.and_then(|item| item.check);
        let check = match obj.get("check") {
            Some(patch) => LayoutCheck::patched(prior, patch)?,
            None => prior,
        };
        let targets = if let Some(targets) = targets {
            let mut seen = HashSet::new();
            targets
                .iter()
                .map(|s| {
                    let id = s
                        .parse::<NodeId>()
                        .ok()
                        .filter(|id| id.to_string() == *s)
                        .ok_or_else(|| format!("Use a canonical layer ID instead of {s:?}."))?;
                    if !seen.insert(id) {
                        return Err(format!("Duplicate target {id}. Link each layer once."));
                    }
                    Ok(id)
                })
                .collect::<Result<_, String>>()?
        } else {
            prev.map(|item| item.targets.clone()).unwrap_or_default()
        };
        Ok(Commitment {
            id,
            expected: expected.to_owned(),
            targets,
            check,
            result: WorkResult::default(),
            standing: vec![],
        })
    }

    pub(crate) fn record(&mut self, doc: &Doc, cfg: &RunConfig, input: &Value) -> Result<Commitment, String> {
        let (roots, images) = (cfg.read_roots.as_deref(), cfg.images());
        let mut item = self.updated(input)?;
        if item.check.is_none() {
            let kept = if self.items.contains_key(&item.id) {
                format!(" The recorded {} keeps its check.", item.id)
            } else {
                String::new()
            };
            return Err(format!(
                "Not recorded: {} has nothing to measure. Add a check, such as {{\"count\":3}}, {{\"align\":\"left\"}} \
                 or {{\"gapY\":8}}, with {{\"children\":true}} to measure a container's direct children. Leave out \
                 deliverables a check cannot measure.{kept}",
                item.id
            ));
        }
        if item.expected.is_empty() {
            return Err("track_work needs expected when declaring a deliverable.".into());
        }
        if let Some(id) = item.unavailable(doc, roots) {
            return Err(format!("Cannot link {id}. Choose a readable layer in this draft."));
        }
        if let Some(prev) = self.items.get(&item.id) {
            item.standing = prev.standing_after(&item, doc, roots, &images);
        }
        item.result = item.measure(doc, roots, &images);
        for (intent, restated) in &mut self.refused {
            *restated |= item.restates(intent) || (intent.check.is_none() && item.id == intent.id);
        }
        self.items.insert(item.id.clone(), item.clone());
        Ok(item)
    }

    /// The requirement a rejected declaration states, merged with the one it
    /// would have updated: as sent when only prose or a link was refused, else
    /// after its one mechanical correction. Never recorded as a declaration;
    /// `finish` waits until a later one restates it and it holds, or, when it
    /// can't be read at all, until its work ID is declared. A declaration with
    /// no check vanGogh knows states nothing to recover.
    pub(crate) fn correction(&mut self, input: &Value, schema: &Value) -> Option<Effect> {
        let corrected = || self.updated(&corrected_work(input, schema)?).ok();
        let intended = self.updated(input).ok().or_else(corrected);
        let checks = |k: &String| !schema["properties"]["check"]["properties"][k].is_null();
        let measures = match &intended {
            Some(item) => item.check.is_some(),
            None => input["check"].as_object().is_some_and(|check| check.keys().any(checks)),
        };
        let intended = intended.or_else(|| {
            let named = self.updated(&serde_json::json!({ "id": input["id"] })).ok()?;
            let expected = input["expected"].as_str().unwrap_or(&named.id).to_owned();
            Some(Commitment { check: None, targets: vec![], expected, ..named })
        })?;
        if !measures {
            return Some(Effect::WorkUnmeasured(intended.id));
        }
        self.refused.push((intended.clone(), false));
        Some(Effect::WorkRefused(Box::new(intended)))
    }

    /// Why `finish` is refused: declared deliverables still unmet for a
    /// reason their author can act on, and refused declarations whose intent
    /// was never declared again or no longer holds on `doc`. What only a person can confirm never holds it.
    pub(crate) fn unmet(&self, doc: &Doc, cfg: &RunConfig) -> Option<String> {
        let mut lines: Vec<String> = self.items.values().filter(|item| item.unmet()).map(Commitment::report).collect();
        let (roots, images) = (cfg.read_roots.as_deref(), cfg.images());
        for (intended, restated) in &self.refused {
            let current = self.items.get(&intended.id);
            if !restated {
                lines.push(format!(
                    "{} · Your declaration was refused and never made again. Declare it as you intended, with its \
                     check, or list it in remaining.",
                    intended.id
                ));
                continue;
            }
            if current.is_some_and(|c| c.restates(intended)) {
                continue; // Measured as the current declaration.
            }
            let mut intent = Commitment { standing: vec![], ..intended.clone() };
            if intent.targets.is_empty() {
                intent.targets = current.map(|c| c.targets.clone()).unwrap_or_default();
            }
            intent.result = if intent.unavailable(doc, roots).is_some() {
                WorkResult::unverified("A linked layer is unavailable.")
            } else {
                intent.measure(doc, roots, &images)
            };
            if intent.unmet() {
                lines.push(format!(
                    "{}\nThat is {} as you declared it after a refusal: it still applies.",
                    intent.report(),
                    intent.id
                ));
            }
        }
        if lines.is_empty() {
            return None;
        }
        let mut text = String::from("not finished: a deliverable you declared is not met.");
        for line in lines {
            let _ = write!(text, "\n{line}");
        }
        text.push_str(
            "\nChange the design or the declaration, then call finish again. If you cannot finish it, list it in \
             remaining.",
        );
        Some(text)
    }

    /// Remeasure the linked groups an edit can change. A subject's geometry
    /// depends on its own subtree and its ancestors. Its presence depends on
    /// every layer composed with it under the same export root: a later
    /// sibling can cover it, a page colour can swallow it. Derived edits
    /// include reflow and component propagation. A removal or move may affect
    /// a former parent, and a font change may have no edit at all: then all
    /// linked groups are resampled. Finish always remeasures.
    pub(crate) fn after_edit(
        &mut self,
        doc: &Doc,
        cfg: &RunConfig,
        ops: &[Op],
        fonts_changed: bool,
        message: &mut String,
    ) {
        let mut linked = self.items.values_mut().filter(|item| item.measured() && !item.targets.is_empty()).peekable();
        if linked.peek().is_none() {
            return;
        }
        let affected: Option<HashSet<_>> = if fonts_changed {
            None
        } else {
            ops.iter()
                .map(|op| match op {
                    Op::Move { .. } | Op::Delete { .. } => None,
                    _ => Some(op.target()),
                })
                .collect()
        };
        let (roots, images) = (cfg.read_roots.as_deref(), cfg.images());
        let containers: HashSet<_> = affected.iter().flatten().flat_map(|&id| doc.ancestors(id)).collect();
        for item in linked {
            if let Some(changed) = &affected
                && !item.targets.iter().chain(item.standing.iter().flat_map(|r| &r.targets)).any(|&id| {
                    changed.contains(&id)
                        || doc.ancestors(id).any(|a| changed.contains(&a))
                        || containers.contains(&id)
                        || vangogh_render::composition_root(doc, roots, id).is_some_and(|r| containers.contains(&r))
                })
            {
                continue;
            }
            let result = if item.unavailable(doc, roots).is_some() {
                WorkResult::unverified("A linked layer is unavailable. Update targets.")
            } else {
                item.measure(doc, roots, &images)
            };
            if item.result != result {
                item.result = result;
                let _ = write!(message, "\n{}", item.report());
            }
        }
    }

    /// The last recorded state of each declaration, remeasured on `doc`.
    pub(super) fn final_items(
        steps: &[Step],
        doc: Option<&Doc>,
        roots: Option<&[NodeId]>,
        images: &dyn ImageSource,
    ) -> Vec<Commitment> {
        let mut items: BTreeMap<String, Commitment> = BTreeMap::new();
        for step in steps {
            match &step.effect {
                Effect::Work(item) if step.ok => drop(items.insert(item.id.clone(), (**item).clone())),
                // Open until it is declared again, also when its author goes on with the run.
                Effect::WorkRefused(item) => items.entry(item.id.clone()).or_insert((**item).clone()).invalidate(),
                _ => {}
            }
        }
        items
            .into_values()
            .map(|mut item| {
                match doc {
                    Some(doc) => item.remeasure(doc, roots, images),
                    None => item.invalidate(),
                }
                item
            })
            .collect()
    }
}

/// One misspelled field has a single possible spelling in this command.
/// Do not change it implicitly. The retry must supply the correct field.
fn misspelt(input: &Value, schema: &Value) -> Option<(String, String)> {
    let fields = schema["properties"].as_object()?;
    let args = input.as_object()?;
    let mut unknown = args.keys().filter(|k| !fields.contains_key(*k));
    let from = unknown.next()?;
    if unknown.next().is_some() || !from.is_ascii() || from.len() < 2 {
        return None;
    }
    let mut candidates = fields.keys().filter(|k| {
        if !k.is_ascii() || k.len().abs_diff(from.len()) > 1 || args.contains_key(*k) {
            return false;
        }
        let prefix = k.bytes().zip(from.bytes()).take_while(|(a, b)| a == b).count();
        k.get((prefix + 1).min(k.len())..) == from.get((prefix + 1).min(from.len())..)
            || k.get(prefix..) == from.get(prefix + 1..)
            || k.get(prefix + 1..) == from.get(prefix..)
            || (k.len() == from.len()
                && prefix + 1 < k.len()
                && k.as_bytes()[prefix] == from.as_bytes()[prefix + 1]
                && k.as_bytes()[prefix + 1] == from.as_bytes()[prefix]
                && k[prefix + 2..] == from[prefix + 2..])
    });
    let to = candidates.next()?;
    candidates.next().is_none().then(|| (from.clone(), to.clone()))
}

/// The one unambiguous correction of a malformed declaration: a misspelled
/// check field, numbers sent as strings, duplicate targets. Never run: it only
/// names the intent a later declaration must restate. Preserve IDs, order and values.
fn corrected_work(input: &Value, schema: &Value) -> Option<Value> {
    let mut retry = input.clone();
    if let Some(check) = retry.get_mut("check").filter(|c| c.is_object()) {
        if let Some((from, to)) = misspelt(check, &schema["properties"]["check"]) {
            let fields = check.as_object_mut()?;
            let value = fields.remove(&from)?;
            fields.insert(to, value);
        }
        for name in ["count", "gapX", "gapY"] {
            if let Some(value) = check.get_mut(name)
                && let Some(number) = value.as_str().and_then(|s| s.parse().ok())
            {
                *value = Value::Number(number);
            }
        }
    }
    if let Some(ids) = retry.get_mut("targets").and_then(Value::as_array_mut) {
        let mut seen = HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
    }
    (retry != *input).then_some(retry)
}
