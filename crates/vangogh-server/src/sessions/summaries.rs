//! The editor polls small session summaries. Keep closed transcripts out of
//! repeated scans, even across restarts. Cached rows are never used to build
//! model input, launch a direction or resume a provider.
use super::*;
use crate::jsonl::{self, Stamp};
use recovery::Recovery;
use std::path::Path;

#[derive(Serialize, Deserialize)]
pub(super) struct Row {
    pub info: SessionInfo,
    pub parents: Vec<(String, Stamp)>,
    // Undo can commit a receipt before the session file is replaced.
    pub applied: Option<(String, String)>,
}

fn generation(dir: &Path, id: &str) -> Option<Stamp> {
    if !valid_id(id) {
        return None;
    }
    let file = jsonl::open_log(&dir.join(format!("{id}.json"))).ok()?;
    jsonl::stamp(&file).ok()
}

impl Row {
    pub(super) fn current(&self, dir: &Path, recovery: &mut Recovery<'_>) -> bool {
        if !self.parents.iter().all(|(id, stamp)| generation(dir, id).as_ref() == Some(stamp)) {
            return false;
        }
        match &self.applied {
            Some((file, run)) => {
                valid_id(file)
                    && valid_id(run)
                    && recovery.terminal(file, run, true).is_none_or(|r| r.status == RunStatus::Applied)
            }
            None => self.info.state != SessionState::Applied,
        }
    }
}

impl SessionFile {
    pub(super) fn settled(&self) -> bool {
        self.queued_direction.is_none()
            && self
                .runs
                .iter()
                .all(|r| !matches!(r.info.status, RunStatus::AwaitingReview | RunStatus::Running | RunStatus::Failed))
    }

    pub(super) fn latest_applied(&self) -> Option<(String, String)> {
        self.runs
            .iter()
            .rfind(|r| r.info.session_id.as_deref() == Some(&self.id))
            .filter(|r| r.info.status == RunStatus::Applied)
            .map(|r| (r.file_id.clone(), r.info.run_id.clone()))
    }
}

impl Sessions {
    /// The session lock covers the scan. Keep disk reads and JSON decoding
    /// off the runtime threads serving edits and native messages.
    pub async fn list(self: &Arc<Self>, project_id: &str) -> ApiResult<Vec<SessionInfo>> {
        let _g = self.locked(project_id).await?;
        let dir = self.dir(project_id).await?;
        let writable = self.ws.ensure_project_writable(project_id).await.is_ok();
        let sessions = self.clone();
        let project = project_id.to_owned();
        crate::workspace::blocking(move || sessions.scan(&project, &dir, writable)).await
    }

    fn scan(&self, project: &str, dir: &Path, writable: bool) -> ApiResult<Vec<SessionInfo>> {
        let mut out = vec![];
        let mut recovery = Recovery::new(&self.live, project, dir, writable);
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id)) else { continue };
            match self.row(project, dir, id, &mut recovery, writable) {
                Ok(info) => out.push(info),
                Err(e) => tracing::warn!("skipping session {name}: {}", e.message),
            }
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(out)
    }

    fn row(
        &self,
        project: &str,
        dir: &Path,
        id: &str,
        recovery: &mut Recovery<'_>,
        writable: bool,
    ) -> ApiResult<SessionInfo> {
        let path = dir.join(format!("{id}.json"));
        if let Some(source) = generation(dir, id)
            && let Some(row) = jsonl::cached::<Row>(&path, &source)
            && row.info.project_id == project
            && row.info.id == id
            && row.current(dir, recovery)
        {
            return Ok(row.info);
        }

        let (raw, stamp) = storage::read(dir, id)?;
        let mut parents = vec![];
        let mut s = storage::resolve(dir, raw, &mut parents)?;
        // Small independent threads are as cheap to read as a new sidecar.
        // Pending states can recover from a draft or a live worker at any time.
        let stable = writable && (stamp.len >= 16384 || !parents.is_empty()) && s.settled();
        let applied = s.latest_applied();
        recovery.normalize(&mut s)?;
        let info = self.info(project, &s);
        if stable && applied.is_some() == (info.state == SessionState::Applied) {
            let row = Row { info, parents, applied };
            jsonl::cache(&path, &stamp, &row);
            return Ok(row.info);
        }
        Ok(info)
    }
}
