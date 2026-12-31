use super::*;
use vangogh_schema::{InstanceData, override_key, override_path};

fn claims(unit: &str, path: &str, field: &str) -> bool {
    // A whole layout write can own both sizing axes. A dotted write can
    // only claim its own axis or the complete inherited layout field.
    unit == field || unit.strip_prefix(path).is_some_and(|s| s.is_empty() || s.starts_with('.'))
}

impl Draft {
    /// A replay needs the original override intent before the first batch.
    /// Other evidence, including the original base values, is restored after.
    pub fn reviewing(live: &Doc, evidence: &Dependencies) -> Self {
        let mut d = Self::new(live);
        d.dependencies.override_units.clone_from(&evidence.override_units);
        d
    }

    /// Go on staging a saved suggestion that still fits `live` ([`Draft::check_inputs`]): replay its
    /// inputs on this, and the evidence for old and new edits alike is recorded from `live`. What only
    /// the command that placed or laid out a layer could measure is kept as it was.
    pub fn resumed(live: &Doc, evidence: &Dependencies) -> Self {
        let mut d = Self::reviewing(live, evidence);
        d.dependencies.placements.clone_from(&evidence.placements);
        d.dependencies.layouts.clone_from(&evidence.layouts);
        d.original = Some(std::sync::Arc::new(live.clone()));
        d
    }

    /// Old proposals and wired component properties carry an explicit
    /// instance write. If it was omitted, the instance pass may have put
    /// the original value straight back. Never acknowledge that as an edit.
    pub(super) fn lost_instance_edit(
        &self,
        node: &Node,
        path: &str,
        requested: &serde_json::Value,
        original: &serde_json::Value,
    ) -> bool {
        if (node.instance.is_none() && node.instance_source.is_none()) || requested == original {
            return false;
        }
        let unit = override_path(path);
        if !crate::overridable(&unit, node.instance_source.is_none()) || !self.doc.inherits(node.id, &unit) {
            return false;
        }
        let Some(owner) = self.doc.outer_instance(node.id) else { return false };
        if self.base.get(&owner).is_some_and(|paths| paths.contains_key("instance")) {
            return false;
        }
        self.doc
            .get(node.id)
            .is_some_and(|n| crate::path::get(&serde_json::to_value(n).expect("a node serializes"), path) == *original)
    }
}

impl Dependencies {
    /// A legacy override list or a wired property is an explicit instance
    /// write. Splitting it from the values it owns can either revert a
    /// selected value or register an override the reviewer rejected.
    pub(super) fn instance_links(&self, live: &Doc, inputs: &[Op], batches: &[usize]) -> Vec<(usize, usize)> {
        let metadata = |op: &Op| matches!(op, Op::Set { path, .. } if path == "instance");
        if !inputs.iter().any(metadata) {
            return vec![];
        }
        let mut links = BTreeMap::new();
        let mut end = 0;
        for &len in batches {
            let start = end;
            end += len;
            let batch = &inputs[start..end];
            if len < 2 || !batch.iter().any(metadata) {
                continue;
            }
            let owners: BTreeMap<_, _> = batch
                .iter()
                .enumerate()
                .filter_map(|(i, op)| {
                    if let Op::Set { id, path, value, .. } = op
                        && path == "instance"
                    {
                        return Some((*id, (start + i, value)));
                    }
                    None
                })
                .collect();
            for (i, op) in batch.iter().enumerate() {
                let Op::Set { id, path, .. } = op else { continue };
                // Pre-link files have no saved source path. Live membership
                // can require a joint decision, never grant an override.
                let source: Vec<_> = if let Some(original) = &self.links {
                    original
                        .get(id)
                        .into_iter()
                        .flatten()
                        .filter_map(|link| match link {
                            Binding::Source(id) => Some(*id),
                            _ => None,
                        })
                        .collect()
                } else {
                    live.get(*id).and_then(|node| node.instance_source.clone()).unwrap_or_default()
                };
                let key = override_key(&source);
                let field = override_path(path);
                let wired = source
                    .last()
                    .and_then(|id| self.definitions.get(id).map(AsRef::as_ref).or_else(|| live.get(*id)))
                    .and_then(|node| node.component_property_references.as_deref())
                    .and_then(|refs| match field.as_str() {
                        "text" | "text.characters" => refs.characters.as_deref(),
                        "visible" => refs.visible.as_deref(),
                        _ => None,
                    });
                let ancestors = std::iter::successors(Some(*id), |id| match self.positions.get(id) {
                    Some((parent, _)) => *parent,
                    None if self.links.is_none() => live.get(*id)?.parent,
                    None => None,
                });
                for ancestor in ancestors.take(crate::MAX_TREE_DEPTH + 1) {
                    let Some(&(owner, data)) = owners.get(&ancestor) else { continue };
                    if ancestor == *id && path == "instance" {
                        continue;
                    }
                    let owns =
                        data.get("overrides").and_then(|v| v.get(&key)).and_then(|v| v.as_array()).is_some_and(
                            |list| list.iter().filter_map(|v| v.as_str()).any(|u| claims(u, path, &field)),
                        );
                    if owns || wired.is_some_and(|k| data.get("componentProperties").and_then(|v| v.get(k)).is_some()) {
                        links.insert(start + i, owner);
                        break;
                    }
                }
            }
        }
        // A wired value inside a nested instance also has an outer owner.
        links
            .iter()
            .map(|(&i, &owner)| {
                let chain = std::iter::successors(Some(owner), |i| links.get(i).copied());
                (i, chain.take(crate::MAX_TREE_DEPTH + 1).last().unwrap_or(owner))
            })
            .collect()
    }

    pub(in crate::draft) fn remember_overrides(&mut self, recorded: BTreeMap<NodeId, Vec<String>>) {
        for (id, units) in recorded {
            self.override_units.entry(id).or_default().extend(units);
        }
    }

    pub(in crate::draft) fn apply_overrides(&self, doc: &Doc, tx: &mut Transaction) {
        if self.override_units.is_empty() {
            return;
        }
        let mut owners = BTreeMap::<NodeId, InstanceData>::new();
        for op in &tx.ops {
            let Op::Set { id, path, .. } = op else { continue };
            let Some(units) = self.override_units.get(id) else { continue };
            let field = override_path(path);
            let mut edits = units.iter().filter(|unit| claims(unit, path, &field)).peekable();
            if edits.peek().is_none() {
                continue;
            }
            let Some(owner) = doc.outer_instance(*id) else { continue };
            let Some(data) = doc.get(owner).and_then(|n| n.instance.as_deref()) else { continue };
            let source = doc.get(*id).and_then(|n| n.instance_source.as_deref()).unwrap_or_default();
            let current = owners.entry(owner).or_insert_with(|| data.clone());
            let values = current.overrides.entry(override_key(source)).or_default();
            values.extend(edits.cloned());
            values.sort();
            values.dedup();
        }
        // A command that explicitly swaps, resets or wires the instance owns
        // its metadata. Only ordinary property edits get generated ownership.
        for op in &tx.ops {
            if let Op::Set { id, path, .. } = op
                && path == "instance"
            {
                owners.remove(id);
            }
        }
        tx.ops.extend(owners.into_iter().map(|(id, data)| Op::set(id, "instance", data)));
    }
}
