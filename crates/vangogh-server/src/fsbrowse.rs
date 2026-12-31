//! A minimal server-side folder browser for "Open folder…" (the browser can't see local paths),
//! and "Reveal in folder" (opens the system file manager). Loopback-only like the rest of the API.

use crate::error::{ApiError, ApiResult};
use serde::Serialize;
use std::path::{Path, PathBuf};
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    /// Has a `vangogh.project.json`.
    pub is_project: bool,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DirListing {
    pub path: String,
    pub parent: Option<String>,
    /// Sub-folders (hidden ones left out), by name.
    pub entries: Vec<DirEntry>,
    /// `.vangogh` files directly in this folder (they become the project's files).
    pub vangogh_files: usize,
    pub is_project: bool,
    /// More sub-folders than listed.
    pub truncated: bool,
}

const MAX_ENTRIES: usize = 500;

/// List the sub-folders of `path` (default: the home folder).
pub fn list_dirs(path: Option<&str>) -> ApiResult<DirListing> {
    let dir = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => std::env::home_dir().ok_or_else(|| ApiError::internal("no home folder"))?,
    };
    if !dir.is_absolute() {
        return Err(ApiError::bad_request("use a full path"));
    }
    let dir = dir.canonicalize().map_err(|_| ApiError::not_found(format!("{} doesn't exist", dir.display())))?;
    let read =
        std::fs::read_dir(&dir).map_err(|e| ApiError::bad_request(format!("can't open {}: {e}", dir.display())))?;
    let mut entries = vec![];
    let mut vangogh_files = 0;
    for e in read.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        if path.is_file() && name.ends_with(".vangogh") {
            vangogh_files += 1;
        }
        if name.starts_with('.') || !path.is_dir() {
            continue;
        }
        entries.push(DirEntry {
            is_project: path.join(crate::model::PROJECT_CONFIG).exists(),
            path: path.display().to_string(),
            name,
        });
    }
    entries.sort_by_key(|e| e.name.to_lowercase());
    let truncated = entries.len() > MAX_ENTRIES;
    entries.truncate(MAX_ENTRIES);
    Ok(DirListing {
        is_project: dir.join(crate::model::PROJECT_CONFIG).exists(),
        parent: dir.parent().map(|p| p.display().to_string()),
        path: dir.display().to_string(),
        entries,
        vangogh_files,
        truncated,
    })
}

/// The command that shows `path` in the system file manager (selecting it where supported).
pub fn reveal_command(path: &Path) -> (String, Vec<String>) {
    let p = path.display().to_string();
    if cfg!(target_os = "macos") {
        ("open".into(), vec!["-R".into(), p])
    } else if cfg!(target_os = "windows") {
        ("explorer".into(), vec![format!("/select,{p}")])
    } else {
        // xdg-open can't select a file: open its folder.
        let dir = if path.is_dir() { path.to_path_buf() } else { path.parent().unwrap_or(path).to_path_buf() };
        ("xdg-open".into(), vec![dir.display().to_string()])
    }
}

/// Open the file manager at `path` (not waited on; reaped on a background thread).
pub fn reveal(path: &Path) -> ApiResult<()> {
    let (cmd, args) = reveal_command(path);
    let mut child = std::process::Command::new(&cmd)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| ApiError::internal(format!("couldn't run {cmd}: {e}")))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_sub_folders_and_vangogh_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("b-proj")).unwrap();
        std::fs::write(dir.path().join("b-proj").join("vangogh.project.json"), "{}").unwrap();
        std::fs::create_dir_all(dir.path().join("A")).unwrap();
        std::fs::create_dir_all(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("x.vangogh"), "{}").unwrap();
        let l = list_dirs(Some(&dir.path().display().to_string())).unwrap();
        assert_eq!(l.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["A", "b-proj"]);
        assert!(l.entries[1].is_project && !l.entries[0].is_project);
        assert_eq!(l.vangogh_files, 1);
        assert!(l.parent.is_some());
        assert!(list_dirs(Some("relative/path")).is_err());
        assert!(list_dirs(Some("/definitely/not/here/vangogh")).is_err());
    }

    #[test]
    fn reveal_opens_the_containing_folder_on_linux() {
        if cfg!(target_os = "linux") {
            let (cmd, args) = reveal_command(Path::new("/tmp/some/file.vangogh"));
            assert_eq!((cmd.as_str(), args), ("xdg-open", vec!["/tmp/some".to_string()]));
        }
    }
}
