//! Retain the exact bytes and starting offset of a failed conversation write.
//! A retry must handle both a short append and a completed write whose fsync
//! failed. Refuse to append to a changed tail rather than losing either copy.
use super::*;
use std::io::Write;

pub(in crate::sessions) enum Append {
    Messages(Vec<ConversationLine>),
    Writing { start: u64, bytes: Vec<u8> },
    Saved,
}

impl Append {
    pub(in crate::sessions) fn new(messages: Vec<ConversationLine>) -> Self {
        Self::Messages(messages)
    }

    pub(in crate::sessions) fn flush(&mut self, path: &Path) -> io::Result<()> {
        if matches!(self, Self::Saved) {
            return Ok(());
        }
        let mut file = crate::jsonl::append_log(path)?;
        let before = stamp(&file)?;
        let mut spans = None;
        if let Self::Messages(lines) = self {
            let mut bytes = vec![];
            if before.len > 0 {
                file.seek(SeekFrom::End(-1))?;
                let mut last = [0];
                file.read_exact(&mut last)?;
                if last[0] != b'\n' {
                    // Keep the torn line separate for recovery.
                    bytes.push(b'\n');
                } else {
                    spans = cached(path, &before);
                }
            } else {
                spans = Some(vec![]);
            }
            let payloads = path.with_file_name("payloads");
            let results = path.with_file_name("tool-results");
            for run in lines.chunk_by_mut(|a, b| a.run_id == b.run_id) {
                run[0].count = Some(run.len());
                for line in run {
                    line.pack_images(&payloads);
                    line.pack_results(&results);
                    serde_json::to_writer(&mut bytes, line)?;
                    bytes.push(b'\n');
                }
            }
            *self = Self::Writing { start: before.len, bytes };
        }
        let Self::Writing { start, bytes } = self else { unreachable!() };
        let changed = || io::Error::other("Session log changed while saving. Retaining unsaved conversation.");
        let written = before.len.checked_sub(*start).filter(|n| *n <= bytes.len() as u64).ok_or_else(changed)? as usize;
        if written != 0 {
            file.seek(SeekFrom::Start(*start))?;
            let mut buf = [0; 16 * 1024];
            for part in bytes[..written].chunks(buf.len()) {
                file.read_exact(&mut buf[..part.len()])?;
                if *part != buf[..part.len()] {
                    return Err(changed());
                }
            }
        }
        file.write_all(&bytes[written..])?;
        file.sync_data()?;
        let after = stamp(&file)?;
        if after.len != *start + bytes.len() as u64 {
            return Err(changed());
        }
        if let Some(ref mut spans) = spans {
            scan(&bytes[..], *start, spans)?;
            cache(path, &after, spans);
        }
        *self = Self::Saved;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_retry_appends_only_the_missing_suffix_and_never_overwrites_a_new_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.messages.jsonl");
        let body = "Example checkout €\n".repeat(2000).into_bytes();
        for n in [0, 1, 16_384, body.len() - 1, body.len()] {
            let mut pending = Append::Writing { start: 2, bytes: body.clone() };
            fs::write(&path, [b"x\n".as_slice(), &body[..n]].concat()).unwrap();
            pending.flush(&path).unwrap();
            pending.flush(&path).unwrap();
            assert_eq!(&fs::read(&path).unwrap()[2..], body);
        }
        fs::write(&path, b"x\nEdited").unwrap();
        let mut pending = Append::Writing { start: 2, bytes: body };
        assert!(pending.flush(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"x\nEdited");
    }

    #[cfg(unix)]
    #[test]
    fn linked_logs_are_neither_opened_nor_extended() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        fs::write(&other, b"unrelated").unwrap();
        for hard in [false, true] {
            let path = dir.path().join(format!("s{hard}.messages.jsonl"));
            if hard {
                fs::hard_link(&other, &path).unwrap();
            } else {
                std::os::unix::fs::symlink(&other, &path).unwrap();
            }
            assert!(crate::jsonl::append_log(&path).is_err());
            assert!(crate::jsonl::open_log(&path).is_err());
        }
        assert_eq!(fs::read(&other).unwrap(), b"unrelated");
    }
}
