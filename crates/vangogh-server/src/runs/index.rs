//! The latest complete line for each run. Both ranges point into the original
//! JSONL so Activity can fetch just RunInfo, never steps, context or inverse ops.
use super::{RunInfo, RunRecord, RunStatus};
use crate::jsonl::{Stamp, cache, cached, open_log, stamp};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub(crate) type Index = BTreeMap<String, Offset>;

#[derive(Serialize, Deserialize)]
pub(crate) struct Offset {
    pub at: String,
    // Invalidate cached receipts written before Undo required a guard.
    #[serde(rename = "guardedUndo")]
    pub can_revert: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_id: Option<String>,
    start: u64,
    end: u64,
    info_start: u64,
    info_end: u64,
}

#[derive(Deserialize)]
struct Fields<'a> {
    #[serde(borrow)]
    run: &'a RawValue,
}

pub(crate) fn time(run: &RunInfo) -> &str {
    run.finished_at.as_deref().unwrap_or(&run.created_at)
}

fn observe(index: &mut Index, start: u64, line: &[u8]) {
    let Ok(fields) = serde_json::from_slice::<Fields>(line) else { return };
    // Skip malformed records just as the old full log reader did. The next
    // lookup should still find an earlier undoable result for this id.
    let Ok(record) = serde_json::from_slice::<RunRecord>(line) else { return };
    let run = record.run;
    let can_revert = run.can_revert(&record.reverse, record.undo_guard.as_deref());
    // serde borrows this JSON value directly from the line, regardless of key order.
    let info_start = start + (fields.run.get().as_ptr() as usize - line.as_ptr() as usize) as u64;
    let offset = Offset {
        file_id: record.file_id,
        start,
        end: start + line.len() as u64,
        info_start,
        info_end: info_start + fields.run.get().len() as u64,
        at: time(&run).to_owned(),
        can_revert,
    };
    index.insert(run.run_id, offset);
}

fn valid(path: &Path, source: &Stamp) -> Option<Index> {
    let index: Index = cached(path, source)?;
    index
        .values()
        .all(|r| r.start < r.info_start && r.info_start < r.info_end && r.info_end < r.end && r.end <= source.len)
        .then_some(index)
}

fn rebuild(path: &Path, file: &mut File, source: &Stamp, writable: bool) -> io::Result<Index> {
    let mut index = Index::new();
    let mut input = BufReader::new(file.take(source.len));
    let mut pos = 0;
    let mut line = vec![];
    while input.read_until(b'\n', &mut line)? > 0 {
        if !line.ends_with(b"\n") {
            break;
        }
        observe(&mut index, pos, &line);
        pos += line.len() as u64;
        line.clear();
    }
    if writable && &stamp(file)? == source {
        cache(path, source, &index);
    }
    Ok(index)
}

pub(crate) fn latest(path: &Path) -> Index {
    // Generic readers have no project write grant. Append and workspace
    // listing paths refresh sidecars when storage allows it.
    load(path, false)
}

pub(crate) fn load(path: &Path, writable: bool) -> Index {
    match load_checked(path, writable) {
        Ok(index) => index,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(path = %path.display(), %e, "Run log unavailable");
            }
            Index::new()
        }
    }
}

pub(crate) fn load_checked(path: &Path, writable: bool) -> io::Result<Index> {
    let mut file = open_log(path)?;
    let source = stamp(&file)?;
    match valid(path, &source) {
        Some(index) => Ok(index),
        None => rebuild(path, &mut file, &source, writable),
    }
}

/// Reconcile a stale session or draft after interruption between receipt and cleanup.
pub(crate) fn terminal(index: &Index, path: &Path, id: &str, project: &str) -> Option<RunInfo> {
    index.get(id)?.info(path, id).filter(|info| {
        info.belongs_to(project) && !matches!(info.status, RunStatus::Running | RunStatus::AwaitingReview)
    })
}

/// A queued Undo supersedes its Applied line. Other queued copies cannot
/// override a durable terminal result.
pub(crate) fn prefer_pending(logged: Option<&RunInfo>, queued: &RunInfo) -> bool {
    logged.is_none_or(|r| {
        matches!(r.status, RunStatus::Running | RunStatus::AwaitingReview)
            || (queued.status == RunStatus::Reverted && r.status != RunStatus::Reverted)
    })
}

/// Fold an enumerated receipt into an Activity scan. Never expose the same run twice.
pub(crate) fn pending(
    history: &mut Index,
    log: &Path,
    path: &Path,
    id: &str,
    project: &str,
) -> io::Result<Option<(RunInfo, bool)>> {
    if !crate::model::valid_id(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid queued receipt id"));
    }
    crate::jsonl::check_directory(log)?;
    let (record, _) = super::receipts::read_pending(path, id, project)?;
    if !prefer_pending(terminal(history, log, id, project).as_ref(), &record.run) {
        return Ok(None);
    }
    history.remove(id);
    let can_revert = record.run.can_revert(&record.reverse, record.undo_guard.as_deref());
    Ok(Some((record.run, can_revert)))
}

pub(super) fn append(path: &Path, mut line: Vec<u8>) -> io::Result<()> {
    let mut file = crate::jsonl::append_log(path)?;
    let before = stamp(&file)?;
    let mut index = if before.len == 0 { Some(Index::new()) } else { valid(path, &before) };
    if before.len > 0 {
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last != [b'\n'] {
            file.write_all(b"\n")?;
            index = None;
        }
    }
    line.push(b'\n');
    file.write_all(&line)?;
    file.sync_data()?;
    if let Some(mut index) = index
        && let Ok(after) = stamp(&file)
        && after.len == before.len + line.len() as u64
    {
        observe(&mut index, before.len, &line);
        cache(path, &after, &index);
    }
    Ok(())
}

impl Offset {
    fn read<T: serde::de::DeserializeOwned>(&self, path: &Path, start: u64, end: u64) -> Option<T> {
        let mut file = open_log(path).ok()?;
        let mut delimiter = [0];
        for pos in [self.start, self.end] {
            if pos == 0 {
                continue;
            }
            file.seek(SeekFrom::Start(pos - 1)).ok()?;
            file.read_exact(&mut delimiter).ok()?;
            if delimiter != [b'\n'] {
                return None;
            }
        }
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        file.take(end - start).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 != end - start {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }

    pub(crate) fn info(&self, path: &Path, id: &str) -> Option<RunInfo> {
        if self.file_id.as_deref().is_some_and(|owner| path.file_stem() != Some(owner.as_ref())) {
            return None;
        }
        self.read::<RunInfo>(path, self.info_start, self.info_end)
            .filter(|r| r.run_id == id && time(r) == self.at)
            .or_else(|| self.record(path, id).map(|r| r.run))
    }

    /// Read only the indexed record. Recovery callers can have a read-only project.
    pub(crate) fn record(&self, path: &Path, id: &str) -> Option<RunRecord> {
        let read = |r: &Offset| {
            r.read::<RunRecord>(path, r.start, r.end)
                .filter(|v| v.run.run_id == id && time(&v.run) == r.at && v.belongs_to_log(path))
        };
        read(self).or_else(|| {
            let mut file = open_log(path).ok()?;
            let source = stamp(&file).ok()?;
            read(rebuild(path, &mut file, &source, false).ok()?.get(id)?)
        })
    }
}

pub(super) fn detail(path: &Path, id: &str) -> Option<RunRecord> {
    latest(path).get(id)?.record(path, id)
}

#[cfg(test)]
mod tests;
