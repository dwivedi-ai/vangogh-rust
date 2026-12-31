//! The runner (lens-open-anything §1.3, work package L2): run a codebase's own commands — install,
//! dev server, build — and a capture driver, each in its own process group, and say honestly
//! why one failed.
//!
//! - **Env:** `BROWSER=none`, `NO_COLOR=1`, `FORCE_COLOR=0`, `CI` unset, `PORT` = the run's port.
//! - **URL:** the first `http://(localhost|127.0.0.1|0.0.0.0|[::]):N` the server prints; else a
//!   socket the process group listens on (`/proc`). **Ready** = it answers `/` with HTML, a status
//!   below 500 and no dev-overlay error marker.
//! - **Failures** are classified from the last lines of output ([`Failure`]): each says what
//!   happened in one plain line, and the ladder takes the next rung.
//! - **Lifecycle:** a [`Proc`] kills its whole group when dropped or killed; [`kill_all`] stops
//!   every group still running (the server calls it when it stops).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a dev server may take to answer (§1.3).
pub const DEV_TIMEOUT: Duration = Duration::from_secs(90);
/// Lines of output kept for the classifier and "Details".
const TAIL: usize = 200;

/// Commands still running: (process group, marker) — killed by [`kill_all`].
static GROUPS: Mutex<Vec<(i32, String)>> = Mutex::new(Vec::new());

/// Every process Lens starts carries `VANGOGH_LENS_PROC=<marker>` in its environment (children
/// inherit it), so a stop also finds what left the process group (a daemonised server).
pub const MARKER_VAR: &str = "VANGOGH_LENS_PROC";

/// Stop every command a [`Proc`] started that is still running.
pub fn kill_all() {
    let groups: Vec<(i32, String)> = GROUPS.lock().map(|g| g.clone()).unwrap_or_default();
    for (g, m) in groups {
        kill_group(g, &m);
    }
}

#[cfg(unix)]
fn kill_group(pgid: i32, marker: &str) {
    let signal = |sig| {
        unsafe {
            libc::killpg(pgid, sig);
        }
        for pid in members(pgid, marker) {
            unsafe {
                libc::kill(pid, sig);
            }
        }
    };
    // SIGTERM first (servers flush and exit), SIGKILL for whatever is left.
    signal(libc::SIGTERM);
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until && !members(pgid, marker).is_empty() {
        std::thread::sleep(Duration::from_millis(25));
    }
    signal(libc::SIGKILL);
    if let Ok(mut g) = GROUPS.lock() {
        g.retain(|x| x.0 != pgid);
    }
}

/// Windows has no process groups here: `pgid` is the command's own process id, and `taskkill /T`
/// stops it with every process it started.
#[cfg(not(unix))]
fn kill_group(pgid: i32, _marker: &str) {
    if pgid > 0 {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pgid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    if let Ok(mut g) = GROUPS.lock() {
        g.retain(|x| x.0 != pgid);
    }
}

/// The live (not zombie) processes of a command: its process group, and any process whose
/// environment carries its marker (Linux `/proc`; elsewhere the group if `kill(-pgid, 0)`).
#[cfg(unix)]
pub fn members(pgid: i32, marker: &str) -> Vec<i32> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        let alive = unsafe { libc::killpg(pgid, 0) } == 0;
        return if alive { vec![pgid] } else { vec![] };
    };
    let tag = format!("{MARKER_VAR}={marker}");
    let mut out = vec![];
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        // "pid (comm) state ppid pgrp …": comm may hold spaces and parentheses.
        let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) else { continue };
        let f: Vec<&str> = rest.split_whitespace().collect();
        if f.len() < 3 || f[0] == "Z" || f[0] == "X" {
            continue;
        }
        let in_group = f[2].parse::<i32>().ok() == Some(pgid);
        let tagged = || {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|env| env.split(|b| *b == 0).any(|kv| kv == tag.as_bytes()))
        };
        if in_group || tagged() {
            out.push(pid);
        }
    }
    out
}

/// The environment a codebase's command gets: the person's own (their toolchain: `PATH`,
/// `HOME`, `NVM_DIR`, `PNPM_HOME`, `CARGO_HOME`, proxies, a project's own `DB_ADAPTER`…), minus
/// exactly vanGogh's: its own settings (`VANGOGH_*`, which include the adapter's), the AI's
/// (adapter-specific namespaces), the variables `cargo run` gives the server about its
/// own crate ([`CARGO_CRATE_VARS`]), and `CI` (CLIs go non-interactive and stricter with it).
/// Names and values pass through as they are (a variable that isn't UTF-8 too).
pub fn child_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    vars.filter(|(k, _)| !k.to_str().is_some_and(vangoghs)).collect()
}

/// What cargo sets for the crate it runs or tests (`CARGO_PKG_NAME`, `CARGO_MANIFEST_DIR`…): about
/// vanGogh's server, not the person's setup (unlike `CARGO_HOME`, `CARGO_TARGET_DIR`).
const CARGO_CRATE_VARS: &[&str] = &[
    "CARGO",
    "CARGO_MANIFEST_DIR",
    "CARGO_MANIFEST_PATH",
    "CARGO_MANIFEST_LINKS",
    "CARGO_CRATE_NAME",
    "CARGO_BIN_NAME",
    "CARGO_PRIMARY_PACKAGE",
    "CARGO_TARGET_TMPDIR",
    "CARGO_RUSTC_CURRENT_DIR",
];

fn vangoghs(k: &str) -> bool {
    let prefixed = |p: &str| k.starts_with(p);
    ["VANGOGH_", "CARGO_PKG_", "CARGO_BIN_EXE_"].iter().any(|p| prefixed(p))
        || crate::adapters::private(k)
        || k == "CI"
        || CARGO_CRATE_VARS.contains(&k)
}

static NEXT_MARKER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Which output stream a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

/// A running command and its process group.
pub struct Proc {
    child: Child,
    pub pgid: i32,
    pub lines: Receiver<(Stream, String)>,
    tail: Arc<Mutex<VecDeque<String>>>,
    killed: bool,
    /// Its `VANGOGH_LENS_PROC` value.
    pub marker: String,
}

/// What a command runs: program + arguments, in a folder, with extra env.
pub struct Spec<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub dir: &'a Path,
    pub port: Option<u16>,
    pub env: &'a [(String, String)],
}

impl Proc {
    /// Start a command in its own process group with Lens's env (see the module docs).
    pub fn spawn(s: &Spec) -> Result<Proc, Failure> {
        let mut cmd = Command::new(s.program);
        cmd.args(s.args)
            .current_dir(s.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear()
            .envs(child_env(std::env::vars_os()))
            .env("BROWSER", "none")
            .env("NO_COLOR", "1")
            .env("FORCE_COLOR", "0");
        let marker = format!("{}-{}", std::process::id(), NEXT_MARKER.fetch_add(1, Ordering::Relaxed));
        cmd.env(MARKER_VAR, &marker);
        if let Some(p) = s.port {
            cmd.env("PORT", p.to_string());
        }
        for (k, v) in s.env {
            cmd.env(k, v);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Failure::Missing(s.program.to_string()),
            _ => Failure::Exited(format!("{} couldn't start: {e}", s.program)),
        })?;
        let pgid = child.id() as i32;
        if let Ok(mut g) = GROUPS.lock() {
            g.push((pgid, marker.clone()));
        }
        let (tx, rx) = channel();
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let out = child.stdout.take().expect("piped");
        let err = child.stderr.take().expect("piped");
        read_lines(out, Stream::Out, tx.clone(), tail.clone());
        read_lines(err, Stream::Err, tx, tail.clone());
        Ok(Proc { child, pgid, lines: rx, tail, killed: false, marker })
    }

    /// The last lines of output (both streams, in arrival order).
    pub fn tail(&self) -> Vec<String> {
        self.tail.lock().map(|t| t.iter().cloned().collect()).unwrap_or_default()
    }

    /// Its live processes (the group, and whatever left it carrying its marker).
    pub fn members(&self) -> Vec<i32> {
        #[cfg(unix)]
        return members(self.pgid, &self.marker);
        #[cfg(not(unix))]
        return vec![];
    }

    /// Wait for the leader to exit (its output has ended); its status.
    pub fn wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child.wait().ok()
    }

    /// The leader's exit status if it has exited.
    pub fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Stop the whole group (idempotent).
    pub fn kill(&mut self) {
        if self.killed {
            return;
        }
        self.killed = true;
        kill_group(self.pgid, &self.marker);
        // Never wait on a process that may still run (`taskkill` missing or refused on Windows).
        #[cfg(not(unix))]
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill();
    }
}

fn read_lines(
    r: impl Read + Send + 'static,
    s: Stream,
    tx: Sender<(Stream, String)>,
    tail: Arc<Mutex<VecDeque<String>>>,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).split(b'\n') {
            let Ok(line) = line else { break };
            let line = strip_ansi(&String::from_utf8_lossy(&line)).trim_end_matches('\r').to_string();
            if let Ok(mut t) = tail.lock() {
                if t.len() == TAIL {
                    t.pop_front();
                }
                t.push_back(line.clone());
            }
            if tx.send((s, line)).is_err() {
                // Nobody listens any more; keep draining so the process never blocks on a full pipe.
                continue;
            }
        }
    });
}

/// Text without terminal colour and cursor codes.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Why a command didn't give Lens what it needed (§1.3's classifier).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The program itself isn't on this machine (`npm`, `pnpm`, `node`).
    Missing(String),
    /// Its packages aren't installed (`Cannot find module`, `command not found: vite`).
    NotInstalled(String),
    /// It needs environment variables that aren't set.
    Env(Vec<String>),
    /// It needs a database or service that isn't running ("Postgres").
    Service(&'static str),
    /// It needs another Node version (the line that says so).
    Version(String),
    /// Its port was taken.
    PortInUse,
    /// No server answered in time.
    Timeout(Duration),
    /// It stopped; the first error line.
    Exited(String),
    Cancelled,
}

impl Failure {
    /// The calm, specific line (§1.6) — what happened, not what to do next.
    pub fn line(&self, what: &str) -> String {
        match self {
            Failure::Missing(p) => format!("`{p}` isn't installed on this machine"),
            Failure::NotInstalled(l) => format!("The {what} stopped: its packages aren't installed (`{l}`)"),
            Failure::Env(vars) if vars.is_empty() => {
                format!("The {what} stopped: it needs environment variables that aren't set")
            }
            Failure::Env(vars) => format!(
                "The {what} didn't start: {} {} set",
                vars.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(", "),
                if vars.len() == 1 { "isn't" } else { "aren't" }
            ),
            Failure::Service(s) => format!("It needs a {s} database that isn't running"),
            Failure::Version(l) => format!("It needs another Node version (`{l}`)"),
            Failure::PortInUse => format!("The {what}'s port was taken"),
            Failure::Timeout(d) => format!("The {what} didn't start in {} s", d.as_secs()),
            Failure::Exited(l) if l.is_empty() => format!("The {what} stopped"),
            Failure::Exited(l) => format!("The {what} stopped: `{l}`"),
            Failure::Cancelled => "Cancelled".into(),
        }
    }
}

fn shorten(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 160 { format!("{}…", s.chars().take(160).collect::<String>()) } else { s.to_string() }
}

/// Classify the last lines of a failed command.
pub fn classify(tail: &[String]) -> Failure {
    let has = |needles: &[&str]| tail.iter().find(|l| needles.iter().any(|n| l.contains(n)));
    if has(&["EADDRINUSE", "ddress already in use", "is already in use"]).is_some() {
        return Failure::PortInUse;
    }
    if let Some(l) = has(&["ECONNREFUSED", "P1001", "Can't reach database server"]) {
        let svc = [(":5432", "Postgres"), (":3306", "MySQL"), (":6379", "Redis"), (":27017", "MongoDB")]
            .iter()
            .find(|(p, _)| tail.iter().any(|l| l.contains(p)))
            .map(|(_, s)| *s);
        if let Some(s) = svc {
            return Failure::Service(s);
        }
        if l.contains("P1001") || l.contains("database") {
            return Failure::Service("SQL");
        }
    }
    if let Some(l) =
        has(&["Invalid environment variables", "Missing environment variable", "environment variable", "process.env."])
    {
        let mut vars: Vec<String> = vec![];
        for line in tail.iter().filter(|x| {
            x.contains("env") || x.contains("Env") || x.contains("Required") || x.starts_with(char::is_whitespace)
        }) {
            for w in line.split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')) {
                if w.len() >= 4
                    && w.contains('_')
                    && w.starts_with(|c: char| c.is_ascii_uppercase())
                    && !vars.iter().any(|v| v == w)
                {
                    vars.push(w.to_string());
                }
            }
        }
        if !vars.is_empty() || !l.contains("process.env.") || l.contains("undefined") {
            return Failure::Env(vars);
        }
    }
    if let Some(l) =
        has(&["Unsupported engine", "requires Node", "Node.js version", "is not supported by", "The engine \"node\""])
    {
        return Failure::Version(shorten(l));
    }
    if let Some(l) = has(&[
        "Cannot find module",
        "ERR_MODULE_NOT_FOUND",
        "command not found",
        ": not found",
        "Cannot find package",
        "is not recognized as",
    ]) {
        return Failure::NotInstalled(shorten(l));
    }
    let first_error = tail
        .iter()
        .find(|l| {
            let t = l.trim_start();
            t.starts_with("Error") || t.starts_with("error") || t.contains("Error:") || t.starts_with("ERR")
        })
        .or_else(|| tail.iter().rev().find(|l| !l.trim().is_empty()));
    Failure::Exited(first_error.map(|l| shorten(l)).unwrap_or_default())
}

/// A port nothing listens on: from `range` when given (tests and shared machines), else the OS's.
/// Ports handed out by [`free_port`] whose server hasn't bound them yet.
static GIVEN: Mutex<Vec<(u16, Instant)>> = Mutex::new(Vec::new());

/// The server given `port` has bound it, or has failed: it needn't stay reserved.
pub fn release_port(port: u16) {
    if let Ok(mut g) = GIVEN.lock() {
        g.retain(|(p, _)| *p != port);
    }
}

pub fn free_port(range: Option<(u16, u16)>) -> Option<u16> {
    // A port handed out stays reserved until its server is up (or a minute at most): two runs
    // starting at once never get the same one before either server has bound it.
    let mut given = GIVEN.lock().ok()?;
    given.retain(|(_, at)| at.elapsed() < Duration::from_secs(60));
    let free = |p: u16| {
        !given.iter().any(|(g, _)| *g == p)
            && std::net::TcpListener::bind(("127.0.0.1", p)).is_ok()
            && std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_millis(50)).is_err()
    };
    let port = match range {
        Some((a, b)) => (a..=b).find(|p| free(*p)),
        None => (0..20).find_map(|_| {
            let p = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?.local_addr().ok()?.port();
            free(p).then_some(p)
        }),
    }?;
    given.push((port, Instant::now()));
    Some(port)
}

/// Run a command to its end (an install, a build): `Ok` on exit status 0. Lines go to `on_line`.
pub fn run_to_end(
    s: &Spec,
    timeout: Duration,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(Stream, &str),
) -> Result<(), Failure> {
    let mut p = Proc::spawn(s)?;
    let until = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            p.kill();
            return Err(Failure::Cancelled);
        }
        match p.lines.recv_timeout(Duration::from_millis(100)) {
            Ok((st, l)) => on_line(st, &l),
            Err(RecvTimeoutError::Disconnected) => {
                // Both pipes closed: the program (and anything holding its pipes) is done.
                let status = p.child.wait().ok();
                p.killed = true;
                kill_group(p.pgid, &p.marker); // anything it left running in the background
                return match status {
                    Some(s) if s.success() => Ok(()),
                    _ => Err(classify(&p.tail())),
                };
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() > until {
            p.kill();
            return Err(Failure::Timeout(timeout));
        }
    }
}

/// The first local server address in a line (`0.0.0.0` and `[::]` read as `localhost`), `http`
/// or `https` (a dev server with a local certificate).
pub fn url_in(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(i) = rest.find("http") {
        let at = &rest[i..];
        let (scheme, after) = if let Some(a) = at.strip_prefix("https://") {
            ("https", a)
        } else if let Some(a) = at.strip_prefix("http://") {
            ("http", a)
        } else {
            rest = &rest[i + 4..];
            continue;
        };
        for (host, as_) in [
            ("localhost", "localhost"),
            ("127.0.0.1", "127.0.0.1"),
            ("0.0.0.0", "localhost"),
            ("[::]", "localhost"),
            ("[::1]", "[::1]"),
        ] {
            if let Some(port) = after.strip_prefix(host).and_then(|r| r.strip_prefix(':')) {
                let digits: String = port.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(n) = digits.parse::<u16>() {
                    let path: String = port[digits.len()..]
                        .chars()
                        .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | ')' | '│' | '┃'))
                        .collect();
                    let path = if path.starts_with('/') { path } else { "/".into() };
                    return Some(format!("{scheme}://{as_}:{n}{path}"));
                }
            }
        }
        rest = after;
    }
    None
}

/// `scheme://host:port` of a URL (no path).
fn origin_of(url: &str) -> &str {
    let after = url.find("://").map_or(0, |i| i + 3);
    url[after..].find('/').map_or(url, |i| &url[..after + i])
}

/// The port of a URL (its scheme's default when it names none).
pub fn port_of(url: &str) -> Option<u16> {
    let origin = origin_of(url);
    let host = &origin[origin.find("://").map_or(0, |i| i + 3)..];
    match host.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !p.contains(']') => p.parse().ok(),
        _ if url.starts_with("https://") => Some(443),
        _ => Some(80),
    }
}

/// Whether a URL names this machine (`localhost`, `127.x`, `::1`).
pub fn is_loopback_url(url: &str) -> bool {
    let origin = origin_of(url);
    let host = &origin[origin.find("://").map_or(0, |i| i + 3)..];
    let host = match host.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Where a redirect's `Location` points, from the page that sent it.
fn resolve(from: &str, location: &str) -> String {
    if location.starts_with("http://") || location.starts_with("https://") {
        location.to_string()
    } else if let Some(rest) = location.strip_prefix("//") {
        format!("{}://{rest}", if from.starts_with("https://") { "https" } else { "http" })
    } else if location.starts_with('/') {
        format!("{}{location}", origin_of(from))
    } else {
        let path_end = from.find(['?', '#']).unwrap_or(from.len());
        let dir = &from[..path_end];
        let dir = &dir[..dir.rfind('/').filter(|&i| i >= origin_of(from).len()).map_or(dir.len(), |i| i + 1)];
        if dir.ends_with('/') { format!("{dir}{location}") } else { format!("{dir}/{location}") }
    }
}

/// A header of a raw HTTP answer (case-insensitive name).
fn header_in(answer: &str, name: &str) -> Option<String> {
    let head = &answer[..answer.find("\r\n\r\n").unwrap_or(answer.len())];
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

/// What a GET of a page answered: (status, the answer as text: head, blank line, the start of the
/// body). Redirects are not followed. `https` accepts a self-signed certificate on loopback only
/// (a dev server's own certificate).
pub fn get(url: &str, timeout: Duration) -> std::io::Result<(u16, String)> {
    if url.starts_with("https://") {
        return get_tls(url, timeout);
    }
    let rest = url.strip_prefix("http://").ok_or_else(|| std::io::Error::other("only http and https"))?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    use std::net::ToSocketAddrs;
    let addrs: Vec<_> = host.to_socket_addrs()?.collect();
    let mut last = std::io::Error::other("no address");
    for a in addrs {
        match std::net::TcpStream::connect_timeout(&a, Duration::from_secs(2)) {
            Ok(mut s) => {
                // `timeout` bounds the whole answer, not each read (a server that trickles).
                let until = Instant::now() + timeout;
                write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\nAccept: text/html\r\nConnection: close\r\n\r\n")?;
                let mut buf = vec![];
                let mut chunk = [0u8; 16 * 1024];
                while buf.len() < 512 * 1024 {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(std::io::ErrorKind::TimedOut.into());
                    }
                    s.set_read_timeout(Some(left))?;
                    match s.read(&mut chunk)? {
                        0 => break,
                        n => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&buf).into_owned();
                let status = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
                return Ok((status, text));
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn get_tls(url: &str, timeout: Duration) -> std::io::Result<(u16, String)> {
    let local = is_loopback_url(url);
    let mut client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(2))
        .redirect(reqwest::redirect::Policy::none())
        .tls_danger_accept_invalid_certs(local);
    if local {
        client = client.no_proxy();
    }
    let client = client.build().map_err(std::io::Error::other)?;
    let res = client.get(url).header("accept", "text/html").send().map_err(std::io::Error::other)?;
    let status = res.status().as_u16();
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (k, v) in res.headers() {
        head.push_str(&format!("{}: {}\r\n", k, v.to_str().unwrap_or_default()));
    }
    // What arrived counts even if the body ends badly: plenty of servers close a TLS connection
    // without `close_notify`, which reads as an error after the whole page.
    let mut body = vec![];
    let _ = res.take(512 * 1024).read_to_end(&mut body);
    Ok((status, format!("{head}\r\n{}", String::from_utf8_lossy(&body))))
}

/// Dev overlays that mean the page is an error, not the app.
const OVERLAY_MARKERS: &[&str] =
    &["vite-error-overlay", "__next_error__", "nextjs__container_errors", "astro-dev-overlay-error"];

/// Redirects followed on the app's own origin before judging the page.
const MAX_REDIRECTS: usize = 5;

/// Whether `url` serves the app: HTML, a status below 500, no error overlay. Waits at most
/// `timeout` for its answer (no answer yet: `Ok(false)`). A redirect on the same origin (`/` →
/// `/login`) is followed; one to another origin (a sign-in service) means the app answers.
pub fn ready(url: &str, timeout: Duration) -> Result<bool, String> {
    let until = Instant::now() + timeout;
    let mut at = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        let Ok((status, answer)) = get(&at, left) else { return Ok(false) };
        if (300..400).contains(&status)
            && let Some(location) = header_in(&answer, "location")
        {
            let next = resolve(&at, &location);
            if origin_of(&next) != origin_of(&at) {
                return Ok(true);
            }
            at = next;
            continue;
        }
        return judge(status, &answer);
    }
    // Redirects in a circle: not the app yet.
    Ok(false)
}

/// [`ready`]'s verdict on one answer.
fn judge(status: u16, answer: &str) -> Result<bool, String> {
    if status >= 500 {
        return Err(format!("it answered {status}"));
    }
    if let Some(m) = OVERLAY_MARKERS.iter().find(|m| answer.contains(*m)) {
        return Err(format!("it shows an error page ({m})"));
    }
    let lower = answer.to_ascii_lowercase();
    let html =
        lower.contains("<html") || lower.contains("<!doctype") || lower.contains("<body") || lower.contains("<div");
    if status >= 400 {
        // The app's own not-found page loads its scripts or styles; a bare error page ("Cannot GET /"
        // from an API server, or a dev server before its first build) isn't the app.
        return Ok(html && (lower.contains("<script") || lower.contains("<link")));
    }
    Ok(status > 0 && html)
}

/// Ports the group listens on (Linux: its sockets' inodes in `/proc/net/tcp*`).
pub fn listening_ports(pids: &[i32]) -> Vec<u16> {
    #[cfg(unix)]
    {
        let mut inodes = std::collections::HashSet::new();
        for pid in pids {
            let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
            for fd in fds.flatten() {
                if let Ok(t) = std::fs::read_link(fd.path()) {
                    let t = t.to_string_lossy();
                    if let Some(i) = t.strip_prefix("socket:[").and_then(|r| r.strip_suffix(']')) {
                        inodes.insert(i.to_string());
                    }
                }
            }
        }
        let mut ports = vec![];
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let Ok(text) = std::fs::read_to_string(table) else { continue };
            for line in text.lines().skip(1) {
                let f: Vec<&str> = line.split_whitespace().collect();
                // local_address rem_address st … inode
                if f.len() > 9
                    && f[3] == "0A"
                    && inodes.contains(f[9])
                    && let Some(p) = f[1].rsplit_once(':').and_then(|(_, p)| u16::from_str_radix(p, 16).ok())
                    && !ports.contains(&p)
                {
                    ports.push(p);
                }
            }
        }
        ports
    }
    #[cfg(not(unix))]
    {
        let _ = pids;
        vec![]
    }
}

/// A server that answers: its process group (kill it when done) and its URL.
pub struct Server {
    pub proc: Proc,
    pub url: String,
    pub port: u16,
}

/// Start a server command (`dev`, `preview`) on a free port and wait until it answers (see the
/// module docs). A taken port gets one more try on another. `args(port)` builds the arguments.
#[allow(clippy::too_many_arguments)]
pub fn start_server(
    program: &str,
    args: &dyn Fn(u16) -> Vec<String>,
    dir: &Path,
    env: &[(String, String)],
    ports: Option<(u16, u16)>,
    timeout: Duration,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(Stream, &str),
) -> Result<Server, Failure> {
    let mut tried_port_again = false;
    loop {
        let port = free_port(ports).ok_or(Failure::PortInUse)?;
        let a = args(port);
        let r = wait_ready(Spec { program, args: &a, dir, port: Some(port), env }, port, timeout, cancel, on_line);
        release_port(port);
        match r {
            Err(Failure::PortInUse) if !tried_port_again => tried_port_again = true,
            other => return other,
        }
    }
}

fn wait_ready(
    s: Spec,
    port: u16,
    timeout: Duration,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(Stream, &str),
) -> Result<Server, Failure> {
    let mut p = Proc::spawn(&s)?;
    let start = Instant::now();
    let mut url: Option<String> = None;
    let mut last_try = Instant::now() - Duration::from_secs(1);
    let mut last_scan = Instant::now();
    let mut closed = false;
    // The readiness check in flight: on its own thread, so a dev server that holds the request
    // (compiling its first page) never keeps this loop from seeing a cancel or the timeout.
    let mut check: Option<(String, Receiver<Result<bool, String>>)> = None;
    // Answers in a row from the current address that weren't the app yet.
    let mut misses = 0u32;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::Cancelled);
        }
        if start.elapsed() > timeout {
            return Err(Failure::Timeout(timeout));
        }
        if !closed {
            match p.lines.recv_timeout(Duration::from_millis(100)) {
                Ok((st, l)) => {
                    on_line(st, &l);
                    // The first address it prints, unless a later one is on the port it was given
                    // (`concurrently` printing an API's address before the web app's).
                    if let Some(u) = url_in(&l)
                        && (url.is_none()
                            || (port_of(&u) == Some(port) && url.as_deref().and_then(port_of) != Some(port)))
                    {
                        url = Some(u);
                        misses = 0;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => closed = true,
                Err(RecvTimeoutError::Timeout) => {}
            }
        } else {
            std::thread::sleep(Duration::from_millis(100));
        }
        if p.exited().is_some() && p.members().is_empty() {
            // Everything it printed last (until both pipes close), then why it stopped.
            while let Ok((st, l)) = p.lines.recv_timeout(Duration::from_secs(1)) {
                on_line(st, &l);
            }
            return Err(classify(&p.tail()));
        }
        // No address printed after a while: the sockets the group listens on. A printed address
        // that keeps not serving the app gives way to the port it was given, once that one listens.
        let off_port = url.as_deref().is_some_and(|u| port_of(u) != Some(port)) && misses >= 3;
        if (url.is_none() || off_port)
            && start.elapsed() > Duration::from_secs(2)
            && last_scan.elapsed() > Duration::from_millis(500)
        {
            last_scan = Instant::now();
            let ports = listening_ports(&p.members());
            if url.is_none() {
                let pick = if ports.contains(&port) { Some(port) } else { ports.first().copied() };
                url = pick.map(|n| format!("http://localhost:{n}/"));
            } else if ports.contains(&port) {
                url = Some(format!("http://localhost:{port}/"));
                misses = 0;
            }
        }
        if check.is_none()
            && let Some(u) = &url
            && last_try.elapsed() >= Duration::from_millis(300)
        {
            last_try = Instant::now();
            let (tx, rx) = channel();
            let (u, left) = (u.clone(), timeout.saturating_sub(start.elapsed()));
            check = Some((u.clone(), rx));
            std::thread::spawn(move || {
                let _ = tx.send(ready(&u, left));
            });
        }
        let answer = match &check {
            Some((u, rx)) => match rx.try_recv() {
                Ok(r) => Some((u.clone(), r)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((u.clone(), Ok(false))),
            },
            None => None,
        };
        if let Some((u, r)) = answer {
            check = None;
            last_try = Instant::now();
            match r {
                Ok(true) => {
                    let port = port_of(&u).unwrap_or(port);
                    return Ok(Server { proc: p, url: u, port });
                }
                Ok(false) => {
                    if url.as_deref() == Some(u.as_str()) {
                        misses += 1;
                    }
                }
                // An error page: what its log says (a database it can't reach…), else the page.
                Err(why) => {
                    return Err(match classify(&p.tail()) {
                        c
                        @ (Failure::Service(_) | Failure::Env(_) | Failure::NotInstalled(_) | Failure::Version(_)) => c,
                        _ => Failure::Exited(why),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::RwLock;

    /// `kill_all` stops every group of the process: the tests that start processes share this
    /// lock, and the one that calls `kill_all` takes it alone.
    static PROCS: RwLock<()> = RwLock::new(());
    fn shared() -> std::sync::RwLockReadGuard<'static, ()> {
        PROCS.read().unwrap_or_else(|e| e.into_inner())
    }

    /// A fake project folder with a `server.sh` (no network beyond loopback, no installs).
    fn fake(name: &str, script: &str) -> tempfile::TempDir {
        let dir = tempfile::Builder::new().prefix(name).tempdir().unwrap();
        std::fs::write(dir.path().join("server.sh"), script).unwrap();
        dir
    }

    /// A tiny HTTP server in Python (always on this machine) that prints its URL like a dev server.
    const PY_SERVER: &str = r#"
import http.server, os, sys
port = int(os.environ.get("PORT", sys.argv[1] if len(sys.argv) > 1 else "0"))
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.send_header("content-type", "text/html"); self.end_headers()
        self.wfile.write(b"<!doctype html><html><body><h1>hi</h1></body></html>")
    def log_message(self, *a): pass
s = http.server.HTTPServer(("127.0.0.1", port), H)
msg = os.environ.get("MSG", "  Local:   http://localhost:%d/")
print(msg % s.server_port if "%d" in msg else msg, flush=True)
s.serve_forever()
"#;

    /// Each test its own ports (tests run in parallel; this package may use 7455–7469).
    fn start(dir: &Path, script: &str, ports: (u16, u16)) -> Result<Server, Failure> {
        let cancel = AtomicBool::new(false);
        let script = script.to_string();
        start_server(
            "sh",
            &move |_| vec!["-c".into(), script.clone()],
            dir,
            &[],
            Some(ports),
            Duration::from_secs(60),
            &cancel,
            &mut |_, _| {},
        )
    }

    #[test]
    fn a_server_that_prints_its_url_is_ready_and_its_group_dies_with_it() {
        let _g = shared();
        let folder = fake("url", PY_SERVER);
        let dir = folder.path();
        std::fs::write(dir.join("s.py"), PY_SERVER).unwrap();
        // Through a shell, like `npm run dev` → node: the server is a grandchild.
        let mut s = start(dir, "python3 s.py & wait", (7455, 7457)).expect("ready");
        assert!(s.url.starts_with("http://localhost:7"), "{}", s.url);
        let (pgid, marker) = (s.proc.pgid, s.proc.marker.clone());
        assert!(!members(pgid, &marker).is_empty());
        s.proc.kill();
        assert!(members(pgid, &marker).is_empty(), "the whole group is gone, grandchildren included");
    }

    #[test]
    fn a_daemonised_child_dies_with_the_run() {
        let _g = shared();
        let folder = fake("daemon", "");
        let dir = folder.path();
        // Start one child in its own session. An intermediate shell may fork an extra process on some systems.
        let mut p = Proc::spawn(&Spec {
            program: "sh",
            args: &["-c".into(), "setsid sleep 300 & wait".into()],
            dir,
            port: None,
            env: &[],
        })
        .unwrap();
        let escaped = || {
            members(p.pgid, &p.marker)
                .into_iter()
                .filter(|pid| {
                    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
                    let pgrp =
                        stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(2)?.parse::<i32>().ok());
                    pgrp != Some(p.pgid)
                })
                .collect::<Vec<_>>()
        };
        let until = Instant::now() + Duration::from_secs(60);
        while escaped().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let outside = escaped();
        assert_eq!(outside.len(), 1, "one process left the group");
        p.kill();
        let gone =
            |pid: &i32| std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |s| s.contains(") Z "));
        assert!(outside.iter().all(gone), "the daemonised child was stopped too");
    }

    #[test]
    fn commands_get_the_persons_env_without_vangoghs() {
        use std::os::unix::ffi::OsStringExt;
        let kept = [
            ("PATH", "/usr/bin"),
            ("HOME", "/h"),
            ("NVM_DIR", "/n"),
            ("HTTPS_PROXY", "p"),
            // The project's own and the person's toolchain, though their names look like vanGogh's.
            ("DB_ADAPTER", "postgres"),
            ("STORAGE_ADAPTER", "s3"),
            ("CARGO_HOME", "/h/.cargo"),
            ("RUSTUP_HOME", "/h/.rustup"),
            ("CARGO_TARGET_DIR", "/h/target"),
            ("RUST_LOG", "debug"),
            ("CIRCLE_TOKEN", "x"),
        ];
        let dropped = [
            ("VANGOGH_SECRET", "s"),
            ("VANGOGH_ADAPTER_KEY", "k"),
            ("ANTHROPIC_API_KEY", "k"),
            ("CLAUDE_ADAPTER_API_KEY", "k"),
            ("CLAUDECODE", "1"),
            ("CODEX_API_KEY", "x"),
            ("OPENAI_API_KEY", "x"),
            ("CI", "1"),
            ("CARGO", "/h/.cargo/bin/cargo"),
            ("CARGO_PKG_NAME", "vangogh-server"),
            ("CARGO_MANIFEST_DIR", "/src/vangogh"),
            ("CARGO_BIN_EXE_vangogh-lens", "/t/vangogh-lens"),
            ("CARGO_CRATE_NAME", "vangogh_server"),
        ];
        let os = |(k, v): &(&str, &str)| (OsString::from(k), OsString::from(v));
        let env = child_env(kept.iter().chain(dropped.iter()).map(os));
        let names: Vec<&str> = env.iter().map(|(k, _)| k.to_str().unwrap()).collect();
        assert_eq!(names, kept.map(|(k, _)| k));
        // A value (or a name) that isn't UTF-8 passes through untouched.
        let raw = OsString::from_vec(vec![b'/', 0xff, b'x']);
        let env = child_env(
            [(OsString::from("WEIRD"), raw.clone()), (OsString::from_vec(vec![0xfe]), raw.clone())].into_iter(),
        );
        assert_eq!(env.len(), 2);
        assert_eq!(env[0].1, raw);
        // A real command: none of the server's own variables (cargo sets CARGO_* for this test).
        let _g = shared();
        let folder = fake("env", "");
        let dir = folder.path();
        let cancel = AtomicBool::new(false);
        let mut seen = vec![];
        run_to_end(
            &Spec { program: "env", args: &[], dir, port: Some(7469), env: &[("FROM_PLAN".into(), "1".into())] },
            Duration::from_secs(10),
            &cancel,
            &mut |_, l| seen.push(l.to_string()),
        )
        .unwrap();
        assert!(std::env::var("CARGO_MANIFEST_DIR").is_ok() && std::env::var("CARGO_PKG_NAME").is_ok());
        assert!(!seen.iter().any(|l| l.starts_with("CARGO_MANIFEST_DIR=") || l.starts_with("CARGO_PKG_")), "{seen:?}");
        for want in ["BROWSER=none", "NO_COLOR=1", "PORT=7469", "FROM_PLAN=1"] {
            assert!(seen.iter().any(|l| l == want), "{want} in {seen:?}");
        }
        assert!(
            seen.iter().any(|l| l.starts_with("PATH=")) && seen.iter().any(|l| l.starts_with("VANGOGH_LENS_PROC="))
        );
    }

    #[test]
    fn a_hard_coded_port_is_found_from_what_it_prints_or_its_socket() {
        let _g = shared();
        let folder = fake("hard", "");
        let dir = folder.path();
        std::fs::write(dir.join("s.py"), PY_SERVER).unwrap();
        // Ignores PORT and prints a different address format.
        let s = start(dir, "PORT=7468 MSG='ready on http://127.0.0.1:%d' python3 s.py", (7466, 7466)).expect("ready");
        assert_eq!(s.url, "http://127.0.0.1:7468/");
        drop(s);
        // Prints nothing at all: found by its listening socket.
        let s = start(dir, "PORT=7467 MSG='started' python3 s.py", (7466, 7466)).expect("ready");
        assert_eq!((s.port, s.url.as_str()), (7467, "http://localhost:7467/"));
    }

    #[test]
    fn failures_are_classified() {
        let _g = shared();
        let folder = fake("fail", "");
        let dir = folder.path();
        let cases: Vec<(&str, Failure)> = vec![
            (
                "echo \"Error: Cannot find module 'vite'\" >&2; exit 1",
                Failure::NotInstalled("Error: Cannot find module 'vite'".into()),
            ),
            (
                "echo '❌ Invalid environment variables:'; echo '  DATABASE_URL: Required'; exit 1",
                Failure::Env(vec!["DATABASE_URL".into()]),
            ),
            ("echo 'Error: connect ECONNREFUSED 127.0.0.1:5432' >&2; exit 1", Failure::Service("Postgres")),
            (
                "echo 'error: Unsupported engine: wanted {\"node\":\">=24\"}' >&2; exit 1",
                Failure::Version("error: Unsupported engine: wanted {\"node\":\">=24\"}".into()),
            ),
            (
                "echo 'build step'; echo 'TypeError: x is not a function' >&2; exit 3",
                Failure::Exited("TypeError: x is not a function".into()),
            ),
        ];
        for (script, want) in cases {
            let got = start(dir, script, (7458, 7460)).err().unwrap();
            assert_eq!(got, want, "{script}");
        }
        assert_eq!(
            Failure::Env(vec!["DATABASE_URL".into()]).line("dev server"),
            "The dev server didn't start: `DATABASE_URL` isn't set"
        );
    }

    #[test]
    fn a_taken_port_is_tried_once_more_and_a_hang_times_out() {
        let _g = shared();
        let folder = fake("busy", "");
        let dir = folder.path();
        // Says its port is taken the first time only.
        let script = format!(
            "if [ -e {0}/once ]; then python3 {0}/s.py; else touch {0}/once; echo 'Error: listen EADDRINUSE: address already in use' >&2; exit 1; fi",
            dir.display()
        );
        std::fs::write(dir.join("s.py"), PY_SERVER).unwrap();
        assert!(start(dir, &script, (7461, 7463)).is_ok());
        let cancel = AtomicBool::new(false);
        let t = Instant::now();
        let r = start_server(
            "sh",
            &|_| vec!["-c".into(), "sleep 30".into()],
            dir,
            &[],
            Some((7464, 7465)),
            Duration::from_secs(1),
            &cancel,
            &mut |_, _| {},
        );
        assert_eq!(r.err(), Some(Failure::Timeout(Duration::from_secs(1))));
        assert!(t.elapsed() < Duration::from_secs(20), "the hung server was stopped, not waited for");
    }

    /// A dev server that accepts the request and holds it (Next compiling its first page).
    const HOLDING_SERVER: &str = r#"
import os, socket, time
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", int(os.environ["PORT"]))); s.listen(8)
print("  Local:   http://localhost:%d/" % s.getsockname()[1], flush=True)
held = []
while True:
    c, _ = s.accept(); held.append(c)
"#;

    #[test]
    fn readiness_checks_honour_cancel_and_the_timeout_while_a_server_holds_the_request() {
        let _g = shared();
        let folder = fake("hold", "");
        let dir = folder.path();
        std::fs::write(dir.join("hold.py"), HOLDING_SERVER).unwrap();
        let start = |cancel: &AtomicBool, timeout: Duration, ports| {
            start_server("python3", &|_| vec!["hold.py".into()], dir, &[], Some(ports), timeout, cancel, &mut |_, _| {})
        };
        // Cancel while the request is held: stopped soon, not when the minute is over.
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            c.store(true, Ordering::Relaxed);
            Instant::now()
        });
        let r = start(&cancel, Duration::from_secs(60), (7450, 7451));
        let cancelled_at = canceller.join().unwrap();
        assert_eq!(r.err(), Some(Failure::Cancelled));
        assert!(
            cancelled_at.elapsed() < Duration::from_secs(20),
            "stopped {:?} after the cancel",
            cancelled_at.elapsed()
        );
        // The dev timeout holds too (the request is never answered).
        let r = start(&AtomicBool::new(false), Duration::from_secs(2), (7452, 7453));
        assert_eq!(r.err(), Some(Failure::Timeout(Duration::from_secs(2))));
    }

    #[test]
    fn run_to_end_reports_success_failure_and_a_missing_program() {
        let _g = shared();
        let folder = fake("end", "");
        let dir = folder.path();
        let cancel = AtomicBool::new(false);
        let mut seen = vec![];
        let ok = run_to_end(
            &Spec {
                program: "sh",
                args: &["-c".into(), "echo built; echo $NO_COLOR$BROWSER$CI".into()],
                dir,
                port: None,
                env: &[],
            },
            Duration::from_secs(10),
            &cancel,
            &mut |_, l| seen.push(l.to_string()),
        );
        assert_eq!(ok, Ok(()));
        assert_eq!(seen, ["built", "1none"]);
        let bad = run_to_end(
            &Spec {
                program: "sh",
                args: &["-c".into(), "echo 'sh: 1: astro: not found' >&2; exit 127".into()],
                dir,
                port: None,
                env: &[],
            },
            Duration::from_secs(10),
            &cancel,
            &mut |_, _| {},
        );
        assert_eq!(bad, Err(Failure::NotInstalled("sh: 1: astro: not found".into())));
        let missing = run_to_end(
            &Spec { program: "no-such-pm-xyz", args: &[], dir, port: None, env: &[] },
            Duration::from_secs(1),
            &cancel,
            &mut |_, _| {},
        );
        assert_eq!(missing, Err(Failure::Missing("no-such-pm-xyz".into())));
    }

    #[test]
    fn kill_all_stops_every_group() {
        let _g = PROCS.write().unwrap_or_else(|e| e.into_inner());
        let folder = fake("all", "");
        let dir = folder.path();
        let p = Proc::spawn(&Spec {
            program: "sh",
            args: &["-c".into(), "sleep 30 & sleep 30".into()],
            dir,
            port: None,
            env: &[],
        })
        .unwrap();
        let (pgid, marker) = (p.pgid, p.marker.clone());
        std::mem::forget(p); // as if the run's thread were gone
        assert!(!members(pgid, &marker).is_empty());
        kill_all();
        assert!(members(pgid, &marker).is_empty());
    }

    /// A loopback server that answers each path with a canned response (status line, headers, body).
    fn canned(routes: &'static [(&'static str, &'static str)]) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                // The whole head (a client may send it in pieces).
                let (mut req, mut chunk) = (vec![], [0u8; 1024]);
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&chunk[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req).lines().next().unwrap_or_default().to_string();
                let path = line.split(' ').nth(1).unwrap_or("/");
                let answer = routes.iter().find(|(p, _)| *p == path).map_or("HTTP/1.1 404 Not Found\r\n\r\n", |r| r.1);
                let _ = s.write_all(answer.as_bytes());
            }
        });
        base
    }

    #[test]
    fn readiness_follows_redirects_on_the_apps_origin() {
        let html = "<!doctype html><html><body><div id=root></div><script src=/a.js></script></body></html>";
        let page = Box::leak(format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\n\r\n{html}").into_boxed_str());
        let routes: &'static [(&str, &str)] = Box::leak(Box::new([
            (
                "/",
                "HTTP/1.1 302 Found\r\nLocation: /login\r\ncontent-type: text/plain\r\n\r\nFound. Redirecting to /login",
            ),
            ("/login", page),
            ("/loop", "HTTP/1.1 307 Temporary Redirect\r\nLocation: /loop\r\n\r\n"),
            ("/away", "HTTP/1.1 302 Found\r\nLocation: https://accounts.example.com/signin\r\n\r\n"),
        ]));
        let base = canned(routes);
        let t = Duration::from_secs(5);
        assert_eq!(ready(&format!("{base}/"), t), Ok(true), "/ → /login: the app answers");
        assert_eq!(ready(&format!("{base}/loop"), t), Ok(false), "a redirect circle isn't the app yet");
        assert_eq!(ready(&format!("{base}/away"), t), Ok(true), "a sign-in elsewhere: the app answers");
    }

    #[test]
    fn a_bare_not_found_page_is_not_the_app() {
        let express = "HTTP/1.1 404 Not Found\r\ncontent-type: text/html\r\n\r\n<!DOCTYPE html><html><head><title>Error</title></head><body><pre>Cannot GET /</pre></body></html>";
        let app_404 = "HTTP/1.1 404 Not Found\r\ncontent-type: text/html\r\n\r\n<!DOCTYPE html><html><head><link rel=stylesheet href=/s.css></head><body><div id=__next></div><script src=/_next/main.js></script></body></html>";
        assert_eq!(judge(404, express), Ok(false));
        assert_eq!(judge(404, app_404), Ok(true), "the app's own not-found page (a base path it didn't print)");
        assert_eq!(judge(200, "HTTP/1.1 200 OK\r\n\r\n<!doctype html><p>hi"), Ok(true));
        assert!(judge(500, "HTTP/1.1 500\r\n\r\n").is_err());
    }

    #[test]
    fn redirect_targets_and_ports_are_read_from_urls() {
        assert_eq!(resolve("http://localhost:3000/", "/login"), "http://localhost:3000/login");
        assert_eq!(resolve("http://localhost:3000/a/b", "c"), "http://localhost:3000/a/c");
        assert_eq!(resolve("http://localhost:3000", "c"), "http://localhost:3000/c");
        assert_eq!(resolve("https://localhost:3000/", "//cdn.test/x"), "https://cdn.test/x");
        assert_eq!(resolve("http://localhost:3000/", "https://x.test/y"), "https://x.test/y");
        assert_eq!(port_of("http://localhost:3000/a"), Some(3000));
        assert_eq!(port_of("http://[::1]:8080/"), Some(8080));
        assert_eq!(port_of("https://example.com/"), Some(443));
        assert_eq!(port_of("http://[::1]/"), Some(80));
        assert!(is_loopback_url("https://localhost:5173/") && is_loopback_url("https://[::1]:1/"));
        assert!(is_loopback_url("http://127.0.0.1:1") && !is_loopback_url("https://example.com/"));
    }

    #[test]
    fn the_given_port_wins_over_another_address_printed_first() {
        let _g = shared();
        let folder = fake("api-web", PY_SERVER);
        let dir = folder.path();
        std::fs::write(dir.join("s.py"), PY_SERVER).unwrap();
        // `concurrently`: an API prints its address first (nothing answers there), then the web app
        // serves the port it was given, printing nothing useful.
        let script = "echo '[api] listening on http://localhost:1/' && MSG='[web] started' exec python3 s.py";
        let s = start(dir, script, (7454, 7454)).expect("ready on the given port");
        assert_eq!((s.port, s.url.as_str()), (7454, "http://localhost:7454/"));
    }

    /// A self-signed certificate for `localhost` and 127.0.0.1 (valid until 2126), as a dev
    /// server's own (Vite's basicSsl, `next --experimental-https`) would be.
    const TEST_CERT: &str = "-----BEGIN CERTIFICATE-----\nMIIBejCCASCgAwIBAgIUDv5Z+syBSm/cS1jfksSiQCuF6howCgYIKoZIzj0EAwIw\nFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIxNDIxMjExN1oYDzIxMjYxMTIw\nMjEyMTE3WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjO\nPQMBBwNCAATgA0Z2/VcpDy6PCmn6QSFN+g3TMi8fK02rDfOWEG7EkYFLEDhw0wdB\na9SZ6s56xGaRm67TOirgPkSO8c7BO2Jzo04wTDAdBgNVHQ4EFgQUOXKbN25IZotj\nGRyFYIPz/OxfWq8wDwYDVR0TAQH/BAUwAwEB/zAaBgNVHREEEzARgglsb2NhbGhv\nc3SHBH8AAAEwCgYIKoZIzj0EAwIDSAAwRQIhAPx7z49s227IBdIUYVl7IMwP5oIq\nl9G29VTvrYy19FlvAiBYwxFbQHcAjxLIgX3WF8N/1A09xu79rhAoTReb4JqTpA==\n-----END CERTIFICATE-----\n";
    const TEST_KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgJPVISP20a6UgYhJu\n/h7pgrKn2NhrgWKQaTMg7Yt7Z8+hRANCAATgA0Z2/VcpDy6PCmn6QSFN+g3TMi8f\nK02rDfOWEG7EkYFLEDhw0wdBa9SZ6s56xGaRm67TOirgPkSO8c7BO2Jz\n-----END PRIVATE KEY-----\n";

    #[test]
    fn an_https_dev_server_with_its_own_certificate_is_ready() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("c.pem"), TEST_CERT).unwrap();
        std::fs::write(dir.path().join("k.pem"), TEST_KEY).unwrap();
        // Python's server closes without TLS close_notify, like many dev servers.
        let script = r#"
import http.server, ssl, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.send_header("content-type", "text/html"); self.end_headers()
        self.wfile.write(b"<!doctype html><html><body>secure</body></html>")
    def log_message(self, *a): pass
s = http.server.HTTPServer(("127.0.0.1", 0), H)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain("c.pem", "k.pem")
s.socket = c.wrap_socket(s.socket, server_side=True)
print("  Local:   https://localhost:%d/" % s.server_port, flush=True)
s.serve_forever()
"#;
        std::fs::write(dir.path().join("s.py"), script).unwrap();
        let _g = shared();
        let s = start(dir.path(), "exec python3 s.py", (7449, 7449)).expect("an https dev server is ready");
        assert!(s.url.starts_with("https://localhost:"), "{}", s.url);
        assert_eq!(ready(&s.url, Duration::from_secs(5)), Ok(true));
        // Off this machine a certificate is still checked: the same server by another name fails.
        assert!(is_loopback_url(&s.url) && !is_loopback_url("https://example.com/"));
    }

    #[test]
    fn urls_are_read_from_dev_server_banners() {
        assert_eq!(url_in("  ➜  Local:   http://localhost:5173/"), Some("http://localhost:5173/".into()));
        assert_eq!(url_in("┃ Local    http://localhost:4321/"), Some("http://localhost:4321/".into()));
        assert_eq!(url_in("- Local:        http://0.0.0.0:3000"), Some("http://localhost:3000/".into()));
        assert_eq!(url_in("Server at http://[::]:8080/base/ ok"), Some("http://localhost:8080/base/".into()));
        assert_eq!(url_in("see https://vite.dev and http://example.com:80"), None);
        assert_eq!(url_in("  ➜  Local:   https://localhost:5173/"), Some("https://localhost:5173/".into()));
        assert_eq!(url_in("https://example.com then http://127.0.0.1:3000"), Some("http://127.0.0.1:3000/".into()));
        assert_eq!(
            strip_ansi("\u{1b}[32mhttp://localhost:\u{1b}[1m5173\u{1b}[22m/\u{1b}[39m"),
            "http://localhost:5173/"
        );
    }
}
