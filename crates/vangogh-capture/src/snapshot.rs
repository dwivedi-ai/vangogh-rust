//! The capture driver's output (`tools/vangogh-lens/lens.mjs`): one CDP `DOMSnapshot.captureSnapshot`
//! per route × breakpoint plus what a snapshot lacks, indexed for the converter.

use serde::Deserialize;
use std::collections::HashMap;
use vangogh_geometry::Rect;

/// One capture file (`captures/<slug>@<width>.json`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureFile {
    pub url: String,
    pub width: f64,
    #[serde(default)]
    pub viewport_height: f64,
    #[serde(default)]
    pub doc_width: f64,
    pub doc_height: f64,
    #[serde(default)]
    pub title: String,
    /// Authored sizes per tagged element (`data-lens` index), in `spec_props` order.
    #[serde(default)]
    pub spec: Vec<Vec<Option<String>>>,
    #[serde(default)]
    pub spec_props: Vec<String>,
    pub style_props: Vec<String>,
    #[serde(default)]
    pub images: HashMap<String, ImageRef>,
    #[serde(default)]
    pub svgs: HashMap<String, ImageRef>,
    /// Canvas, video, iframe, object and embed elements by `data-lens` tag: their pixels as
    /// the page showed them (clipped screenshots).
    #[serde(default)]
    pub embeds: HashMap<String, ImageRef>,
    /// `"<font-family>|<weight>|<style>"` → the platform fonts Chrome drew it with.
    #[serde(default)]
    pub fonts: HashMap<String, serde_json::Value>,
    /// Backend node id of a text node → the fonts Chrome drew it with, most glyphs first.
    #[serde(default)]
    pub text_fonts: HashMap<String, Vec<crate::fonts::PlatformFont>>,
    pub snapshot: RawSnapshot,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImageRef {
    #[serde(default)]
    pub hash: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// Pixels per CSS px the blob was rasterized at (SVG images: 2× → 0.5).
    #[serde(default)]
    pub scale: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct RawSnapshot {
    pub documents: Vec<RawDoc>,
    pub strings: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawDoc {
    pub nodes: RawNodes,
    pub layout: RawLayout,
    pub text_boxes: RawTextBoxes,
}

#[derive(Debug, Default, Deserialize)]
pub struct Rare {
    #[serde(default)]
    pub index: Vec<usize>,
    #[serde(default)]
    pub value: Vec<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RareBool {
    #[serde(default)]
    pub index: Vec<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawNodes {
    pub parent_index: Vec<i64>,
    pub node_type: Vec<i64>,
    pub node_name: Vec<i64>,
    pub node_value: Vec<i64>,
    #[serde(default)]
    pub backend_node_id: Vec<i64>,
    #[serde(default)]
    pub attributes: Vec<Vec<i64>>,
    #[serde(default)]
    pub pseudo_type: Rare,
    #[serde(default, rename = "currentSourceURL")]
    pub current_source_url: Rare,
    #[serde(default)]
    pub input_value: Rare,
    #[serde(default)]
    pub is_clickable: RareBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawLayout {
    pub node_index: Vec<usize>,
    pub styles: Vec<Vec<i64>>,
    pub bounds: Vec<Vec<f64>>,
    pub text: Vec<i64>,
    #[serde(default)]
    pub paint_orders: Vec<i64>,
    #[serde(default)]
    pub stacking_contexts: RareBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawTextBoxes {
    pub layout_index: Vec<usize>,
    pub bounds: Vec<Vec<f64>>,
    pub start: Vec<usize>,
    pub length: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Element,
    Text,
    Other,
}

/// A DOM node (elements, text, pseudo-elements; comments and the like are `Other`).
#[derive(Debug, Clone)]
pub struct DNode {
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub kind: NodeType,
    /// Upper case for HTML elements (`DIV`), as is for SVG/MathML (`path`), `::before` for pseudos.
    pub name: String,
    pub value: String,
    pub attrs: Vec<(String, String)>,
    pub layout: Option<usize>,
    pub src: Option<String>,
    pub input_value: Option<String>,
    /// The driver's `data-lens` tag: index into [`CaptureFile::spec`].
    pub lens: Option<usize>,
    pub clickable: bool,
    /// CDP backend node id.
    pub backend: i64,
}

impl DNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

/// A line fragment of a text node: its box and its characters in the layout text (UTF-16).
#[derive(Debug, Clone, Copy)]
pub struct TextBox {
    pub bounds: Rect,
    pub start: usize,
    pub len: usize,
}

/// A layout object: the box Chrome laid out for a node.
#[derive(Debug, Clone)]
pub struct LNode {
    pub node: usize,
    /// Border box in page coordinates.
    pub bounds: Rect,
    pub styles: Vec<i64>,
    /// Rendered text (whitespace collapsed, `text-transform` applied); text nodes and `<br>`.
    pub text: Option<String>,
    pub paint_order: i64,
    pub stacking_context: bool,
    pub boxes: Vec<TextBox>,
}

/// One captured page, indexed.
pub struct Page {
    pub file: CaptureFile,
    pub nodes: Vec<DNode>,
    pub layouts: Vec<LNode>,
    style_index: HashMap<String, usize>,
    spec_index: HashMap<String, usize>,
}

fn rect(v: &[f64]) -> Rect {
    Rect::new(
        v.first().copied().unwrap_or(0.0),
        v.get(1).copied().unwrap_or(0.0),
        v.get(2).copied().unwrap_or(0.0).max(0.0),
        v.get(3).copied().unwrap_or(0.0).max(0.0),
    )
}

impl Page {
    pub fn parse(text: &str) -> anyhow::Result<Page> {
        let file: CaptureFile = serde_json::from_str(text)?;
        Ok(Page::new(file))
    }

    pub fn new(mut file: CaptureFile) -> Page {
        let raw = file.snapshot.documents.remove(0);
        let strings = &file.snapshot.strings;
        let s = |i: i64| if i >= 0 { strings.get(i as usize).cloned().unwrap_or_default() } else { String::new() };
        let n = raw.nodes.parent_index.len();
        let mut nodes: Vec<DNode> = (0..n)
            .map(|i| {
                let attrs: Vec<(String, String)> = raw
                    .nodes
                    .attributes
                    .get(i)
                    .map(|a| a.chunks(2).map(|kv| (s(kv[0]), kv.get(1).map(|v| s(*v)).unwrap_or_default())).collect())
                    .unwrap_or_default();
                let lens = attrs.iter().find(|(k, _)| k == "data-lens").and_then(|(_, v)| v.parse().ok());
                let kind = match raw.nodes.node_type[i] {
                    1 => NodeType::Element,
                    3 => NodeType::Text,
                    _ => NodeType::Other,
                };
                DNode {
                    parent: (raw.nodes.parent_index[i] >= 0).then(|| raw.nodes.parent_index[i] as usize),
                    children: vec![],
                    kind,
                    name: s(raw.nodes.node_name[i]),
                    value: s(raw.nodes.node_value[i]),
                    attrs,
                    layout: None,
                    src: None,
                    input_value: None,
                    lens,
                    clickable: false,
                    backend: raw.nodes.backend_node_id.get(i).copied().unwrap_or(-1),
                }
            })
            .collect();
        for (k, &i) in raw.nodes.pseudo_type.index.iter().enumerate() {
            if let Some(node) = nodes.get_mut(i) {
                // Pseudo-elements are elements for the converter (their own boxes and styles).
                node.kind = NodeType::Element;
                node.name = format!("::{}", s(raw.nodes.pseudo_type.value[k]));
            }
        }
        for (k, &i) in raw.nodes.current_source_url.index.iter().enumerate() {
            nodes[i].src = Some(s(raw.nodes.current_source_url.value[k]));
        }
        for (k, &i) in raw.nodes.input_value.index.iter().enumerate() {
            nodes[i].input_value = Some(s(raw.nodes.input_value.value[k]));
        }
        for &i in &raw.nodes.is_clickable.index {
            nodes[i].clickable = true;
        }
        for i in 0..n {
            if let Some(p) = nodes[i].parent {
                nodes[p].children.push(i);
            }
        }
        let stacking: std::collections::HashSet<usize> = raw.layout.stacking_contexts.index.iter().copied().collect();
        let mut layouts: Vec<LNode> = raw
            .layout
            .node_index
            .iter()
            .enumerate()
            .map(|(li, &node)| LNode {
                node,
                bounds: rect(&raw.layout.bounds[li]),
                styles: raw.layout.styles.get(li).cloned().unwrap_or_default(),
                text: raw.layout.text.get(li).filter(|t| **t >= 0).map(|t| s(*t)),
                paint_order: raw.layout.paint_orders.get(li).copied().unwrap_or(0),
                stacking_context: stacking.contains(&li),
                boxes: vec![],
            })
            .collect();
        for (k, &li) in raw.text_boxes.layout_index.iter().enumerate() {
            layouts[li].boxes.push(TextBox {
                bounds: rect(&raw.text_boxes.bounds[k]),
                start: raw.text_boxes.start[k],
                len: raw.text_boxes.length[k],
            });
        }
        for (li, l) in layouts.iter().enumerate() {
            // A node can own several layout objects (e.g. ::first-letter); the first is its box.
            if nodes[l.node].layout.is_none() {
                nodes[l.node].layout = Some(li);
            }
        }
        let style_index = file.style_props.iter().enumerate().map(|(i, p)| (p.clone(), i)).collect();
        let spec_index = file.spec_props.iter().enumerate().map(|(i, p)| (p.clone(), i)).collect();
        Page { file, nodes, layouts, style_index, spec_index }
    }

    /// Computed (resolved) style `prop` of layout object `li` ("" when not captured).
    pub fn style(&self, li: usize, prop: &str) -> &str {
        let Some(&k) = self.style_index.get(prop) else { return "" };
        match self.layouts[li].styles.get(k) {
            Some(&i) if i >= 0 => self.file.snapshot.strings.get(i as usize).map(String::as_str).unwrap_or(""),
            _ => "",
        }
    }

    /// Authored (Typed OM computed) value of `prop` for DOM node `node` (`auto`, `50%`, …).
    pub fn spec(&self, node: usize, prop: &str) -> Option<&str> {
        let k = *self.spec_index.get(prop)?;
        self.file.spec.get(self.nodes[node].lens?)?.get(k)?.as_deref()
    }

    /// The `<body>` element, else the root element.
    pub fn body(&self) -> Option<usize> {
        let el = |name: &str| self.nodes.iter().position(|n| n.kind == NodeType::Element && n.name == name);
        el("BODY").or_else(|| el("HTML"))
    }

    pub fn html(&self) -> Option<usize> {
        self.nodes.iter().position(|n| n.kind == NodeType::Element && n.name == "HTML")
    }

    /// Layout text of a text layout object as UTF-16, for the text boxes' offsets.
    pub fn utf16(&self, li: usize) -> Vec<u16> {
        self.layouts[li].text.as_deref().unwrap_or("").encode_utf16().collect()
    }
}
