//! A verified on-disk proposal keeps only a summary and its revision resident.
//! Read-only clients get temporary data. Mutating reviews hydrate under the
//! same file lock as their final dependency check.
use super::*;
use crate::docs::{DocState, OpenDoc};
use crate::wire::DraftSummary;
use std::{fs, io};
use vangogh_commands::CommandError;

pub(super) fn read_stamped(path: &Path) -> io::Result<(Vec<u8>, crate::jsonl::Stamp)> {
    use std::io::Read;
    let mut file = crate::jsonl::open_log(path)?;
    let source = crate::jsonl::stamp(&file)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if crate::jsonl::stamp(&file)? != source {
        return Err(io::Error::other("Suggestion changed while loading. Try again."));
    }
    Ok((bytes, source))
}

pub(super) fn unchanged(path: &Path, source: &crate::jsonl::Stamp) -> io::Result<()> {
    if crate::jsonl::stamp(&crate::jsonl::open_log(path)?)? != *source {
        return Err(io::Error::other("Suggestion changed since review. Keeping the replacement."));
    }
    Ok(())
}

pub(super) fn publish(path: &Path, bytes: &[u8], entry: &RunEntry) -> io::Result<()> {
    let staged = vangogh_io::stage_existing(path, bytes).map_err(io::Error::other)?;
    if let Some(checked) = entry.pending.as_ref().and_then(|p| p.checked.as_deref()) {
        unchanged(path, checked)?;
    } else if path.try_exists()? {
        // Journal recovery and a failed first save may have no active pointer.
        // Never overwrite an unreadable or unrelated proposal at that path.
        let (prior, source) = read_stamped(path)?;
        let saved: SavedDraft = serde_json::from_slice(&prior)?;
        let dir = path.parent().expect("draft directory");
        if !saved.matches(&entry.project_id, dir, &entry.info.run_id) || saved.run.session_id != entry.info.session_id {
            return Err(io::Error::other("The existing draft belongs to another review."));
        }
        unchanged(path, &source)?;
    } else {
        return staged.commit_new(path).map_err(io::Error::other);
    }
    staged.commit(path).map_err(io::Error::other)
}

/// Retire an unreadable proposal only after publishing its exact original
/// bytes durably. A prior recovery copy can belong to an older revision.
pub(super) fn recover_original(file: &Path, revision: &str) -> io::Result<String> {
    let dir = file.parent().expect("draft directory").join("recovery");
    let id = file.file_stem().and_then(|s| s.to_str()).expect("validated draft id");
    let bytes = crate::jsonl::bytes(file)?;
    if sha256_hex(&bytes) != revision {
        return Err(io::Error::other("suggestion changed during recovery"));
    }
    crate::workspace::ensure_child(&dir).map_err(io::Error::other)?;
    let mut name = format!("{id}.json");
    if dir.join(&name).try_exists()? {
        name = format!("{id}-{revision}.json");
    }
    let dest = dir.join(&name);
    if !dest.try_exists()? {
        vangogh_io::stage_existing(&dest, &bytes).and_then(|s| s.commit_new(&dest)).map_err(io::Error::other)?;
    }
    if crate::jsonl::bytes(&dest)? != bytes || crate::jsonl::bytes(file)? != bytes {
        return Err(io::Error::other("could not verify draft recovery"));
    }
    fs::remove_file(file)?;
    Ok(name)
}

pub(crate) struct Replay {
    pub(super) recovered: bool,
    pub(super) revision: String,
    /// Only the revision verified for a decision can be removed after commit.
    pub(super) checked: Option<Box<crate::jsonl::Stamp>>,
    pub(super) data: Option<Box<Inputs>>,
    pub(crate) summary: DraftSummary,
    highest_session: u32,
}

impl Replay {
    pub(super) fn new(data: Inputs, revision: String, recovered: bool) -> Box<Self> {
        Box::new(Self {
            recovered,
            revision,
            checked: None,
            summary: DraftSummary::from_ops(data.staged()),
            highest_session: highest_session(&data.input),
            data: Some(Box::new(data)),
        })
    }
}

// Library and instance children have hash-derived ids in reserved ranges.
fn highest_session(inputs: &[Op]) -> u32 {
    inputs
        .iter()
        .filter_map(|op| match op {
            Op::Create { node } if node.id.session < vangogh_doc::LIBRARY_SESSIONS => Some(node.id.session),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

struct Stored {
    file: PathBuf,
    project: String,
    revision: String,
    recovered: bool,
}

impl Stored {
    fn checked_bytes(&self) -> Result<(Vec<u8>, crate::jsonl::Stamp), CommandError> {
        let (bytes, source) = read_stamped(&self.file)
            .map_err(|e| CommandError::new("storage_error", format!("Could not read the saved suggestion: {e}")))?;
        if sha256_hex(&bytes) != self.revision {
            return Err(CommandError::new(
                "conflict",
                "The saved suggestion changed on disk. Reopen the file before deciding.",
            ));
        }
        Ok((bytes, source))
    }

    fn read(self, doc: &Doc) -> Result<RunEntry, CommandError> {
        let mut saved: SavedDraft = serde_json::from_slice(&self.checked_bytes()?.0)
            .map_err(|e| CommandError::new("storage_error", format!("Could not decode the saved suggestion: {e}")))?;
        let dir = self.file.parent().expect("draft directory");
        let id = self.file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if !saved.matches(&self.project, dir, id) {
            return Err(CommandError::new("conflict", "The saved suggestion belongs to another file or project."));
        }
        let data = decode(doc, &mut saved, true).map_err(|e| CommandError::new("conflict", e))?;
        let mut run = from_saved(saved);
        run.info.status = RunStatus::AwaitingReview;
        run.pending = Some(Replay::new(data, self.revision, self.recovered));
        Ok(run)
    }
}

impl RunEntry {
    fn stored(&self, dir: &Path) -> Option<Stored> {
        let p = self.pending.as_ref()?;
        Some(Stored {
            file: path(dir, &self.info.run_id),
            project: self.project_id.clone(),
            revision: p.revision.clone(),
            recovered: p.recovered,
        })
    }

    pub(crate) fn highest_session(&self) -> u32 {
        self.pending.as_ref().map_or_else(|| highest_session(self.inputs()), |p| p.highest_session)
    }

    pub(crate) fn saved_revision(&mut self, dir: &Path) -> Result<Option<String>, CommandError> {
        let Some(stored) = self.stored(dir) else { return Ok(None) };
        let (_, source) = stored.checked_bytes()?;
        self.pending.as_mut().expect("saved proposal").checked = Some(Box::new(source));
        Ok(Some(stored.revision))
    }

    /// Only release after saving, checking the bytes and announcing the result.
    pub(crate) fn release_proposal(&mut self) {
        let Some(p) = self.pending.as_mut() else { return };
        if self.draft.is_some() || p.data.take().is_none() {
            return;
        }
        self.streamed = Default::default();
        self.steps = Vec::new();
        self.context = String::new();
        self.text = String::new();
        self.reverse = Vec::new();
        self.requests = Vec::new();
    }

    /// A saved proposal read from disk for a review decision, as an owned entry: `None` when it is
    /// live or already loaded.
    pub(crate) fn read_inactive(&self, dir: &Path, doc: &Doc) -> Result<Option<RunEntry>, CommandError> {
        if self.draft.is_some() || self.loaded().is_some() {
            return Ok(None);
        }
        self.stored(dir).map(|stored| stored.read(doc)).transpose()
    }
}

impl DocState {
    /// At most one saved proposal can remain loaded after a refused decision.
    pub(crate) fn prepare_review(&mut self, id: &str) -> Result<(), CommandError> {
        let Some(run) = self.runs.get(id) else { return Ok(()) };
        if let Some(entry) = run.read_inactive(&self.drafts_dir, &self.doc)? {
            for previous in self.runs.values_mut() {
                previous.release_proposal();
            }
            self.runs.insert(id.to_owned(), entry);
        }
        Ok(())
    }
}

impl OpenDoc {
    /// Snapshot the proposal pointer and document together. Loading a large
    /// preview must not stall manual editing or pin the payload in the room.
    pub(crate) async fn read_run<T: Send + 'static>(
        &self,
        id: &str,
        read: impl FnOnce(&RunEntry, &Doc) -> T + Send + 'static,
    ) -> Result<Option<T>, CommandError> {
        let st = self.state.lock().await;
        let Some(run) = st.runs.get(id) else { return Ok(None) };
        if run.draft.is_none()
            && run.loaded().is_none()
            && let Some(stored) = run.stored(&st.drafts_dir)
        {
            let live = st.doc.clone();
            drop(st);
            return tokio::task::spawn_blocking(move || {
                let entry = stored.read(&live)?;
                Ok(Some(read(&entry, &live)))
            })
            .await
            .map_err(|e| CommandError::new("storage_error", format!("Could not read the suggestion: {e}")))?;
        }
        Ok(Some(read(run, &st.doc)))
    }
}
