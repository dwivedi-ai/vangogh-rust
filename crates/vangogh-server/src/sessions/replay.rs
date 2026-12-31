//! Disposable run offsets. The JSONL log is authoritative. Published under the
//! session lock only after writing the log. Rebuild by streaming, one line at a time.
use super::ConversationLine;
use crate::jsonl::{Stamp, cache, stamp};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use vangogh_ai::{
    history::{REPLAY_BUDGET, TRIMMED_NOTE},
    messages::{Message, Role},
};

/// A stop or failed preflight can legitimately have no provider messages.
pub(super) struct Run {
    pub(super) id: String,
    pub(super) owner: Option<PathBuf>,
    pub(super) expected: bool,
}

const GAP_NOTE: &str =
    "[Earlier session history is missing or incomplete. Verify prior decisions against the current design.]";

#[derive(Serialize, Deserialize)]
struct Span {
    run: String,
    start: u64,
    end: u64,
    cost: usize,
    image_chars: usize,
}

#[derive(Default)]
struct Validation {
    pending: HashSet<String>,
    invalid: bool,
    count: Option<usize>,
    seen: usize,
}

impl Validation {
    fn complete(&self) -> bool {
        !self.invalid && self.pending.is_empty() && self.count.is_none_or(|n| n == self.seen)
    }

    fn observe(&mut self, line: &ConversationLine) {
        let m = &line.message;
        if self.seen == 0 {
            self.invalid |= m.role != Role::User;
            self.count = line.count;
        } else {
            self.invalid |= line.count.is_some();
        }
        self.seen += 1;
        for b in &m.content {
            match b["type"].as_str() {
                Some("tool_use") => {
                    self.invalid |= m.role != Role::Assistant
                        || !b["id"].as_str().is_some_and(|id| self.pending.insert(id.to_owned()))
                }
                Some("tool_result") => {
                    self.invalid |=
                        m.role != Role::User || !b["tool_use_id"].as_str().is_some_and(|id| self.pending.remove(id))
                }
                _ => {}
            }
        }
    }
}

fn scan(input: impl BufRead, pos: u64, spans: &mut Vec<Span>) -> io::Result<()> {
    scan_limited(input, pos, spans, u64::MAX)
}

fn scan_limited(mut input: impl BufRead, mut pos: u64, spans: &mut Vec<Span>, line_limit: u64) -> io::Result<()> {
    let mut current: Option<Span> = None;
    let mut validation = Validation::default();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let start = pos;
        pos += (&mut input).take(line_limit).read_until(b'\n', &mut buf)? as u64;
        if !buf.ends_with(b"\n") {
            if buf.len() as u64 == line_limit {
                return Err(io::Error::other("A session entry exceeds the transcript limit"));
            }
            break;
        }
        let Ok(mut line) = serde_json::from_slice::<ConversationLine>(&buf) else {
            // A torn tail may be followed by a new run after restart.
            // Only invalidate the previous run if the gap was *inside* it.
            continue;
        };
        if current.as_ref().is_none_or(|s| s.run != line.run_id) {
            if let Some(span) = current.take()
                && validation.complete()
            {
                spans.push(span);
            }
            validation = Validation::default();
            current = Some(Span { run: line.run_id.clone(), start, end: start, cost: 0, image_chars: 0 });
        }
        let span = current.as_mut().unwrap();
        validation.invalid |= span.end != start;
        validation.observe(&line);
        span.image_chars = span.image_chars.saturating_add(line.attachment_chars());
        span.cost = span.cost.saturating_add(line.replay_cost());
        span.end = pos;
    }
    if let Some(span) = current
        && validation.complete()
    {
        spans.push(span);
    }
    Ok(())
}

fn cached(path: &Path, source: &Stamp) -> Option<Vec<Span>> {
    let spans: Vec<Span> = crate::jsonl::cached(path, source)?;
    let mut end = 0;
    for s in &spans {
        if s.start < end || s.start >= s.end || s.end > source.len {
            return None;
        }
        end = s.end;
    }
    Some(spans)
}

mod append;
mod transcript;
pub(super) use append::Append;

#[cfg(test)]
fn append(path: &Path, lines: &mut [ConversationLine]) -> io::Result<()> {
    Append::new(lines.to_vec()).flush(path)
}

struct Log {
    source: Stamp,
    payloads: std::path::PathBuf,
    results: PathBuf,
    file: File,
    spans: HashMap<String, Span>,
}

enum Access {
    Replay { rebuild: bool },
    Transcript,
}

fn open(path: &Path, rebuild: bool) -> io::Result<Log> {
    indexed(path, Access::Replay { rebuild })
}

fn indexed(path: &Path, access: Access) -> io::Result<Log> {
    let mut file = crate::jsonl::open_log(path)?;
    let source = stamp(&file)?;
    let spans = if !matches!(access, Access::Replay { rebuild: true })
        && let Some(spans) = cached(path, &source)
    {
        spans
    } else {
        let mut spans = vec![];
        let limit = match access {
            Access::Replay { .. } => u64::MAX,
            Access::Transcript => transcript::RUN_BYTES,
        };
        scan_limited(BufReader::new(&mut file), 0, &mut spans, limit)?;
        if stamp(&file)? != source {
            return Err(io::Error::other("Session changed while indexing"));
        }
        if matches!(access, Access::Replay { .. }) {
            cache(path, &source, &spans);
        }
        spans
    };
    let count = spans.len();
    let spans: HashMap<_, _> = spans.into_iter().map(|s| (s.run.clone(), s)).collect();
    if matches!(access, Access::Transcript) && spans.len() != count {
        return Err(io::Error::other("Ambiguous session offsets"));
    }
    Ok(Log {
        source,
        payloads: path.with_file_name("payloads"),
        results: path.with_file_name("tool-results"),
        file,
        spans,
    })
}

impl Log {
    fn read(&mut self, span: &Span, bytes: &mut u64) -> io::Result<Option<Vec<Message>>> {
        let mut messages = vec![];
        let complete = Self::visit(&mut self.file, span, |mut record| {
            *bytes += record.load_attachments(&self.payloads);
            let Some(loaded) = record.load_results(&self.results) else {
                tracing::warn!(run = %span.run, "A stored tool result is missing or corrupt");
                return false;
            };
            *bytes += loaded;
            messages.push(record.message);
            true
        })?;
        Ok(complete.then_some(messages))
    }

    /// Validate every record before returning any projected data. A transcript
    /// needs the same identity and completeness checks, but no tool or image IO.
    fn visit(file: &mut File, span: &Span, mut visit: impl FnMut(ConversationLine) -> bool) -> io::Result<bool> {
        file.seek(SeekFrom::Start(span.start.saturating_sub(1)))?;
        if span.start > 0 {
            let mut delimiter = [0];
            file.read_exact(&mut delimiter)?;
            if delimiter != [b'\n'] {
                return Err(io::Error::other("Invalid session offset"));
            }
        }
        let mut input = BufReader::new(file.take(span.end - span.start));
        let mut line = vec![];
        let mut validation = Validation::default();
        let mut cost = 0usize;
        let mut image_chars = 0usize;
        while input.read_until(b'\n', &mut line)? > 0 {
            let mut record: ConversationLine = serde_json::from_slice(&line)?;
            if record.run_id != span.run || !line.ends_with(b"\n") {
                return Err(io::Error::other("Invalid session record"));
            }
            validation.observe(&record);
            cost = cost.saturating_add(record.replay_cost());
            image_chars = image_chars.saturating_add(record.attachment_chars());
            if image_chars > span.image_chars {
                return Err(io::Error::other("Invalid session attachment budget"));
            }
            if !visit(record) {
                return Ok(false);
            }
            line.clear();
        }
        if !validation.complete()
            || cost != span.cost
            || image_chars != span.image_chars
            || input.into_inner().limit() != 0
        {
            return Err(io::Error::other("Incomplete session run"));
        }
        Ok(true)
    }
}

/// New forks read inherited runs from the parent's log. Old forks with their own
/// complete copy prefer that copy and never replay a run twice.
pub(super) fn recent(path: &Path, runs: &[Run]) -> io::Result<(Vec<Message>, u64, bool)> {
    match read_recent(path, runs, false) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => read_recent(path, runs, true),
        result => result,
    }
}

// Empty sessions and forks can legitimately have no local message log.
// A real I/O error must surface before a follow-up loses its context.
fn optional_log(path: &Path, rebuild: bool) -> io::Result<Option<Log>> {
    match open(path, rebuild) {
        Ok(log) => Ok(Some(log)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn read_recent(path: &Path, runs: &[Run], rebuild: bool) -> io::Result<(Vec<Message>, u64, bool)> {
    let mut own = optional_log(path, rebuild)?;
    let mut inherited: Option<(&PathBuf, Option<Log>)> = None;
    let mut chunks = vec![];
    let mut cost = 0usize;
    let mut bytes = 0;
    let mut note = None;
    let mut image_chars = 0usize;
    for Run { id, owner, expected } in runs.iter().rev() {
        let log = if let Some(source) = owner
            && own.as_ref().is_none_or(|l| !l.spans.contains_key(id))
        {
            // Only one extra log handle is needed as inherited runs are
            // contiguous by owner. Stop opening ancestors at the budget.
            if inherited.as_ref().is_none_or(|(path, _)| *path != source) {
                inherited = Some((source, optional_log(source, rebuild)?));
            }
            inherited.as_mut().and_then(|(_, log)| log.as_mut())
        } else {
            own.as_mut()
        };
        if let Some(log) = log
            && let Some(span) = log.spans.remove(id)
        {
            cost = cost.saturating_add(span.cost);
            image_chars = image_chars.saturating_add(span.image_chars);
            if !chunks.is_empty() && (cost > REPLAY_BUDGET || image_chars > super::payloads::REPLAY_IMAGE_CHARS) {
                note = Some(TRIMMED_NOTE);
                break;
            }
            bytes += span.end - span.start;
            if let Some(messages) = log.read(&span, &mut bytes)? {
                chunks.push(messages);
                continue;
            }
        } else if !expected {
            continue;
        }
        if chunks.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "The latest conversation is missing or incomplete. Restore its history from backup or start a new session.",
            ));
        }
        note = Some(GAP_NOTE);
        break;
    }
    let mut messages: Vec<Message> = chunks.into_iter().rev().flatten().collect();
    if let Some(text) = note
        && let Some(m) = messages.first_mut()
    {
        m.content.insert(0, serde_json::json!({"type":"text","text":text}));
    }
    Ok((messages, bytes, note.is_some()))
}

#[cfg(test)]
mod tests;
