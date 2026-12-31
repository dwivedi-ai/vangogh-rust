//! Activity (docs/15 § 5, docs/16 § Run tracking): AI runs and comment threads across the
//! workspace, a project or a file, newest first — read from the project folders themselves
//! (`.vangogh/runs/*.jsonl`, queued receipts, `.vangogh/comments/*.json`), so nothing outside them is needed.

use crate::comments::{Author, CommentsFile};
use crate::error::{ApiError, ApiResult};
use crate::runs::{RunInfo, index};
use crate::workspace::Workspace;
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export)]
pub enum ActivityItem {
    #[serde(rename_all = "camelCase")]
    Run {
        id: String,
        project_id: String,
        project_name: String,
        file_id: String,
        /// Null when the file was deleted since.
        file_name: Option<String>,
        at: String,
        run: Box<RunInfo>,
        /// Whether "Undo run" can work (it was applied and recorded how to undo it).
        can_revert: bool,
    },
    #[serde(rename_all = "camelCase")]
    Comment {
        id: String,
        project_id: String,
        project_name: String,
        file_id: String,
        file_name: Option<String>,
        at: String,
        author: String,
        body: String,
        resolved: bool,
        replies: usize,
    },
}

enum Row {
    Run { path: PathBuf, offset: index::Offset },
    Pending { run: Box<RunInfo>, can_revert: bool },
    Comment { author: String, body: String, resolved: bool, replies: usize },
}

// Newest first. The source list is sorted by project id, so ties across
// files, projects and kinds have a deterministic order on every page.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Key {
    at: Reverse<String>,
    id: String,
    file_id: String,
    source: usize,
    comment: bool,
}

// Keep only the requested window, including when a caller supplies an
// enormous offset. A deep jump can rescan compact indexes after the last key.
pub(crate) const WINDOW: usize = 4096;

struct Window {
    after: Option<Key>,
    rows: BTreeMap<Key, Row>,
    total: usize,
    keep: usize,
}

impl Window {
    fn offer(&mut self, source: usize, file: &str, id: String, at: String, row: Row) {
        let key =
            Key { at: Reverse(at), id, file_id: file.into(), source, comment: matches!(row, Row::Comment { .. }) };
        if self.after.as_ref().is_some_and(|previous| key <= *previous) {
            return;
        }
        self.total += 1;
        if self.rows.len() == self.keep && self.rows.last_key_value().is_some_and(|(last, _)| key >= *last) {
            return;
        }
        self.rows.insert(key, row);
        if self.rows.len() > self.keep {
            self.rows.pop_last();
        }
    }
}

pub(crate) struct Source {
    pub project_id: String,
    pub name: String,
    pub meta: PathBuf,
    pub files: BTreeMap<String, String>,
    pub writable: bool,
    pub selected: bool,
}

impl Source {
    /// A scoped request must distinguish unavailable history from an empty
    /// list. Global Activity still includes records from healthy projects.
    fn problem(&self, path: &Path, error: impl std::fmt::Display) -> ApiResult<()> {
        tracing::warn!(project = self.project_id, path = %path.display(), %error, "Activity record unavailable");
        if self.selected {
            return Err(ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "activity_unavailable",
                format!(
                    "Could not read Activity in {}. Check {} and restore damaged files from backup. {error}",
                    self.name,
                    path.display()
                ),
            ));
        }
        Ok(())
    }

    fn entries(
        &self,
        folder: &str,
        suffixes: &[&str],
        file: Option<&str>,
        mut visit: impl FnMut(&str, &Path) -> io::Result<()>,
    ) -> ApiResult<()> {
        let dir = self.meta.join(folder);
        match dir.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return self.problem(&dir, e),
            Ok(m) if !m.is_dir() => return self.problem(&dir, "Expected a project directory."),
            Ok(_) => {}
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => return self.problem(&dir, e),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    self.problem(&dir, e)?;
                    continue;
                }
            };
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|name| suffixes.iter().find_map(|suffix| name.strip_suffix(*suffix)))
            else {
                continue;
            };
            if file.is_some_and(|file| file != id) {
                continue;
            }
            let path = entry.path();
            if let Err(err) = visit(id, &path) {
                self.problem(&path, err)?;
            }
        }
        Ok(())
    }

    fn runs(&self, source: usize, file: Option<&str>, window: &mut Window) -> ApiResult<()> {
        // A first receipt can be queued before the log itself exists.
        let mut files = BTreeSet::new();
        self.entries("runs", &[".jsonl", ".pending"], file, |id, _| {
            files.insert(id.to_owned());
            Ok(())
        })?;
        for file_id in files {
            let log = vangogh_store::fs::layout::runs(&self.meta, &file_id);
            let mut history = match index::load_checked(&log, self.writable) {
                Ok(history) => history,
                Err(e) => {
                    if e.kind() != io::ErrorKind::NotFound {
                        self.problem(&log, e)?;
                    }
                    index::Index::new()
                }
            };
            let pending = format!("runs/{file_id}.pending");
            self.entries(&pending, &[".json"], None, |id, path| {
                if let Some((run, can_revert)) = index::pending(&mut history, &log, path, id, &self.project_id)? {
                    let at = index::time(&run).to_owned();
                    window.offer(source, &file_id, id.into(), at, Row::Pending { run: Box::new(run), can_revert });
                }
                Ok(())
            })?;
            for (id, offset) in history {
                window.offer(source, &file_id, id, offset.at.clone(), Row::Run { path: log.clone(), offset });
            }
        }
        Ok(())
    }

    fn comments(&self, source: usize, file: Option<&str>, window: &mut Window) -> ApiResult<()> {
        self.entries("comments", &[".json"], file, |file_id, path| {
            let file = vangogh_store::fs::open_regular(path)?;
            let comments: CommentsFile = serde_json::from_reader(io::BufReader::new(file))?;
            for t in comments.threads {
                let Some(first) = t.comments.first() else { continue };
                let author = match &first.author {
                    Author::User { name } => name.clone(),
                    Author::Ai => "AI".into(),
                };
                window.offer(
                    source,
                    file_id,
                    t.id,
                    t.updated_at,
                    Row::Comment {
                        author,
                        body: first.body.chars().take(280).collect(),
                        resolved: t.resolved,
                        replies: t.comments.len() - 1,
                    },
                );
            }
            Ok(())
        })
    }
}

#[derive(Clone, Copy, serde::Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Run,
    Comment,
}

pub struct ActivityQuery<'a> {
    pub project_id: Option<&'a str>,
    pub file_id: Option<&'a str>,
    pub limit: usize,
}

pub async fn list(ws: &Workspace, q: ActivityQuery<'_>) -> ApiResult<Vec<ActivityItem>> {
    page(ws, q, 0, None).await
}

pub async fn page(
    ws: &Workspace,
    q: ActivityQuery<'_>,
    offset: usize,
    kind: Option<Kind>,
) -> ApiResult<Vec<ActivityItem>> {
    let mut sources = ws.activity_sources(q.project_id, q.file_id).await?;
    sources.sort_unstable_by(|a, b| a.project_id.cmp(&b.project_id));
    let file = q.file_id.map(str::to_owned);
    crate::workspace::blocking(move || collect(&sources, file.as_deref(), offset, q.limit, kind)).await
}

fn collect(
    sources: &[Source],
    file: Option<&str>,
    mut offset: usize,
    limit: usize,
    kind: Option<Kind>,
) -> ApiResult<Vec<ActivityItem>> {
    let mut page = vec![];
    let mut after = None;
    while page.len() < limit {
        let keep = offset.saturating_add(limit - page.len()).min(WINDOW);
        let mut window = Window { after, rows: BTreeMap::new(), total: 0, keep };
        for (source, project) in sources.iter().enumerate() {
            if kind != Some(Kind::Comment) {
                project.runs(source, file, &mut window)?;
            }
            if kind != Some(Kind::Run) {
                project.comments(source, file, &mut window)?;
            }
        }
        if offset >= window.total {
            break;
        }
        let more = window.rows.len() < window.total;
        after = window.rows.last_key_value().map(|(key, _)| key.clone());
        let skip = offset.min(window.rows.len());
        offset -= skip;
        for (key, row) in window.rows.into_iter().skip(skip) {
            if let Some(item) = item(&sources[key.source], key, row)? {
                page.push(item);
            }
        }
        if !more {
            break;
        }
    }
    Ok(page)
}

fn item(project: &Source, key: Key, row: Row) -> ApiResult<Option<ActivityItem>> {
    let Key { id, file_id, at: Reverse(at), .. } = key;
    let project_id = project.project_id.clone();
    let project_name = project.name.clone();
    let file_name = project.files.get(&file_id).cloned();
    let (run, can_revert) = match row {
        Row::Run { path, offset } => {
            let Some(info) = offset.info(&path, &id).filter(|info| info.belongs_to(&project_id)) else {
                project.problem(&path, "Run details changed or belong to another file or project.")?;
                return Ok(None);
            };
            (Box::new(info), offset.can_revert)
        }
        Row::Pending { run, can_revert } => (run, can_revert),
        Row::Comment { author, body, resolved, replies } => {
            return Ok(Some(ActivityItem::Comment {
                id,
                project_id,
                project_name,
                file_id,
                file_name,
                at,
                author,
                body,
                resolved,
                replies,
            }));
        }
    };
    Ok(Some(ActivityItem::Run { id, project_id, project_name, file_id, file_name, at, run, can_revert }))
}
