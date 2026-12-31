use crate::cow_map::CowMap;
use crate::fractional::FractionalIndex;
use crate::ids::{NodeId, ROOT_ID};
use crate::node::{Node, NodeKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use ts_rs::TS;

/// File format tag written into every document snapshot.
pub const DOCUMENT_FORMAT: &str = "vangogh/0";

/// The colour space a document's colours are in (P3.8b, Figma's File ▸ Colour profile). Values
/// stay as they are when it changes (Figma's "assign"): the same numbers show more saturated in
/// Display P3. Images are converted into it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ColorProfile {
    #[default]
    Srgb,
    DisplayP3,
}

/// Document-wide settings, on the root node (`None` = the defaults).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DocumentData {
    #[serde(default)]
    pub color_profile: ColorProfile,
    /// Authoring default for future text. Existing layers store their own choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_font_family: Option<String>,
    /// The libraries enabled in this file (Figma's Libraries ▸ This file), in the order enabled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub libraries: Vec<EnabledLibrary>,
}

/// A library enabled in a file: the publishing file, and its name when it was enabled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EnabledLibrary {
    pub file_key: String,
    pub name: String,
}

/// A design file's content: a flat, normalized map of nodes. Tree structure is expressed only
/// by each node's `parent` + `index`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Document {
    pub format: String,
    // Copy-on-write (P0.4.15): a clone shares the map's chunks and every node (`Arc`), so drafts,
    // snapshots and undo records share all they don't change. Serialized as a plain map of nodes.
    #[schemars(with = "BTreeMap<NodeId, Node>")]
    #[ts(as = "BTreeMap<NodeId, Node>")]
    pub nodes: CowMap<NodeId, Arc<Node>>,
    /// The rules (`vangogh_doc::DERIVE_RULES`) its derived geometry — auto layout, group boxes,
    /// text sizes — is up to date with. Loading normalizes documents without it or with older
    /// rules and skips the ones already current (the full layout pass is most of a load).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub derived: Option<u32>,
}

impl Document {
    /// A new document with one empty page.
    pub fn new_with_page(page_name: &str) -> Document {
        let mut nodes = CowMap::new();
        let root = Node::new(ROOT_ID, NodeKind::Document, None, FractionalIndex("V".into()), "Document");
        let page_id = NodeId::new(0, 1);
        let page = Node::new(page_id, NodeKind::Page, Some(ROOT_ID), FractionalIndex::first(), page_name);
        nodes.insert(ROOT_ID, Arc::new(root));
        nodes.insert(page_id, Arc::new(page));
        Document { format: DOCUMENT_FORMAT.into(), nodes, derived: None }
    }

    pub fn root(&self) -> Option<&Node> {
        self.nodes.get(&ROOT_ID).map(|n| &**n)
    }

    /// The file's explicit choice, if any. A missing installed face is still
    /// a choice and must be retained when creating a layer.
    pub fn default_font_family(&self) -> Option<&str> {
        self.root()?.document.as_ref()?.default_font_family.as_deref()
    }

    /// The colour space its colours are in.
    pub fn color_profile(&self) -> ColorProfile {
        self.root().and_then(|r| r.document.as_ref()).map(|d| d.color_profile).unwrap_or_default()
    }
}
