//! Workspace byte counts and explicit cleanup. Only vanGogh thumbnails and
//! disposable log indexes are caches. Keep original assets, revision blobs,
//! payloads, proposals, Trash and every source log intact.
use super::{ApiResult, Workspace, mount};
use crate::model::{ProjectConfig, valid_file_name, valid_id};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize)]
pub(super) struct Summary {
    designs: u64,
    assets: u64,
    history: u64,
    cache: u64,
    other: u64,
}

impl Summary {
    pub fn total(&self) -> u64 {
        self.designs + self.assets + self.history + self.cache + self.other
    }
}

fn thumbnail(config: &ProjectConfig, name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".png") else { return false };
    match stem.split_once('-') {
        None => config.files.contains_key(stem),
        Some((id, node)) => {
            config.files.contains_key(id)
                && node.split_once('_').is_some_and(|(s, n)| s.parse::<u32>().is_ok() && n.parse::<u32>().is_ok())
        }
    }
}

fn read_prefix(path: &Path, prefix: &mut [u8]) -> io::Result<()> {
    if path.canonicalize()? != path {
        return Err(io::Error::other("Cache path contains a symbolic link"));
    }
    vangogh_store::fs::open_regular(path)?.read_exact(prefix)
}

/// Match exact project-relative names and generated formats. A user file
/// containing "thumbs" or ".offsets" elsewhere must never be selected.
pub(super) fn generated(project: &Path, config: &ProjectConfig, relative: &Path) -> bool {
    let Some(name) = relative.file_name().and_then(|n| n.to_str()) else { return false };
    let Some(parent) = relative.parent() else { return false };
    if parent == Path::new(".vangogh/thumbs") && thumbnail(config, name) {
        let mut signature = [0; 8];
        return read_prefix(&project.join(relative), &mut signature).is_ok() && signature == *b"\x89PNG\r\n\x1a\n";
    }
    let Some(stem) = name.strip_suffix(".offsets") else { return false };
    let (id, source) = if parent == Path::new(".vangogh/runs") && config.files.contains_key(stem) {
        (stem, "jsonl")
    } else if parent == Path::new(".vangogh/sessions") {
        stem.strip_suffix(".messages").map_or((stem, "json"), |id| (id, "jsonl"))
    } else {
        return false;
    };
    if !valid_id(id) {
        return false;
    }
    let path = project.join(relative);
    if !path.with_extension(source).symlink_metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut prefix = [0; 65];
    read_prefix(&path, &mut prefix).is_ok() && prefix[64] == b'[' && prefix[..64].iter().all(u8::is_ascii_hexdigit)
}

/// Count the root once, excluding symlinks and externally linked projects.
/// An incomplete scan is reported as unavailable instead of a partial total.
pub(super) fn measure(root: &Path, writable: &HashMap<PathBuf, ProjectConfig>) -> io::Result<Summary> {
    let mut sizes = Summary::default();
    let mut todo = vec![root.to_owned()];
    while let Some(dir) = todo.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                todo.push(path);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let size = entry.metadata()?.len();
            let mut parts = path.strip_prefix(root).expect("root entry").components();
            let first = parts.next().expect("workspace path");
            let relative = parts.as_path();
            if first.as_os_str() == ".trash" {
                sizes.history += size;
            } else if relative.starts_with("assets") || relative.starts_with(".vangogh/blobs") {
                sizes.assets += size;
            } else if relative.to_str().is_some_and(valid_file_name) {
                sizes.designs += size;
            } else if relative.starts_with(".vangogh") {
                let project = root.join(first);
                if writable.get(&project).is_some_and(|config| generated(&project, config, relative))
                    && !mount::read_only(&dir)
                {
                    sizes.cache += size;
                } else {
                    sizes.history += size;
                }
            } else {
                sizes.other += size;
            }
        }
    }
    Ok(sizes)
}

pub(super) fn clear(ws: &Workspace) -> ApiResult<()> {
    ws.writable_root()?;
    for project in ws.projects.blocking_lock().values() {
        if project.linked || project.writable().is_err() || project.dir.join(super::backup::CHECKSUM).exists() {
            continue;
        }
        for folder in ["thumbs", "runs", "sessions"] {
            let dir = project.meta_dir().join(folder);
            if mount::read_only(&dir) || !dir.try_exists()? {
                continue;
            }
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let relative = Path::new(".vangogh").join(folder).join(entry.file_name());
                if !entry.file_type()?.is_file() || !generated(&project.dir, &project.config, &relative) {
                    continue;
                }
                if dir.canonicalize()? != dir {
                    return Err(io::Error::other("Cache directory changed during cleanup").into());
                }
                match fs::remove_file(entry.path()) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    Ok(())
}
