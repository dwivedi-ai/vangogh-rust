//! A read-only review of the original inputs. This never constructs a private
//! document. The transaction still rechecks the evidence under the file lock.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use vangogh_schema::NodeId;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewConflicts {
    pub version: u64,
    pub pending: bool,
    pub recovered: bool,
    pub accepted_some: bool,
    pub blocked: BTreeMap<NodeId, &'static str>,
    pub stale: BTreeMap<NodeId, Vec<String>>,
    /// Omitted when every preview operation is a reviewable input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_indices: Option<Vec<usize>>,
    /// Pairs of input indices (dependent edit, owning review decision).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order_links: Vec<(usize, usize)>,
    /// An input may require a component elsewhere in the proposal.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub required_components: Vec<(usize, NodeId)>,
}

impl ReviewConflicts {
    fn linked_property(path: &str) -> bool {
        matches!(path, "autoLayout" | "instance" | "instance.componentId" | "transform" | "layout" | "boundVariables")
    }

    // A conversion or swap can be stale while an unrelated property
    // on the same layer remains valid. Created groups are indivisible.
    fn protect(&mut self, live: &Doc, op: &Op, why: &'static str) {
        let id = op.target();
        if let Op::Set { path, .. } = op
            && Self::linked_property(path)
            && live.get(id).is_some()
        {
            let paths = self.stale.entry(id).or_default();
            if !paths.iter().any(|p| p == path) {
                paths.push(path.to_string());
            }
        } else {
            self.blocked.entry(id).or_insert(why);
        }
    }
}

impl RunEntry {
    fn review_batches(&self) -> &[usize] {
        self.draft
            .as_ref()
            .map(Draft::batch_lengths)
            .or_else(|| self.loaded().map(|p| p.batches.as_slice()))
            .unwrap_or_default()
    }

    /// Check the actual split before accepting *or* rejecting. The journal
    /// can then recover exactly those picks, including pre-upgrade ones.
    pub(crate) fn check_split(&self, live: &Doc, picked: &[Vec<Op>]) -> Result<(), vangogh_commands::CommandError> {
        use vangogh_commands::CommandError;
        if picked.is_empty() {
            return Err(CommandError::invalid("none of those changes are in this suggestion"));
        }
        let inputs = self.inputs();
        let links = self.evidence().1.review_links(live, inputs, self.review_batches());
        if links.is_empty() {
            return Ok(());
        }
        fn key(op: &Op) -> Option<(NodeId, &str)> {
            match op {
                Op::Set { id, path, .. } => Some((*id, path)),
                _ => None,
            }
        }
        let selected: BTreeSet<_> = picked
            .iter()
            .flat_map(|batch| Draft::direct_inputs(batch, &[batch.len()]))
            .filter_map(|(_, op)| key(op))
            .collect();
        for (edit, owner) in links {
            let Some(field) = key(&inputs[edit]) else { continue };
            let Some(metadata) = key(&inputs[owner]) else { continue };
            if selected.contains(&field) != selected.contains(&metadata) {
                return Err(CommandError::new(
                    "conflict",
                    format!(
                        "Review {} on {} together with {} on {}, or decide the full proposal.",
                        field.1, field.0, metadata.1, metadata.0
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn review_conflicts(&self, live: &Doc) -> ReviewConflicts {
        let mut report = ReviewConflicts {
            version: live.version(),
            pending: self.info.status == RunStatus::AwaitingReview,
            recovered: self.pending.as_ref().is_some_and(|p| p.recovered),
            accepted_some: self.accepted_some,
            blocked: BTreeMap::new(),
            stale: BTreeMap::new(),
            input_indices: None,
            order_links: vec![],
            required_components: vec![],
        };
        let Some((preview, base)) = self.preview().filter(|_| report.pending) else { return report };
        let inputs = self.inputs();
        if inputs.len() != preview.len() {
            report.input_indices = Some(input_indices(inputs, preview).collect());
        }
        // Include materialized instance children, which need not have their
        // own Create in the input. They are created between staging batches.
        let created: BTreeSet<_> = preview
            .iter()
            .filter_map(|op| match op {
                Op::Create { node } => Some(node.id),
                _ => None,
            })
            .collect();
        let missing = |id| live.get(id).is_none() && !created.contains(&id);
        let (_, dependencies) = self.evidence();
        let batches = self.review_batches();
        let mut order_links = Draft::order_links(inputs, batches);
        let mut conflict = dependencies.conflict_checker(live, live, inputs, &order_links);
        let mut released = BTreeSet::new();
        let mut required = vec![];
        for (i, op) in inputs.iter().enumerate() {
            let id = op.target();
            if report.blocked.contains_key(&id) {
                continue;
            }
            if let Some(main) = dependencies.required_main(op) {
                required.push((i, main));
            }
            let issue = match op {
                Op::Create { .. } if live.get(id).is_some() && !released.remove(&id) => {
                    Some("The proposed layer ID is already in use.")
                }
                Op::Create { node } if node.parent.is_some_and(missing) => {
                    Some("The proposed parent layer was removed.")
                }
                Op::Move { parent, .. } if missing(*parent) => Some("The destination layer was removed."),
                _ if missing(id) => Some("The original layer was removed."),
                _ => conflict(i, op),
            };
            if let Some(why) = issue {
                let owner = match op {
                    Op::Move { .. } => order_links
                        .binary_search_by_key(&i, |&(child, _)| child)
                        .ok()
                        .map(|k| &inputs[order_links[k].1]),
                    _ => None,
                };
                report.protect(live, owner.unwrap_or(op), why);
            } else if matches!(op, Op::Delete { .. }) && !created.is_empty() {
                // Restore, flatten and outline can reuse an ID. Release only
                // the original subtree after its deletion passed review.
                released.extend(dependencies.deleted_ids(id).filter(|key| created.contains(key)));
            }
        }
        for (&id, paths) in base {
            if report.blocked.contains_key(&id) {
                continue;
            }
            let Some(node) = live.get(id) else { continue };
            let current = serde_json::to_value(node).expect("a node serializes");
            for (path, original) in paths {
                if vangogh_doc::path::get(&current, path) != *original {
                    let changed = report.stale.entry(id).or_default();
                    if !ReviewConflicts::linked_property(path) || !changed.contains(path) {
                        changed.push(path.clone());
                    }
                }
            }
        }
        for (i, main) in required {
            if !created.contains(&main) || report.blocked.contains_key(&main) {
                report.protect(live, &inputs[i], "The new component this change needs is unavailable.");
            } else {
                report.required_components.push((i, main));
            }
        }
        drop(conflict);
        order_links.extend(dependencies.review_links(live, inputs, batches));
        for &(child, owner) in &order_links {
            let id = inputs[child].target();
            let stale = matches!(&inputs[child], Op::Set { path, .. }
                if report.stale.get(&id).is_some_and(|paths| paths.iter().any(|p| p == path)));
            if stale || report.blocked.contains_key(&id) {
                report.protect(live, &inputs[owner], "A linked edit has a conflict.");
            }
        }
        report.order_links = order_links;
        report
    }
}
