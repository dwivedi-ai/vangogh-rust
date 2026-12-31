//! One writer at a time: an OS advisory lock on `.vangogh/versions.lock`.
//!
//! Writers (commit, tags, purge) take it exclusively; readers take it shared, so a purge never
//! deletes objects under a concurrent read. The OS releases the lock when its holder exits or
//! crashes, so a crash never leaves the repository locked (unlike a `*.lock` file, which is why
//! [`crate::Versions`] removes git's stale `*.lock` files while holding this lock).

use std::fs::{File, OpenOptions};
use std::path::Path;

use crate::Error;

pub(crate) struct Guard {
    file: File,
}

pub(crate) fn exclusive(path: &Path) -> Result<Guard, Error> {
    let file = open(path)?;
    file.lock().map_err(|e| Error::io(path, e))?;
    Ok(Guard { file })
}

pub(crate) fn shared(path: &Path) -> Result<Guard, Error> {
    let file = open(path)?;
    file.lock_shared().map_err(|e| Error::io(path, e))?;
    Ok(Guard { file })
}

fn open(path: &Path) -> Result<File, Error> {
    OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path).map_err(|e| Error::io(path, e))
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
