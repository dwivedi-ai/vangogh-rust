//! Display-only offsets for settled transcripts. Only a canonical load can
//! populate the cache. All writers, recovery and provider replay still load
//! the session files directly, including every inherited boundary.
use super::*;
use crate::jsonl::{Stamp, open_log, stamp};
use recovery::Recovery;
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use summaries::Row;

#[cfg(test)]
mod tests;

const ENTRIES: usize = 8;
const MAX_ROWS: usize = 16_384;
const MAX_SUMMARY: usize = 128 * 1024;
type Id = [u8; 26];

struct Span {
    id: Id,
    owner: u8,
    start: u64,
    len: u32,
}

struct Index {
    project: Id,
    session: Id,
    rows: Box<[Span]>,
    // A byte cap covers variable-sized names, file IDs, prompts and ancestry.
    summary: Box<[u8]>,
}

#[derive(Default)]
pub(super) struct Cache(std::sync::Mutex<VecDeque<Index>>);

impl Cache {
    fn take(&self, project: &str, session: &str) -> Option<Index> {
        let mut entries = self.0.lock().unwrap();
        let at = entries
            .iter()
            .position(|entry| entry.project == project.as_bytes() && entry.session == session.as_bytes())?;
        entries.remove(at)
    }

    fn put(&self, index: Index) {
        let mut entries = self.0.lock().unwrap();
        if entries.len() == ENTRIES {
            entries.pop_front();
        }
        entries.push_back(index);
    }
}

#[derive(Default)]
pub(super) struct Builder {
    sources: Vec<(String, Stamp)>,
    spans: HashMap<Id, Span>,
}

impl Builder {
    pub(super) fn capture(&mut self, s: &SessionFile, source: &Stamp, bytes: &[u8]) -> Option<()> {
        // Flattened legacy forks need the full prefix comparison against
        // their original sources. Never infer a log owner from their IDs.
        if (s.fork_of.is_some() && s.inherited_runs.is_none())
            || (self.sources.is_empty() && s.inherited_runs.is_none() && source.len < 16_384)
            || self.sources.len() >= 64
            || s.runs.len() > MAX_ROWS - self.spans.len()
        {
            return None;
        }
        #[derive(Deserialize)]
        struct Rows<'a> {
            #[serde(borrow)]
            runs: Vec<&'a serde_json::value::RawValue>,
        }
        let raw = serde_json::from_slice::<Rows>(bytes).ok()?;
        let owner = self.sources.len() as u8;
        self.sources.push((s.id.clone(), source.clone()));
        for (run, value) in s.runs.iter().zip(raw.runs) {
            if run.info.session_id.as_deref() != Some(&s.id) || !valid_id(&run.info.run_id) {
                return None;
            }
            let id = run.info.run_id.as_bytes().try_into().ok()?;
            let value = value.get();
            let start = (value.as_ptr() as usize).checked_sub(bytes.as_ptr() as usize)? as u64;
            let len = value.len().try_into().ok()?;
            if len > 256 * 1024 || self.spans.insert(id, Span { id, owner, start, len }).is_some() {
                return None;
            }
        }
        Some(())
    }

    fn finish(mut self, s: &SessionFile, info: &SessionInfo, applied: Option<(String, String)>) -> Option<Index> {
        if applied.is_some() != (info.state == SessionState::Applied) {
            return None;
        }
        let project = info.project_id.as_bytes().try_into().ok()?;
        let session = s.id.as_bytes().try_into().ok()?;
        let row = Row { info: info.clone(), parents: self.sources, applied };
        let summary = serde_json::to_vec(&row).ok()?;
        if summary.len() > MAX_SUMMARY {
            return None;
        }
        // Resolve truncation and branch order from the already validated
        // canonical result. A duplicate or ambiguous ID disables caching.
        let rows =
            s.runs.iter().map(|run| self.spans.remove(run.info.run_id.as_bytes())).collect::<Option<Box<[_]>>>()?;
        Some(Index { project, session, rows, summary: summary.into_boxed_slice() })
    }
}

pub(super) enum Metadata {
    Cached { runs: Vec<SessionRun>, older: Option<String>, inherited: HashMap<String, PathBuf> },
    Full { session: Box<SessionFile>, parents: Vec<(String, Stamp)> },
}

impl Index {
    fn select(
        &self,
        dir: &Path,
        recovery: &mut Recovery<'_>,
        before: Option<&str>,
        limit: usize,
    ) -> Option<(SessionInfo, Metadata)> {
        let row: Row = serde_json::from_slice(&self.summary).ok()?;
        if !row.current(dir, recovery) {
            return None;
        }
        let range = page_range(&self.rows, before, Some(limit), |span, id| span.id == id.as_bytes()).ok()?;
        let mut inherited = HashMap::new();
        let mut runs = Vec::with_capacity(range.len());
        let mut bytes = Vec::new();
        for group in self.rows[range.clone()].chunk_by(|a, b| a.owner == b.owner) {
            let (owner, generation) = row.parents.get(group[0].owner as usize)?;
            let mut file = open_log(&dir.join(format!("{owner}.json"))).ok()?;
            for span in group {
                file.seek(SeekFrom::Start(span.start)).ok()?;
                bytes.resize(span.len as usize, 0);
                file.read_exact(&mut bytes).ok()?;
                let run: SessionRun = serde_json::from_slice(&bytes).ok()?;
                if run.info.run_id.as_bytes() != span.id
                    || run.info.session_id.as_ref() != Some(owner)
                    || !run.info.belongs_to(&row.info.project_id)
                {
                    return None;
                }
                if owner != &row.info.id {
                    inherited.insert(run.info.run_id.clone(), dir.join(format!("{owner}.messages.jsonl")));
                }
                runs.push(run);
            }
            if &stamp(&file).ok()? != generation {
                return None;
            }
        }
        recovery.normalize_runs(&row.info.id, &mut runs);
        let older = (range.start > 0).then(|| runs[0].info.run_id.clone());
        Some((row.info, Metadata::Cached { runs, older, inherited }))
    }
}

impl Sessions {
    pub(super) async fn metadata(
        self: &Arc<Self>,
        dir: &Path,
        project: &str,
        id: &str,
        before: Option<&str>,
        limit: Option<usize>,
    ) -> ApiResult<(SessionInfo, Metadata)> {
        let writable = self.ws.ensure_project_writable(project).await.is_ok();
        let (sessions, dir, project, id, before) =
            (self.clone(), dir.to_owned(), project.to_owned(), id.to_owned(), before.map(str::to_owned));
        crate::workspace::blocking(move || {
            let mut recovery = Recovery::new(&sessions.live, &project, &dir, writable);
            if let Some(limit) = limit
                && let Some(index) = sessions.pages.take(&project, &id)
                && let Some(hit) = index.select(&dir, &mut recovery, before.as_deref(), limit)
            {
                sessions.pages.put(index);
                return Ok(hit);
            }
            // Unix stamps include device, inode and ctime in addition to
            // size and mtime. Never rely on a mutable timestamp alone.
            let mut builder = (cfg!(unix) && limit.is_some()).then(Builder::default);
            let mut parents = Vec::new();
            let mut session = storage::indexed(&dir, &id, &mut parents, &mut builder)?;
            if !session.settled() {
                builder = None;
            }
            let applied = session.latest_applied();
            recovery.normalize(&mut session)?;
            let info = sessions.info(&project, &session);
            if let Some(index) = builder.and_then(|b| b.finish(&session, &info, applied)) {
                sessions.pages.put(index);
            }
            Ok::<_, ApiError>((info, Metadata::Full { session: Box::new(session), parents }))
        })
        .await
    }
}
