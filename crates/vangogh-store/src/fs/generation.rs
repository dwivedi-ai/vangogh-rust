//! Bind the in-memory log position to the exact bytes the writer saw.
//! Normal appends hash only the new batch. Permission changes, a failed
//! write rolled back in place or a restored copy can retry after verifying
//! the existing bytes, without trusting a changed path or timestamp.
use super::{Error, Result, disk_revision, mutable_metadata, open_optional};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl From<Metadata> for Stamp {
    fn from(m: Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: m.len(),
            modified: m.modified().ok(),
            #[cfg(unix)]
            identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Generation {
    stamp: Option<Stamp>,
    digest: Sha256,
}

impl Generation {
    pub(super) fn read(path: &Path) -> Result<(Vec<u8>, Self)> {
        let Some(mut file) = open_optional(path)? else { return Ok((vec![], Self::default())) };
        let before = Stamp::from(file.metadata()?);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if before != Stamp::from(file.metadata()?) || before.len != bytes.len() as u64 {
            return Err(Error::JournalChanged);
        }
        let digest = Sha256::new_with_prefix(&bytes);
        Ok((bytes, Self { stamp: Some(before), digest }))
    }

    pub(super) fn empty(&self) -> bool {
        self.stamp.is_none_or(|s| s.len == 0)
    }

    pub(super) fn same_bytes(&self, other: &Self) -> bool {
        self.digest.clone().finalize() == other.digest.clone().finalize()
    }

    pub(super) fn check(&self, path: &Path, file: Option<&File>) -> Result<u64> {
        let Some(file) = file else {
            return if self.empty() && !path.try_exists()? { Ok(0) } else { Err(Error::JournalChanged) };
        };
        let stamp = Stamp::from(mutable_metadata(path, file)?);
        if stamp.len != self.stamp.map_or(0, |s| s.len) {
            return Err(Error::JournalChanged);
        }
        if stamp.len > 0
            && (cfg!(not(unix)) || stamp.modified.is_none() || self.stamp != Some(stamp))
            && disk_revision(path)? != format!("{:x}", self.digest.clone().finalize())
        {
            return Err(Error::JournalChanged);
        }
        Ok(stamp.len)
    }

    /// Remove a torn tail only from the bytes that produced this head.
    pub(super) fn trim(&mut self, bytes: &[u8], valid: usize) -> Result<()> {
        if Sha256::digest(bytes) != self.digest.clone().finalize() {
            return Err(Error::JournalChanged);
        }
        self.digest = Sha256::new_with_prefix(&bytes[..valid]);
        Ok(())
    }

    pub(super) fn written(mut self, meta: Metadata, before: u64, bytes: &[u8]) -> Result<Self> {
        if !meta.is_file() || meta.len() != before + bytes.len() as u64 {
            return Err(Error::JournalChanged);
        }
        self.stamp = Some(meta.into());
        self.digest.update(bytes);
        Ok(self)
    }
}
