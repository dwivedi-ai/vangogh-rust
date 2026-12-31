//! On-disk project config (`vangogh.project.json`) and the API's JSON shapes.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

pub const PROJECT_CONFIG: &str = "vangogh.project.json";
pub const PROJECT_CONFIG_VERSION: u32 = 1;

/// `<project>/vangogh.project.json`. The project folder is the unit of storage: copy or zip it and
/// nothing is lost.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfig {
    pub version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub created_at: String,
    #[serde(default)]
    pub files: BTreeMap<String, FileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    /// File name inside the project folder, e.g. "Checkout.vangogh".
    pub file_name: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub last_opened_at: Option<String>,
    #[serde(default)]
    pub starred: bool,
    #[serde(default = "one")]
    pub page_count: usize,
    #[serde(default)]
    pub screen_count: usize,
    /// Whether the first page shows anything (so the file has a thumbnail).
    #[serde(default)]
    pub has_content: bool,
}

fn one() -> usize {
    1
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: String,
    pub created_at: String,
    pub updated_at: String,
    pub file_count: usize,
    /// Opened from a folder outside the workspace ("Open folder…"). Deleting it only removes
    /// it from the workspace; the folder is never moved.
    pub linked: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileMeta {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_opened_at: Option<String>,
    pub starred: bool,
    pub page_count: usize,
    pub screen_count: usize,
    pub thumbnail_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectDetail {
    #[serde(flatten)]
    pub project: Project,
    pub files: Vec<FileMeta>,
}

pub fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .expect("RFC 3339 formatting never fails for UTC")
}

/// RFC 3339 time for Unix epoch milliseconds (out-of-range values clamp to the epoch).
pub fn iso_millis(ms: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp_nanos(ms as i128 * 1_000_000)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
        .format(&time::format_description::well_known::Rfc3339)
        .expect("RFC 3339 formatting never fails for UTC")
}

pub fn new_id() -> String {
    ulid::Ulid::generate().to_string()
}

/// Ids we create are ULIDs. Ids read from disk (a project's config, trash, sessions) become parts
/// of paths, so anything else is refused (H1 S3: "../../x" escaped the project).
pub fn valid_id(id: &str) -> bool {
    id.parse::<ulid::Ulid>().is_ok() && id.len() == 26
}

/// A design file's name inside its project folder: one plain path component ending in `.vangogh`
/// (not hidden, no separators or traversal).
pub fn valid_file_name(name: &str) -> bool {
    let p = std::path::Path::new(name);
    name.ends_with(".vangogh")
        && name.len() > ".vangogh".len()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && p.components().count() == 1
        && matches!(p.components().next(), Some(std::path::Component::Normal(_)))
}

/// A deleted file, waiting in `<project>/.vangogh/trash/` (Trash page).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrashedFile {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub name: String,
    pub deleted_at: String,
    pub page_count: usize,
    pub screen_count: usize,
}

/// A deleted project folder, waiting in `<workspace>/.trash/`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrashedProject {
    pub id: String,
    pub name: String,
    pub deleted_at: String,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrashList {
    pub projects: Vec<TrashedProject>,
    pub files: Vec<TrashedFile>,
}

/// Sidecar `<project>/.vangogh/trash/<fileId>.json`: what is needed to restore a file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedFileInfo {
    pub entry: FileEntry,
    pub deleted_at: String,
}

/// `<trashed project>/.vangogh/trashed.json`: when it was deleted and the folder it came from.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedProjectInfo {
    pub deleted_at: String,
    pub folder: String,
}

/// RFC 3339 timestamp of a file's modification time (for items trashed before sidecars existed).
pub fn mtime_rfc3339(path: &std::path::Path) -> String {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| time::OffsetDateTime::from(t).format(&time::format_description::well_known::Rfc3339).ok())
        .unwrap_or_else(now)
}

/// The local person (Settings → Profile), `<workspace>/.vangogh-workspace/profile.json`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Profile {
    pub name: String,
}

impl Default for Profile {
    fn default() -> Self {
        Profile { name: "You".into() }
    }
}

/// A screen of a recently opened file (Home → Recent screens).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RecentScreen {
    pub id: String,
    pub file_id: String,
    pub file_name: String,
    pub project_name: String,
    pub name: String,
    /// desktop | tablet | phone | custom
    #[ts(type = "\"desktop\" | \"tablet\" | \"phone\" | \"custom\"")]
    pub device: String,
    pub w: f64,
    pub h: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_file_names_from_disk_are_checked() {
        assert!(valid_id(&new_id()));
        for bad in [
            "../../../x",
            "",
            "..",
            "01M4DJMYVJMKDV670M6H7K2AH",
            "01M4DJMYVJMKDV670M6H7K2AHX/",
            "-".repeat(26).as_str(),
        ] {
            assert!(!valid_id(bad), "{bad:?}");
        }
        assert!(valid_file_name("Login.vangogh"));
        assert!(valid_file_name("My file (2).vangogh"));
        for bad in [
            "/abs/other.vangogh",
            "../up.vangogh",
            "a/b.vangogh",
            "a\\b.vangogh",
            ".vangogh",
            ".hidden.vangogh",
            "notes.txt",
            "..",
            "x.vangogh\0",
        ] {
            assert!(!valid_file_name(bad), "{bad:?}");
        }
    }
}
