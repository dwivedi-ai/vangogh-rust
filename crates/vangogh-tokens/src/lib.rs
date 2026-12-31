//! vanGogh's design-token interchange (docs/08 § Variables, § Import / export; TODO P5.7;
//! PLAN-P5-P6 5.B1).
//!
//! A neutral [`TokenSet`] mirrors docs/08 variables (collections, modes, aliases, scopes, code
//! syntax) without depending on the document model, so the editor maps its variables onto it and
//! back. On top of it:
//!
//! - **DTCG JSON** (W3C Design Tokens 2025.10): [`to_dtcg`], [`from_dtcg`], and
//!   [`from_dtcg_files`] for a file per mode. Lossless for supported features:
//!   `from_dtcg(to_dtcg(set)) == set` up to the order of variables, which follows the groups.
//! - **Figma REST variables JSON** (`GET /v1/files/:key/variables/local`): [`from_figma_variables`]
//!   (vanGogh writes it from the document itself).
//! - **CSS custom properties** ([`to_css`]), **Tailwind** v4 `@theme` CSS ([`to_tailwind_v4`]) and
//!   v3 config ([`to_tailwind_v3`]), **SwiftUI** ([`to_swiftui`]) and **Compose** ([`to_compose`]).
//! - **CSS / Tailwind v4 import** ([`from_css`]): a stylesheet's theme variables (`:root`,
//!   `@theme`, mode blocks) as a set; the same declarations come back through [`to_css`].
//! - **Validation** ([`TokenSet::validate`]) and **resolution** ([`TokenSet::resolver`]).
//!
//! Names: a variable's name is its slash path (`color/action/primary`), the same name vanGogh's
//! codegen binds; platform names derive from it exactly as codegen does (`--color-action-primary`,
//! `colorActionPrimary`) unless the variable's code syntax sets them.

mod css;
mod css_import;
mod css_syntax;
mod dtcg;
mod error;
mod figma_rest;
mod json;
mod model;
mod names;
mod native;
mod validate;

pub use css::{Namespace, css_string, tailwind_namespace, to_css, to_tailwind_v3, to_tailwind_v4};
pub use css_import::from_css;
pub use dtcg::{DtcgFile, from_dtcg, from_dtcg_files, to_dtcg};
pub use error::{Error, join as join_errors};
pub use figma_rest::from_figma_variables;
pub use model::*;
pub use names::{camel, css_name, kebab, kotlin_name, platform_view, swift_name, words};
pub use native::{to_compose, to_swiftui};
pub use validate::check_name;
