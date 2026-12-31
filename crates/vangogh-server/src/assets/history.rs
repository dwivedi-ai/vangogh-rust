//! Hash mentions in saved records are evidence of a reference, not a layer
//! placement. Keep collection independent of the bounded UI examples.
use serde::Serialize;
use std::{
    fs,
    io::{self, Read},
    path::Path,
};
use vangogh_versions::{ChangeKind, ListQuery, VersionInfo, Versions};

pub(crate) const ROOTS: &[&str] = &[
    "trash",
    "drafts",
    "libraries",
    "recovery",
    "runs",
    "oplog",
    "history",
    "memory",
    "brief.md",
    "research",
    "comments",
    "sessions",
];

fn unsafe_entry() -> io::Error {
    io::Error::other("Cannot verify asset references through a symlink or special file")
}

/// Scan one record at a time, retaining at most a hash across buffer boundaries.
/// Includes hashes in prose, deliberately preferring false positives for GC.
fn hashes(path: &Path, mut found: impl FnMut(&[u8])) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = options.open(path)?;
    let original = file.metadata()?;
    if !original.is_file() {
        return Err(unsafe_entry());
    }
    let mut buf = [0_u8; 16384];
    let mut hash = [0_u8; 64];
    let mut len = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            if len == 64 {
                found(&hash);
            }
            let current = path.symlink_metadata()?;
            if !current.is_file() || current.len() != original.len() || current.modified()? != original.modified()? {
                return Err(io::Error::other("Project changed while checking image references"));
            }
            return Ok(());
        }
        for &b in &buf[..n] {
            if b.is_ascii_digit() || (b'a'..=b'f').contains(&b) {
                if len < 64 {
                    hash[len] = b;
                }
                len += 1;
            } else {
                if len == 64 {
                    found(&hash);
                }
                len = 0;
            }
        }
    }
}

pub(crate) fn records(root: &Path, mut visit: impl FnMut(&Path, &[u8])) -> io::Result<()> {
    let mut pending = vec![root.to_owned()];
    while let Some(path) = pending.pop() {
        let entry = match fs::symlink_metadata(&path) {
            // Metadata roots are created on first use. A missing design or
            // disappearing child, however, makes this scan incomplete.
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && path == root
                    && path.extension().is_none_or(|x| x != "vangogh") =>
            {
                continue;
            }
            result => result?,
        };
        if entry.is_dir() {
            for child in fs::read_dir(&path)? {
                let child = child?;
                // Session payloads are independent binary copies. Their
                // content hashes already occur in the session replay log.
                if path == root && root.ends_with("sessions") && child.file_name() == "payloads" {
                    continue;
                }
                pending.push(child.path());
            }
        } else if entry.is_file() {
            hashes(&path, |hash| visit(&path, hash))?;
        } else {
            return Err(unsafe_entry());
        }
    }
    Ok(())
}

/// Visit changed designs only. Unchanged files share their earlier snapshot.
/// Never initialize a missing repository during a lookup or sweep.
pub(crate) fn versions(meta: &Path, mut visit: impl FnMut(&VersionInfo, &str, &[String])) -> io::Result<()> {
    let git = meta.join(vangogh_versions::REPO_DIR);
    match fs::symlink_metadata(&git) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Ok(m) if !m.is_dir() => return Err(unsafe_entry()),
        result => {
            result?;
        }
    }
    let lock = meta.join(vangogh_versions::LOCK_FILE);
    if !fs::symlink_metadata(git.join("HEAD"))?.is_file() || lock.is_symlink() {
        return Err(unsafe_entry());
    }
    let repo = Versions::open(meta).map_err(io::Error::other)?;
    let mut query = ListQuery::default();
    loop {
        let page = repo.list(&query).map_err(io::Error::other)?;
        for version in page.versions {
            for change in &version.changes {
                if change.change == ChangeKind::Removed || !change.path.ends_with(".vangogh") {
                    continue;
                }
                // A checkpoint can name an unavailable image. Its hash still
                // protects bytes recovered after the checkpoint was made.
                let content = repo
                    .read(&version.id, &change.path)
                    .map_err(io::Error::other)?
                    .ok_or_else(|| io::Error::other("Missing design in version history"))?;
                visit(&version, &change.path, &vangogh_versions::image_hashes_in(&content));
            }
        }
        if page.next.is_none() {
            return Ok(());
        }
        query.after = page.next;
    }
}

#[derive(Default, Serialize)]
pub(super) struct History {
    groups: Vec<Group>,
    incomplete: Vec<&'static str>,
}

#[derive(Serialize)]
struct Group {
    kind: &'static str,
    count: usize,
    examples: Vec<String>,
}

impl Group {
    fn add(&mut self, example: impl FnOnce() -> String) {
        self.count += 1;
        if self.examples.len() < 5 {
            self.examples.push(example());
        }
    }
}

pub(super) fn scan(meta: &Path, hash: &str, files: &[crate::model::FileMeta]) -> History {
    let mut history = History::default();
    let mut group = Group { kind: "versions", count: 0, examples: vec![] };
    if versions(meta, |version, file, images| {
        if images.iter().any(|image| image == hash) {
            group.add(|| {
                let id = version.id.as_str().chars().take(10).collect::<String>();
                let title = version.tags.first().map_or(&version.summary, |tag| &tag.name);
                let name = files.iter().find(|f| f.id == file.trim_end_matches(".vangogh")).map_or(file, |f| &f.name);
                format!("{name} · {title} · {id}")
            });
        }
    })
    .is_err()
    {
        history.incomplete.push(group.kind);
    }
    if group.count > 0 {
        history.groups.push(group);
    }
    for &kind in ROOTS {
        let root = meta.join(kind);
        let mut group = Group { kind, count: 0, examples: vec![] };
        let mut last = None;
        if records(&root, |path, value| {
            if value == hash.as_bytes() && last.as_deref() != Some(path) {
                last = Some(path.to_owned());
                group.add(|| path.strip_prefix(meta).expect("under metadata").to_string_lossy().into_owned());
            }
        })
        .is_err()
        {
            history.incomplete.push(kind);
        }
        if group.count > 0 {
            history.groups.push(group);
        }
    }
    history
}
