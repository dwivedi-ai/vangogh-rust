//! `find_layers`: the in-app AI's tool and vangogh-mcp's, one implementation.

use vangogh_doc::{Doc, Query};
use vangogh_schema::NodeId;

#[derive(Debug, Clone, PartialEq)]
pub enum FindError {
    /// `within` is outside the read roots.
    Unreadable,
    /// The selector doesn't parse: a message the model can act on.
    Invalid(String),
}

/// Run `q` on `doc`, never naming layers outside `read_roots` (`None` = all readable), and format
/// one line per match: id, kind, name, where it is, hidden, the start of its text.
pub fn find_layers(doc: &Doc, q: &Query, read_roots: Option<&[NodeId]>) -> Result<String, FindError> {
    let readable = |id: NodeId| read_roots.is_none_or(|r| r.contains(&id) || doc.ancestors(id).any(|a| r.contains(&a)));
    if let Some(w) = q.within
        && !readable(w)
    {
        return Err(FindError::Unreadable);
    }
    let limit = q.limit.unwrap_or(vangogh_doc::QUERY_LIMIT).min(vangogh_doc::QUERY_LIMIT_MAX);
    let invalid = |e: vangogh_doc::SelectorError| FindError::Invalid(format!("invalid_selector: {e}"));
    let hits: Vec<NodeId> = match (read_roots, q.within) {
        // Searching the whole file under a read scope searches each readable subtree.
        (Some(roots), None) => {
            let mut all = vec![];
            for r in roots {
                all.extend(doc.query(&Query { within: Some(*r), ..q.clone() }).map_err(invalid)?);
            }
            all.truncate(limit);
            all
        }
        _ => doc.query(q).map_err(invalid)?,
    };
    if hits.is_empty() {
        return Ok("no layers match".into());
    }
    let mut lines: Vec<String> = hits
        .iter()
        .filter_map(|id| doc.get(*id))
        .map(|n| {
            let kind = if doc.is_screen(n.id) { "screen".to_string() } else { format!("{:?}", n.kind).to_lowercase() };
            let parent = n
                .parent
                .filter(|p| readable(*p))
                .and_then(|p| doc.get(p))
                .map(|p| format!(" in “{}” ({})", p.name, p.id))
                .unwrap_or_default();
            let hidden = if n.visible { "" } else { " [hidden]" };
            let text = n
                .text
                .as_ref()
                .map(|t| format!(": “{}”", t.characters.chars().take(60).collect::<String>()))
                .unwrap_or_default();
            format!("{} {kind} “{}”{parent}{hidden}{text}", n.id, n.name)
        })
        .collect();
    if hits.len() >= limit {
        lines.push(format!("(first {limit} matches; narrow the query or raise limit)"));
    }
    Ok(lines.join("\n"))
}
