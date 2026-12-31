//! Writes that verify themselves (`docs/research/ai-design-loop.md` § 3.2): a write tool's
//! result ends with the check the model would otherwise spend a turn on — the changed layers as
//! they are now (sizes measured with the real fonts, auto layout resolved) and the lint problems
//! the change fixed or introduced. With it, the model can `finish` in the same response as its
//! last change.

use crate::agent::RunConfig;
use std::collections::{BTreeSet, HashSet};
use vangogh_doc::{ChangeSummary, Doc, Op};
use vangogh_lint::{Finding, Severity};
use vangogh_schema::{NodeId, NodeKind};

/// Most characters of changed-layer outline a check shows.
pub const MAX_OUTLINE_CHARS: usize = 2_500;
/// Most new lint problems a check lists (the rest are counted).
pub const MAX_PROBLEMS: usize = 6;
/// Levels of a created subtree a check shows.
const CREATED_DEPTH: usize = 2;

/// A lint run on the layers a change touches, before or after it.
#[derive(Debug, Default)]
pub struct Lint {
    containers: Vec<NodeId>,
    findings: Vec<Finding>,
}

/// What a write's check found.
#[derive(Debug, Default, PartialEq)]
pub struct Check {
    /// Readable layer IDs in first-change order, with creations first.
    pub changed: Vec<NodeId>,
    /// The text appended to the write's result.
    pub text: String,
    /// New error-severity lint problems (a `finish` in the same response is
    /// refused over them). Author feedback is listed, never refused over.
    pub new_errors: Vec<(String, vangogh_lint::CheckTarget)>,
}

/// Include the original parents of deleted and moved layers. They can
/// expose siblings that need checking after the command.
pub fn touched(doc: &Doc, ops: &[Op]) -> Vec<NodeId> {
    let mut ids = crate::verify::changed_layers(doc, ops);
    ids.retain(|id| doc.get(*id).is_some());
    ids
}

/// The top-level layers (screens, frames, groups directly on a page or in a section) holding
/// `ids`, as far as the run may read them; a layer whose top-level container it may not read
/// stands for itself.
fn containers(doc: &Doc, cfg: &RunConfig, ids: &[NodeId]) -> Vec<NodeId> {
    let mut out = BTreeSet::new();
    for &id in ids {
        let Some(node) = doc.get(id) else { continue };
        if matches!(node.kind, NodeKind::Document | NodeKind::Page | NodeKind::Section) {
            continue;
        }
        let top = std::iter::once(id).chain(doc.ancestors(id)).find(|n| {
            doc.get(*n)
                .and_then(|n| n.parent)
                .and_then(|p| doc.get(p))
                .is_some_and(|p| matches!(p.kind, NodeKind::Page | NodeKind::Section | NodeKind::Document))
        });
        match top {
            Some(t) if cfg.can_read(doc, t) => {
                out.insert(t);
            }
            _ if cfg.can_read(doc, id) => {
                out.insert(id);
            }
            _ => {}
        }
    }
    // A layer outside any screen sees paint from the whole page. Only
    // include that context in feedback when the run may read it.
    let pages: HashSet<_> = ids.iter().filter_map(|id| doc.page_of(*id)).collect();
    for page in pages {
        if cfg.can_read(doc, page) {
            out.extend(vangogh_lint::rules::page_connectors(doc, page));
        }
    }
    out.into_iter().collect()
}

/// Lint the containers of `ids` (before a change: pass [`touched`]).
pub fn lint(doc: &Doc, cfg: &RunConfig, ids: &[NodeId]) -> Lint {
    let containers = containers(doc, cfg, ids);
    if containers.is_empty() {
        return Lint::default();
    }
    let mut report = vangogh_lint::lint_report(doc, Some(&containers), &cfg.lint, &crate::lint::LintProvider);
    crate::verify::silence_off_hints(&mut report, &cfg.rules);
    crate::lint::hide_unreadable(doc, cfg, &mut report.findings);
    Lint { containers, findings: report.findings }
}

/// The check after a change: `before` is [`lint`] of what it touched, before it applied.
pub fn after(doc: &Doc, cfg: &RunConfig, changes: &ChangeSummary, touched_before: &[NodeId], before: &Lint) -> Check {
    // A newly created layer can also move or resize in the same command.
    // Keep the first occurrence so the new subtree's root stays first.
    let mut seen = HashSet::new();
    let changed: Vec<NodeId> = changes
        .created
        .iter()
        .chain(changes.updated.keys())
        .chain(&changes.moved)
        .copied()
        .filter(|&id| seen.insert(id) && cfg.can_read(doc, id))
        .collect();

    // The compact outline shows each instance once, even when an edit to
    // its main changed many descendants. Keep the actual IDs in the result.
    seen.clear();
    let mut displayed: Vec<NodeId> = changed
        .iter()
        .filter_map(|&id| {
            let n = doc.get(id)?;
            let shown = if n.instance_source.is_some() { doc.outer_instance(id).unwrap_or(id) } else { id };
            (seen.insert(shown) && (shown == id || cfg.can_read(doc, shown))).then_some(shown)
        })
        .collect();

    // The changed layers as they are now: each created subtree once (from its top), then each
    // updated or moved layer's own line, in document order, up to the size cap.
    let mut created = seen;
    created.clear();
    created.extend(&changes.created);
    let mut lines = String::new();
    let mut left = 0usize;
    document_order(doc, &mut displayed);
    for &id in &displayed {
        if !created.is_empty() && doc.ancestors(id).any(|a| created.contains(&a)) {
            continue; // shown inside a created subtree
        }
        let room = MAX_OUTLINE_CHARS.saturating_sub(lines.len());
        if room < crate::outline::MIN_LAYER_BYTES {
            left += 1;
            continue;
        }
        let depth = if created.contains(&id) { CREATED_DEPTH } else { 0 };
        lines.push_str(&crate::outline::excerpt(doc, id, Some(depth), 0, room));
    }
    let mut out = String::new();
    if !lines.is_empty() {
        out.push_str("\nNow:\n");
        out.push_str(lines.trim_end());
        if left > 0 {
            out.push_str(&format!("\n{{/* … {left} more changed layers: read them with get_outline */}}"));
        }
    }
    if !changes.deleted.is_empty() {
        out.push_str(&format!("\nDeleted {} layer(s).", changes.deleted.len()));
    }

    // Lint the same containers (and any new top-level layer) again; report the difference.
    let mut ids = touched_before.to_vec();
    ids.extend(&displayed);
    let now = lint(doc, cfg, &ids);
    let (mut new, fixed) = crate::verify::delta(&before.findings, &now.findings);
    new.retain(|f| f.severity != Severity::Info);
    new.sort_by_key(|f| crate::lint::priority(f));
    let new_errors = new
        .iter()
        .filter(|f| f.severity == Severity::Error && !vangogh_lint::author_feedback(&f.rule))
        .map(|f| f.recheck())
        .collect();
    if !now.containers.is_empty() || !before.containers.is_empty() {
        // A finding can disappear because its subject went away or
        // became unmeasurable. Only the finish check confirms a repair.
        let fixed_text = match fixed {
            0 => String::new(),
            1 => "1 prior finding cleared, ".into(),
            n => format!("{n} prior findings cleared, "),
        };
        if new.is_empty() {
            out.push_str(&format!("\nLint: {fixed_text}no new problems."));
        } else {
            out.push_str(&format!("\nLint: {fixed_text}{} new problem(s):", new.len()));
            for note in crate::fonts::missing_notes(new.iter().copied()) {
                out.push_str(&format!("\n{note}"));
            }
            let mut others = new.iter().filter(|f| !crate::fonts::missing_resource(f));
            for f in others.by_ref().take(MAX_PROBLEMS) {
                out.push_str(&format!("\n{}", crate::lint::finding_line(f)));
            }
            let more = others.count();
            if more > 0 {
                out.push_str(&format!("\n(+{more} more: run_lint lists them)"));
            }
        }
    }
    Check { changed, text: out, new_errors }
}

/// Siblings are ordered by (index, id). Sort only the changed paths instead of visiting
/// every node and then linearly searching the results again for each changed layer.
fn document_order(doc: &Doc, ids: &mut [NodeId]) {
    ids.sort_by_cached_key(|id| {
        let mut path: Vec<_> = std::iter::once(*id)
            .chain(doc.ancestors(*id))
            .filter_map(|id| doc.get(id).map(|n| (&n.index, id)))
            .collect();
        path.reverse();
        path
    });
}
