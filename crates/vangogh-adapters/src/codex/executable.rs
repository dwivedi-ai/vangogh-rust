//! Resolve the CLI in the server environment, before changing the working
//! directory. Also protect interpreter lookup in package-manager shims.
use super::*;
use std::env;
use std::ffi::{OsStr, OsString};
use tokio::process::Command;

pub(super) const MISSING: &str =
    "Codex CLI was not found. Install Codex or check PATH and CODEX_INSTALL_DIR, then check again.";
const PRIVATE: &str = "Choose a Codex installation outside the project.";
pub(super) const CHANGED: &str = "The Codex executable changed. Check again in Settings before starting another run.";

#[derive(Clone, PartialEq)]
pub(super) struct Executable {
    path: PathBuf,
    target: PathBuf,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(not(unix))]
    identity: (u64, Option<std::time::SystemTime>),
}

fn absolute_path(path: &OsStr) -> Result<OsString, ProviderError> {
    env::join_paths(env::split_paths(path).filter(|dir| dir.is_absolute())).map_err(error)
}

// Desktop launchers may not inherit a login shell's PATH. The standalone
// installer publishes a stable command here, separate from the package cache.
fn installer_bin() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("Programs/OpenAI/Codex/bin"))
    }
    #[cfg(not(windows))]
    {
        env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin"))
    }
}

impl Executable {
    pub(super) fn find(binary: &Path, project: Option<&Path>) -> Result<Self, ProviderError> {
        let cli = if binary.is_absolute() {
            Self::inspect(binary)
        } else if binary.components().count() == 1 {
            let path = env::var_os("PATH").unwrap_or_default();
            let custom = env::var_os("CODEX_INSTALL_DIR").map(PathBuf::from);
            Self::search(binary, &path, custom, installer_bin())
        } else {
            return Err(error("Choose an absolute path to the Codex CLI."));
        }
        .ok_or_else(|| error(MISSING))?;
        if let Some(dir) = project
            && (cli.path.starts_with(dir) || cli.target.starts_with(dir))
        {
            return Err(error(PRIVATE));
        }
        Ok(cli)
    }

    fn search(binary: &Path, path: &OsStr, custom: Option<PathBuf>, standard: Option<PathBuf>) -> Option<Self> {
        let fallback = [custom, standard].into_iter().flatten().filter(|_| binary == Path::new("codex"));
        env::split_paths(path).chain(fallback).filter(|dir| dir.is_absolute()).find_map(|dir| {
            let candidate = dir.join(binary);
            #[cfg(windows)]
            for ext in ["exe", "cmd", "bat"] {
                if let Some(cli) = Self::inspect(&candidate.with_extension(ext)) {
                    return Some(cli);
                }
            }
            Self::inspect(&candidate)
        })
    }

    fn inspect(path: &Path) -> Option<Self> {
        let target = path.canonicalize().ok()?;
        let meta = target.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            if meta.mode() & 0o111 == 0 {
                return None;
            }
            (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
        };
        #[cfg(not(unix))]
        let identity = (meta.len(), meta.modified().ok());
        // Keep the invoked name for multi-call binaries and version-manager aliases.
        let path = path.parent()?.canonicalize().ok()?.join(path.file_name()?);
        Some(Self { path, target, identity })
    }

    pub(super) fn command(&self) -> Result<Command, ProviderError> {
        if Self::inspect(&self.path).as_ref() != Some(self) {
            return Err(error(CHANGED));
        }
        let mut command = Command::new(&self.path);
        if let Some(path) = env::var_os("PATH") {
            let safe = absolute_path(&path)?;
            if safe.is_empty() {
                // An empty PATH entry would search the project. The CLI
                // itself is absolute, so let interpreters use system defaults.
                command.env_remove("PATH");
            } else {
                command.env("PATH", safe);
            }
        }
        Ok(command)
    }
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn shims_cannot_resolve_interpreters_relative_to_the_project() {
        assert_eq!(absolute_path(OsStr::new(":.:bin:/usr/bin::/usr/local/bin:")).unwrap(), "/usr/bin:/usr/local/bin");
        assert!(Executable::find(Path::new("./codex"), None).is_err());
    }

    #[test]
    fn native_installer_paths_are_fallbacks_only_for_the_default_cli() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let user = root.join(".local/bin");
        let custom = root.join("preferred");
        let system = root.join("system");
        let binary = Path::new("codex");
        let find = |path: &OsStr| Executable::search(binary, path, Some(custom.clone()), Some(user.clone()));
        assert!(find(system.as_os_str()).is_none());
        for dir in [&user, &custom, &system] {
            std::fs::create_dir_all(dir).unwrap();
            let cli = dir.join(binary);
            std::fs::write(&cli, b"fixture").unwrap();
            std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(find(system.as_os_str()).unwrap().path, cli);
        }
        assert_eq!(find(OsStr::new(".:bin")).unwrap().path, custom.join(binary));
        std::fs::copy(user.join(binary), user.join("other")).unwrap();
        assert!(Executable::search(Path::new("other"), OsStr::new(""), None, Some(user)).is_none());
        assert!(Executable::find(&root.join("disabled/codex"), None).is_err());
    }

    #[tokio::test]
    async fn a_project_cannot_supply_the_cli_or_replace_the_probed_executable() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().canonicalize().unwrap();
        let cwd = install.join("project");
        std::fs::create_dir(&cwd).unwrap();
        let cli = install.join("codex");
        let local = cwd.join("codex");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py");
        symlink(&fixture, &local).unwrap();
        assert!(Executable::find(&local, Some(&cwd)).is_err());
        std::fs::remove_file(&local).unwrap();
        std::fs::copy(&fixture, &local).unwrap();
        symlink(&local, &cli).unwrap();
        assert!(Executable::find(&cli, Some(&cwd)).is_err());
        std::fs::remove_file(&cli).unwrap();

        std::fs::copy(&fixture, &cli).unwrap();
        let provider = Codex::with_binary(cli.clone());
        provider.catalog().await.unwrap();
        let marker = install.join("launched");
        std::fs::write(&cli, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            matches!(provider.probe(Some(&cwd)).await, Err(ProviderError::Native(ref message)) if message.ends_with(CHANGED))
        );
        assert!(!marker.exists());
    }
}
