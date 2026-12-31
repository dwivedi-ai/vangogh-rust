//! A file's revision (the SHA-256 of its bytes) without reading the file every time.
//!
//! Every save checks that the design on disk is still the revision the editor last saw, so a
//! change made by another program is never overwritten, and so does the first edit after each
//! save. For a 230 MB file, reading and hashing it took about 0.2 s on a warm cache and seconds
//! under memory pressure, and both checks ran while the editor's lock was held.
//!
//! Now a revision is remembered with the file's [`Stamp`] (device, inode, size, mtime, ctime) and
//! reused while the stamp is unchanged. Every write to a file moves its ctime, and no program can
//! set ctime back: the stale-guard test rewrites the bytes and restores both size and mtime, and
//! ctime still shows it. A write that lands within the same timestamp granule as the file's last
//! change might leave ctime as it was, though. So, as git does with its "racily clean" index
//! entries, a stamp is remembered only once it is *settled*: its last change was at least a
//! granule before the file was read for the hash. Then any later write lands in a later granule
//! and changes the stamp. A stamp that isn't settled yet is hashed again instead.
//! [`FsStore::settle_later`](super::FsStore) does that hash off every lock, shortly after the store
//! writes the file and after a load, so the checks under the editor's lock come down to a `stat`.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::Result;

/// What changes whenever a file's bytes change. Two equal stamps taken at different times mean
/// equal bytes once the first was settled (see the module notes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

/// Timestamp granule of a file system that stores whole seconds (FAT, HFS+).
const COARSE_GRANULE: Duration = Duration::from_secs(2);
/// Nanosecond timestamps still advance only at the kernel's clock tick (at most 10 ms, HZ=100).
const FINE_GRANULE: Duration = Duration::from_millis(20);

impl Stamp {
    /// The file's stamp now; `None` when it is missing, or where file systems have no inode
    /// change time (Windows): there every check hashes the file, as before.
    pub(super) fn of(path: &Path) -> io::Result<Option<Stamp>> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            match path.symlink_metadata() {
                Ok(m) => Ok(Some(Stamp {
                    dev: m.dev(),
                    ino: m.ino(),
                    len: m.len(),
                    mtime: (m.mtime(), m.mtime_nsec()),
                    ctime: (m.ctime(), m.ctime_nsec()),
                })),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(None)
        }
    }

    fn granule(&self) -> Duration {
        if self.mtime.1 == 0 && self.ctime.1 == 0 { COARSE_GRANULE } else { FINE_GRANULE }
    }

    /// When a write may still leave this stamp as it is: up to a granule after its last change.
    fn settles_at(&self) -> SystemTime {
        let (secs, nanos) = self.ctime;
        let changed = SystemTime::UNIX_EPOCH + Duration::new(secs.max(0) as u64, nanos.clamp(0, 999_999_999) as u32);
        changed + self.granule()
    }

    /// How long until [`Stamp::settles_at`], from now.
    pub(super) fn unsettled_for(&self) -> Duration {
        self.settles_at().duration_since(SystemTime::now()).unwrap_or_default()
    }
}

struct Known {
    path: PathBuf,
    stamp: Stamp,
    revision: String,
}

/// Each file's last settled revision, per file id.
#[derive(Default)]
pub(super) struct Revisions(std::sync::Mutex<HashMap<String, Known>>);

impl Revisions {
    /// The file's revision, if the file at `path` still has the settled stamp it was hashed with;
    /// with that stamp, to check again after copying the file.
    pub(super) fn known(&self, file: &str, path: &Path) -> io::Result<Option<(String, Stamp)>> {
        let Some(now) = Stamp::of(path)? else { return Ok(None) };
        let known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        Ok(known.get(file).filter(|k| k.path == path && k.stamp == now).map(|k| (k.revision.clone(), now)))
    }

    /// The revision of the file at `path` now: remembered, or hashed.
    pub(super) fn current(&self, file: &str, path: &Path) -> Result<String> {
        match self.known(file, path)? {
            Some((revision, _)) => Ok(revision),
            None => self.hash(file, path),
        }
    }

    /// Read and hash the file; remember the revision if its stamp was settled before the read
    /// began and stayed the same throughout.
    pub(super) fn hash(&self, file: &str, path: &Path) -> Result<String> {
        let started = SystemTime::now();
        let before = Stamp::of(path)?;
        let revision = super::disk_revision(path)?;
        let after = Stamp::of(path)?;
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match before {
            Some(stamp) if after.as_ref() == Some(&stamp) && stamp.settles_at() <= started => {
                known.insert(file.to_owned(), Known { path: path.to_owned(), stamp, revision: revision.clone() });
            }
            _ => {
                known.remove(file);
            }
        }
        Ok(revision)
    }

    pub(super) fn forget(&self, file: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(file);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_is_trusted_only_once_settled_and_while_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.vangogh");
        std::fs::write(&path, b"one").unwrap();
        let revisions = Revisions::default();
        // Just written: not settled, so it is hashed but not remembered.
        assert_eq!(revisions.hash("F", &path).unwrap(), crate::sha256_hex(b"one"));
        assert!(revisions.known("F", &path).unwrap().is_none());
        std::thread::sleep(Stamp::of(&path).unwrap().unwrap().unsettled_for() + Duration::from_millis(5));
        revisions.hash("F", &path).unwrap();
        assert_eq!(revisions.known("F", &path).unwrap().unwrap().0, crate::sha256_hex(b"one"));
        // Rewritten in place, same size: the stamp changes, so the remembered revision is not used.
        std::fs::write(&path, b"two").unwrap();
        assert!(revisions.known("F", &path).unwrap().is_none());
        assert_eq!(revisions.current("F", &path).unwrap(), crate::sha256_hex(b"two"));
        // Remembered per path: the same file id at another path is hashed.
        assert!(revisions.known("F", &dir.path().join("b.vangogh")).unwrap().is_none());
    }
}
