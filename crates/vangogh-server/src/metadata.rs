//! Local project records, including settings, skills and append-only history.
use crate::error::{ApiError, ApiResult};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub(crate) fn check_directory(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), check_records_directory)
}

pub(crate) fn check_records_directory(parent: &Path) -> io::Result<()> {
    // Check the entire metadata path, including project skill directories and recovery copies.
    let root = parent.ancestors().find(|p| p.ends_with(".vangogh")).and_then(Path::parent).unwrap_or(parent);
    for dir in parent.ancestors() {
        if dir.is_symlink() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "A project metadata directory is a symbolic link"));
        }
        if dir == root {
            break;
        }
    }
    Ok(())
}

pub(crate) fn checked(file: File) -> io::Result<File> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Expected a regular project file"));
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err(io::Error::other("Unexpected hard link to project data"));
    }
    Ok(file)
}

pub(crate) fn open(path: &Path) -> io::Result<File> {
    check_directory(path)?;
    checked(vangogh_store::fs::open_regular(path)?)
}

pub(crate) fn bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    open(path)?.read_to_end(&mut data)?;
    Ok(data)
}

/// Config files live under the metadata root, which can be absent on a new
/// project. Never recreate a missing project or follow a redirected folder.
pub(crate) fn save_config(path: &Path, bytes: &[u8]) -> ApiResult<()> {
    check_directory(path)?;
    let config = path.parent().expect("config directory");
    let metadata = config.parent().expect("project metadata");
    crate::workspace::ensure_child(metadata)?;
    crate::workspace::ensure_child(config)?;
    crate::workspace::require_writable(path)?;
    replace(path, bytes)
}

pub(crate) fn replace(path: &Path, bytes: &[u8]) -> ApiResult<()> {
    if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(ApiError::bad_request("Expected a regular metadata file."));
    }
    vangogh_io::stage_existing(path, bytes)?.commit(path)?;
    Ok(())
}
