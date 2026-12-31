//! The managed bridge has one supervised process group per local server.
//! Its initial launch and subsequent retries share the same lock and key.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub(super) struct ManagedAdapter {
    dir: PathBuf,
    log: PathBuf,
    port: u16,
    key: String,
    process: Mutex<State>,
    stopping: AtomicBool,
}

#[derive(Default)]
struct State {
    active: Option<Sidecar>,
    failure: Option<(Instant, String)>,
    billing: Billing,
}

/// Only the managed child receives a newly supplied Console key. Never
/// log this value or put it in a project, launch argument or status.
#[derive(Default)]
pub(super) enum Billing {
    #[default]
    FromEnvironment,
    Local,
    Approved {
        source: &'static str,
        key: Option<String>,
    },
}

impl Billing {
    fn apply(&self, command: &mut tokio::process::Command) {
        match self {
            Self::FromEnvironment if std::env::var_os("CLAUDE_ADAPTER_PROVIDER").is_some() => {}
            Self::FromEnvironment | Self::Local => {
                // A personal launch uses Claude Code's native account. Do not
                // inherit credentials which a non-interactive CLI would prefer.
                command.env("CLAUDE_ADAPTER_PROVIDER", "local").env_remove("ANTHROPIC_API_KEY");
            }
            Self::Approved { source, key } => {
                command.env("CLAUDE_ADAPTER_PROVIDER", source);
                if let Some(key) = key {
                    command.env("ANTHROPIC_API_KEY", key);
                } else if *source != "anthropic" {
                    command.env_remove("ANTHROPIC_API_KEY");
                    command.env(format!("CLAUDE_CODE_USE_{}", source.to_ascii_uppercase()), "1");
                }
            }
        }
    }
}

impl ManagedAdapter {
    pub fn new(dir: PathBuf, log: PathBuf) -> Result<Self, String> {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("No free port for Claude Code. {e}"))?
            .port();
        Ok(Self {
            dir,
            log,
            port,
            key: ulid::Ulid::generate().to_string(),
            process: Mutex::default(),
            stopping: AtomicBool::new(false),
        })
    }

    pub fn endpoint(&self) -> (String, String) {
        (format!("http://127.0.0.1:{}", self.port), self.key.clone())
    }

    pub async fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(old) = self.process.lock().await.active.take() {
            old.stop(SIDECAR_GRACE).await;
        }
    }

    pub(super) async fn metered_source(&self) -> Option<String> {
        match &self.process.lock().await.billing {
            Billing::FromEnvironment => std::env::var("CLAUDE_ADAPTER_PROVIDER")
                .ok()
                .map(|p| p.trim().to_ascii_lowercase())
                .filter(|p| matches!(p.as_str(), "anthropic" | "bedrock" | "vertex" | "foundry")),
            Billing::Local => None,
            Billing::Approved { source, .. } => Some((*source).to_owned()),
        }
    }

    pub(super) async fn configure(&self, billing: Billing) {
        let mut state = self.process.lock().await;
        if let Some(old) = state.active.take() {
            old.stop(SIDECAR_GRACE).await;
        }
        state.billing = billing;
        state.failure = None;
    }

    pub async fn ensure_running(&self) -> Result<(), String> {
        let mut state = self.process.lock().await;
        if self.stopping.load(Ordering::Acquire) {
            return Err("The server is shutting down.".into());
        }
        if let Some(child) = state.active.as_mut() {
            match child.child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(status)) => tracing::warn!("Claude bridge exited ({status})"),
                Err(e) => return Err(format!("Cannot check Claude bridge. {e}")),
            }
        }
        if let Some((at, error)) = &state.failure
            && at.elapsed() < RESTART_GAP
        {
            return Err(error.clone());
        }
        if let Some(old) = state.active.take() {
            old.stop(SIDECAR_GRACE).await;
        }
        match self.spawn(&state.billing).await {
            Ok(child) => {
                state.active = Some(child);
                state.failure = None;
                Ok(())
            }
            Err(message) => {
                state.failure = Some((Instant::now(), message.clone()));
                Err(message)
            }
        }
    }
}

/// How long a stopping sidecar gets to exit on SIGTERM before the rest of its group is killed.
const SIDECAR_GRACE: Duration = Duration::from_secs(3);

/// claude-adapter as this server started it: uv and the Python server uv launches, in their own
/// process group so they stop together.
struct Sidecar {
    child: tokio::process::Child,
    #[cfg(unix)]
    group: i32,
}

impl Sidecar {
    fn new(child: tokio::process::Child) -> Sidecar {
        // `process_group(0)`: the group id is the leader's pid.
        #[cfg(unix)]
        let group = child.id().and_then(|p| i32::try_from(p).ok()).expect("a just-spawned child has a pid");
        Sidecar {
            child,
            #[cfg(unix)]
            group,
        }
    }

    #[cfg(not(unix))]
    async fn stop(mut self, _grace: Duration) {
        // Windows has no POSIX process groups. Target the child tree only
        // while its leader is alive. Never resolve a command in the project.
        #[cfg(windows)]
        if let Some(pid) = self.child.id()
            && let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from).filter(|p| p.is_absolute())
        {
            let mut stop = tokio::process::Command::new(root.join("System32/taskkill.exe"));
            stop.args(["/T", "/F", "/PID", &pid.to_string()]).kill_on_drop(true);
            let _ = tokio::time::timeout(_grace, stop.output()).await;
        }
        let _ = self.child.kill().await;
    }

    /// Stop every process in the group: SIGTERM, then SIGKILL for whatever is left after `grace`.
    /// The whole group, even when uv itself already exited: killing only uv used to orphan the
    /// Python server, which kept its port and its Claude Code processes (H1 S17).
    #[cfg(unix)]
    async fn stop(mut self, grace: Duration) {
        // SAFETY: kill(2) with a negative pid signals a process group; no memory is involved.
        let signal = |sig| unsafe { libc::kill(-self.group, sig) } == 0;
        signal(libc::SIGTERM);
        let deadline = std::time::Instant::now() + grace;
        loop {
            let _ = self.child.try_wait(); // reap uv, or its zombie keeps the group alive
            if !signal(0) {
                return; // nobody left
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        signal(libc::SIGKILL);
        let _ = self.child.wait().await;
        // What uv forked is reaped by init, not here: until then its zombie keeps the group
        // alive. Briefly wait for that, so a stopped sidecar is gone when this returns.
        let reaped = std::time::Instant::now() + Duration::from_secs(1);
        while signal(0) && std::time::Instant::now() < reaped {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// Least time between two restarts of a dead claude-adapter.
const RESTART_GAP: Duration = Duration::from_secs(10);

/// Whether claude-adapter answers its health check at `url`.
async fn adapter_answers(client: &reqwest::Client, url: &str, instance: &str) -> bool {
    client.get(format!("{url}/health")).timeout(Duration::from_secs(2)).send().await.is_ok_and(|r| {
        r.status().is_success() && r.headers().get("x-claude-adapter-instance").is_some_and(|id| id == instance)
    })
}

/// The end of the log so far (at most [`PREVIOUS_LOG_BYTES`]), copied to `<log>.1` under the same
/// rules as the log itself: a regular file of this user's, never through a link.
const PREVIOUS_LOG_BYTES: u64 = 1 << 20;

fn keep_previous_log(file: &std::fs::File, log: &std::path::Path) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(());
    }
    let mut bytes = vec![];
    let mut reader = file;
    reader.seek(SeekFrom::Start(len.saturating_sub(PREVIOUS_LOG_BYTES)))?;
    reader.take(PREVIOUS_LOG_BYTES).read_to_end(&mut bytes)?;
    let mut name = log.file_name().unwrap_or_default().to_os_string();
    name.push(".1");
    let previous = log.with_file_name(name);
    if previous.is_symlink() {
        return Err(std::io::Error::other("the previous log is a symbolic link"));
    }
    let mut options = std::fs::OpenOptions::new();
    // Not truncated on open: a hard link elsewhere is refused below before anything is written.
    options.create(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut out = options.open(&previous)?;
    let meta = out.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(std::io::Error::other("the previous log must be a regular file"));
        }
    }
    #[cfg(not(unix))]
    if !meta.is_file() {
        return Err(std::io::Error::other("the previous log must be a regular file"));
    }
    out.set_len(0)?;
    out.write_all(&bytes)
}

impl ManagedAdapter {
    async fn spawn(&self, billing: &Billing) -> Result<Sidecar, String> {
        let Self { dir, log, port, key, .. } = self;
        if !dir.join("pyproject.toml").exists() {
            return Err(format!("{} is not a claude-adapter checkout (no pyproject.toml)", dir.display()));
        }
        // Absolute, because uv runs inside the directory (a relative `--project` would resolve twice).
        let dir = &std::fs::canonicalize(dir).map_err(|e| format!("cannot resolve {}: {e}", dir.display()))?;
        if let Some(parent) = log.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Cannot create Claude log directory. {e}"))?;
        }
        let mut options = std::fs::OpenOptions::new();
        if log.is_symlink() {
            return Err("The Claude log cannot be a symbolic link.".into());
        }
        options.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let log_file = options.open(log).map_err(|e| format!("cannot write {}: {e}", log.display()))?;
        let meta = log_file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("The Claude log must be a regular file.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if meta.nlink() != 1 {
                return Err("The Claude log cannot be a hard link.".into());
            }
            log_file.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        }
        // The last run's log explains a crash this spawn restarts after: keep it beside the new one.
        if let Err(e) = keep_previous_log(&log_file, log) {
            tracing::warn!("could not keep the previous Claude log: {e}");
        }
        log_file.set_len(0).map_err(|e| e.to_string())?;
        let python = dir.join("runtime/bin/python3");
        let bundled = dir.join("runtime").exists();
        let mut command = if bundled {
            let mut cmd = tokio::process::Command::new(&python);
            cmd.args(["-I", "-B", "-m", "claude_adapter.cli"]);
            cmd
        } else {
            let mut cmd = tokio::process::Command::new("uv");
            cmd.args(["run", "--locked", "--no-dev", "--inexact", "--project"]).arg(dir).arg("claude-adapter");
            cmd
        };
        let instance = ulid::Ulid::generate().to_string();
        billing.apply(&mut command);
        for name in crate::other_credentials("claude-adapter") {
            command.env_remove(name);
        }
        command
            .env("CLAUDE_ADAPTER_INSTANCE", &instance)
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
            .current_dir(dir)
            .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
            .env_remove("CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR")
            .env_remove("VANGOGH_ADAPTER_KEY")
            .env_remove("VANGOGH_ANTHROPIC_API_KEY")
            .env_remove("VANGOGH_SECRET")
            .env_remove("VANGOGH_SECRET_KEYS")
            .env("CLAUDE_ADAPTER_API_KEY", key)
            .stdin(std::process::Stdio::null())
            .stdout(log_file.try_clone().map_err(|e| e.to_string())?)
            .stderr(log_file)
            .kill_on_drop(true);
        // Own the process group on graceful shutdown. If this server dies
        // unexpectedly, the bridge sees EOF on its dedicated parent pipe.
        #[cfg(unix)]
        command.process_group(0).env("CLAUDE_ADAPTER_WATCH_STDIN", "1").stdin(std::process::Stdio::piped());
        let url = format!("http://127.0.0.1:{port}");
        let client = super::adapter_http_client(&url).map_err(|e| e.to_string())?;
        let child = command.spawn().map_err(|e| {
            if bundled {
                format!("Could not start the packaged Claude bridge ({e}). Check the installation.")
            } else {
                format!("Could not start the Claude bridge with uv ({e}). Check that uv is installed.")
            }
        })?;
        let mut adapter = Sidecar::new(child);
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if self.stopping.load(Ordering::Acquire) {
                adapter.stop(SIDECAR_GRACE).await;
                return Err("The server is shutting down.".into());
            }
            if adapter_answers(&client, &url, &instance).await {
                tracing::info!("claude-adapter started on {url} (log: {})", log.display());
                return Ok(adapter);
            }
            if let Ok(Some(status)) = adapter.child.try_wait() {
                adapter.stop(SIDECAR_GRACE).await;
                return Err(format!("claude-adapter exited ({status}) before it was ready; see {}", log.display()));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        adapter.stop(SIDECAR_GRACE).await;
        Err(format!("claude-adapter did not start within 30 s; see {}", log.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_keeps_the_previous_log_beside_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("claude-adapter.log");
        std::fs::write(&log, "Traceback: the crash\n").unwrap();
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&log).unwrap();
        keep_previous_log(&file, &log).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("claude-adapter.log.1")).unwrap(), "Traceback: the crash\n");
        // A `.1` hard-linked to another file is refused, and that file is left as it was.
        #[cfg(unix)]
        {
            let other = dir.path().join("other");
            std::fs::write(&other, "keep me").unwrap();
            std::fs::remove_file(dir.path().join("claude-adapter.log.1")).unwrap();
            std::fs::hard_link(&other, dir.path().join("claude-adapter.log.1")).unwrap();
            assert!(keep_previous_log(&file, &log).is_err());
            assert_eq!(std::fs::read_to_string(&other).unwrap(), "keep me");
        }
    }

    #[cfg(unix)]
    fn alive(group: i32) -> bool {
        // SAFETY: signal 0 only checks that the group exists.
        unsafe { libc::kill(-group, 0) == 0 }
    }

    #[cfg(unix)]
    fn spawn(script: &str) -> Sidecar {
        Sidecar::new(tokio::process::Command::new("sh").args(["-c", script]).process_group(0).spawn().unwrap())
    }

    /// H1 S17: the leader (uv) is gone, but what it started is still running — it goes too.
    #[cfg(unix)]
    #[tokio::test]
    async fn stopping_a_sidecar_stops_its_whole_group() {
        let orphaned = spawn("sleep 30 & exit 0");
        let group = orphaned.group;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(alive(group), "the background sleep outlives its shell");
        orphaned.stop(Duration::from_secs(3)).await;
        assert!(!alive(group));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn processes_ignoring_sigterm_are_killed_after_the_grace_period() {
        // The shell says when its trap is in place: a fixed wait raced it under load (a TERM that
        // came first killed it at once).
        let dir = tempfile::tempdir().unwrap();
        let ready = dir.path().join("trapped");
        // `; exit` keeps sleep a forked child whatever the shell (bash would exec it as the
        // leader; dash forks it), so the group outliving its reaped leader is what's tested.
        let stubborn = spawn(&format!("trap '' TERM; touch '{}'; sleep 30; exit", ready.display()));
        let group = stubborn.group;
        let waiting = std::time::Instant::now();
        while !ready.exists() {
            assert!(waiting.elapsed() < Duration::from_secs(60), "the shell never set its trap");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let started = std::time::Instant::now();
        stubborn.stop(Duration::from_millis(200)).await;
        assert!(!alive(group));
        assert!(started.elapsed() >= Duration::from_millis(200));
    }
}
