//! Expand only visible long replies. Raw provider messages, reasoning, tool calls
//! and attachments stay out of the session API, even for inherited runs.
use super::{Access, Log, REPLAY_BUDGET, Role, indexed, stamp};
use crate::error::{ApiError, ApiResult};
use crate::sessions::{RUN_TEXT_CHARS, SessionDetail, SessionRun, Sessions, page_range, pages::Metadata, valid_id};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Display only. A single answer cannot exceed a whole context replay.
/// Bound extra UTF-8 bytes per request even for unpaged Markdown exports.
const PAGE_BYTES: usize = 8 * 1024 * 1024;
/// Legacy messages can include four inline 5 MiB input images in base64.
pub(super) const RUN_BYTES: u64 = 32 * 1024 * 1024;
const PREVIEW_NOTICE: &str =
    "Showing the saved reply preview. The full response could not be verified or exceeds the transcript limit.";

fn preview(run: &SessionRun, project: &str) -> bool {
    run.text.len() >= RUN_TEXT_CHARS
        && run.text.chars().count() == RUN_TEXT_CHARS
        && run.info.project_id.as_deref() == Some(project)
        && valid_id(&run.info.run_id)
}

impl Sessions {
    pub(crate) async fn transcript_page(
        self: &Arc<Self>,
        project: &str,
        id: &str,
        before: Option<&str>,
        limit: Option<usize>,
    ) -> ApiResult<SessionDetail> {
        let guard = self.locked(project).await?;
        let dir = self.dir(project).await?;
        let (info, metadata) = self.metadata(&dir, project, id, before, limit).await?;
        let (runs, older, inherited) = match metadata {
            Metadata::Cached { runs, older, inherited } => (runs, older, Some(inherited)),
            Metadata::Full { session, parents } => {
                let page = page_range(&session.runs, before, limit, |r, id| r.info.run_id == id)?;
                let visible = &session.runs[page.clone()];
                let mut seen = HashSet::new();
                let inherited = if !visible.iter().any(|r| preview(r, project))
                    || !session.runs.iter().all(|r| seen.insert(&r.info.run_id))
                {
                    None
                } else if session.fork_of.is_some()
                    && visible.iter().any(|r| r.info.session_id.as_deref() != Some(id) && preview(r, project))
                {
                    Some(self.inherited_sources(project, &session, &dir, parents).await)
                } else {
                    Some(HashMap::new())
                };
                let mut runs = session.runs;
                runs.truncate(page.end);
                let older = if page.start > 0 {
                    runs = runs.split_off(page.start);
                    runs.first().map(|r| r.info.run_id.clone())
                } else {
                    None
                };
                (runs, older, inherited)
            }
        };
        let mut detail = SessionDetail { info, runs, older };
        drop(guard);
        let Some(inherited) = inherited.filter(|_| detail.runs.iter().any(|r| preview(r, project))) else {
            return Ok(detail);
        };
        // The logs are append-only. Keep the project write lock free while
        // reading immutable spans and recheck the source stamp on every read.
        let own = dir.join(format!("{id}.messages.jsonl"));
        crate::workspace::blocking(move || {
            expand(&mut detail, &own, inherited);
            Ok::<_, ApiError>(detail)
        })
        .await
    }
}

fn expand(detail: &mut SessionDetail, own: &Path, inherited: HashMap<String, PathBuf>) {
    let mut left = PAGE_BYTES;
    let mut current: Option<(&Path, Option<Log>)> = None;
    // A branch's runs are contiguous by owner, so keep just one log open.
    for row in detail.runs.iter_mut().rev().filter(|r| preview(r, &detail.info.project_id)) {
        let id = &row.info.run_id;
        let path = if row.info.session_id.as_deref() == Some(&detail.info.id) {
            own
        } else if let Some(owner) = inherited.get(id) {
            owner
        } else {
            continue;
        };
        if left > 0 {
            if current.as_ref().is_none_or(|(p, _)| *p != path) {
                current = Some((path, indexed(path, Access::Transcript).ok()));
            }
            if let Some((_, Some(log))) = current.as_mut()
                && let Ok(reply) = log.reply(id)
                && let Some(extra) = reply.strip_prefix(&row.text)
                && extra.len() <= left
            {
                left -= extra.len();
                row.text = reply;
                continue;
            }
        }
        row.info.warnings.push(PREVIEW_NOTICE.to_owned());
    }
}

impl Log {
    fn reply(&mut self, id: &str) -> io::Result<String> {
        let unavailable = || io::Error::other("Incomplete or oversized session reply");
        let span = self.spans.remove(id).ok_or_else(unavailable)?;
        if span.end - span.start > RUN_BYTES {
            return Err(unavailable());
        }
        let mut text = String::new();
        let complete = Self::visit(&mut self.file, &span, |line| {
            if line.message.role == Role::Assistant {
                let turn = vangogh_ai::messages::Turn { content: line.message.content, ..Default::default() };
                turn.append_text(&mut text);
            }
            text.len() <= REPLAY_BUDGET * 4
        })?;
        if !complete || stamp(&self.file)? != self.source || text.chars().count() > REPLAY_BUDGET {
            return Err(unavailable());
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests;
