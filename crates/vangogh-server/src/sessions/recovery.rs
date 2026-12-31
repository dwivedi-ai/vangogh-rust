//! Reconcile session states with authoritative receipts and saved proposals.
//! A whole project listing needs each file’s receipt index at most once.
use super::*;
use std::path::Path;
use vangogh_store::fs::layout;

pub(super) struct Recovery<'a> {
    live: &'a LiveRuns,
    project: &'a str,
    meta: &'a Path,
    writable: bool,
    histories: HashMap<String, (crate::runs::index::Index, bool)>,
}

impl<'a> Recovery<'a> {
    pub(super) fn new(live: &'a LiveRuns, project: &'a str, dir: &'a Path, writable: bool) -> Self {
        Self {
            live,
            project,
            meta: dir.parent().expect("session store in metadata"),
            writable,
            histories: HashMap::new(),
        }
    }

    pub(super) fn terminal(&mut self, file: &str, id: &str, applied: bool) -> Option<RunInfo> {
        let path = layout::runs(self.meta, file);
        let (index, queued) = self.histories.entry(file.to_owned()).or_insert_with(|| {
            (crate::runs::index::load(&path, self.writable), path.with_extension("pending").is_dir())
        });
        // A queued Reverted supersedes a logged Applied. Avoid a file
        // read for each old applied turn when the index agrees.
        let pending = (*queued).then(|| crate::runs::queued_receipt(&path, id, self.project)).flatten();
        if applied && pending.is_none() && index.get(id).is_none_or(|o| o.can_revert) {
            return None;
        }
        let logged = crate::runs::index::terminal(index, &path, id, self.project);
        match pending {
            Some(record) if crate::runs::index::prefer_pending(logged.as_ref(), &record.run) => Some(record.run),
            _ => logged,
        }
    }

    /// A crash can strand a Running session behind either a saved suggestion
    /// or a receipt. An interrupted Undo can also leave Applied in the thread.
    pub(super) fn normalize(&mut self, s: &mut SessionFile) -> ApiResult<()> {
        s.check_project(self.project)?;
        self.normalize_runs(&s.id, &mut s.runs);
        Ok(())
    }

    pub(super) fn normalize_runs(&mut self, session: &str, runs: &mut [SessionRun]) {
        for r in runs {
            let what = match r.info.status {
                RunStatus::Running => "finished",
                RunStatus::AwaitingReview => "reviewed",
                RunStatus::Applied if r.info.session_id.as_deref() == Some(session) => "undone",
                RunStatus::Failed
                    if r.info
                        .error
                        .as_deref()
                        .is_some_and(|msg| msg.starts_with("Interrupted: the server stopped before this run was ")) =>
                {
                    "finished"
                }
                _ => continue,
            };
            if self.live.lock().unwrap().contains(&(self.project.to_owned(), r.info.run_id.clone())) {
                continue;
            }
            if valid_id(&r.file_id) && valid_id(&r.info.run_id) {
                let chosen = self.terminal(&r.file_id, &r.info.run_id, r.info.status == RunStatus::Applied);
                if r.info.status != RunStatus::Applied
                    && chosen.as_ref().is_some_and(|info| info.session_conflicts(&r.info))
                {
                    r.info.status = RunStatus::Failed;
                    r.info.session = None;
                    r.info.context_revision = None;
                    r.info.error = Some(
                        "The run receipt belongs to another session. Check the original project history. Saved work remains on disk.".into(),
                    );
                    continue;
                }
                if let Some(info) = chosen
                    && info.session_id == r.info.session_id
                    && info.project_id == r.info.project_id
                {
                    // A durable terminal receipt can precede the first session
                    // flush. Restore the transcript in that gap, without
                    // seeking through previously settled runs.
                    if info.step_count > r.steps.len() || (r.text.is_empty() && r.info.status != RunStatus::Applied) {
                        let log = layout::runs(self.meta, &r.file_id);
                        let id = &info.run_id;
                        let receipt = self
                            .histories
                            .get(&r.file_id)
                            .and_then(|(index, _)| index.get(id)?.record(&log, id))
                            .filter(|record| record.run.status == info.status)
                            .or_else(|| crate::runs::queued_receipt(&log, id, self.project));
                        if let Some(receipt) = receipt
                            && receipt.run.status == info.status
                            && receipt.run.session_id == info.session_id
                            && receipt.run.project_id == info.project_id
                        {
                            if r.text.is_empty() {
                                r.text = response_preview(&receipt.text);
                            }
                            if receipt.steps.len() > r.steps.len() {
                                r.steps = step_summaries(&receipt.steps);
                            }
                        }
                    }
                    r.info = info;
                    continue;
                }
                let dir = layout::drafts(self.meta, &r.file_id);
                if r.info.status != RunStatus::Applied && self.restore_suggestion(r, &dir) {
                    continue;
                }
            }
            if matches!(r.info.status, RunStatus::Running | RunStatus::AwaitingReview) {
                r.info.status = RunStatus::Failed;
                r.info.session = None;
                r.info.context_revision = None;
                let why = format!("Interrupted: the server stopped before this run was {what}.");
                let receipt = r.info.work.get_or_insert_with(|| {
                    vangogh_ai::completion::decide(
                        &vangogh_ai::Stop::Failed(why.clone()),
                        &[],
                        None,
                        None,
                        r.info.input_revision,
                    )
                });
                receipt.invalidate();
                receipt.state = vangogh_ai::completion::WorkState::Partial;
                r.info.stopped_early = Some(why.clone());
                r.info.error = Some(why);
            }
        }
    }

    fn restore_suggestion(&self, r: &mut SessionRun, dir: &Path) -> bool {
        // Ignore heavy operation arrays and native tool arguments. The editor
        // validates and indexes the actual draft when it opens the document.
        // Skipping them still scans every byte (drafts run to megabytes and a
        // listing repeats for each waiting run), so the header is kept in a
        // sidecar for as long as the draft file is exactly the one it read.
        #[derive(Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Header {
            #[serde(default)]
            version: u32,
            project_id: Option<String>,
            file_id: Option<String>,
            run: RunInfo,
            #[serde(default)]
            text: String,
            #[serde(default)]
            steps: Vec<StepSummary>,
        }
        let file = dir.join(format!("{}.json", r.info.run_id));
        let Ok(saved) = crate::jsonl::open_log(&file) else { return false };
        let stamp = crate::jsonl::stamp(&saved).ok();
        let header = match stamp.as_ref().and_then(|s| crate::jsonl::cached::<Header>(&file, s)) {
            Some(header) => header,
            None => {
                let Ok(header) = serde_json::from_reader::<_, Header>(std::io::BufReader::new(saved)) else {
                    return false;
                };
                if let Some(stamp) = stamp.as_ref().filter(|_| self.writable) {
                    crate::jsonl::cache(&file, stamp, &header);
                }
                header
            }
        };
        if header.version > crate::drafts::DRAFT_FILE_VERSION
            || header.project_id.is_some_and(|id| id != self.project)
            || header.file_id.is_some_and(|id| id != r.file_id)
            || header.run.status != RunStatus::AwaitingReview
            || header.run.run_id != r.info.run_id
            || header.run.session_id != r.info.session_id
            || header.run.project_id != r.info.project_id
        {
            return false;
        }
        r.info = header.run;
        r.text = response_preview(&header.text);
        r.steps = header.steps;
        true
    }
}
