//! The vanGogh document store.
//!
//! All mutation goes through [`Doc::apply`] with a [`Transaction`] of four primitive [`Op`]s
//! (create / delete / set / move). `apply` is atomic: it validates every op, records the
//! inverse ops (for undo and drafts), and rolls back completely on the first error.

pub mod definitions;
mod diff;
mod doc;
mod draft;
mod fields;
mod history;
mod ids;
mod instances;
pub mod layout;
mod links;
mod ops;
pub mod path;
mod query;
mod refs;
mod resolve;
mod selector;
pub mod token_set;

pub use diff::{LayerChanges, diff_ops, subtree_ops};
pub use doc::{Applied, ChangeSummary, DERIVE_RULES, Doc, DocError, MAX_TREE_DEPTH, Placement};
pub use draft::{BaseValues, Dependencies, Draft, Pick, pick_ops};
pub use history::{History, Step, undo_fingerprint};
pub use ids::{IdGen, LIBRARY_SESSIONS, library_id};
pub use instances::{
    DERIVED_SESSIONS, Inherit, changed_units, copy_unit, inherit, overridable, take_from_main, unit_ops,
};
pub use ops::{Actor, Op, Origin, PropPath, Transaction};
pub use query::{QUERY_LIMIT, QUERY_LIMIT_MAX, Query, QueryKind};
pub use refs::{Ref, image_refs_in_ops, refs_of};
pub use selector::{Selector, SelectorError};
