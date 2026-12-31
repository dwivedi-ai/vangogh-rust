//! A project's AI policy (docs/16 § Safety model): `<project>/.vangogh/config/ai-policy.json`.
//! It can forbid Apply mode, limit how much of a file a run may change, and set when a
//! suggestion is destructive enough to always need an explicit accept.

use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;
use vangogh_schema::NodeId;

pub(crate) const READ_CHANGED: &str = "Project read access changed. Start a new run.";

/// How much of the file one run may change, from least to most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MaxScope {
    /// Runs must be given layers to work on.
    Selection,
    /// Whole-file runs are allowed.
    File,
}

/// What a run may read, from most to least.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReadScope {
    /// The whole file (context and reading tools).
    #[default]
    File,
    /// Only the pages holding the layers it works on.
    Pages,
    /// Only the layers it works on (and what's inside them).
    Selection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AiPolicy {
    /// Allow Apply mode (AI changes land without a review step; still one undoable unit).
    pub allow_apply: bool,
    pub max_scope: MaxScope,
    /// A suggestion that deletes at least this many layers (or any screen) always needs an
    /// explicit accept, even in Apply mode.
    pub confirm_deletes_from: usize,
    /// What the AI may read; anything narrower than the file needs layers to work on.
    pub read_scope: ReadScope,
    /// Design, code, and research runs may search and read the web through the selected runtime.
    /// (Its key, `researchWeb`, is from when only research runs used the web.)
    /// Queries and URLs are sent to external services.
    pub research_web: bool,
}

impl Default for AiPolicy {
    fn default() -> Self {
        AiPolicy {
            allow_apply: true,
            max_scope: MaxScope::File,
            confirm_deletes_from: 10,
            read_scope: ReadScope::File,
            research_web: true,
        }
    }
}

/// The limits in force when the run started, including any scope expansion
/// by its skill. They apply through automatic or later agent acceptance.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunGrant {
    pub read_scope: ReadScope,
    pub selection_only: bool,
    pub confirm_from: usize,
}

impl ReadScope {
    /// What a run that works on `scope` may read in `doc` (None: everything).
    pub(crate) fn roots(self, doc: &vangogh_doc::Doc, scope: &[NodeId]) -> Option<Vec<NodeId>> {
        match self {
            ReadScope::File => None,
            ReadScope::Selection => Some(scope.to_vec()),
            ReadScope::Pages => {
                let mut pages = vec![];
                for page in scope.iter().filter_map(|id| doc.page_of(*id)) {
                    if !pages.contains(&page) {
                        pages.push(page);
                    }
                }
                Some(pages)
            }
        }
    }
}

impl RunGrant {
    /// Keep the stricter deletion limit. A new read boundary needs a new
    /// context. Changes to write permissions can leave work for a person.
    pub(crate) fn current(self, dir: &Path) -> Option<AiPolicy> {
        let mut policy = AiPolicy::load(dir).ok()?;
        if self.read_scope != policy.read_scope {
            return None;
        }
        policy.allow_apply &= self.selection_only || policy.max_scope == MaxScope::File;
        policy.confirm_deletes_from = policy.confirm_deletes_from.min(self.confirm_from);
        Some(policy)
    }
}

const FILE: &str = "config/ai-policy.json";

impl AiPolicy {
    /// The policy in a project's `.vangogh/` folder (defaults when no file exists).
    pub fn load(meta_dir: &Path) -> ApiResult<AiPolicy> {
        match crate::metadata::bytes(&meta_dir.join(FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| ApiError::internal(format!("Invalid project AI policy: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, meta_dir: &Path) -> ApiResult<()> {
        if self.confirm_deletes_from == 0 || self.confirm_deletes_from > 10_000 {
            return Err(ApiError::bad_request("confirmDeletesFrom must be between 1 and 10000"));
        }
        crate::metadata::save_config(&meta_dir.join(FILE), &serde_json::to_vec_pretty(self).expect("serializes"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restored_grant_cannot_widen_original_or_current_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let expanded = RunGrant { read_scope: ReadScope::File, selection_only: false, confirm_from: 3 };
        let scoped = RunGrant { selection_only: true, ..expanded };
        let current = |g: RunGrant| g.current(dir.path()).unwrap();
        assert_eq!(current(expanded).confirm_deletes_from, 3);
        let mut policy = AiPolicy { max_scope: MaxScope::Selection, confirm_deletes_from: 1, ..Default::default() };
        policy.save(dir.path()).unwrap();
        assert!(!current(expanded).allow_apply);
        assert!(current(scoped).allow_apply);
        assert_eq!(current(scoped).confirm_deletes_from, 1);
        policy.allow_apply = false;
        policy.save(dir.path()).unwrap();
        assert!(!current(scoped).allow_apply);
        policy.read_scope = ReadScope::Pages;
        policy.save(dir.path()).unwrap();
        assert!(scoped.current(dir.path()).is_none());
    }

    #[test]
    fn defaults_partial_files_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(AiPolicy::load(dir.path()).unwrap(), AiPolicy::default());
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(dir.path().join(FILE), r#"{"allowApply": false}"#).unwrap();
        let p = AiPolicy::load(dir.path()).unwrap();
        assert_eq!((p.allow_apply, p.max_scope, p.confirm_deletes_from), (false, MaxScope::File, 10));
        std::fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(AiPolicy::load(dir.path()).is_err());
        let q = AiPolicy { max_scope: MaxScope::Selection, confirm_deletes_from: 3, ..p };
        q.save(dir.path()).unwrap();
        assert_eq!(AiPolicy::load(dir.path()).unwrap(), q);
        assert!(AiPolicy { confirm_deletes_from: 0, ..q }.save(dir.path()).is_err());
        assert!(MaxScope::Selection < MaxScope::File);
    }
}
