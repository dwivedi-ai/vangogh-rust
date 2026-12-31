//! Bounded, scope-aware navigation. Traverse pages and sections, never their
//! entire contents just to decide which boards to open.
use super::{Doc, Node, NodeId, NodeKind, attrs, excerpt, pages, tag};
use crate::agent::MAX_OUTLINE_CHARS;
use crate::context::readable;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write;
use vangogh_schema::ROOT_ID;

fn boards(doc: &Doc, roots: &[NodeId]) -> Vec<NodeId> {
    let mut seen = HashSet::new();
    let mut pending = roots.iter().rev().copied().collect::<Vec<_>>();
    let mut result = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        match doc.get(id).map(|n| n.kind) {
            Some(NodeKind::Document) => pending.extend(doc.pages().into_iter().rev()),
            Some(NodeKind::Page | NodeKind::Section) => pending.extend(doc.children(id).iter().rev().copied()),
            Some(_) => result.push(id),
            None => {}
        }
    }
    result
}

fn label(s: &str) -> String {
    let text: String = s.chars().take(80).collect();
    super::quote(&text).replace('<', "&lt;").replace('>', "&gt;")
}

fn summary(doc: &Doc, node: &Node, roots: Option<&[NodeId]>) -> String {
    let mut line = format!(
        "{} {} {} {}×{} ({} children)",
        node.id,
        tag(node),
        label(&node.name),
        super::num(node.size.w),
        super::num(node.size.h),
        doc.children(node.id).len()
    );
    if let Some(parent) = node.parent.filter(|&id| readable(doc, roots, id)).and_then(|id| doc.get(id)) {
        let _ = write!(line, " in {} {}", parent.id, label(&parent.name));
    }
    line
}

fn map(doc: &Doc, ids: &[NodeId], roots: Option<&[NodeId]>, offset: usize, limit: usize) -> Result<String, String> {
    if offset > 0 && offset >= ids.len() {
        return Err("invalid_args: board offset out of range".into());
    }
    let mut out = format!("{} boards · offset {offset}\n", ids.len());
    for (i, id) in ids.iter().enumerate().skip(offset) {
        let Some(n) = doc.get(*id) else { continue };
        let line = summary(doc, n, roots);
        if out.len() + line.len() + 100 > limit {
            let _ = writeln!(out, "{} omitted. get_outline view=map offset={i}", ids.len() - i);
            break;
        }
        let _ = writeln!(out, "{line}");
    }
    Ok(out)
}

fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// Preserve the original outline for small files. On large ones, spend the
/// same budget on an index and relevant boards, with document order for ties.
pub(crate) fn focused(doc: &Doc, roots: Option<&[NodeId]>, prompt: &str, recent: &[NodeId]) -> String {
    let ids = boards(doc, roots.unwrap_or(&[ROOT_ID]));
    if ids.len() <= 1 {
        return pages::overview(doc, roots, 3);
    }
    if ids.len() <= 6 && recent.is_empty() {
        let overview = pages::overview(doc, roots, 3);
        if overview.len() + super::MIN_LAYER_BYTES < MAX_OUTLINE_CHARS {
            return overview;
        }
    }
    let terms = words(prompt).collect::<HashSet<_>>();
    let mentioned = prompt
        .split(|c: char| !(c.is_ascii_digit() || c == ':'))
        .filter_map(|s| s.parse::<NodeId>().ok())
        .filter(|&id| readable(doc, roots, id))
        .collect::<HashSet<_>>();
    // A mention or a change may point to a deeply nested layer.
    let lineage = |ids: &HashSet<NodeId>| {
        ids.iter().flat_map(|&id| std::iter::once(id).chain(doc.ancestors(id))).collect::<HashSet<_>>()
    };
    let mentioned = lineage(&mentioned);
    let previous = lineage(&recent.iter().copied().filter(|&id| readable(doc, roots, id)).collect());
    let mut ranked = ids
        .iter()
        .filter_map(|&id| {
            let n = doc.get(id)?;
            let hits = words(&n.name).filter(|word| terms.contains(word)).count();
            let direct = mentioned.contains(&id);
            let changed = previous.contains(&id);
            (direct || hits > 0 || changed).then_some((id, (direct, hits, changed)))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|&(_, rank)| std::cmp::Reverse(rank));
    let mut out = map(doc, &ids, roots, 0, MAX_OUTLINE_CHARS / 4).expect("offset zero");
    if ranked.is_empty() {
        // Reserve room for recent additions even when the request says "that one".
        let split = ids.len().saturating_sub(2);
        let (first, last) = ids.split_at(split);
        ranked.extend(last.iter().rev().chain(first.iter().take(2)).map(|&id| (id, (false, 0, false))));
    }
    out.push_str("Focused outlines (use get_outline roots for related boards)\n");
    let count = ranked.len().min(6);
    for (i, (id, (_, _, changed))) in ranked.into_iter().take(count).enumerate() {
        if changed {
            let _ = writeln!(out, "Recent edit in {id}");
        }
        // Reuse space left over by small boards, including on the final read.
        let share = MAX_OUTLINE_CHARS.saturating_sub(out.len()) / (count - i);
        out.push_str(&excerpt(doc, id, Some(2), 0, share));
    }
    out
}

/// Nearby examples require an actual component link, shared role, or an
/// exact layer name in the same container. Never infer a rule from a color.
pub(crate) fn peers(doc: &Doc, selected: &[NodeId], roots: Option<&[NodeId]>) -> String {
    let mut out = String::new();
    for &id in selected.iter().take(6) {
        let Some(node) = doc.get(id) else { continue };
        let source = doc.go_to_main(id).filter(|&main| readable(doc, roots, main));
        if let Some(main) = source {
            let _ = writeln!(out, "{id} uses source {main}");
        }
        let Some(parent) = node.parent.filter(|&p| readable(doc, roots, p)) else { continue };
        let role = node.semantics.as_ref().and_then(|s| s.role.as_ref());
        let mut matches = doc.children(parent).iter().copied().filter_map(|other| {
            if id == other {
                return None;
            }
            let candidate = doc.get(other)?;
            if !candidate.visible || candidate.kind != node.kind {
                return None;
            }
            let reason = if source.is_some() && source == doc.go_to_main(other) {
                "same source"
            } else if role.is_some() && role == candidate.semantics.as_ref().and_then(|s| s.role.as_ref()) {
                "same role"
            } else if !node.name.is_empty() && node.name == candidate.name {
                "same name"
            } else {
                return None;
            };
            Some((other, reason))
        });
        for (other, reason) in matches.by_ref().take(3) {
            let _ = writeln!(out, "{id} · {reason} as {other} in {parent}");
        }
    }
    out
}

/// Compare authored attributes, including the presence or absence of a
/// binding. Keep differing content and identity separate from shared values.
fn properties(doc: &Doc, n: &Node) -> BTreeSet<String> {
    let mut fields = crate::ds::split_attrs(&attrs(doc, n))
        .into_iter()
        .filter(|a| !matches!(crate::ds::attr_key(a), "name" | "id"))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    if let Some(role) = n.semantics.as_ref().and_then(|s| s.role.as_ref()) {
        fields.insert(format!("role={role:?}"));
    }
    if let Some(instance) = &n.instance {
        fields.insert(format!("component={}", instance.component_id));
    }
    if let Some(bindings) = &n.bound_variables {
        fields.extend(bindings.iter().map(|(k, v)| format!("{k}→{v}")));
    }
    if let Some(modes) = &n.explicit_variable_modes {
        fields.extend(modes.iter().map(|(k, v)| format!("mode[{k}]={v}")));
    }
    fields
}

fn compare(doc: &Doc, ids: &[NodeId], roots: Option<&[NodeId]>, offset: usize) -> Result<String, String> {
    if offset >= ids.len() {
        return Err("invalid_args: comparison offset out of range".into());
    }
    let first = doc.get(ids[0]).expect("validated layer");
    let base = properties(doc, first);
    let mut out = format!("Compared to {} · shown attributes only · + added, - removed\n", first.id);
    for (i, &id) in ids.iter().enumerate().skip(offset) {
        let node = doc.get(id).expect("validated layer");
        let mut line = summary(doc, node, roots);
        let fields = if i == 0 { &base } else { &properties(doc, node) };
        if i == 0 {
            for a in &base {
                let _ = write!(line, " {a}");
            }
        } else {
            for a in fields.difference(&base) {
                let _ = write!(line, " +{a}");
            }
            for a in base.difference(fields) {
                let _ = write!(line, " -{a}");
            }
        }
        if line.len() + 256 > MAX_OUTLINE_CHARS {
            line = format!("{} · attributes too large, use get_node", summary(doc, node, roots));
        }
        if out.len() + line.len() + 128 > MAX_OUTLINE_CHARS {
            let _ = writeln!(out, "{} omitted. Repeat with offset={i}", ids.len() - i);
            break;
        }
        let _ = writeln!(out, "{line}");
    }
    Ok(out)
}

/// The embedded and standalone tools must apply identical visibility checks.
/// A revision identifies this exact response, independent of unrelated edits.
pub fn inspect(doc: &Doc, default: NodeId, args: &Value, roots: Option<&[NodeId]>) -> Result<String, String> {
    let view = match args.get("view") {
        None => "outline",
        Some(v) => v.as_str().ok_or("invalid_args: view must be a string")?,
    };
    let ids = match (args.get("root"), args.get("roots")) {
        (Some(_), Some(_)) => return Err("invalid_args: supply root or roots, not both".into()),
        (Some(root), None) => {
            vec![root.as_str().and_then(|s| s.parse().ok()).ok_or("invalid_args: root must be a layer ID")?]
        }
        (None, Some(v)) => {
            serde_json::from_value::<Vec<NodeId>>(v.clone()).map_err(|_| "invalid_args: roots must be layer IDs")?
        }
        (None, None) if view == "map" => roots.unwrap_or(&[ROOT_ID]).to_vec(),
        (None, None) => vec![default],
    };
    let mut unique = HashSet::new();
    if ids.is_empty() || ids.iter().any(|id| !unique.insert(*id)) {
        return Err("invalid_args: supply distinct layer IDs".into());
    }
    // Validate only the requested IDs. An unrelated default may have been
    // deleted during the run. Do not reveal whether a private ID exists.
    if let Some(allowed) = roots
        && ids.iter().any(|&id| !readable(doc, roots, id))
    {
        let names = allowed.iter().map(NodeId::to_string).collect::<Vec<_>>().join(", ");
        return Err(format!(
            "out_of_scope: outside what this project lets the AI read; you can read only {names} and what's inside"
        ));
    }
    if let Some(missing) = ids.iter().find(|&&id| doc.get(id).is_none()) {
        return Err(format!("not_found: node {missing} does not exist"));
    }
    let offset = pages::integer(args, "offset")?.unwrap_or_default();
    let result = match view {
        "map" => map(doc, &boards(doc, &ids), roots, offset, MAX_OUTLINE_CHARS - 96)?,
        "compare" => compare(doc, &ids, roots, offset)?,
        "outline" if ids.len() == 1 && args.get("ifRevision").is_none() && args.get("roots").is_none() => {
            return pages::read(doc, ids[0], args);
        }
        "outline" => {
            let share = (MAX_OUTLINE_CHARS - 96) / ids.len();
            if share < super::MIN_LAYER_BYTES {
                return Err("invalid_args: use fewer roots per read or view=compare".into());
            }
            let mut result = String::new();
            for id in ids {
                result.push_str(&pages::read_with_limit(doc, id, args, share)?);
            }
            result
        }
        _ => return Err("invalid_args: unknown outline view".into()),
    };
    let revision = format!("{:x}", Sha256::digest(result.as_bytes()));
    if args.get("ifRevision").and_then(Value::as_str) == Some(&revision) {
        return Ok(format!("unchanged {revision}"));
    }
    Ok(format!("revision {revision}\n{result}"))
}
