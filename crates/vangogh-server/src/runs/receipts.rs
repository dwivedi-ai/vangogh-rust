//! The document journal may already have committed when Activity becomes
//! unavailable. Preserve the decision and inverse, and retry on file open.
use super::{RunEntry, RunRecord, RunStatus, index};
use crate::error::{ApiError, ApiResult};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

impl RunEntry {
    pub(crate) fn from_record(r: RunRecord, project_id: String) -> Self {
        RunEntry {
            info: r.run,
            draft: None,
            pending: None,
            carried: None,
            streamed: Default::default(),
            steps: r.steps,
            text: r.text,
            project_id,
            thread_id: None,
            abort: None,
            accepted_some: false,
            decisions: r.decisions,
            context: r.context,
            reverse: r.reverse,
            undo_guard: r.undo_guard,
            requests: r.requests,
        }
    }
}

pub(crate) fn latest_receipt(path: &Path, id: &str, project: &str) -> Option<RunRecord> {
    let logged = super::last_record(path, id).filter(|r| r.run.belongs_to(project));
    if logged.as_ref().is_some_and(|r| r.run.status == RunStatus::Reverted) {
        return logged;
    }
    let queued = queued_receipt(path, id, project);
    match queued {
        Some(r) if index::prefer_pending(logged.as_ref().map(|r| &r.run), &r.run) => Some(r),
        _ => logged,
    }
}

pub(super) fn read_pending(source: &Path, id: &str, project: &str) -> io::Result<(RunRecord, Vec<u8>)> {
    let mut bytes = vec![];
    crate::jsonl::open_log(source)?.read_to_end(&mut bytes)?;
    let record: RunRecord = serde_json::from_slice(&bytes)?;
    // Only our own compact single-line encoding can be appended verbatim.
    if bytes.contains(&b'\n')
        || record.run.run_id != id
        || !record.run.belongs_to(project)
        || source.parent().is_none_or(|dir| !record.belongs_to_log(dir))
        || matches!(record.run.status, RunStatus::Running | RunStatus::AwaitingReview)
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Queued receipt does not match its run"));
    }
    Ok((record, bytes))
}

pub(crate) fn queued_receipt(path: &Path, id: &str, project: &str) -> Option<RunRecord> {
    if !crate::model::valid_id(id) || crate::jsonl::check_directory(path).is_err() {
        return None;
    }
    let file = path.with_extension("pending").join(format!("{id}.json"));
    match read_pending(&file, id, project) {
        Ok((r, _)) => Some(r),
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                tracing::warn!(?file, %err, "Queued receipt unavailable");
            }
            None
        }
    }
}

fn queue(path: &Path, id: &str, bytes: &[u8], project: &str) -> ApiResult<()> {
    if !crate::model::valid_id(id) {
        return Err(ApiError::bad_request("Invalid receipt ID"));
    }
    let dir = path.with_extension("pending");
    crate::workspace::prepare_records(&dir)?;
    if !dir.is_dir() {
        fs::create_dir(&dir)?;
        #[cfg(unix)]
        fs::File::open(dir.parent().expect("runs directory"))?.sync_all()?;
    }
    let pending = dir.join(format!("{id}.json"));
    let staged = vangogh_io::stage_existing(&pending, bytes)?;
    if pending.try_exists()? {
        // A Reverted receipt can supersede the Applied one. Keep corrupt or
        // unrelated records intact until the owner can recover them.
        read_pending(&pending, id, project)?;
        staged.commit(&pending)?;
    } else {
        staged.commit_new(&pending)?;
    }
    Ok(())
}

fn remove_pending(source: &Path) {
    if let Err(e) = fs::remove_file(source)
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(?source, %e, "Could not remove a delivered receipt");
    }
}

const FAILURE: &str = "Could not save the run receipt. Check free space and permissions before closing this file.";

pub(crate) fn defer(entry: &mut RunEntry, unsaved: &mut std::collections::BTreeSet<String>) {
    unsaved.insert(entry.info.run_id.clone());
    let prior = entry.info.error.take().unwrap_or_default();
    entry.info.error = Some(format!("{prior} {FAILURE}").trim().to_owned());
}

/// True when the receipt is durably logged or queued.
pub(crate) fn append_record(path: &Path, entry: &mut RunEntry) -> bool {
    if !entry.info.belongs_to(&entry.project_id) {
        tracing::error!(?path, "Run project and receipt project differ");
        return false;
    }
    if let Some(prior) = entry.info.error.as_deref().and_then(|s| s.strip_suffix(FAILURE)) {
        entry.info.error = (!prior.trim().is_empty()).then(|| prior.trim().to_owned());
    }
    let record = serde_json::json!({
        "fileId": path.file_stem().and_then(|s| s.to_str()),
        "run": entry.info, "steps": entry.steps, "context": entry.context,
        "text": crate::sessions::response_preview(&entry.text),
        "reverse": entry.reverse, "undoGuard": entry.undo_guard,
        "requests": entry.requests, "decisions": entry.decisions,
    });
    let id = &entry.info.run_id;
    let pending = path.with_extension("pending").join(format!("{id}.json"));
    let encode = || serde_json::to_vec(&record).expect("a JSON value serializes");
    if let Err(e) = index::append(path, encode()) {
        tracing::error!(?path, %e, "could not write run log");
        let queued = queue(path, id, &encode(), &entry.project_id)
            .inspect_err(|e| tracing::error!(?path, %e, "Could not queue the run receipt"))
            .is_ok();
        let warning = if queued {
            "Activity is unavailable. The receipt is saved locally and will be retried when the file reopens."
        } else {
            FAILURE
        };
        let prior = entry.info.error.take().unwrap_or_default();
        entry.info.error = Some(format!("{prior} {warning}").trim().to_owned());
        return queued;
    }
    if entry.info.status == RunStatus::Reverted && queued_receipt(path, id, &entry.project_id).is_some() {
        // An earlier Applied receipt may have been queued while the log was unavailable.
        remove_pending(&pending);
    }
    true
}

pub(crate) fn retry_receipts(path: &Path, project: &str) {
    let dir = path.with_extension("pending");
    if crate::jsonl::check_directory(path).is_err() || !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    let files = match fs::read_dir(&dir) {
        Ok(files) => files,
        Err(err) => {
            tracing::warn!(?dir, %err, "Could not read queued receipts");
            return;
        }
    };
    let history = index::latest(path);
    for file in files {
        let Ok(file) = file.inspect_err(|e| tracing::warn!(?dir, %e, "Queued receipt unavailable")) else { continue };
        let source = file.path();
        let Some(id) = source.file_stem().and_then(|s| s.to_str()).filter(|id| crate::model::valid_id(id)) else {
            continue;
        };
        if source.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok((record, bytes)) = read_pending(&source, id, project)
            .inspect_err(|e| tracing::warn!(?source, %e, "Retaining an unreadable receipt"))
        else {
            continue;
        };
        let done = index::terminal(&history, path, id, project)
            .is_some_and(|old| old.status == record.run.status || old.status == RunStatus::Reverted);
        if done || index::append(path, bytes).is_ok() {
            remove_pending(&source);
        } else {
            tracing::warn!(?source, "run receipt still waiting for Activity");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn missing_or_redirected_project_cannot_publish_or_consume_a_receipt() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("project");
        let meta = project.join(".vangogh");
        let logs = meta.join("runs");
        let log = logs.join("file.jsonl");
        let id = crate::model::new_id();
        let bytes = serde_json::to_vec(&serde_json::json!({
            "run":{"runId":id,"status":"completed","prompt":"Header","model":"test","scope":[],
                   "requestedBy":1,"usage":{"inputTokens":1,"outputTokens":2},"stepCount":0,
                   "createdAt":"2026-12-12T00:00:00Z"}
        }))
        .unwrap();
        assert!(index::append(&log, bytes.clone()).is_err());
        assert!(queue(&log, &id, &bytes, "P").is_err());
        assert!(!project.exists());
        fs::create_dir(&project).unwrap();
        queue(&log, &id, &bytes, "P").unwrap();
        assert!(queued_receipt(&log, &id, "P").is_some());
        let elsewhere = tmp.path().join("external");
        fs::rename(&logs, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &logs).unwrap();
        assert!(queued_receipt(&log, &id, "P").is_none());
        assert!(index::append(&log, bytes.clone()).is_err());
        assert!(queue(&log, &id, &bytes, "P").is_err());
        retry_receipts(&log, "P");
        assert!(!log.exists());
        fs::remove_file(&logs).unwrap();
        fs::rename(&elsewhere, &logs).unwrap();
        retry_receipts(&log, "P");
        retry_receipts(&log, "P");
        assert!(queued_receipt(&log, &id, "P").is_none());
        assert_eq!(crate::runs::read_records(&log).len(), 1);
    }
}
