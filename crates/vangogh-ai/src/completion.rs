//! Shared outcome policy. Execution, evidence and what the person subsequently
//! does with the proposed changes are independent facts.
use crate::{
    Step, Stop,
    verify::{Verification, blocking},
};
mod effect;
mod layout;
mod refused;
mod work;
pub use effect::Effect;
pub use layout::{Alignment, Difference, LayoutCheck, MissingEvidence, WorkResult};
pub use refused::{Refusal, Refused, unmade};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
pub(crate) use work::WorkItems;
pub use work::{Commitment, Requirement};

/// Submission shared by the model's `finish`, the MCP client and the external run endpoint.
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Submission {
    pub summary: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remaining: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resolved: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
}

/// A problem the check found that its author left on purpose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct Kept {
    pub layers: Vec<vangogh_schema::NodeId>,
    pub why: String,
}

/// Whether `kept` answers for a problem on `id`: it names the layer or one it is in.
pub(crate) fn answered(kept: &[Kept], doc: &vangogh_doc::Doc, id: vangogh_schema::NodeId) -> bool {
    kept.iter().any(|k| k.layers.iter().any(|&l| l == id || doc.is_ancestor(l, id)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum WorkState {
    /// The model supplied a response. This makes no claim about canvas edits.
    Answered,
    /// An explicit submission passed checks against this draft and base.
    Checked,
    Partial,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkReceipt {
    pub execution: String,
    pub state: WorkState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Commitment>>")]
    pub commitments: Vec<Commitment>,
    pub remaining: Vec<String>,
    pub resolved: Vec<String>,
    /// Identifies where the checks were made, even after later manual review.
    #[ts(type = "number | null")]
    pub base: Option<u64>,
    /// Problems left on purpose, with the reasons: a person sees them before anything is applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Kept>>")]
    pub kept: Vec<Kept>,
    /// Refused changes that no later step made, and refused submissions over a problem that
    /// was not shown to be fixed: its layer was removed or hidden, or can't be measured now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Refused>>")]
    pub refused: Vec<Refused>,
}

impl WorkReceipt {
    pub fn may_apply(&self) -> bool {
        self.state == WorkState::Checked
            && !self.commitments.iter().any(Commitment::open)
            && self.kept.is_empty()
            && self.refused.is_empty()
    }

    /// Add what an earlier stint of this run left, `before` steps ago, unless `steps` settled it.
    pub fn carry(
        &mut self,
        earlier: &[Refused],
        before: usize,
        steps: &[Step],
        doc: &vangogh_doc::Doc,
        report: Option<&Verification>,
    ) {
        self.refused.iter_mut().for_each(|r| r.step += before);
        // The gate goes on with the earlier problems, so this stint's own refusal names them too.
        let answered = refused::settled(steps, report) || self.refused.iter().any(|r| r.flagged);
        let left = |r: &Refused| match r.flagged {
            true => (!answered).then(|| r.clone()),
            false => r.change.left(steps, doc).map(|change| Refused { change, ..r.clone() }),
        };
        self.refused.splice(0..0, earlier.iter().filter_map(left));
        self.hold_resolved();
    }

    /// Work with something refused in it finishes no earlier request.
    fn hold_resolved(&mut self) {
        if !self.refused.is_empty() {
            self.resolved.clear();
        }
    }

    pub fn invalidate(&mut self) {
        if self.state == WorkState::Checked {
            self.state = WorkState::Unverified;
        }
        self.resolved.clear();
        for item in &mut self.commitments {
            item.invalidate();
        }
    }
}

/// Check promised artifact references against the *last* draft. A later deletion
/// or a stale ID cannot supply evidence. This does not judge visual quality.
/// It loads no image pixels: a measured subject that an image paint reaches
/// stays unverified. A host with the run's images uses [`decide_scoped`].
pub fn decide(
    stop: &Stop,
    steps: &[Step],
    draft: Option<&vangogh_doc::Draft>,
    evidence: Option<&Verification>,
    base: Option<u64>,
) -> WorkReceipt {
    decide_scoped(stop, steps, draft, evidence, base, None, &vangogh_render::NoImages)
}

/// The whole draft still determines whether it is safe to apply. A receipt
/// shared with an agent may name only the layers it could read. `images`
/// supplies image pixels for measuring what the final design shows.
pub fn decide_scoped(
    stop: &Stop,
    steps: &[Step],
    draft: Option<&vangogh_doc::Draft>,
    evidence: Option<&Verification>,
    base: Option<u64>,
    roots: Option<&[vangogh_schema::NodeId]>,
    images: &dyn vangogh_render::ImageSource,
) -> WorkReceipt {
    let items = WorkItems::final_items(steps, draft.map(vangogh_doc::Draft::view), roots, images);
    let current = evidence
        .filter(|report| draft.is_some_and(|d| Some(d.base_version()) == base && report.matches_stamp(d.stamp())));
    let mut resources = vec![];
    if let Some((d, report)) = draft.zip(current) {
        let mut outside = false;
        resources = crate::fonts::missing_notes(report.lint.new.iter().filter(|f| {
            if !blocking(f) || !crate::fonts::missing_resource(f) {
                return false;
            }
            let visible = crate::context::readable(d.view(), roots, f.node_id);
            outside |= !visible;
            visible
        }));
        if outside {
            resources.push("Text outside this run’s read scope needs a font review.".into());
        }
    }
    let kept: Vec<Kept> =
        submitted(steps).and_then(|s| serde_json::from_value(s.input["kept"].clone()).ok()).unwrap_or_default();
    let clean = draft.zip(current).is_some_and(|(d, report)| {
        !report.lint.new.iter().any(|f| blocking(f) && !answered(&kept, d.view(), f.node_id))
    });
    let changed = draft.is_some_and(|d| !d.is_empty());
    let mut receipt = assess(stop, steps, changed, clean, base, items, resources);
    receipt.kept = kept;
    receipt.refused = draft.map(|d| refused::unmade(steps, d.view())).unwrap_or_default();
    receipt.refused.extend(refused::unsettled(steps, current));
    receipt.refused.sort_by_key(|r| r.step);
    receipt.hold_resolved();
    if receipt.commitments.iter().any(|c| c.measured())
        && (stop.early().is_some()
            || draft.is_none_or(|d| Some(d.base_version()) != base || (!d.is_empty() && current.is_none())))
    {
        receipt.invalidate();
    }
    if let Some(draft) = draft.filter(|d| !d.is_empty())
        && let Some(note) = stale_text(inspections(steps), draft.view())
    {
        receipt.invalidate();
        receipt.remaining.push(note);
    }
    receipt
}

/// Real PNG deliveries. A reference to an earlier image is not new evidence.
pub fn inspections(steps: &[Step]) -> impl Iterator<Item = &crate::snapshot::Observation> + Clone {
    steps.iter().filter_map(|step| match &step.effect {
        Effect::Snapshot { view, delivered: true } if step.ok => Some(view.as_ref()),
        _ => None,
    })
}

/// A font can change pixels without changing layout. Tool feedback and
/// completion must use the same evidence, including after unrelated edits.
pub(crate) fn stale_text<'a>(
    mut images: impl Iterator<Item = &'a crate::snapshot::Observation> + Clone,
    doc: &vangogh_doc::Doc,
) -> Option<String> {
    let mut stale = std::collections::BTreeSet::new();
    while let Some(text) = images.next() {
        stale.extend(text.unrefreshed(doc, images.clone()));
    }
    if stale.is_empty() {
        return None;
    }
    let ids = stale.iter().take(8).map(ToString::to_string).collect::<Vec<_>>().join(", ");
    Some(format!("Fonts changed after the snapshot. Inspect the updated text on {ids}."))
}

fn submitted(steps: &[Step]) -> Option<&Step> {
    steps.iter().rev().find(|s| s.tool == "finish" && s.ok)
}

/// `clean`: this draft was checked, and its author answered for every problem it adds.
fn assess(
    stop: &Stop,
    steps: &[Step],
    changed: bool,
    clean: bool,
    base: Option<u64>,
    commitments: Vec<Commitment>,
    resources: Vec<String>,
) -> WorkReceipt {
    let submitted = submitted(steps);
    let values = |field: &str| -> Vec<String> {
        submitted
            .and_then(|s| s.input[field].as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    };
    let mut remaining = values("remaining");
    remaining.extend(resources);
    let state = if stop.early().is_some()
        || !remaining.is_empty()
        || commitments.iter().any(Commitment::unmet)
        || steps.iter().any(|s| s.tool == "pending_update")
    {
        WorkState::Partial
    } else if commitments.iter().any(Commitment::open) {
        // Only what this host could not draw is open: a person must look.
        WorkState::Unverified
    } else if !changed && submitted.is_none() && steps.iter().any(|s| matches!(s.effect, Effect::Refused(_))) {
        WorkState::Unverified
    } else if !changed {
        WorkState::Answered
    } else if matches!(stop, Stop::Finished) && submitted.is_some() && clean {
        WorkState::Checked
    } else {
        WorkState::Unverified
    };
    let resolved = if matches!(stop, Stop::Finished)
        && state != WorkState::Unverified
        && !commitments.iter().any(|c| c.measured() && c.open())
    {
        values("resolved")
    } else {
        Vec::new()
    };
    WorkReceipt {
        execution: stop.label(),
        state,
        remaining,
        resolved,
        base,
        commitments,
        kept: vec![],
        refused: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_clean_submission_is_eligible_for_auto_apply() {
        let submitted = [Step {
            effect: Default::default(),
            tool: "finish".into(),
            ok: true,
            input: serde_json::json!({"summary":"Submitted."}),
            result: String::new(),
            summary: String::new(),
        }];
        let eligible = |stop: Stop, clean| assess(&stop, &submitted, true, clean, Some(1), vec![], vec![]).may_apply();
        assert!(!assess(&Stop::Finished, &[], true, true, Some(1), vec![], vec![]).may_apply());
        assert!(eligible(Stop::Finished, true));
        assert!(!eligible(Stop::EndTurn, true));
        assert!(!eligible(Stop::Finished, false));
        assert!(!eligible(Stop::Budget("calls".into()), true));
        let step = Step {
            effect: Default::default(),
            tool: "finish".into(),
            input: serde_json::json!({"remaining":["Draw list"]}),
            ok: true,
            result: String::new(),
            summary: String::new(),
        };
        assert_eq!(assess(&Stop::Finished, &[step], true, true, Some(1), vec![], vec![]).state, WorkState::Partial);
    }
}
