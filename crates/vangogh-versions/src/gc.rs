//! Garbage collection and purge.
//!
//! gix has no `git gc`, so this module does the part vanGogh needs itself: find every object
//! reachable from a ref, delete every other object file, and unpack (then delete) any pack, so a
//! deleted object's bytes are not left inside a pack. Called with the writer lock held.

use std::collections::HashSet;
use std::path::Path;

use gix::ObjectId;
use gix::objs::Write as _;
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result, VersionId, Writer, commit_of, git, head, read_tag, resolve, sync_dir, sync_ref, tag_refs,
    tree_entries, update_ref, write_tag,
};

/// What [`crate::Versions::gc`] removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GcReport {
    /// Objects kept (reachable from the history or a name).
    pub objects_kept: usize,
    /// Unreachable object files deleted.
    pub objects_deleted: usize,
    /// Pack files deleted (after their reachable objects were written out loose).
    pub packs_deleted: usize,
}

/// What [`crate::Versions::purge`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeReport {
    pub removed: VersionId,
    /// Later versions, rewritten onto the removed one's parent: `(old id, new id)`, oldest first.
    /// Anything that stored an old id (Activity links, a run's version) must be updated.
    pub rewritten: Vec<(VersionId, VersionId)>,
    /// Named versions that pointed at the removed version (now deleted).
    pub tags_removed: Vec<String>,
    pub gc: GcReport,
}

/// Remove what a crashed writer can leave behind: git's `*.lock` files (the OS lock in
/// [`crate::lock`] is what guards writers; holding it means any `*.lock` is stale) and temp
/// files from interrupted object writes.
pub(crate) fn clear_stale(git_dir: &Path) -> Result<()> {
    fn locks(dir: &Path) -> std::io::Result<()> {
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let p = e.path();
            if e.file_type()?.is_dir() {
                locks(&p)?;
            } else if p.extension().is_some_and(|x| x == "lock") {
                std::fs::remove_file(&p)?;
            }
        }
        Ok(())
    }
    let refs = git_dir.join("refs");
    if refs.exists() {
        locks(&refs).map_err(io(&refs))?;
    }
    for name in ["HEAD.lock", "packed-refs.lock", "config.lock"] {
        let p = git_dir.join(name);
        if p.exists() {
            std::fs::remove_file(&p).map_err(io(&p))?;
        }
    }
    let objects = git_dir.join("objects");
    if let Ok(entries) = std::fs::read_dir(&objects) {
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_file()) {
                std::fs::remove_file(e.path()).map_err(io(&e.path()))?;
            }
        }
    }
    Ok(())
}

/// Every object reachable from any ref.
fn reachable(repo: &gix::Repository) -> Result<HashSet<ObjectId>> {
    let mut seen = HashSet::new();
    let mut stack: Vec<ObjectId> = Vec::new();
    for r in repo.references().map_err(git)?.all().map_err(git)? {
        let r = r.map_err(git)?;
        if let Some(id) = r.target().try_id() {
            stack.push(id.to_owned());
        }
    }
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let obj = repo.find_object(id).map_err(git)?;
        match obj.kind {
            gix::objs::Kind::Commit => {
                let c = gix::objs::CommitRef::from_bytes(&obj.data, repo.object_hash()).map_err(git)?;
                stack.push(c.tree());
                stack.extend(c.parents());
            }
            gix::objs::Kind::Tag => {
                let t = gix::objs::TagRef::from_bytes(&obj.data, repo.object_hash()).map_err(git)?;
                stack.push(t.target());
            }
            gix::objs::Kind::Tree => {
                drop(obj);
                for (_, (mode, oid)) in tree_entries(repo, id)? {
                    if mode.is_tree() {
                        stack.push(oid);
                    } else if mode.is_blob() || mode.is_link() {
                        seen.insert(oid); // no need to read blobs
                    }
                }
            }
            gix::objs::Kind::Blob => {}
        }
    }
    Ok(seen)
}

/// Turn `packed-refs` into loose refs, so ref updates never leave old ids in it.
fn unpack_refs(repo: &gix::Repository, git_dir: &Path) -> Result<bool> {
    let packed = git_dir.join("packed-refs");
    if !packed.exists() {
        return Ok(false);
    }
    for r in repo.references().map_err(git)?.all().map_err(git)? {
        let r = r.map_err(git)?;
        let name = r.name().as_bstr().to_string();
        let Some(id) = r.target().try_id().map(|i| i.to_owned()) else { continue };
        let path = git_dir.join(&name);
        if !path.exists() {
            let dir = path.parent().expect("refs have a directory");
            std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
            let tmp = path.with_extension("unpack-tmp");
            std::fs::write(&tmp, format!("{id}\n")).map_err(|e| Error::io(&tmp, e))?;
            std::fs::File::open(&tmp).and_then(|f| f.sync_all()).map_err(|e| Error::io(&tmp, e))?;
            std::fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
            sync_ref(git_dir, &name)?;
        }
    }
    std::fs::remove_file(&packed).map_err(|e| Error::io(&packed, e))?;
    sync_dir(git_dir)?;
    Ok(true)
}

pub(crate) fn collect(repo: &gix::Repository, git_dir: &Path) -> Result<GcReport> {
    let repo = if unpack_refs(repo, git_dir)? { crate::open_repo(git_dir)?.to_thread_local() } else { repo.clone() };
    let keep = reachable(&repo)?;
    let objects = git_dir.join("objects");
    let loose_path = |id: &ObjectId| {
        let hex = id.to_string();
        objects.join(&hex[..2]).join(&hex[2..])
    };

    // Reachable objects that only live in a pack (or an alternate): write them out loose.
    let loose = gix::odb::loose::Store::at(&objects, repo.object_hash());
    let mut unpacked = Writer { repo: &repo, new: Vec::new() };
    for id in &keep {
        if !loose_path(id).exists() {
            let obj = repo.find_object(*id).map_err(git)?;
            loose.write_buf(obj.kind, &obj.data).map_err(git)?;
            unpacked.new.push(*id);
        }
    }
    unpacked.sync_new_objects(git_dir)?;

    let mut report = GcReport { objects_kept: keep.len(), ..GcReport::default() };
    for fan in std::fs::read_dir(&objects).map_err(io(&objects))?.flatten() {
        let fan_name = fan.file_name().to_string_lossy().into_owned();
        let dir = fan.path();
        if fan_name.len() != 2 || !fan_name.bytes().all(|b| b.is_ascii_hexdigit()) || !dir.is_dir() {
            continue;
        }
        let mut left = 0;
        for f in std::fs::read_dir(&dir).map_err(io(&dir))?.flatten() {
            let hex = format!("{fan_name}{}", f.file_name().to_string_lossy());
            let keep_it = ObjectId::from_hex(hex.as_bytes()).is_ok_and(|id| keep.contains(&id));
            if keep_it {
                left += 1;
            } else {
                std::fs::remove_file(f.path()).map_err(io(&f.path()))?;
                report.objects_deleted += 1;
            }
        }
        if left == 0 {
            std::fs::remove_dir(&dir).map_err(io(&dir))?;
        } else {
            sync_dir(&dir)?;
        }
    }

    // Packs and everything derived from them, then reflogs and stray *_HEAD files.
    let pack_dir = objects.join("pack");
    if let Ok(entries) = std::fs::read_dir(&pack_dir) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().ends_with(".pack") {
                report.packs_deleted += 1;
            }
            remove_any(&e.path())?;
        }
        sync_dir(&pack_dir)?;
    }
    for p in ["info/packs", "info/commit-graph", "info/commit-graphs", "info/multi-pack-index"] {
        remove_any(&objects.join(p))?;
    }
    remove_any(&git_dir.join("logs"))?;
    if let Ok(entries) = std::fs::read_dir(git_dir) {
        for e in entries.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.ends_with("_HEAD") {
                remove_any(&e.path())?;
            }
        }
    }
    sync_dir(&objects)?;
    sync_dir(git_dir)?;
    Ok(report)
}

fn io(p: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |e| Error::io(p, e)
}

fn remove_any(p: &Path) -> Result<()> {
    let r = match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p),
        Err(_) => return Ok(()),
    };
    r.map_err(|e| Error::io(p, e))
}

pub(crate) fn purge(repo: &gix::Repository, git_dir: &Path, version: &VersionId) -> Result<PurgeReport> {
    let repo = if unpack_refs(repo, git_dir)? { crate::open_repo(git_dir)?.to_thread_local() } else { repo.clone() };
    let target = resolve(&repo, version)?;
    let old_head = head(&repo)?.ok_or_else(|| Error::UnknownVersion(version.0.clone()))?;

    // The versions after the target, newest first.
    let mut later = Vec::new();
    let mut cursor = Some(old_head);
    loop {
        match cursor {
            Some(id) if id == target => break,
            Some(id) => {
                later.push(id);
                cursor = commit_of(&repo, id)?.parents.first().copied();
            }
            None => return Err(Error::UnknownVersion(version.0.clone())),
        }
    }

    // Rewrite them onto the target's parent, oldest first; trees, messages and authors stay.
    let mut base = commit_of(&repo, target)?.parents.first().copied();
    let mut w = Writer { repo: &repo, new: Vec::new() };
    let mut rewritten = Vec::new();
    for old in later.iter().rev() {
        let mut c = commit_of(&repo, *old)?;
        let rest: Vec<ObjectId> = c.parents.iter().skip(1).copied().collect();
        c.parents = base.into_iter().chain(rest).collect();
        let new = w.object(&c)?;
        rewritten.push((*old, new));
        base = Some(new);
    }
    w.sync_new_objects(git_dir)?;

    // Names: delete those on the target, move those on rewritten versions.
    let mut tags_removed = Vec::new();
    for (tag_id, tag_oid) in tag_refs(&repo)? {
        let Some(named) = read_tag(&repo, &tag_id, tag_oid)? else { continue };
        let on = named.version.oid()?;
        let name = format!("refs/tags/{tag_id}");
        if on == target {
            update_ref(&repo, &name, Some(tag_oid), None, "purge")?;
            tags_removed.push(tag_id);
        } else if let Some((_, new)) = rewritten.iter().find(|(old, _)| *old == on) {
            let (new_tag, _) =
                write_tag(&repo, git_dir, &tag_id, *new, &named.name, &named.description, &named.author, named.time)?;
            update_ref(&repo, &name, Some(tag_oid), Some(new_tag), "purge")?;
            sync_ref(git_dir, &name)?;
        }
    }
    update_ref(&repo, crate::MAIN, Some(old_head), base, "purge")?;
    if base.is_some() {
        sync_ref(git_dir, crate::MAIN)?;
    }

    let fresh = crate::open_repo(git_dir)?.to_thread_local();
    let gc = collect(&fresh, git_dir)?;
    let hex = target.to_string();
    if git_dir.join("objects").join(&hex[..2]).join(&hex[2..]).exists() {
        return Err(Error::Git(format!("purge left version {hex} on disk")));
    }
    Ok(PurgeReport {
        removed: version.clone(),
        rewritten: rewritten.into_iter().map(|(a, b)| (VersionId::from_oid(a), VersionId::from_oid(b))).collect(),
        tags_removed,
        gc,
    })
}
