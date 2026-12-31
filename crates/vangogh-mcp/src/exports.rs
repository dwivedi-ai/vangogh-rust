//! The folder a session may save pictures in, chosen by whoever starts `vangogh-mcp` (`--exports`).
//! An agent names a file, never a place: it writes only there, and replaces only what it saved.

use crate::backend::ExportFormat;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// File names are limited to 255 bytes; this leaves room for the temporary one.
const LONGEST_NAME: usize = 200;

pub struct Exports {
    folder: PathBuf,
    /// What this session saved, as it left it.
    saved: HashMap<String, Mark>,
}

type Mark = (u64, Option<SystemTime>);

fn mark(path: &Path) -> io::Result<Mark> {
    let meta = fs::symlink_metadata(path)?;
    Ok((meta.len(), meta.modified().ok()))
}

impl Exports {
    /// Make the folder if it isn't there yet.
    pub fn open(folder: &Path) -> io::Result<Exports> {
        fs::create_dir_all(folder)?;
        Ok(Exports { folder: folder.canonicalize()?, saved: HashMap::new() })
    }

    /// The picture `name` stands for, if it is a plain file name.
    pub fn format(name: &str) -> Result<ExportFormat, String> {
        let plain = !name.starts_with('.')
            && name.len() <= LONGEST_NAME
            && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'));
        let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        match extension.as_deref() {
            Some("png") if plain => Ok(ExportFormat::Png),
            Some("jpg" | "jpeg") if plain => Ok(ExportFormat::Jpg),
            Some("pdf") if plain => Ok(ExportFormat::Pdf),
            _ => Err(format!(
                "name {name:?} must be a plain file name ending in .png, .jpg or .pdf, without a folder, e.g. \"login.png\""
            )),
        }
    }

    /// Save `bytes` as `name`. A file this session didn't save, or that changed since, is kept.
    pub fn save(&mut self, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        Self::format(name)?;
        let path = self.folder.join(name);
        let failed = |e: io::Error| format!("couldn't save {}: {e}", path.display());
        let taken = || format!("{} is already there and isn't yours to replace; choose another name", path.display());
        let write = |to: &Path| {
            let mut file = OpenOptions::new().write(true).create_new(true).open(to)?;
            file.write_all(bytes).inspect_err(|_| drop(fs::remove_file(to)))
        };
        let own = self.saved.get(name).is_some_and(|saved| mark(&path).is_ok_and(|now| now == *saved));
        if own {
            let part = self.folder.join(format!(".{}-{name}", std::process::id()));
            write(&part).map_err(failed)?;
            fs::rename(&part, &path).inspect_err(|_| drop(fs::remove_file(&part))).map_err(failed)?;
        } else {
            // Never through a link, and never over a file: that is what `create_new` promises.
            write(&path).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { taken() } else { failed(e) })?;
        }
        self.saved.insert(name.to_owned(), mark(&path).map_err(failed)?);
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_picture_names_are_names() {
        for (name, format) in
            [("fern.png", ExportFormat::Png), ("Login v2.JPEG", ExportFormat::Jpg), ("a..b.pdf", ExportFormat::Pdf)]
        {
            assert_eq!(Exports::format(name), Ok(format));
        }
        let long = format!("{}.png", "a".repeat(LONGEST_NAME));
        for name in [
            "",
            "png",
            ".png",
            "fern",
            "fern.sh",
            "fern.png.sh",
            "../fern.png",
            "/tmp/fern.png",
            "a/b.png",
            "a\\b.png",
            "C:fern.png",
            "fern\n.png",
            "fern\0.png",
            "..",
            &long,
        ] {
            assert!(Exports::format(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_session_replaces_only_what_it_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut exports = Exports::open(&dir.path().join("new/out")).unwrap();
        let path = exports.save("fern.png", b"one").unwrap();
        assert_eq!(exports.save("fern.png", b"three").unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), b"three");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "nothing left behind");

        // A person's file, one they changed, and another session's.
        fs::write(path.with_file_name("mine.png"), "theirs").unwrap();
        assert!(exports.save("mine.png", b"x").unwrap_err().contains("choose another name"));
        assert_eq!(fs::read(path.with_file_name("mine.png")).unwrap(), b"theirs");
        fs::write(&path, "retouched").unwrap();
        assert!(exports.save("fern.png", b"x").unwrap_err().contains("choose another name"));
        let mut later = Exports::open(path.parent().unwrap()).unwrap();
        assert!(later.save("fern.png", b"x").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"retouched");
        assert!(exports.save("../fern.png", b"x").is_err());
    }

    /// A link in the folder can't lead a picture out of it.
    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.png");
        let mut exports = Exports::open(&dir.path().join("out")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.path().join("out/link.png")).unwrap();
        assert!(exports.save("link.png", b"x").is_err());
        assert!(!outside.exists());
    }
}
