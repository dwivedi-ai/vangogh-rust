//! Source file policy for Lens reads, edits and per-comment Undo.
//! Native tools have their own permission boundaries.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Folders it never lists, searches, reads or writes: dependencies, builds, caches, VCS.
pub const SKIPPED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".astro",
    ".output",
    ".vercel",
    ".netlify",
    ".turbo",
    ".cache",
    ".parcel-cache",
    "dist",
    "build",
    "out",
    "coverage",
    "target",
    "__pycache__",
    ".venv",
    "venv",
    ".vangogh",
];

/// Files it never writes (dependencies are the project's call, not a comment's).
const LOCKFILES: &[&str] =
    &["package-lock.json", "yarn.lock", "pnpm-lock.yaml", "bun.lockb", "bun.lock", "Cargo.lock", "poetry.lock"];

pub(super) const MAX_FILE: usize = 1 << 20;

/// File names excluded from automatic Lens reads and writes.
fn is_secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n == ".env" || (n.starts_with(".env.") && !n.ends_with(".example") && !n.ends_with(".sample")))
        || n.ends_with(".pem")
        || n.ends_with(".key")
        || n.starts_with("id_rsa")
        || n.starts_with("id_ed25519")
        || n == ".npmrc"
        || n == ".netrc"
        // Per-folder env and local dev secrets (direnv, Cloudflare Workers), git and package-index
        // credentials, cloud and SSH folders, key stores and service-account keys.
        || matches!(n.as_str(), ".envrc" | ".dev.vars" | ".git-credentials" | ".pypirc" | ".aws" | ".ssh" | ".gnupg")
        || n == "credentials.json"
        || (n.ends_with(".json") && (n.starts_with("service-account") || n.starts_with("serviceaccount")))
        || [".p12", ".pfx", ".jks", ".keystore", ".ppk"].iter().any(|ext| n.ends_with(ext))
        || n.starts_with("id_ecdsa")
        || n.starts_with("id_dsa")
}

/// Validate a path both as the agent submitted it and as it resolves on disk.
/// An in-project alias must not give access to a secret or a skipped tree.
fn validate(path: &Path, write: bool) -> Result<(), String> {
    if path.is_absolute() {
        return Err("use a path relative to the codebase".into());
    }
    for component in path.components() {
        let part = match component {
            Component::Normal(name) => name.to_str().ok_or("use a UTF-8 path")?,
            Component::CurDir => continue,
            _ => return Err("paths stay inside the codebase (no `..`)".into()),
        };
        if part.contains('\\') {
            return Err("use / between path segments".into());
        }
        if SKIPPED_DIRS.contains(&part) {
            return Err(format!("`{part}/` is off limits (dependencies, builds, caches)"));
        }
        if is_secret(part) {
            return Err(format!("{part} may hold secrets: it's off limits"));
        }
    }
    if write && path.file_name().and_then(|s| s.to_str()).is_some_and(|n| LOCKFILES.contains(&n)) {
        return Err("dependencies and lockfiles aren't changed here".into());
    }
    Ok(())
}

/// Resolve the existing portion first, so even a new child of a linked
/// directory is recorded under its actual local path for Undo.
pub fn resolve(root: &Path, rel: &str, write: bool) -> Result<PathBuf, String> {
    if root.is_symlink() {
        return Err("the original codebase has moved".into());
    }
    let path = Path::new(rel.trim());
    validate(path, write)?;
    let requested = root.join(path);
    let mut parent = requested.as_path();
    while let Err(e) = parent.symlink_metadata() {
        if e.kind() != std::io::ErrorKind::NotFound || parent == root {
            return Err(e.to_string());
        }
        parent = parent.parent().ok_or("missing codebase")?;
    }
    let root_real = root.canonicalize().map_err(|e| e.to_string())?;
    let target = parent.canonicalize().map_err(|e| e.to_string())?;
    let local = target.strip_prefix(&root_real).map_err(|_| format!("{rel} leads outside the codebase"))?;
    validate(local, write)?;
    let mut full = root.join(local);
    if parent != requested {
        full.push(requested.strip_prefix(parent).map_err(|e| e.to_string())?);
    }
    Ok(full)
}

pub(super) fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Stream large trees. A linked directory is traversable only via an
/// explicit path that passed the same validation as a direct read.
pub(super) fn walk(dir: &Path, depth: usize) -> impl Iterator<Item = walkdir::DirEntry> {
    walkdir::WalkDir::new(dir)
        .min_depth(1)
        .max_depth(depth)
        .sort_by_file_name()
        .follow_root_links(false)
        .into_iter()
        .filter_entry(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| !(is_secret(n) || e.file_type().is_dir() && SKIPPED_DIRS.contains(&n)))
        })
        .filter_map(Result::ok)
}

fn source(path: &Path, limit: usize) -> Result<(String, fs::Permissions), String> {
    if !path.symlink_metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("not a regular file".into());
    }
    let mut options = fs::File::options();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.read(true).open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err("linked source files are off limits".into());
    }
    if meta.len() > limit as u64 {
        return Err(format!("too big to read here ({} KB)", meta.len() / 1024));
    }
    let mut text = String::new();
    file.take(limit as u64 + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    if text.len() > limit || text.contains('\0') {
        return Err("expected a bounded text file".into());
    }
    Ok((text, meta.permissions()))
}

pub(super) fn read_text(path: &Path) -> Result<String, String> {
    source(path, MAX_FILE).map(|(text, _)| text)
}

fn unchanged(path: &Path, expected: &str) -> Result<fs::Permissions, String> {
    let (text, mode) = source(path, MAX_FILE.max(expected.len()))?;
    if text != expected || mode.readonly() {
        return Err("the file has changed or is read-only".into());
    }
    Ok(mode)
}

pub(super) fn remove_unchanged(path: &Path, expected: &str) -> Result<(), String> {
    unchanged(path, expected)?;
    fs::remove_file(path).map_err(|e| e.to_string())
}

/// A file Lens writes must still be readable for a later edit or Undo.
pub(super) fn write_text(path: &Path, text: &str, before: Option<&str>) -> Result<(), String> {
    if text.len() > MAX_FILE || text.contains('\0') {
        return Err("Lens changes must be text up to 1 MiB".into());
    }
    if let Some(old) = before {
        let stage = vangogh_io::stage_existing(path, text.as_bytes()).map_err(|e| e.to_string())?;
        let mode = unchanged(path, old)?;
        stage.commit_with_permissions(path, mode)
    } else {
        vangogh_io::stage(path, text.as_bytes()).and_then(|stage| stage.commit_new(path))
    }
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_creations_preserve_intervening_changes_and_remove_staging_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        fs::write(&path, "manual").unwrap();
        assert!(write_text(&path, "replacement", Some("earlier")).is_err());
        assert!(write_text(&path, "replacement", None).is_err());
        assert!(remove_unchanged(&path, "earlier").is_err());
        assert_eq!(read_text(&path).unwrap(), "manual");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn in_project_links_cannot_expand_access_and_history_follows_the_real_source() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(".env"), "private").unwrap();
        fs::write(root.join("Cargo.lock"), "lock").unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        symlink(".env", root.join("hidden")).unwrap();
        symlink("Cargo.lock", root.join("lock")).unwrap();
        symlink(".git", root.join("metadata")).unwrap();
        symlink("missing", root.join("dangling")).unwrap();
        fs::hard_link(root.join(".env"), root.join("hard")).unwrap();
        assert!(resolve(root, "hidden", false).is_err());
        assert!(resolve(root, "lock", true).is_err());
        assert!(resolve(root, "metadata/new", true).is_err());
        assert!(resolve(root, "dangling", true).is_err());
        assert!(read_text(&root.join("hard")).is_err());

        let path = root.join("test.sh");
        fs::write(&path, "before").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        symlink("test.sh", root.join("alias")).unwrap();
        let mut reply = |_: &str, _: &str, _: &[String]| {};
        let mut bench = super::super::Workbench::new(root.into(), ["T".into()], &mut reply);
        let edit = serde_json::json!({"path":"alias","comment":"T","old_text":"before","new_text":"after"});
        assert!(bench.call("edit_file", &edit).0);
        assert!(root.join("alias").is_symlink());
        assert_eq!(bench.edits[0].path, "test.sh");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o750);

        // A symlink replacing the original path cannot redirect Undo even to identical bytes.
        let other = root.join("other");
        fs::rename(&path, &other).unwrap();
        symlink(&other, &path).unwrap();
        assert_eq!(super::super::undo(root, &bench.edits, "T").1, ["test.sh"]);
        assert_eq!(read_text(&other).unwrap(), "after");
        fs::remove_file(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        assert_eq!(super::super::undo(root, &bench.edits, "T").0, ["test.sh"]);
        assert_eq!(read_text(&path).unwrap(), "before");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o750);
    }
}
