//! Checked local storage shared by the research tools and library API.
//! Notes are portable Markdown. A malformed or missing record never permits
//! replacing a different one, even after a project moves between machines.
use super::{MAX_FILE_BYTES, NoteInfo, ResearchPlan, ResearchSession, parse_note};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

fn directory(path: &Path, create: bool) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => Ok(true),
        Ok(_) => Err(io::Error::other("Research folders must be real directories")),
        Err(e) if e.kind() == ErrorKind::NotFound && create => match fs::create_dir(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => directory(path, false),
            Err(e) => Err(e),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn checked_dir(notes: &Path, create: bool) -> io::Result<bool> {
    let meta = notes.parent().ok_or_else(|| io::Error::other("Missing project metadata folder"))?;
    if !meta.as_os_str().is_empty() && !directory(meta, create && meta.ends_with(".vangogh"))? {
        if create {
            return Err(io::Error::other("Project folder unavailable"));
        }
        return Ok(false);
    }
    directory(notes, create)
}

fn ordinary_file(path: &Path, writing: bool) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() && !(writing && m.permissions().readonly()) => Ok(true),
        Ok(_) => Err(io::Error::other("Refusing a link, special file or read-only research write")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

pub(super) fn read(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    if !ordinary_file(path, false)? {
        return Ok(None);
    }
    let mut bytes = vec![];
    options().read(true).open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("Research record is too large"));
    }
    Ok(Some(bytes))
}

pub(super) fn write(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::other("Research record exceeds 4 MB"));
    }
    let staged = vangogh_io::stage_existing(path, bytes).map_err(io::Error::other)?;
    if replace && ordinary_file(path, true)? { staged.commit(path) } else { staged.commit_new(path) }
        .map_err(io::Error::other)
}

/// Keep one lock across ID allocation and publication. Every writer takes
/// this project-local lock, including note removal and session updates.
pub fn locked<T>(notes: &Path, f: impl FnOnce() -> T) -> io::Result<T> {
    // Serialize the short in-process publications. A lock owned by another
    // process must not indefinitely strand a worker or prevent cancellation.
    static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITES.lock().unwrap_or_else(|e| e.into_inner());
    checked_dir(notes, true)?;
    let path = notes.join(".lock");
    ordinary_file(&path, true)?;
    let lock = options().create(true).truncate(false).write(true).open(path)?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => io::Error::new(
            ErrorKind::WouldBlock,
            "Another process is updating project notes. Try again after it finishes.",
        ),
        fs::TryLockError::Error(e) => e,
    })?;
    let out = f();
    lock.unlock()?;
    Ok(out)
}

pub(super) fn check_session(id: &str) -> io::Result<()> {
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
        return Err(io::Error::other("Invalid research session ID"));
    }
    Ok(())
}

impl ResearchSession {
    pub fn path(notes: &Path, id: &str) -> PathBuf {
        notes.join("sessions").join(format!("{id}.json"))
    }

    pub fn try_load(notes: &Path, id: &str) -> io::Result<Option<Self>> {
        check_session(id)?;
        if !checked_dir(notes, false)? || !directory(&notes.join("sessions"), false)? {
            return Ok(None);
        }
        let Some(bytes) = read(&Self::path(notes, id), MAX_FILE_BYTES)? else { return Ok(None) };
        let mut session: Self = serde_json::from_slice(&bytes)?;
        session.estimates = None;
        if session.session_id != id {
            return Err(io::Error::other("Research session ID does not match its file"));
        }
        Ok(Some(session))
    }

    pub fn load(notes: &Path, id: &str) -> Option<Self> {
        Self::try_load(notes, id).unwrap_or_else(|e| {
            tracing::warn!("Unable to read research session: {e}");
            None
        })
    }

    pub fn update(
        notes: &Path,
        id: &str,
        new: impl FnOnce() -> Self,
        change: impl FnOnce(&mut Self),
    ) -> io::Result<Self> {
        check_session(id)?;
        locked(notes, || {
            let previous = Self::try_load(notes, id)?;
            let exists = previous.is_some();
            let mut session = previous.unwrap_or_else(new);
            change(&mut session);
            if session.session_id != id {
                return Err(io::Error::other("Research session changed. Refresh before continuing."));
            }
            directory(&notes.join("sessions"), true)?;
            write(&Self::path(notes, id), &serde_json::to_vec_pretty(&session)?, exists)?;
            Ok(session)
        })?
    }

    pub fn discard_if_unchanged(&self, notes: &Path) -> io::Result<()> {
        locked(notes, || {
            if Self::try_load(notes, &self.session_id)?.as_ref() == Some(self) {
                fs::remove_file(Self::path(notes, &self.session_id))?;
            }
            Ok(())
        })?
    }

    /// Do not let a rejected or stale Start restore an older session over
    /// concurrent work. Successful note writes and plan changes both count.
    pub fn set_plan(&self, notes: &Path, plan: Option<ResearchPlan>, started: bool) -> io::Result<Self> {
        check_session(&self.session_id)?;
        locked(notes, || {
            if Self::try_load(notes, &self.session_id)?.as_ref() != Some(self) {
                return Err(io::Error::new(
                    ErrorKind::WouldBlock,
                    "Research changed. Refresh the plan before starting.",
                ));
            }
            let next = Self { plan, started, ..self.clone() };
            write(&Self::path(notes, &self.session_id), &serde_json::to_vec_pretty(&next)?, true)?;
            Ok(next)
        })?
    }
}

pub(super) fn number(id: &str) -> Option<u64> {
    let digits = id.strip_prefix("R-")?;
    (digits.len() >= 3 && digits.bytes().all(|c| c.is_ascii_digit())).then(|| digits.parse().ok())?
}

pub(super) fn files(notes: &Path) -> io::Result<BTreeMap<u64, PathBuf>> {
    let mut records = BTreeMap::new();
    if !checked_dir(notes, false)? {
        return Ok(records);
    }
    for entry in fs::read_dir(notes)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".md")) else { continue };
        let Some(tail) = stem.strip_prefix("R-") else { continue };
        let digits = tail.split('-').next().unwrap_or_default();
        let Some(n) = number(&stem[..2 + digits.len()]) else { continue };
        if !entry.file_type()?.is_file() || records.insert(n, entry.path()).is_some() {
            return Err(io::Error::other("Duplicate or unsafe research note in the library"));
        }
    }
    Ok(records)
}

fn detail(path: &Path, n: u64) -> io::Result<(NoteInfo, String)> {
    let bytes = read(path, MAX_FILE_BYTES)?.ok_or_else(|| io::Error::other("Research note disappeared"))?;
    parse(path, n, bytes)
}

/// Ordinary prompts and directory searches only need the frontmatter and
/// answer excerpt. Never follow links or accept a truncated record as a
/// complete note. A long frontmatter falls back to the checked full read.
pub(super) fn preview(path: &Path, n: u64) -> io::Result<(NoteInfo, String)> {
    const PREFIX: u64 = 8192;
    if !ordinary_file(path, false)? {
        return Err(io::Error::other("Research note disappeared"));
    }
    let file = options().read(true).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(io::Error::other("Unsafe or oversized research note"));
    }
    let mut bytes = vec![];
    file.take(PREFIX).read_to_end(&mut bytes)?;
    if meta.len() > PREFIX {
        if let Err(e) = std::str::from_utf8(&bytes)
            && e.error_len().is_none()
        {
            bytes.truncate(e.valid_up_to());
        }
        if !bytes.windows(5).any(|window| window == b"\n---\n") {
            return detail(path, n);
        }
        bytes.extend_from_slice("…".as_bytes());
    }
    parse(path, n, bytes)
}

fn parse(path: &Path, n: u64, bytes: Vec<u8>) -> io::Result<(NoteInfo, String)> {
    let text = String::from_utf8(bytes).map_err(io::Error::other)?;
    let mut note = parse_note(&text)
        .filter(|note| note.id.len() <= 255 && number(&note.id) == Some(n))
        .ok_or_else(|| io::Error::other(format!("Check the frontmatter of research note R-{n:03}")))?;
    note.file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok((note, text))
}

pub fn try_list_notes(notes: &Path) -> io::Result<Vec<NoteInfo>> {
    files(notes)?.into_iter().map(|(n, path)| detail(&path, n).map(|(note, _)| note)).collect()
}

pub fn note_detail(notes: &Path, id: &str) -> io::Result<Option<(NoteInfo, String)>> {
    let Some(n) = number(id) else { return Ok(None) };
    let Some(path) = files(notes)?.remove(&n) else { return Ok(None) };
    let data = detail(&path, n)?;
    Ok((data.0.id == id).then_some(data))
}

/// Keep references stable even after deleting the newest note or importing a
/// folder saved before the sequence file existed. Gaps are safe after a crash.
fn reserve(notes: &Path, advance: bool) -> io::Result<u64> {
    let sequence = notes.join(".sequence");
    let last = match read(&sequence, 32)? {
        None => 0,
        Some(bytes) => serde_json::from_slice::<u64>(&bytes)?,
    };
    let highest = files(notes)?.into_keys().next_back().unwrap_or_default().max(last);
    let n = highest.checked_add(u64::from(advance)).ok_or_else(|| io::Error::other("Research ID limit reached"))?;
    if last != n {
        write(&sequence, n.to_string().as_bytes(), true)?;
    }
    Ok(n)
}

pub(super) fn publish(notes: &Path, slug: &str, md: &str) -> io::Result<(String, String)> {
    locked(notes, || {
        let id = format!("R-{:03}", reserve(notes, true)?);
        let file = format!("{id}-{slug}.md");
        write(&notes.join(&file), format!("---\nid: {id}\n{md}").as_bytes(), false)?;
        Ok((id, file))
    })?
}

pub fn delete_note(notes: &Path, id: &str) -> io::Result<bool> {
    if !checked_dir(notes, false)? {
        return Ok(false);
    }
    locked(notes, || {
        let Some((note, _)) = note_detail(notes, id)? else { return Ok(false) };
        reserve(notes, false)?;
        fs::remove_file(notes.join(note.file))?;
        Ok(true)
    })?
}
