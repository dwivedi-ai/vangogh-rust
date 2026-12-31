//! Read-only inspection of image pins in an isolated backup. A version
//! recorded while its original was absent may depend on the live blob.
//! Walk only reachable file trees, sharing unchanged groups and chunks.
use super::{
    CONTENT, Error, IMAGES, LOCK_FILE, REPO_DIR, Result, commit_of, files_of_tree, git, head, open_repo, sha256_hex,
    tags_by_commit, tree_entries,
};
use gix::{ObjectId, bstr::ByteSlice};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Missing images that must be supplied by the project to render any
/// restorable design. `inspect` receives a canonical member key and its
/// compact JSON object to identify actual image references in that schema.
/// The caller provides a stable metadata directory without symbolic links.
pub fn unavailable_images(
    meta: &Path,
    max_bytes: usize,
    mut inspect: impl FnMut(&str, &[u8]) -> Result<HashSet<String>>,
) -> Result<HashSet<String>> {
    let dir = meta.join(REPO_DIR);
    if !dir.try_exists().map_err(|e| Error::io(&dir, e))? {
        return Ok(HashSet::new());
    }
    // Inspection may never initialize or repair a repository, including
    // versions.lock. Keep a shared reader lease until the scan completes.
    let path = meta.join(LOCK_FILE);
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        || !dir.join("HEAD").symlink_metadata().is_ok_and(|m| m.is_file())
        || !path.symlink_metadata().is_ok_and(|m| m.is_file())
        || ["commondir", "objects/info/alternates"].iter().any(|name| dir.join(name).exists())
    {
        return Err(Error::Git("Expected a self-contained version repository".into()));
    }
    let lease = fs::File::open(&path).map_err(|e| Error::io(&path, e))?;
    lease.lock_shared().map_err(|e| Error::io(&path, e))?;
    let repo = open_repo(&dir)?.to_thread_local();
    let mut pending = tags_by_commit(&repo)?.into_keys().collect::<Vec<_>>();
    pending.extend(head(&repo)?);
    let mut commits = HashSet::new();
    let mut designs = HashSet::new();
    let mut chunks = HashMap::new();
    let mut verified = HashMap::new();
    let mut missing = HashSet::new();
    while let Some(id) = pending.pop() {
        if !commits.insert(id) {
            continue;
        }
        let commit = commit_of(&repo, id)?;
        pending.extend(commit.parents);
        for (name, file) in files_of_tree(&repo, commit.tree)? {
            if !name.ends_with(b".vangogh") || !designs.insert(file) {
                continue;
            }
            let parts = tree_entries(&repo, file)?;
            let Some((_, tree)) = parts.get(CONTENT.as_bytes()) else {
                return Err(Error::Git("Missing design content".into()));
            };
            let mut needed = references(&repo, *tree, 0, &mut chunks, &mut inspect)?;
            if let Some((_, images)) = parts.get(IMAGES.as_bytes()) {
                for (name, (_, blob)) in tree_entries(&repo, *images)? {
                    let hash = name.to_str().map_err(git)?;
                    if !needed.remove(hash) {
                        continue;
                    }
                    if let std::collections::hash_map::Entry::Vacant(entry) = verified.entry(blob) {
                        let header = repo.find_header(blob).map_err(git)?;
                        if !header.kind().is_blob() || header.size() > max_bytes as u64 {
                            return Err(Error::Git("Invalid historical image".into()));
                        }
                        entry.insert(sha256_hex(&repo.find_object(blob).map_err(git)?.data));
                    }
                    if verified[&blob] != hash {
                        return Err(Error::Git("Historical image does not match its revision".into()));
                    }
                }
            }
            missing.extend(needed);
        }
    }
    Ok(missing)
}

// Canonical JSON has one node per line, and a chunk never splits a line.
// Non-image nodes and unchanged object IDs require no JSON decoding.
fn references(
    repo: &gix::Repository,
    id: ObjectId,
    depth: u8,
    cache: &mut HashMap<ObjectId, HashSet<String>>,
    inspect: &mut impl FnMut(&str, &[u8]) -> Result<HashSet<String>>,
) -> Result<HashSet<String>> {
    if let Some(found) = cache.get(&id) {
        return Ok(found.clone());
    }
    let obj = repo.find_object(id).map_err(git)?;
    let mut pins = HashSet::new();
    if obj.kind == gix::objs::Kind::Tree && depth < 2 {
        let tree = gix::objs::TreeRef::from_bytes(&obj.data, repo.object_hash()).map_err(git)?;
        for entry in tree.entries {
            pins.extend(references(repo, entry.oid.to_owned(), depth + 1, cache, inspect)?);
        }
    } else if obj.kind == gix::objs::Kind::Blob && depth > 0 {
        for line in obj.data.split(|c| *c == b'\n') {
            let Some(raw) = line.strip_prefix(b"    \"") else { continue };
            if !raw.contains_str(b"\"hash\":\"") {
                continue;
            }
            if let Some(split) = raw.find(b"\": {") {
                let key = raw[..split].to_str().map_err(git)?;
                let value = &raw[split + 3..];
                pins.extend(inspect(key, value.strip_suffix(b",").unwrap_or(value))?);
            }
        }
    } else {
        return Err(Error::Git("Invalid design chunk tree".into()));
    }
    // Whole content trees are already deduplicated with their owning
    // files. Keep references for shared chunks and groups only.
    if depth != 0 {
        cache.insert(id, pins.clone());
    }
    Ok(pins)
}
