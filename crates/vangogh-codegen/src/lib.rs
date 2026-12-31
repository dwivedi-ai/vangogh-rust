//! # vangogh-codegen
//!
//! Design → **UI IR** → code (docs/12 F14).
//!
//! ```text
//! vangogh_schema::Document ──lower()──▶ IrDocument ──emit()──▶ HTML+CSS · Tailwind · React · SwiftUI · Compose
//!                         ▲
//!                    Provider (how layers are laid out, how text measures)
//! ```
//!
//! - [`lower`] turns the subtree under a node (a screen, a frame, any layer) into a stable,
//!   serializable [`IrDocument`]: kinds (`Stack`, `Grid`, `Box`, `Text`, `Image`, `Vector`,
//!   `ComponentRef`), layout (auto layout + sizing + constraints, with every box computed by
//!   `vangogh-layout`), style (paints, strokes, radius, effects, blend, typography; values may be
//!   design-token references: the variables bound in the document, named like its token export),
//!   semantics and children; instances reference the components the document defines
//!   ([`IrDocument::components`]). Layout comes from a [`Provider`] ([`DocProvider`]: the
//!   document's auto layout).
//! - [`emit`] / [`emit_files`] are pure functions IR → source, one per [`Target`].
//! - [`generate`] does both.
//!
//! ```
//! use vangogh_codegen::{generate, Options, Target};
//! use vangogh_schema::*;
//!
//! let mut doc = Document::new_with_page("Page 1");
//! let page = NodeId::new(0, 1);
//! let mut card = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(page), FractionalIndex::first(), "Card");
//! card.size = Size::new(200.0, 100.0);
//! card.fills = vec![Paint::solid(Color::WHITE)];
//! card.corner_radius = 12.0;
//! doc.nodes.insert(card.id, card.into());
//!
//! let css = generate(&doc, NodeId::new(1, 1), Target::Html, &Options::default()).unwrap();
//! assert!(css.contains(".card {") && css.contains("border-radius: 12px;"));
//! let swift = generate(&doc, NodeId::new(1, 1), Target::SwiftUi, &Options::default()).unwrap();
//! assert!(swift.contains("struct CardView: View"));
//! ```

pub mod assets;
pub mod emit;
pub mod ir;
pub mod lower;
mod names;
pub mod provider;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vangogh_schema::{Document, NodeId, NodeKind};

pub use assets::{Asset, AssetSource, FontFile, FontNotice, FontUse, assets, font_uses, image_hashes};
pub use emit::{emit, emit_files};
pub use ir::*;
pub use lower::{MAX_DEPTH, lower};
pub use provider::{DocProvider, NoProvider, Prop, Provider, Side, stored_style};

/// What to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, rename = "CodeTarget")]
pub enum Target {
    /// A standalone HTML page with a `<style>` block (one class per layer).
    Html,
    /// A React component styled with Tailwind CSS (v3) utilities.
    Tailwind,
    /// A React component (TSX) + a CSS module.
    React,
    /// A SwiftUI view.
    #[serde(rename = "swiftui")]
    SwiftUi,
    /// A Jetpack Compose composable.
    Compose,
    /// The IR itself as JSON.
    Ir,
}

impl Target {
    /// Every target, in display order.
    pub const ALL: [Target; 6] =
        [Target::Html, Target::Tailwind, Target::React, Target::SwiftUi, Target::Compose, Target::Ir];

    /// The CLI / API name (`html`, `tailwind`, `react`, `swiftui`, `compose`, `ir`).
    pub fn name(self) -> &'static str {
        match self {
            Target::Html => "html",
            Target::Tailwind => "tailwind",
            Target::React => "react",
            Target::SwiftUi => "swiftui",
            Target::Compose => "compose",
            Target::Ir => "ir",
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Target {
    type Err = CodegenError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Target::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(s) || (s.eq_ignore_ascii_case("css") && *t == Target::Html))
            .ok_or_else(|| CodegenError::UnknownTarget(s.to_string()))
    }
}

/// Emitter options. JSON is camelCase; every field has a default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Name of the generated component / view / composable (default: the root layer's name).
    pub component_name: Option<String>,
    /// Add `data-node-id="<id>"` to web elements (inspector ↔ code mapping, fidelity tests).
    pub node_ids: bool,
    /// Give hugging text its designed size instead of letting the platform's font measure it
    /// (Figma Dev Mode style; makes layouts independent of font availability).
    pub pin_text_size: bool,
    /// Prefix of image URLs on the web (`<prefix><blob hash>.<type>`).
    pub asset_base: String,
    /// Compose theme object holding token values (`VanGoghTheme.colors.name`).
    pub compose_theme: String,
    /// Font files the download includes: the code loads them (`@font-face`, Compose font
    /// resources) and says how to register them where the platform needs it.
    pub fonts: Vec<FontFile>,
    /// Fonts the design uses that the download leaves out: the code names them.
    pub unshared_fonts: Vec<FontNotice>,
    /// Image file types by blob hash (`png`, `jpg`, …): image paths end in them.
    pub image_types: std::collections::BTreeMap<String, String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            component_name: None,
            node_ids: false,
            pin_text_size: false,
            asset_base: "assets/".into(),
            compose_theme: "VanGoghTheme".into(),
            fonts: vec![],
            unshared_fonts: vec![],
            image_types: Default::default(),
        }
    }
}

/// One generated source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GeneratedFile {
    /// Suggested file name (`Login.tsx`).
    pub path: String,
    pub contents: String,
}

/// Why code could not be generated.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CodegenError {
    #[error("node {0} not found")]
    NodeNotFound(NodeId),
    #[error("node {id} is a {kind:?}; generate code for a screen, frame or layer")]
    NotRenderable { id: NodeId, kind: NodeKind },
    #[error("the layer tree under {0} is deeper than {MAX_DEPTH} levels")]
    TooDeep(NodeId),
    #[error("layout failed: {0}")]
    Layout(String),
    #[error("unknown target {0:?} (expected html, tailwind, react, swiftui, compose or ir)")]
    UnknownTarget(String),
}

/// Lower the subtree at `root` with no provider and emit `target` (see [`emit`]).
pub fn generate(doc: &Document, root: NodeId, target: Target, opts: &Options) -> Result<String, CodegenError> {
    generate_with(doc, root, target, opts, &NoProvider)
}

/// [`generate`] with a [`Provider`] for layout and text measuring ([`DocProvider`]: the document's
/// auto layout).
pub fn generate_with(
    doc: &Document,
    root: NodeId,
    target: Target,
    opts: &Options,
    provider: &dyn Provider,
) -> Result<String, CodegenError> {
    Ok(emit(&lower(doc, root, provider)?, target, opts))
}
