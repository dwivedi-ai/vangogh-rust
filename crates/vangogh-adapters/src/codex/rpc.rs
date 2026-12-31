//! One private stdio app-server. The native runtime owns login, project
//! discovery and sandbox policy. No project data is staged in temporary files.
use super::*;
use std::collections::VecDeque;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

pub(super) const MAX_EVENT: usize = 64 * 1024 * 1024;

pub(super) struct Rpc {
    child: Option<Process>,
    pub(super) callbacks: Option<Callbacks>,
    pub(super) steering: steering::Steering,
    pub(super) active: Option<Value>,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    seq: u64,
    pub(super) early: VecDeque<Value>,
    pub(super) model: Option<String>,
    pub(super) tokens: Option<Usage>,
    pub(super) context_usage: Option<Usage>,
    pub(super) session: Option<String>,
    pub(super) version: Option<String>,
    pub(super) private_dir: Option<tempfile::TempDir>,
    pub(super) event_bytes: usize,
    queued_bytes: usize,
    /// The CLI's last stderr lines: why it stopped, when it does.
    stderr: Tail,
}

/// Bound the diagnostics even if a native tool writes without a newline.
#[derive(Clone, Default)]
struct Tail(std::sync::Arc<Mutex<VecDeque<u8>>>);

impl Tail {
    fn follow(&self, mut stderr: tokio::process::ChildStderr) {
        let tail = self.clone();
        tokio::spawn(async move {
            let mut bytes = [0; 4096];
            while let Ok(n) = stderr.read(&mut bytes).await {
                if n == 0 {
                    break;
                }
                let mut t = tail.0.lock().unwrap();
                t.extend(&bytes[..n]);
                let excess = t.len().saturating_sub(bytes.len());
                t.drain(..excess);
            }
        });
    }

    /// A public diagnosis of the last non-empty line.
    fn last(&self) -> Option<&'static str> {
        let mut tail = self.0.lock().unwrap();
        let text = String::from_utf8_lossy(tail.make_contiguous());
        let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
        diagnostics::reason(line)
    }
}

/// The server may also host another provider. Its private credentials must
/// not reach project hooks or native tool children. Keep the user's Codex
/// login, configuration and integration-specific variables untouched.
pub(super) fn remove_server_credentials(command: &mut Command) {
    for key in ["VANGOGH_ADAPTER_KEY", "VANGOGH_ADAPTER_URL", "VANGOGH_SECRET", "VANGOGH_SECRET_KEYS"]
        .into_iter()
        .chain(crate::other_credentials("codex"))
    {
        command.env_remove(key);
    }
}

/// How often a quiet turn checks that Codex is still running.
const PROCESS_CHECK: Duration = Duration::from_secs(5);

impl Rpc {
    pub(super) async fn probe(binary: &Executable) -> Result<Self, ProviderError> {
        let dir = tempfile::tempdir().map_err(error)?;
        let mut rpc = Self::open(binary, dir.path(), None).await?;
        rpc.private_dir = Some(dir);
        Ok(rpc)
    }

    pub(super) async fn open(
        binary: &Executable,
        cwd: &Path,
        callbacks: Option<Callbacks>,
    ) -> Result<Self, ProviderError> {
        let mut command = binary.command()?;
        remove_server_credentials(&mut command);
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .args(["app-server", "--listen", "stdio://"])
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => error(executable::MISSING),
                std::io::ErrorKind::PermissionDenied => {
                    error("Cannot start the Codex CLI. Check executable permissions.")
                }
                _ => error(format!("could not start codex app-server: {e}")),
            })?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        let stderr = Tail::default();
        stderr.follow(child.stderr.take().expect("piped stderr"));
        let mut rpc = Self {
            child: Some(Process::new(child)),
            callbacks,
            steering: Default::default(),
            active: None,
            input,
            output,
            seq: 0,
            early: VecDeque::new(),
            model: None,
            tokens: None,
            context_usage: None,
            session: None,
            version: None,
            private_dir: None,
            event_bytes: 0,
            queued_bytes: 0,
            stderr,
        };
        let hello = rpc
            .call(
                "initialize",
                json!({"clientInfo":{"name":"vangogh","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true}}),
            )
            .await?;
        rpc.version = hello["userAgent"]
            .as_str()
            .and_then(|ua| ua.split_whitespace().next()?.split_once('/').map(|(_, v)| v))
            .filter(|v| v.len() <= 64 && !v.is_empty())
            .map(str::to_owned);
        rpc.write(json!({"method":"initialized"})).await?;
        Ok(rpc)
    }

    pub(super) async fn write(&mut self, msg: Value) -> Result<(), ProviderError> {
        Self::write_message(&mut self.input, msg).await
    }

    async fn write_message(input: &mut ChildStdin, msg: Value) -> Result<(), ProviderError> {
        let mut data = serde_json::to_vec(&msg).map_err(error)?;
        data.push(b'\n');
        tokio::time::timeout(crate::provider::STREAM_IDLE, input.write_all(&data))
            .await
            .map_err(|_| error("Codex stopped reading input"))?
            .map_err(error)
    }

    /// The turn's next message. Codex can think or work for a long time without a word, so only its
    /// process ending counts as a failure.
    pub(super) async fn next(&mut self) -> Result<Value, ProviderError> {
        self.next_within(None).await
    }

    /// The next message; Codex has stopped responding when there is none `within` this time, except
    /// while it waits for someone's reply.
    pub(super) async fn next_within(&mut self, within: Option<Duration>) -> Result<Value, ProviderError> {
        let mut bytes = Vec::new();
        let mut limited = (&mut self.output).take(MAX_EVENT as u64 + 1);
        // Keep the in-progress line across replies. A CLI can have several
        // requests outstanding and can withdraw one while a dialog is open.
        {
            let read = limited.read_until(b'\n', &mut bytes);
            tokio::pin!(read);
            loop {
                tokio::select! {
                    count=&mut read => {count.map_err(error)?;break;}
                    Some(response)=async {
                        match self.callbacks.as_mut() {
                            Some(c)=>c.next_reply().await,
                            None=>std::future::pending().await,
                        }
                    }=>{
                        Self::write_message(&mut self.input, response).await?;
                    }
                    Some(input)=self.steering.next()=>{
                        if let Some(request) = self.steering.prepare(input, self.active.as_ref(), &mut self.seq) {
                            Self::write_message(&mut self.input, request).await?;
                        }
                    }
                    _=tokio::time::sleep(within.unwrap_or(PROCESS_CHECK))=>{
                        if within.is_some() && !self.callbacks.as_ref().is_some_and(Callbacks::has_pending) {
                            return Err(error("Codex stopped responding"));
                        }
                        // A subprocess can retain stdout after the app-server
                        // exits. Don't wait forever for an orphaned turn.
                        if let Some(process) = &mut self.child
                            && process.child.try_wait().map_err(error)?.is_some()
                        {
                            return Err(error("Codex exited before it finished"));
                        }
                    },
                }
            }
        }
        if bytes.is_empty() {
            // Let the stderr reader catch up with the CLI's last words.
            tokio::time::sleep(Duration::from_millis(50)).await;
            return Err(error(match self.stderr.last() {
                Some(why) => format!("CLI stopped unexpectedly: {why}"),
                None => "CLI stopped unexpectedly".into(),
            }));
        }
        if bytes.len() > MAX_EVENT {
            return Err(error("CLI event exceeded 64 MiB"));
        }
        self.event_bytes = bytes.len();
        let msg = serde_json::from_slice(&bytes).map_err(error)?;
        if let Some(c) = &mut self.callbacks {
            c.observe_patch(&msg, self.event_bytes)?;
        }
        Ok(msg)
    }

    pub(super) fn request(&self, msg: Value) -> Result<(), ProviderError> {
        let method = msg["method"].as_str().unwrap_or("unknown");
        if matches!(method, "account/chatgptAuthTokens/refresh" | "attestation/generate") {
            return Err(error(format!("{method} needs a supported Codex client. Check Codex sign-in.")));
        }
        let callbacks =
            self.callbacks.as_ref().ok_or_else(|| error("Codex requested input outside an interactive run"))?;
        callbacks.queue(msg, self.event_bytes)
    }

    pub(super) async fn call(&mut self, method: &str, params: Value) -> Result<Value, ProviderError> {
        self.call_observing(method, params, &mut |_| {}).await
    }

    pub(super) async fn call_observing(
        &mut self,
        method: &str,
        params: Value,
        notify: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Value, ProviderError> {
        self.seq += 1;
        let id = self.seq;
        self.write(json!({"id":id,"method":method,"params":params})).await?;
        loop {
            let mut msg = self.next_within(Some(crate::provider::STREAM_IDLE)).await?;
            // A turn/steer acknowledgement can cross the final turn/interrupt.
            if self.steering.resolve(&msg, notify) {
                continue;
            }
            if msg.get("method").is_none() && msg["id"] == id {
                if let Some(e) = msg.get("error") {
                    return Err(diagnostics::failure(method, e));
                }
                return Ok(msg["result"].take());
            }
            // Notifications can race the turn/start acknowledgement. Keep their
            // original order, including dynamic tools that require a draft.
            match msg["method"].as_str() {
                Some("serverRequest/resolved") => {
                    if let Some(c) = &self.callbacks {
                        c.resolved(&msg["params"]["requestId"]);
                    }
                }
                Some(name) if name != "item/tool/call" && msg.get("id").is_some() => self.request(msg)?,
                Some(name)
                    if name.starts_with("item/")
                        || matches!(
                            name,
                            "error"
                                | "turn/completed"
                                | "model/rerouted"
                                | "warning"
                                | "guardianWarning"
                                | "configWarning"
                                | "thread/tokenUsage/updated"
                                | "account/rateLimits/updated"
                                | "account/login/completed"
                        ) =>
                {
                    self.queued_bytes += self.event_bytes;
                    if self.early.len() >= 1024 || self.queued_bytes > MAX_EVENT {
                        return Err(error("too many events before acknowledgement"));
                    }
                    self.early.push_back(msg);
                }
                _ => {}
            }
        }
    }
}

impl Drop for Rpc {
    fn drop(&mut self) {
        // Best effort on task abort too. kill_on_drop is the fallback for a stalled peer.
        if let Some(params) = self.active.take() {
            let line = format!("{}\n", json!({"id":self.seq+1,"method":"turn/interrupt","params":params}));
            let _ = futures::FutureExt::now_or_never(self.input.write_all(line.as_bytes()));
        }
        // Closing stdin asks app-server to shut down and flush its rollout.
        // The guard below also runs if the async runtime itself is stopping.
        if let Some(process) = self.child.take()
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            handle.spawn(process.reap());
        }
    }
}

struct Process {
    child: Child,
    #[cfg(unix)]
    group: libc::pid_t,
}

impl Process {
    fn new(child: Child) -> Self {
        #[cfg(unix)]
        let group = child.id().and_then(|id| i32::try_from(id).ok()).expect("a newly spawned child has a pid");
        Self {
            child,
            #[cfg(unix)]
            group,
        }
    }

    async fn reap(mut self) {
        let exited = tokio::time::timeout(Duration::from_millis(750), self.child.wait()).await;
        if !matches!(exited, Ok(Ok(_))) {
            #[cfg(windows)]
            if let Some(pid) = self.child.id()
                && let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from).filter(|p| p.is_absolute())
            {
                let mut stop = Command::new(root.join("System32/taskkill.exe"));
                stop.args(["/T", "/F", "/PID", &pid.to_string()]).creation_flags(0x0800_0000).kill_on_drop(true);
                let _ = tokio::time::timeout(Duration::from_secs(1), stop.output()).await;
            }
            let _ = self.child.kill().await;
        }
    }
}

#[cfg(unix)]
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: process_group(0) created a private group led by this exact
        // child. Never signal vanGogh's own group, even on runtime shutdown.
        unsafe {
            libc::killpg(self.group, libc::SIGKILL);
        }
    }
}
