//! Bounded design reads shared by embedded and standalone MCP tools.
use super::{Doc, Node, NodeId, excerpt};
use crate::agent::MAX_NODE_CHARS;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub(super) fn integer(args: &Value, key: &str) -> Result<Option<usize>, String> {
    args.get(key)
        .map(|n| {
            n.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("invalid_args: {key} must be a non-negative integer"))
        })
        .transpose()
}

/// Bounded overview for the first design message and the standalone MCP file picker.
pub fn overview(doc: &Doc, roots: Option<&[NodeId]>, depth: usize) -> String {
    let roots = roots.unwrap_or(&[vangogh_schema::ROOT_ID]);
    let share = crate::agent::MAX_OUTLINE_CHARS / roots.len().clamp(1, 6);
    let mut out = String::new();
    for id in roots.iter().take(6) {
        out.push_str(&excerpt(doc, *id, Some(depth), 0, share));
    }
    if roots.len() > 6 {
        let _ = writeln!(out, "{{/* … {} more readable roots; use find_layers and get_outline */}}", roots.len() - 6);
    }
    out
}

/// A page starts at a direct child of its root. Each omitted sibling range includes its
/// own parent and offset, so a caller can jump straight to it without rendering earlier pages.
pub fn read(doc: &Doc, root: NodeId, args: &Value) -> Result<String, String> {
    read_with_limit(doc, root, args, crate::agent::MAX_OUTLINE_CHARS)
}

pub(super) fn read_with_limit(doc: &Doc, root: NodeId, args: &Value, limit: usize) -> Result<String, String> {
    let depth = integer(args, "depth")?;
    let offset = integer(args, "offset")?.unwrap_or(0);
    if offset > 0 {
        let len = if root == vangogh_schema::ROOT_ID { doc.pages().len() } else { doc.children(root).len() };
        if offset >= len || depth == Some(0) {
            return Err(format!("invalid_args: no child at offset {offset} of {root} at this depth"));
        }
    }
    Ok(excerpt(doc, root, depth, offset, limit))
}

/// Whole nodes retain their original JSON shape. A larger node is split at UTF-8
/// boundaries, with a content revision so a read cannot mix parts of two versions.
pub fn read_node(node: &Node, args: &Value) -> Result<String, String> {
    let raw = serde_json::to_string(node).map_err(|e| format!("Could not read layer {}: {e}", node.id))?;
    text_page(raw, args, &node.id.to_string(), "get_node", "jsonPart")
}

/// Large reads (exact JSON or Markdown) use the same revision and offset contract.
pub(crate) fn text_page(raw: String, args: &Value, id: &str, tool: &str, part: &str) -> Result<String, String> {
    let offset = integer(args, "offset")?.unwrap_or(0);
    if offset != 0 && args.get("revision").is_none() {
        return Err(format!("invalid_args: supply the revision from the first {tool} response"));
    }
    if offset == 0 && args.get("revision").is_none() && raw.len() <= MAX_NODE_CHARS {
        return Ok(raw);
    }
    let revision = format!("{:x}", Sha256::digest(raw.as_bytes()));
    if let Some(previous) = args.get("revision")
        && previous.as_str() != Some(&revision)
    {
        return Err(format!("stale: content changed, restart {tool} without offset or revision"));
    }
    if offset >= raw.len() || !raw.is_char_boundary(offset) {
        return Err(format!("invalid_args: use a UTF-8 byte offset from {tool}'s nextOffset"));
    }

    let mut page = json!({
        "id": id, "revision": revision, "offset": offset,
        "totalBytes": raw.len(), "nextOffset": raw.len(), (part): ""
    });
    // Reserve the widest possible next offset. Count the JSON escape
    // overhead of Markdown (including control characters) before slicing.
    let mut room = MAX_NODE_CHARS.checked_sub(page.to_string().len()).ok_or("Record ID too long")?;
    let mut end = offset;
    for ch in raw[offset..].chars() {
        let cost = match ch {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\0'..='\u{1f}' => 6,
            _ => ch.len_utf8(),
        };
        if cost > room {
            break;
        }
        room -= cost;
        end += ch.len_utf8();
    }
    if end == offset {
        return Err("Record ID too long".into());
    }
    page[part] = json!(&raw[offset..end]);
    page["nextOffset"] = json!((end < raw.len()).then_some(end));
    Ok(page.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::{FractionalIndex, NodeKind, TextData};

    #[test]
    fn exact_layer_json_pages_cover_multibyte_and_escaped_text_and_detect_edits() {
        let mut node = Node::new(
            "1:2".parse().unwrap(),
            NodeKind::Text,
            Some("1:1".parse().unwrap()),
            FractionalIndex::first(),
            "Label",
        );
        node.text = Some(TextData { characters: "€ 💳 \"Pay\" \\ \n".repeat(1500), ..TextData::default() });
        let mut args = json!({});
        let mut bytes = String::new();
        let revision = loop {
            let result = read_node(&node, &args).unwrap();
            assert!(result.len() <= MAX_NODE_CHARS);
            let part: Value = serde_json::from_str(&result).unwrap();
            assert_eq!(part["id"], "1:2");
            assert_eq!(part["offset"], bytes.len());
            let fragment = part["jsonPart"].as_str().unwrap();
            assert!(!fragment.is_empty());
            bytes.push_str(fragment);
            if part["nextOffset"].is_null() {
                assert_eq!(part["totalBytes"], bytes.len());
                break part["revision"].clone();
            }
            assert_eq!(part["nextOffset"], bytes.len());
            args = json!({"offset":part["nextOffset"], "revision":part["revision"]});
        };
        assert_eq!(serde_json::from_str::<Node>(&bytes).unwrap(), node);
        assert!(read_node(&node, &json!({"offset":1})).is_err());
        let mid = bytes.find('💳').unwrap() + 1;
        assert!(read_node(&node, &json!({"offset":mid,"revision":revision})).is_err());
        assert!(read_node(&node, &json!({"offset":bytes.len(),"revision":revision})).is_err());
        node.name.push('!');
        assert!(read_node(&node, &args).unwrap_err().starts_with("stale"));
    }
}
