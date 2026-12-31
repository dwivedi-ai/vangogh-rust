//! Consume capture events, persist fonts and screens, and publish progress to editors.
use super::*;

/// The run's side in the server: apply screens as they come, keep the run's state, tell the
/// file's sockets.
pub(super) async fn apply_events(
    app: AppState,
    doc: Arc<crate::docs::OpenDoc>,
    h: Arc<Handle>,
    mut rx: mpsc::UnboundedReceiver<Ev>,
) {
    let (session, mut ids) = app.hub.system_session(&doc).await;
    let page: NodeId = {
        let document = app.hub.document(&doc).await;
        let d = vangogh_doc::Doc::from_document(document).expect("a loaded document is valid");
        d.pages()[0]
    };
    let mut place = Placer::default();
    let widths = app.lens.config().widths;
    let mut desktop: HashMap<String, NodeId> = HashMap::new();
    let mut cap_dir: Option<PathBuf> = None;
    let mut last_publish = Instant::now() - Duration::from_secs(1);
    let mut ready_at: Option<Instant> = None;
    let mut first_screen: Option<f64> = None;
    let started = Instant::now();
    let mut families: Vec<String> = vec![];
    let mut fonts_listed_early = false;
    let origin = origin_of(&h.run.lock().expect("run").source);
    let fonts_dir = app.lens.config().fonts;
    let publish = |h: &Handle, force: bool, last: &mut Instant| {
        if force || last.elapsed() >= Duration::from_millis(250) {
            *last = Instant::now();
            let run = h.run.lock().expect("run").clone();
            doc.publish(json!({ "type": "lens.progress", "run": run }));
        }
    };
    while let Some(ev) = rx.recv().await {
        match ev {
            Ev::Status(status, line, rung) => {
                {
                    let mut r = h.run.lock().expect("run");
                    r.status = status;
                    r.line = line;
                    if rung.is_some() {
                        r.rung = rung;
                    }
                }
                publish(&h, true, &mut last_publish);
            }
            Ev::Detail(line) => {
                let mut r = h.run.lock().expect("run");
                r.details.push(line);
                let n = r.details.len();
                if n > 40 {
                    r.details.drain(..n - 40);
                }
            }
            Ev::Routes(routes) => {
                {
                    let mut r = h.run.lock().expect("run");
                    for p in routes {
                        if !r.routes.iter().any(|x| x.path == p) {
                            r.routes.push(LensRoute { path: p, state: LensRouteState::Pending, error: None });
                        }
                    }
                    r.screens.total = Some((r.routes.len() * widths.len()) as u32);
                }
                publish(&h, true, &mut last_publish);
            }
            Ev::RouteFailed(route, error) => {
                let mut r = h.run.lock().expect("run");
                match r.routes.iter_mut().find(|x| x.path == route) {
                    Some(x) => {
                        x.state = LensRouteState::Failed;
                        x.error = Some(error);
                    }
                    None => r.routes.push(LensRoute { path: route, state: LensRouteState::Failed, error: Some(error) }),
                }
            }
            Ev::AppReady => ready_at = Some(Instant::now()),
            // A new capture (the next rung, another address): the routes it finds start afresh
            // (an earlier rung's failures don't stand for this one's screens).
            Ev::CaptureDir(d) => {
                cap_dir = Some(d);
                let mut r = h.run.lock().expect("run");
                r.routes.clear();
                r.screens.total = None;
            }
            Ev::Fonts(faces) => {
                for face in faces {
                    keep_font(&fonts_dir, &face, &origin).await;
                    if !families.contains(&face.family) {
                        families.push(face.family);
                    }
                }
                // The first screens' fonts show in the font list while the rest are captured
                // (a rebuild takes seconds; the end of the run catches the later ones).
                if !families.is_empty() && !fonts_listed_early {
                    fonts_listed_early = true;
                    tokio::spawn(crate::fonts::refresh());
                }
            }
            Ev::Screen(route, screen) => {
                let t = Instant::now();
                match add_screen(
                    &app,
                    &doc,
                    session,
                    &mut ids,
                    page,
                    &mut place,
                    &widths,
                    &mut desktop,
                    cap_dir.as_deref(),
                    &route,
                    &screen,
                )
                .await
                {
                    Ok(()) => {
                        let since = ready_at.unwrap_or(started).elapsed().as_secs_f64();
                        let mut r = h.run.lock().expect("run");
                        if first_screen.is_none() {
                            first_screen = Some(since);
                            r.details.push(format!(
                                "First screen {since:.1} s after the app answered (converted in {:.0} ms, added in {:.0} ms)",
                                screen.ms,
                                t.elapsed().as_secs_f64() * 1000.0
                            ));
                        }
                        r.screens.done += 1;
                        match r.routes.iter_mut().find(|x| x.path == route) {
                            Some(x) if x.state == LensRouteState::Pending => x.state = LensRouteState::Captured,
                            Some(_) => {}
                            // `/` is captured while the routes are still being found.
                            None => r.routes.push(LensRoute {
                                path: route.clone(),
                                state: LensRouteState::Captured,
                                error: None,
                            }),
                        }
                        r.line = match r.screens.total {
                            Some(total) if total > r.screens.done => {
                                format!("{} of {total} screens · the rest are capturing", r.screens.done)
                            }
                            Some(_) => format!("{} screens", r.screens.done),
                            // Its first screen comes while the routes are being found.
                            None => format!(
                                "{} screen{} · finding the other routes",
                                r.screens.done,
                                if r.screens.done == 1 { "" } else { "s" }
                            ),
                        };
                    }
                    Err(e) => {
                        tracing::warn!("Lens: adding {route} failed: {}", e.message);
                        let mut r = h.run.lock().expect("run");
                        r.details.push(format!("{route} at {} px couldn't be added: {}", screen.width, e.message));
                    }
                }
                publish(&h, false, &mut last_publish);
            }
            Ev::End(status, line) => {
                // Before the run says it is done: the font list has every font it installed, so
                // an editor reading it on "done" finds them (and text in them is measured again).
                if !families.is_empty() {
                    crate::fonts::refresh().await;
                }
                {
                    let mut r = h.run.lock().expect("run");
                    r.status = status;
                    let kept = r.screens.done;
                    r.line = match status {
                        LensStatus::Done => {
                            let failed = r.routes.iter().filter(|x| x.state == LensRouteState::Failed).count();
                            let mut l = format!("{kept} screen{}.", if kept == 1 { "" } else { "s" });
                            if failed > 0 {
                                l += &format!(
                                    " {failed} route{} couldn't be captured.",
                                    if failed == 1 { "" } else { "s" }
                                );
                            }
                            if !line.is_empty() {
                                l += &format!(" {line}");
                            }
                            l
                        }
                        LensStatus::Cancelled => {
                            format!("Cancelled. {kept} screen{} kept.", if kept == 1 { "" } else { "s" })
                        }
                        _ => line,
                    };
                    for x in r.routes.iter_mut().filter(|x| x.state == LensRouteState::Pending) {
                        x.state = LensRouteState::NotReached;
                    }
                    r.details.push(format!("Total {:.1} s", started.elapsed().as_secs_f64()));
                    r.finished_at = Some(now());
                    tracing::info!(
                        run = r.id,
                        file = r.file_id,
                        screens = kept,
                        first_screen_s = first_screen,
                        total_s = started.elapsed().as_secs_f64(),
                        "Lens run ended: {}",
                        r.line
                    );
                }
                *h.url.lock().expect("run") = None;
                publish(&h, true, &mut last_publish);
                break;
            }
        }
    }
    // The worker can only stop without saying so by panicking: never leave the run "running".
    {
        let mut r = h.run.lock().expect("run");
        if !r.ended() {
            r.status = LensStatus::Failed;
            r.line = "Lens stopped unexpectedly (a bug); the screens it added are kept.".into();
            r.finished_at = Some(now());
        }
    }
}

/// Where screens go on the page: one row per route (in the order routes first arrive), one
/// column per device; a screen never overlaps another, and rows line up when routes arrive one
/// after the other.
#[derive(Default)]
struct Placer {
    /// Next free y per column.
    bottom: HashMap<u32, f64>,
    rows: HashMap<String, f64>,
}

const COLUMN_GAP: f64 = 160.0;
const ROW_GAP: f64 = 320.0;

impl Placer {
    fn place(&mut self, route: &str, column: u32, x: f64, h: f64) -> (f64, f64) {
        let next_row = self.bottom.values().copied().fold(0.0, f64::max);
        let row = *self.rows.entry(route.to_string()).or_insert(next_row);
        let y = row.max(self.bottom.get(&column).copied().unwrap_or(0.0));
        self.bottom.insert(column, y + h + ROW_GAP);
        (x, y)
    }
}

#[allow(clippy::too_many_arguments)]
async fn add_screen(
    app: &AppState,
    doc: &crate::docs::OpenDoc,
    session: u32,
    ids: &mut vangogh_doc::IdGen,
    page: NodeId,
    place: &mut Placer,
    widths: &[u32],
    desktop: &mut HashMap<String, NodeId>,
    cap_dir: Option<&std::path::Path>,
    route: &str,
    s: &Screen,
) -> ApiResult<()> {
    // Its images go to the project's blob store first (the layers name them by hash).
    if let Some(dir) = cap_dir {
        for hash in &s.images {
            if let Ok(bytes) = tokio::fs::read(dir.join("blobs").join(hash)).await {
                crate::blobs::put(&*app.storage.blobs, &doc.project_id, &bytes).await?;
            }
        }
    }
    // Columns by width, left to right in the order the widths are captured.
    let w = s.width.round() as u32;
    let column = widths.iter().position(|x| *x == w).unwrap_or(widths.len()) as u32;
    let x: f64 = widths.iter().take(column as usize).map(|w| *w as f64 + COLUMN_GAP).sum();
    let (x, y) = place.place(route, column, x, s.height);
    let variant_of = if s.device == Device::Desktop { None } else { desktop.get(route).copied() };
    let args = json!({
        "page": page.to_string(),
        "nodes": s.nodes,
        "x": x,
        "y": y,
        "route": route,
        "variantOf": variant_of.map(|v| v.to_string()),
    });
    let (_, select) =
        app.hub.exec_system(doc, session, ids, "screen.addCaptured", args).await.map_err(ApiError::from)?;
    if s.device == Device::Desktop
        && let Some(id) = select.and_then(|s| s.first().copied())
    {
        desktop.insert(route.to_string(), id);
    }
    Ok(())
}

/// A web font a capture used, kept in Lens's own folder (`<fonts>/<sha256>/`, never
/// the Google Fonts folder: it isn't an installed family) so screens draw with it after a restart
/// too (`fonts::register_downloaded`, under the same rules: an installed family of its name, or
/// another codebase's font of that name kept first, wins). Already registered by the converter.
async fn keep_font(fonts: &std::path::Path, face: &vangogh_capture::fonts::NewFace, origin: &str) {
    let dir = fonts.join(&face.hash);
    let ext = face.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "font".into());
    if tokio::fs::try_exists(dir.join(crate::fonts::LENS_FACE)).await.unwrap_or(false) {
        return;
    }
    let info = json!({ "family": face.family, "origin": origin, "file": format!("face.{ext}") });
    if let Err(e) = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::copy(&face.path, dir.join(format!("face.{ext}"))).await?;
        // Written last: a folder without it is an unfinished copy, ignored.
        tokio::fs::write(dir.join(crate::fonts::LENS_FACE), info.to_string()).await
    }
    .await
    {
        tracing::warn!("Lens: couldn't keep font {}: {e}", face.family);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_never_overlap_and_rows_line_up_in_order() {
        let mut p = Placer::default();
        // Route A: desktop 1000 high, phone 3000; route B then arrives.
        assert_eq!(p.place("/", 0, 0.0, 1000.0), (0.0, 0.0));
        assert_eq!(p.place("/", 2, 2528.0, 3000.0), (2528.0, 0.0));
        assert_eq!(p.place("/b", 0, 0.0, 500.0), (0.0, 3320.0));
        // Interleaved: A's tablet after B's desktop still sits in A's row.
        assert_eq!(p.place("/", 1, 1600.0, 2000.0), (1600.0, 0.0));
        assert_eq!(p.place("/b", 1, 1600.0, 800.0), (1600.0, 3320.0));
    }
}
