//! Start a capture and supervise the project's build, dev server and browser driver.
use super::*;

pub(super) async fn start(
    app: &AppState,
    project_id: &str,
    file_id: &str,
    source: LensSource,
    plan: OpenPlan,
    dir: Option<PathBuf>,
) -> ApiResult<LensRun> {
    let id = ulid::Ulid::generate().to_string();
    let run = LensRun {
        id: id.clone(),
        project_id: project_id.into(),
        file_id: file_id.into(),
        source: source.clone(),
        status: LensStatus::Probing,
        line: plan.summary.clone(),
        details: vec![],
        rung: None,
        screens: LensScreens { done: 0, total: None },
        routes: vec![],
        started_at: now(),
        finished_at: None,
    };
    let (url_tx, url_rx) = std::sync::mpsc::channel();
    let handle = Arc::new(Handle {
        run: Mutex::new(run.clone()),
        cancel: Arc::new(AtomicBool::new(false)),
        url: Mutex::new(Some(url_tx)),
    });
    let doc = app.hub.open(file_id).await?;
    let _registration = app.hub.lifecycle.read().await;
    if doc.is_closed() || doc.is_stale() || doc.project_id != project_id {
        return Err(ApiError::not_found("The file was moved before Lens could start."));
    }
    let config = app.lens.config();
    let work = config.cache.join(&id);
    sweep_stale(&config.cache);
    let (tx, rx) = mpsc::unbounded_channel();
    let worker = Worker {
        fail: plan.note.clone(),
        plan,
        root: dir,
        source,
        config,
        work: work.clone(),
        cancel: handle.cancel.clone(),
        tx,
        urls: url_rx,
        installed: None,
        servers: vec![],
    };
    std::thread::Builder::new()
        .name(format!("lens-{id}"))
        .spawn(move || worker.run())
        .map_err(|e| ApiError::internal(e.to_string()))?;
    app.lens.add_run(id, handle.clone());
    let app2 = app.clone();
    tokio::spawn(async move {
        super::progress::apply_events(app2, doc, handle, rx).await;
        let _ = tokio::fs::remove_dir_all(&work).await;
    });
    Ok(run)
}

/// The thread that climbs the ladder for one run.
struct Worker {
    plan: OpenPlan,
    /// The codebase's folder (the `.html` file's folder for one page).
    root: Option<PathBuf>,
    source: LensSource,
    config: LensConfig,
    /// `<cache>/<runId>`: captures, builds.
    work: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<Ev>,
    urls: std::sync::mpsc::Receiver<String>,
    /// How the install went, once it ran (a failed one isn't run again by a later rung).
    installed: Option<Result<(), String>>,
    /// Servers the run started (killed when it ends).
    servers: Vec<run::Proc>,
    /// Why the last rung didn't give screens.
    fail: Option<String>,
}

/// How a rung went.
enum Outcome {
    /// Screens came back (how many, and a note for the done line).
    Screens(u32, String),
    /// Nothing; the line says why.
    Failed(String),
    Cancelled,
}

/// What the driver captures.
enum Target {
    Url(String),
    /// Serve a folder (`project`: the codebase, for file routes); `page`: only this file.
    Dir {
        dir: PathBuf,
        page: Option<String>,
    },
}

impl Worker {
    fn send(&self, ev: Ev) {
        let _ = self.tx.send(ev);
    }

    fn status(&self, status: LensStatus, line: impl Into<String>, rung: Option<Rung>) {
        self.send(Ev::Status(status, line.into(), rung.map(Into::into)));
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn run(mut self) {
        let before = self.root.as_deref().map(tracked_changes);
        let end = self.ladder();
        for mut s in self.servers.drain(..) {
            s.kill();
        }
        // Its tools may rewrite tracked files (`next dev` and tsconfig.json): said, never undone.
        if let (Some(root), Some(before)) = (self.root.as_deref(), before) {
            let after = tracked_changes(root);
            let changed: Vec<&str> =
                after.iter().filter(|(f, h)| before.get(*f) != Some(h)).map(|(f, _)| f.as_str()).collect();
            if !changed.is_empty() {
                self.send(Ev::Detail(format!(
                    "Tracked files changed while it ran (by its own tools; left as they are): {}",
                    changed.join(", ")
                )));
            }
        }
        self.send(end);
    }

    fn ladder(&mut self) -> Ev {
        let rungs = self.plan.rungs.clone();
        for (i, rung) in rungs.iter().enumerate() {
            if self.cancelled() {
                return Ev::End(LensStatus::Cancelled, String::new());
            }
            let outcome = match rung {
                Rung::Url => {
                    let LensSource::Url { url } = &self.source else { continue };
                    let url = url.clone();
                    self.status(LensStatus::Capturing, format!("Capturing {url}"), Some(*rung));
                    self.send(Ev::AppReady);
                    self.capture(Target::Url(url))
                }
                Rung::Static => {
                    let root = self.root.clone().expect("a folder");
                    let page = match &self.plan.input {
                        Input::HtmlFile(f) => Some(f.clone()),
                        _ => None,
                    };
                    self.status(LensStatus::Capturing, "Serving the HTML files", Some(*rung));
                    self.send(Ev::AppReady);
                    self.capture(Target::Dir { dir: root.join(self.plan.static_dir.clone().unwrap_or_default()), page })
                }
                Rung::Built => {
                    let b = self.plan.built.clone().expect("a built folder");
                    let line = if b.fresh {
                        format!("Showing the built site in `{}/`", b.dir)
                    } else {
                        format!("Showing the build in `{}/` from {} (older than the code)", b.dir, probe::age(b.age_ms))
                    };
                    self.status(LensStatus::Capturing, line, Some(*rung));
                    self.send(Ev::AppReady);
                    let dir = self.root.clone().expect("a folder").join(&b.dir);
                    match self.capture(Target::Dir { dir, page: None }) {
                        Outcome::Screens(n, _) if !b.fresh => {
                            Outcome::Screens(n, format!("From the build of {}.", probe::age(b.age_ms)))
                        }
                        o => o,
                    }
                }
                Rung::Dev => self.dev(),
                Rung::Build => self.build(),
                Rung::Ask => return self.ask(),
            };
            match outcome {
                Outcome::Screens(_, note) => return Ev::End(LensStatus::Done, note),
                Outcome::Cancelled => return Ev::End(LensStatus::Cancelled, String::new()),
                Outcome::Failed(why) => {
                    let next = match rungs.get(i + 1) {
                        Some(Rung::Build) => "Trying a production build.",
                        Some(Rung::Built) => "Showing the older build instead.",
                        Some(Rung::Dev) => "Starting the dev server.",
                        _ => "",
                    };
                    self.status(LensStatus::Starting, format!("{why}. {next}").trim().to_string(), None);
                    self.fail = Some(why);
                }
            }
        }
        Ev::End(
            LensStatus::Failed,
            self.fail.clone().map(|f| format!("{f}.")).unwrap_or_else(|| "Nothing to open here.".into()),
        )
    }

    /// Wait for an address (`POST …/url`), then capture it; again while captures fail.
    fn ask(&mut self) -> Ev {
        let ask = "Paste the address where it runs, or open its built folder.";
        let mut line = match &self.fail {
            Some(f) => format!("{f}. {ask}"),
            None if !self.plan.candidates.is_empty() => format!(
                "Couldn't tell which app to run ({}). {ask}",
                self.plan.candidates.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ")
            ),
            None => format!("Couldn't run it here. {ask}"),
        };
        loop {
            self.status(LensStatus::NeedsUrl, line.clone(), Some(Rung::Ask));
            let url = loop {
                if self.cancelled() {
                    return Ev::End(LensStatus::Cancelled, String::new());
                }
                match self.urls.recv_timeout(Duration::from_millis(100)) {
                    Ok(u) => break u,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return Ev::End(LensStatus::Cancelled, String::new()),
                }
            };
            self.status(LensStatus::Capturing, format!("Capturing {url}"), Some(Rung::Url));
            self.send(Ev::AppReady);
            match self.capture(Target::Url(url.clone())) {
                Outcome::Screens(_, note) => return Ev::End(LensStatus::Done, note),
                Outcome::Cancelled => return Ev::End(LensStatus::Cancelled, String::new()),
                Outcome::Failed(why) => line = format!("{why}. {ask}"),
            }
        }
    }

    fn on_line(tx: &mpsc::UnboundedSender<Ev>) -> impl FnMut(Stream, &str) + '_ {
        move |_, l: &str| {
            if !l.trim().is_empty() {
                let _ = tx.send(Ev::Detail(l.to_string()));
            }
        }
    }

    fn install(&mut self) -> Result<(), Outcome> {
        let Some(cmd) = self.plan.install.clone() else { return Ok(()) };
        match &self.installed {
            Some(Ok(())) => return Ok(()),
            Some(Err(why)) => return Err(Outcome::Failed(why.clone())),
            None => {}
        }
        let shown = cmd.display();
        self.status(LensStatus::Starting, format!("Installing packages: `{shown}`"), None);
        self.send(Ev::Detail(format!("$ {shown}")));
        let root = self.root.clone().expect("a folder");
        let r = run::run_to_end(
            &run::Spec { program: &cmd.program, args: &cmd.args, dir: &root, port: None, env: &[] },
            Duration::from_secs(15 * 60),
            &self.cancel,
            &mut Self::on_line(&self.tx),
        );
        match r {
            Ok(()) => {
                self.installed = Some(Ok(()));
                Ok(())
            }
            Err(Failure::Cancelled) => Err(Outcome::Cancelled),
            Err(f) => {
                let why = f.line("install");
                self.installed = Some(Err(why.clone()));
                Err(Outcome::Failed(why))
            }
        }
    }

    fn dev(&mut self) -> Outcome {
        if let Err(o) = self.install() {
            return o;
        }
        let cmd = self.plan.dev.clone().expect("a dev script");
        let root = self.root.clone().expect("a folder");
        let fw = self.plan.framework.map(|f| format!("{} ", f.label())).unwrap_or_default();
        self.status(LensStatus::Starting, format!("Starting the {fw}dev server: `{}`", cmd.display()), Some(Rung::Dev));
        let mut env: Vec<(String, String)> = vec![];
        let mut tried_env = false;
        loop {
            let work = self.work.clone();
            let c = cmd.clone();
            let args = move |port: u16| c.args_for(port, &work);
            self.send(Ev::Detail(format!("$ {}", cmd.display())));
            let r = run::start_server(
                &cmd.program,
                &args,
                &root,
                &env,
                self.config.ports,
                self.config.dev_timeout,
                &self.cancel,
                &mut Self::on_line(&self.tx),
            );
            match r {
                Ok(server) => {
                    let url = server.url.clone();
                    self.servers.push(server.proc);
                    self.send(Ev::AppReady);
                    self.status(
                        LensStatus::Capturing,
                        format!("The dev server answers at {url}. Capturing `/` first"),
                        Some(Rung::Dev),
                    );
                    return match self.capture(Target::Url(url)) {
                        // The server stopped while being captured: what it said, not "no screens".
                        Outcome::Failed(why) => match self.servers.last_mut() {
                            Some(p) if p.members().is_empty() => match run::classify(&p.tail()) {
                                Failure::Exited(l) if l.is_empty() => Outcome::Failed(why),
                                f => Outcome::Failed(f.line("dev server")),
                            },
                            _ => Outcome::Failed(why),
                        },
                        o => o,
                    };
                }
                Err(Failure::Cancelled) => return Outcome::Cancelled,
                // Missing variables: once more with the example values, in memory only (§1.3).
                Err(Failure::Env(vars)) if !tried_env && !self.plan.env_example.is_empty() => {
                    tried_env = true;
                    env = self.plan.env_example.clone();
                    env.push(("SKIP_ENV_VALIDATION".into(), "1".into()));
                    let named = Failure::Env(vars).line("dev server");
                    self.status(
                        LensStatus::Starting,
                        format!("{named}. Trying the example values from `.env.example`"),
                        Some(Rung::Dev),
                    );
                }
                Err(f) => return Outcome::Failed(f.line("dev server")),
            }
        }
    }

    fn build(&mut self) -> Outcome {
        if let Err(o) = self.install() {
            return o;
        }
        let cmd = self.plan.build.clone().expect("a build script");
        let root = self.root.clone().expect("a folder");
        let out = self.work.join("build");
        let shown = cmd.display();
        self.status(LensStatus::Starting, format!("Building it: `{shown}`"), Some(Rung::Build));
        self.send(Ev::Detail(format!("$ {shown}")));
        let args = cmd.args_for(0, &out);
        let r = run::run_to_end(
            &run::Spec { program: &cmd.program, args: &args, dir: &root, port: None, env: &[] },
            Duration::from_secs(10 * 60),
            &self.cancel,
            &mut Self::on_line(&self.tx),
        );
        match r {
            Ok(()) if out.join("index.html").exists() || dir_has_html(&out) => {
                self.status(LensStatus::Capturing, "Built. Capturing `/` first", Some(Rung::Build));
                self.send(Ev::AppReady);
                self.capture(Target::Dir { dir: out, page: None })
            }
            Ok(()) => Outcome::Failed("The build finished but wrote no pages".into()),
            Err(Failure::Cancelled) => Outcome::Cancelled,
            Err(f) => Outcome::Failed(f.line("build")),
        }
    }

    /// Run the capture driver on a target; convert and send each screen as it arrives.
    fn capture(&mut self, target: Target) -> Outcome {
        let cap = self.work.join(format!("capture-{}", ulid::Ulid::generate()));
        if let Err(e) = std::fs::create_dir_all(&cap) {
            return Outcome::Failed(format!("Couldn't make a capture folder ({e})"));
        }
        let mut conv = Converter::new(&cap, true);
        conv.set_origin(origin_of(&self.source));
        self.send(Ev::CaptureDir(cap.clone()));
        let widths = self.config.widths.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(",");
        let mut args: Vec<String> = vec![
            self.config.driver.to_string_lossy().into_owned(),
            "capture".into(),
            "--stream".into(),
            "--out".into(),
            cap.to_string_lossy().into_owned(),
            "--widths".into(),
            widths,
            "--workers".into(),
            self.config.workers.to_string(),
        ];
        let base = match &target {
            Target::Url(u) => {
                args.extend(["--url".into(), u.clone()]);
                if let Some(root) = &self.root {
                    args.extend(["--project".into(), root.to_string_lossy().into_owned()]);
                }
                u.clone()
            }
            Target::Dir { dir, page } => {
                args.extend(["--dir".into(), dir.to_string_lossy().into_owned()]);
                match page {
                    Some(p) => args.extend(["--routes".into(), format!("/{p}")]),
                    // File routes come from the codebase (a built folder has none of its own).
                    None => {
                        let project = self.root.clone().unwrap_or_else(|| dir.clone());
                        args.extend(["--project".into(), project.to_string_lossy().into_owned()])
                    }
                }
                dir.to_string_lossy().into_owned()
            }
        };
        let here = self.work.clone();
        let mut p =
            match run::Proc::spawn(&run::Spec { program: "node", args: &args, dir: &here, port: None, env: &[] }) {
                Ok(p) => p,
                Err(Failure::Missing(_)) => {
                    return Outcome::Failed("Node.js isn't installed, and Lens needs it to capture".into());
                }
                Err(f) => return Outcome::Failed(f.line("capture")),
            };
        let mut screens = 0u32;
        let mut routes_total = 0usize;
        loop {
            if self.cancelled() {
                p.kill();
                return Outcome::Cancelled;
            }
            let (stream, line) = match p.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(x) => x,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if stream == Stream::Err {
                if !line.trim().is_empty() {
                    self.send(Ev::Detail(line));
                }
                continue;
            }
            let Ok(e) = serde_json::from_str::<serde_json::Value>(&line) else {
                self.send(Ev::Detail(line));
                continue;
            };
            match e["event"].as_str() {
                Some("browser") => {
                    let major = |v: &str| v.split('.').next().unwrap_or(v).to_string();
                    let version = e["version"].as_str().unwrap_or("?");
                    let rev = e["revision"].as_str().map_or("CHROMIUM_PATH".to_string(), |r| format!("rev {r}"));
                    let good = &e["lastKnownGood"];
                    if e["sandbox"] == json!(false) {
                        self.send(Ev::Detail(
                            "Chrome's sandbox isn't available on this system; captured without it".into(),
                        ));
                    }
                    let mut line = format!("Captured with Chrome {} ({rev})", major(version));
                    if good["version"].as_str().is_some_and(|g| g != version) {
                        line += &format!(
                            "; last measured with Chrome {} (rev {})",
                            major(good["version"].as_str().unwrap_or("?")),
                            good["revision"].as_str().unwrap_or("?")
                        );
                    }
                    self.send(Ev::Detail(line));
                }
                Some("routes") => {
                    let routes: Vec<String> = serde_json::from_value(e["routes"].clone()).unwrap_or_default();
                    routes_total = routes.len();
                    self.send(Ev::Routes(routes));
                }
                Some("capture") => {
                    let route = e["route"].as_str().unwrap_or("/").to_string();
                    let width = e["width"].as_f64().unwrap_or(1440.0);
                    let file = e["file"].as_str().unwrap_or_default().to_string();
                    let fonts: Vec<vangogh_capture::fonts::FontFile> =
                        serde_json::from_value(e["fonts"].clone()).unwrap_or_default();
                    if !fonts.is_empty() {
                        conv.add_fonts(&fonts);
                        let (new, notes) = conv.take_fonts();
                        for n in notes {
                            self.send(Ev::Detail(n));
                        }
                        if !new.is_empty() {
                            self.send(Ev::Fonts(new));
                        }
                    }
                    match conv.screen(&route, width, &file) {
                        Ok(s) => {
                            screens += 1;
                            self.send(Ev::Screen(route, Box::new(s)));
                        }
                        Err(err) => self
                            .send(Ev::RouteFailed(route.clone(), format!("couldn't convert it at {width} px: {err}"))),
                    }
                }
                Some("note") => self.send(Ev::Detail(e["text"].as_str().unwrap_or_default().to_string())),
                Some("routeFailed") => {
                    let route = e["route"].as_str().unwrap_or_default().to_string();
                    let error = e["error"].as_str().unwrap_or_default().to_string();
                    self.send(Ev::Detail(format!("{route}: {error}")));
                    self.send(Ev::RouteFailed(route, error));
                }
                _ => {}
            }
        }
        // Both pipes closed: it has exited (or is about to).
        let ok = p.wait().is_some_and(|s| s.success());
        let tail = p.tail();
        drop(p);
        if screens > 0 {
            let note = if ok { String::new() } else { "The capture stopped early.".into() };
            return Outcome::Screens(screens, note);
        }
        if routes_total == 0 && !ok {
            let why = match run::classify(&tail) {
                Failure::Exited(l) if !l.is_empty() => format!("The capture stopped: `{l}`"),
                _ => format!("Nothing could be captured from {base}"),
            };
            return Outcome::Failed(why);
        }
        Outcome::Failed(format!("No screens came back from {base}"))
    }
}

/// Run folders a server that stopped abruptly left behind (a day old: another server may share
/// the cache and still be using its own).
fn sweep_stale(cache: &std::path::Path) {
    let Ok(dirs) = std::fs::read_dir(cache) else { return };
    for d in dirs.flatten() {
        let old = d
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_secs(24 * 3600)));
        if old && d.file_name().to_str().is_some_and(|n| n.len() == 26 && n.chars().all(|c| c.is_ascii_alphanumeric()))
        {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}

/// A git repo's tracked files that differ from `HEAD`, with a hash of their content now (empty
/// when the folder isn't a git repo). Read-only: `--no-optional-locks` keeps git from refreshing
/// the index.
fn tracked_changes(root: &std::path::Path) -> BTreeMap<String, String> {
    let out = std::process::Command::new("git")
        .args(["--no-optional-locks", "diff", "--relative", "--name-only", "HEAD", "--"])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Some(out) = out.ok().filter(|o| o.status.success()) else { return BTreeMap::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|f| {
            let hash = std::fs::read(root.join(f)).map(|b| vangogh_capture::assets::sha256_hex(&b)).unwrap_or_default();
            (f.to_string(), hash)
        })
        .collect()
}

fn dir_has_html(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|r| {
        r.flatten().any(|e| {
            e.path().extension().is_some_and(|x| x == "html") || (e.path().is_dir() && dir_has_html(&e.path()))
        })
    })
}
