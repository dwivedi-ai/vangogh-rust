//! Append-only JSON-lines files (op logs, run logs, history): read them line by line from raw
//! bytes, so one torn or corrupt line — e.g. a multi-byte character cut by a crash mid-append —
//! is skipped instead of making the whole file unreadable (H1 S2).

use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

use crate::metadata::checked;
pub(crate) use crate::metadata::{bytes, check_directory, check_records_directory, open as open_log};

/// Run and session records have the same privacy and durability requirements.
pub(crate) fn append_log(path: &Path) -> io::Result<File> {
    crate::workspace::prepare_records(path).map_err(io::Error::other)?;
    if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
        return Err(io::Error::other("Expected a regular project log"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = checked(options.open(path)?)?;
    #[cfg(unix)]
    if file.metadata()?.len() == 0 {
        File::open(path.parent().expect("records directory"))?.sync_all()?;
    }
    Ok(file)
}

/// The file's non-empty lines that are valid UTF-8, in order, with their 1-based line numbers,
/// and how many lines were skipped as undecodable. A missing file reads as empty.
pub fn lines(path: &Path) -> (Vec<(usize, String)>, usize) {
    let bytes = match bytes(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(path = %path.display(), %e, "Log unavailable");
            }
            return (vec![], 0);
        }
    };
    let mut out = vec![];
    let mut skipped = 0;
    for (i, raw) in bytes.split(|b| *b == b'\n').enumerate() {
        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match std::str::from_utf8(raw) {
            Ok(s) => out.push((i + 1, s.to_string())),
            Err(_) => {
                tracing::warn!("{} line {}: not valid UTF-8 (torn write?); skipping", path.display(), i + 1);
                skipped += 1;
            }
        }
    }
    (out, skipped)
}

/// Each line parsed as `T`; lines that don't decode or parse are skipped.
pub fn records<T: serde::de::DeserializeOwned>(path: &Path) -> Vec<T> {
    lines(path).0.into_iter().filter_map(|(_, l)| serde_json::from_str(&l).ok()).collect()
}

/// A cache generation must describe exactly this file, even after replacement.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct Stamp {
    pub len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

pub(crate) fn stamp(file: &File) -> io::Result<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    Ok(Stamp {
        len: m.len(),
        modified: m.modified()?,
        #[cfg(unix)]
        identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
    })
}

pub(crate) fn sidecar(path: &Path) -> PathBuf {
    path.with_extension("offsets")
}

pub(crate) fn cache<T: Serialize + ?Sized>(path: &Path, source: &Stamp, spans: &T) {
    let Ok(body) = serde_json::to_vec(&(source, spans)) else { return };
    let mut bytes = vangogh_store::sha256_hex(&body).into_bytes();
    bytes.extend(body);
    let index = sidecar(path);
    if check_directory(path).is_err()
        || index.symlink_metadata().is_ok_and(|m| !m.is_file() || m.permissions().readonly())
    {
        return;
    }
    if let Err(e) = vangogh_io::stage_existing(&index, &bytes).and_then(|staged| staged.commit(&index)) {
        tracing::warn!("could not cache log offsets: {e}");
    }
}

pub(crate) fn cached<T: serde::de::DeserializeOwned>(path: &Path, source: &Stamp) -> Option<T> {
    let bytes = bytes(&sidecar(path)).ok()?;
    let (digest, body) = bytes.split_at_checked(64)?;
    if digest != vangogh_store::sha256_hex(body).as_bytes() {
        return None;
    }
    let (saved, spans): (Stamp, T) = serde_json::from_slice(body).ok()?;
    (source == &saved).then_some(spans)
}

/// Logical reads include cache hits, so a full rescan cannot hide behind a warm OS cache.
/// Measure one isolated test at a time, including any work on the Tokio blocking pool.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn process_read_bytes() -> u64 {
    std::fs::read_to_string("/proc/self/io")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("rchar: "))
        .unwrap()
        .parse()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn torn_and_garbage_lines_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.jsonl");
        let mut bytes = b"{\"a\":1}\n".to_vec();
        bytes.extend(b"{\"label\":\"Caf\xc3\n"); // a multi-byte char cut in half
        bytes.extend(b"\n{\"a\":2}\nnot json\n");
        std::fs::write(&p, &bytes).unwrap();
        let (lines, skipped) = lines(&p);
        assert_eq!(skipped, 1);
        assert_eq!(lines.iter().map(|(n, _)| *n).collect::<Vec<_>>(), vec![1, 4, 5]);
        let recs: Vec<serde_json::Value> = records(&p);
        assert_eq!(recs, vec![serde_json::json!({"a":1}), serde_json::json!({"a":2})]);
        assert_eq!(super::lines(&dir.path().join("missing")).0.len(), 0);
    }
}
