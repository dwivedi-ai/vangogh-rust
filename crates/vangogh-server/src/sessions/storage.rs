//! A transcript is resolved on read. Keep the inherited prefix out of writes,
//! including renames, archival and the receipt for each new run.
use super::*;
use crate::jsonl::{Stamp, open_log, stamp};
use std::path::Path;

fn check_version(version: u32) -> ApiResult<()> {
    if version > SESSION_FILE_VERSION {
        return Err(ApiError::bad_request(format!(
            "Session format version {version} requires a newer version of vanGogh."
        )));
    }
    Ok(())
}

pub(super) fn read(dir: &Path, id: &str) -> ApiResult<(SessionFile, Stamp)> {
    read_indexed(dir, id, &mut None)
}

fn read_indexed(dir: &Path, id: &str, index: &mut Option<pages::Builder>) -> ApiResult<(SessionFile, Stamp)> {
    use std::io::Read;
    if !valid_id(id) {
        return Err(ApiError::not_found(format!("session {id} not found")));
    }
    let path = dir.join(format!("{id}.json"));
    let mut file = match open_log(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::not_found(format!("session {id} not found")));
        }
        Err(e) => return Err(e.into()),
    };
    let source = stamp(&file)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if source != stamp(&file)? {
        return Err(ApiError::bad_request("The session changed while loading. Try again."));
    }
    let s: SessionFile = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::internal(format!("{} is not a valid session file: {e}", path.display())))?;
    check_version(s.version)?;
    if s.id != id {
        return Err(ApiError::bad_request("The session ID does not match its file."));
    }
    if let Some(builder) = index
        && builder.capture(&s, &source, &bytes).is_none()
    {
        *index = None;
    }
    Ok((s, source))
}

fn invalid_fork() -> ApiError {
    ApiError::bad_request(
        "The branch no longer matches its parent. Recover the original session from a project backup.",
    )
}

impl SessionFile {
    pub(super) fn check_project(&self, project: &str) -> ApiResult<()> {
        if self.runs.iter().any(|r| !r.info.belongs_to(project)) {
            return Err(ApiError::bad_request(
                "This conversation contains a run from another project. Restore the original session from backup.",
            ));
        }
        Ok(())
    }

    /// begin_run durably reserves this position before any native work.
    /// An inherited run or a replaced transcript cannot receive its updates.
    pub(super) fn idle(&self) -> Result<(), CommandError> {
        let working = |r: &SessionRun| {
            r.info.status == RunStatus::Running && r.info.session_id.as_deref() == Some(self.id.as_str())
        };
        if !self.runs.iter().any(working) {
            return Ok(());
        }
        let why = "This session is still working. Wait for it to finish, or stop it first.";
        Err(CommandError::new("session_busy", why))
    }

    pub(super) fn owned_run_index(&self, file: &str, run_id: &str) -> ApiResult<usize> {
        self.runs
            .iter()
            .position(|r| r.info.run_id == run_id)
            .filter(|&i| self.runs[i].file_id == file && self.runs[i].info.session_id.as_deref() == Some(&self.id))
            .ok_or_else(|| {
                ApiError::bad_request(
                    "The saved run no longer matches this file and conversation. Restore the original transcript.",
                )
            })
    }
}

impl Sessions {
    pub(super) async fn load(&self, project_id: &str, id: &str) -> ApiResult<SessionFile> {
        let dir = self.dir(project_id).await?;
        self.load_from(&dir, project_id, id, &mut Vec::new()).await
    }

    pub(super) async fn load_from(
        &self,
        dir: &Path,
        project_id: &str,
        id: &str,
        parents: &mut Vec<(String, Stamp)>,
    ) -> ApiResult<SessionFile> {
        let writable = self.ws.ensure_project_writable(project_id).await.is_ok();
        let (dir, project, id, live) = (dir.to_owned(), project_id.to_owned(), id.to_owned(), self.live.clone());
        let (session, sources) = crate::workspace::blocking(move || {
            let mut sources = vec![];
            let mut s = indexed(&dir, &id, &mut sources, &mut None)?;
            recovery::Recovery::new(&live, &project, &dir, writable).normalize(&mut s)?;
            Ok::<_, ApiError>((s, sources))
        })
        .await?;
        parents.extend(sources);
        Ok(session)
    }

    pub(super) async fn save_info(&self, project: &str, s: SessionFile) -> ApiResult<SessionInfo> {
        let info = self.info(project, &s);
        self.save(project, s).await?;
        Ok(info)
    }

    pub(super) async fn save(&self, project_id: &str, mut s: SessionFile) -> ApiResult<()> {
        check_version(s.version)?;
        s.check_project(project_id)?;
        self.ws.ensure_project_writable(project_id).await?;
        let path = self.path(project_id, &s.id).await?;
        crate::workspace::prepare_records(&path)?;
        let target = path.clone();
        let id = s.id.clone();
        let staged = crate::workspace::blocking(move || {
            if let Some(count) = s.inherited_runs {
                if count > s.runs.len() {
                    return Err(invalid_fork());
                }
                s.runs.drain(..count);
            }
            let json = serde_json::to_vec_pretty(&s).map_err(|e| ApiError::internal(e.to_string()))?;
            Ok::<_, ApiError>(vangogh_io::stage_existing(&target, &json)?)
        })
        .await?;
        // A cancelled caller can drop its temporary file, never commit late.
        self.ws.ensure_project_writable(project_id).await?;
        if self.path(project_id, &id).await? != path {
            return Err(ApiError::bad_request("The project moved during save. Reconnect and retry."));
        }
        crate::jsonl::check_directory(&path)?;
        crate::workspace::require_writable(&path)?;
        staged.commit(&path)?;
        Ok(())
    }
}

pub(super) fn resolve(dir: &Path, current: SessionFile, parents: &mut Vec<(String, Stamp)>) -> ApiResult<SessionFile> {
    resolve_with(dir, current, parents, &mut None)
}

pub(super) fn indexed(
    dir: &Path,
    id: &str,
    parents: &mut Vec<(String, Stamp)>,
    index: &mut Option<pages::Builder>,
) -> ApiResult<SessionFile> {
    let current = read_indexed(dir, id, index)?.0;
    resolve_with(dir, current, parents, index)
}

fn resolve_with(
    dir: &Path,
    mut current: SessionFile,
    parents: &mut Vec<(String, Stamp)>,
    index: &mut Option<pages::Builder>,
) -> ApiResult<SessionFile> {
    // A branch can itself branch at an earlier inherited run. Walk the
    // chain iteratively and validate every boundary before using it.
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    while let Some(count) = current.inherited_runs {
        let parent = current.fork_of.as_ref().ok_or_else(invalid_fork)?;
        if count == 0
            || !seen.insert(current.id.clone())
            || current.runs.iter().any(|r| r.info.session_id.as_deref() != Some(&current.id))
        {
            return Err(invalid_fork());
        }
        let (prior, source) = read_indexed(dir, &parent.session_id, index)?;
        parents.push((prior.id.clone(), source));
        chain.push((current, count));
        current = prior;
    }
    while let Some((mut branch, count)) = chain.pop() {
        let anchor = &branch.fork_of.as_ref().ok_or_else(invalid_fork)?.run_id;
        if current.runs.get(count - 1).is_none_or(|r| r.info.run_id != *anchor) {
            return Err(invalid_fork());
        }
        current.runs.truncate(count);
        current.runs.append(&mut branch.runs);
        branch.runs = current.runs;
        current = branch;
    }
    Ok(current)
}
