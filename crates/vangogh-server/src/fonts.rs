//! `GET /api/fonts`: the families text can use (Geist + the system's fonts, as the text engine
//! sees them). Enumerating system fonts takes seconds with fontconfig, so the list is built in
//! the background (warmed at startup) and kept — until the fonts change: every request compares a
//! cheap fingerprint of the font directories (their modification times), and `POST
//! /api/fonts/rescan` rebuilds on demand. A new list also makes text measurement and rendering
//! pick up the new fonts (`vangogh_render::fonts::invalidate`; UF1.3: a font installed while vanGogh
//! ran stayed "missing" until a restart).

use crate::error::{ApiError, ApiResult, Json};
use crate::workspace::blocking;
use axum::extract::Query;
use axum::http::{HeaderName, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock, Weak};
use tokio::sync::Mutex;
use vangogh_ai::fonts::google_catalog;
use vangogh_render::fonts::{
    FontFamilyInfo, fallback_family, fingerprint, generation, script_locale, system_fonts, with_registered_fonts,
};

/// The documents to measure again when fonts change (set by [`watch`]).
static HUB: OnceLock<Weak<crate::docs::DocHub>> = OnceLock::new();
/// How often the watcher compares the font folders' fingerprint.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

struct Cached {
    fingerprint: u64,
    downloads: u64,
    generation: u64,
    installed: Arc<Vec<FontFamilyInfo>>,
    list: Arc<Vec<FontFamilyInfo>>,
    revision: String,
    /// Encode once per catalog rather than rebuilding the same JSON per tab.
    body: axum::body::Bytes,
}

static FONTS: Mutex<Option<Arc<Cached>>> = Mutex::const_new(None);

/// A downloaded file may be replaced without changing its containing directory.
fn downloads_stamp() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for path in downloaded_files() {
        path.hash(&mut hash);
        if let Ok(meta) = path.metadata() {
            meta.len().hash(&mut hash);
            meta.modified().ok().hash(&mut hash);
        }
    }
    hash.finish()
}

async fn current(force: bool, ready: Option<tokio::sync::oneshot::Sender<()>>) -> ApiResult<Arc<Cached>> {
    let mut cached = FONTS.lock().await;
    let (now, downloads) = tokio::task::spawn_blocking(|| (fingerprint(), downloads_stamp()))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let same = cached.as_ref().filter(|c| c.fingerprint == now && !force);
    if let Some(c) = same
        && c.downloads == downloads
        && c.generation == generation()
    {
        return Ok(c.clone());
    }
    let installed = same.map(|c| c.installed.clone());
    let rescan = installed.is_none();
    let refresh_files = rescan || cached.as_ref().is_none_or(|c| c.downloads != downloads);
    if rescan && (cached.is_some() || force) {
        vangogh_render::fonts::invalidate();
    }
    // Stop an abandoned scan between families. Never publish a partial list.
    let (cancel, _receiver) = tokio::sync::oneshot::channel::<()>();
    let fresh = tokio::task::spawn_blocking(move || {
        if refresh_files {
            register_downloaded();
        }
        // Let the first document use on-disk faces immediately. Enumerating
        // the system catalog is slower and isn't needed to shape text.
        if let Some(ready) = ready {
            let _ = ready.send(());
        }
        let installed = match installed {
            Some(list) => list,
            None => {
                let mut list = Vec::new();
                for family in system_fonts() {
                    if cancel.is_closed() {
                        return Err(ApiError::internal("font scan cancelled"));
                    }
                    list.push(family);
                }
                Arc::new(list)
            }
        };
        let generation = generation();
        let list = Arc::new(with_registered_fonts(installed.as_ref().clone()));
        let revision = vangogh_ai::fonts::revision();
        #[derive(Serialize)]
        struct Catalog<'a> {
            revision: &'a str,
            families: &'a [FontFamilyInfo],
        }
        let body = serde_json::to_vec(&Catalog { revision: &revision, families: &list })
            .map_err(|e| ApiError::internal(e.to_string()))?
            .into();
        Ok(Arc::new(Cached { fingerprint: now, downloads, generation, installed, list, revision, body }))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))??;
    let old = cached.replace(fresh.clone());
    drop(cached);
    // A scan can replace bytes without changing the public style descriptors.
    // Live registration alone can use the narrower list of affected families.
    if let Some(hub) = HUB.get().and_then(Weak::upgrade) {
        let families = old.as_ref().filter(|_| !refresh_files).map(|c| changed_families(&c.list, &fresh.list));
        hub.fonts_changed(&fresh.revision, families.as_deref()).await;
    }
    tracing::info!("{} font families available", fresh.list.len());
    Ok(fresh)
}

/// Families that appeared, disappeared or changed their styles between two lists.
fn changed_families(old: &[FontFamilyInfo], new: &[FontFamilyInfo]) -> Vec<String> {
    let index = |l: &[FontFamilyInfo]| {
        l.iter().map(|f| (f.family.clone(), f.styles.clone())).collect::<std::collections::BTreeMap<_, _>>()
    };
    let (a, b) = (index(old), index(new));
    let mut out: Vec<String> = a.keys().chain(b.keys()).filter(|f| a.get(*f) != b.get(*f)).cloned().collect();
    out.sort();
    out.dedup();
    out
}

/// The font list (built on first use; rebuilt after fonts are installed or removed).
pub async fn fonts() -> Arc<Vec<FontFamilyInfo>> {
    current(false, None).await.map(|c| c.list.clone()).unwrap_or_else(|e| {
        tracing::error!("font catalog unavailable: {}", e.message);
        Arc::default()
    })
}

/// Restore managed faces while the workspace opens. Only those files
/// need to be ready for the first document. Enumeration continues in the background.
pub fn warm() -> tokio::sync::oneshot::Receiver<()> {
    let (ready, loaded) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        if let Err(error) = current(false, Some(ready)).await {
            tracing::error!("font catalog unavailable: {}", error.message);
        }
    });
    loaded
}

/// Rebuild the list and remeasure affected text after an install or removal.
pub fn watch(hub: Arc<crate::docs::DocHub>) {
    let _ = HUB.set(Arc::downgrade(&hub));
    tokio::spawn(async {
        loop {
            tokio::time::sleep(WATCH_EVERY).await;
            fonts().await;
        }
    });
}

async fn catalog(force: bool) -> ApiResult<Response> {
    let snapshot = current(force, None).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], snapshot.body.clone()).into_response())
}

pub async fn list_fonts() -> ApiResult<Response> {
    catalog(false).await
}

/// Rebuild the font list now (fonts were installed: vanGogh Lens kept a codebase's web fonts).
pub async fn refresh() {
    fonts().await;
}

/// `POST /api/fonts/rescan`: rebuild the list now (the Missing fonts dialog's "Rescan fonts"),
/// for fonts the fingerprint can't see (e.g. installed outside the usual folders).
pub async fn rescan_fonts() -> ApiResult<Response> {
    catalog(true).await
}

fn regular() -> u16 {
    400
}

#[derive(Deserialize)]
pub struct FaceQuery {
    family: String,
    #[serde(default = "regular")]
    weight: u16,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    optional: bool,
    revision: Option<String>,
}

/// `GET /api/fonts/file?family=&weight=&italic=`: the file of the installed face that text in
/// `family` at that weight and slant draws with here, for the browser engine (P3.6b, D22: it has
/// no system fonts). `X-Font-Index` identifies a face in a collection. `X-Font-Managed`
/// identifies runtime registrations the browser's native text editor also needs.
pub async fn font_file(Query(q): Query<FaceQuery>) -> ApiResult<Response> {
    let (family, weight, italic) = (q.family, q.weight.clamp(1, 1000), q.italic);
    let face = tokio::task::spawn_blocking(move || {
        let (bytes, index) = face_file(&family, weight, italic)?;
        let managed = !family.eq_ignore_ascii_case(vangogh_render::fonts::BUNDLED_FAMILY)
            && vangogh_render::fonts::is_registered(&family);
        Some((bytes, index, managed))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let Some((bytes, index, managed)) = face else {
        if q.optional {
            return Ok((StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "private, no-store")]).into_response());
        }
        return Err(ApiError::not_found("no such font installed"));
    };
    let current = q.revision.is_some_and(|revision| {
        FONTS
            .try_lock()
            .is_ok_and(|cache| cache.as_ref().is_some_and(|c| c.generation == generation() && c.revision == revision))
    });
    let cache = if current { "private, max-age=300" } else { "private, no-store" };
    Ok((
        [
            (header::CONTENT_TYPE, "font/sfnt".to_string()),
            (header::CACHE_CONTROL, cache.to_string()),
            (HeaderName::from_static("x-font-index"), index.to_string()),
            (HeaderName::from_static("x-font-managed"), managed.to_string()),
        ],
        bytes,
    )
        .into_response())
}

/// The face `family` resolves to at a style, and its index in its file. Only the family itself:
/// font managers substitute another family for names they don't have.
pub fn face_file(family: &str, weight: u16, italic: bool) -> Option<(Vec<u8>, u32)> {
    let style =
        vangogh_schema::TextData { font_family: family.to_owned(), font_weight: weight, italic, ..Default::default() };
    let matched = vangogh_render::fonts::resolve(&style.resolve(None))?;
    if !matched.available {
        return None;
    }
    matched.face.to_font_bytes()
}

/// What a code download does with the faces its text uses ([`code_fonts`]).
#[derive(Debug, Default, PartialEq)]
pub struct CodeFonts {
    /// The files it includes, each with the face to ask [`font_file`] for.
    pub files: Vec<(vangogh_codegen::FontFile, vangogh_codegen::FontUse)>,
    /// The families it leaves out, one each.
    pub notices: Vec<vangogh_codegen::FontNotice>,
}

/// What one face comes to: a file (and a fingerprint of its bytes, to share one file between
/// faces it serves) or a reason to leave its family out.
#[derive(Clone)]
enum Shipped {
    File(vangogh_codegen::FontFile, u64),
    Left(vangogh_codegen::FontNotice),
}

/// [`ship`] results by face, for the font generation they were found in (fonts change rarely,
/// code is asked for after every burst of edits).
static SHIPPED: std::sync::Mutex<(u64, Vec<(vangogh_codegen::FontUse, Shipped)>)> =
    std::sync::Mutex::new((0, Vec::new()));

/// The font files a code download includes and the families it names instead: a font is
/// included when its licence lets anyone share it (the bundled Geist, fonts installed from
/// Google Fonts, fonts whose licence is the SIL Open Font License or the Apache License).
/// Blocking: reads font files.
pub fn code_fonts(uses: &[vangogh_codegen::FontUse]) -> CodeFonts {
    let mut out = CodeFonts::default();
    let mut seen: Vec<u64> = vec![];
    for u in uses {
        let shipped = {
            let mut cache = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
            if cache.0 != generation() {
                *cache = (generation(), Vec::new());
            }
            cache.1.iter().find(|(k, _)| k == u).map(|(_, v)| v.clone())
        };
        let shipped = shipped.unwrap_or_else(|| {
            let s = ship(u);
            SHIPPED.lock().unwrap_or_else(|e| e.into_inner()).1.push((u.clone(), s.clone()));
            s
        });
        match shipped {
            Shipped::File(f, digest) if !seen.contains(&digest) => {
                seen.push(digest);
                out.files.push((f, u.clone()));
            }
            Shipped::File(..) => {}
            Shipped::Left(n) if !out.notices.iter().any(|m| m.family == n.family) => out.notices.push(n),
            Shipped::Left(_) => {}
        }
    }
    // Two families can't share a stem in one folder.
    let mut stems = std::collections::BTreeSet::new();
    for (f, _) in &mut out.files {
        let base = f.stem.clone();
        let mut i = 1;
        while !stems.insert(f.stem.clone()) {
            i += 1;
            f.stem = format!("{base}-{i}");
        }
    }
    out
}

/// Whether and how a face's file goes into a code download.
fn ship(u: &vangogh_codegen::FontUse) -> Shipped {
    let left = |reason: &str, source: Option<String>| {
        Shipped::Left(vangogh_codegen::FontNotice { family: u.family.clone(), reason: reason.into(), source })
    };
    let google = google_catalog()
        .iter()
        .find(|g| g.family.eq_ignore_ascii_case(&u.family))
        .map(|g| format!("https://fonts.google.com/specimen/{}", g.family.replace(' ', "+")));
    let style = vangogh_schema::TextData {
        font_family: u.family.clone(),
        font_weight: u.weight,
        italic: u.italic,
        ..Default::default()
    };
    let Some(matched) = vangogh_render::fonts::resolve(&style.resolve(None)).filter(|m| m.available) else {
        return left("it isn't installed on this computer", google);
    };
    let Some((bytes, index)) = matched.face.to_font_bytes() else {
        return left("its file can't be read", google);
    };
    let ext = match bytes.get(..4) {
        Some([0, 1, 0, 0] | b"true") => "ttf",
        Some(b"OTTO") => "otf",
        Some(b"wOF2") => "woff2",
        Some(b"wOFF") => "woff",
        _ => return left("it is one face of a font collection file, which code can't load", google),
    };
    if index != 0 {
        return left("it is one face of a font collection file, which code can't load", google);
    }
    let licence = vangogh_render::fonts::licence(&matched.face);
    let bundled = u.family.eq_ignore_ascii_case(vangogh_render::fonts::BUNDLED_FAMILY);
    let from_google = vangogh_render::fonts::is_registered(&u.family) && google_dir().join(&u.family).is_dir();
    if !(bundled || from_google || licence.open()) {
        let source = google.or(licence.url).or(licence.vendor_url).or(licence.designer_url);
        return left("its licence doesn't say it may be shared", source);
    }
    let face = vangogh_render::fonts::Face::from_typeface(&matched.face);
    let axes = vangogh_render::fonts::font_axes(&matched.face);
    let weight = axes
        .iter()
        .find(|a| a.tag == "wght")
        .map(|a| [a.min.round().clamp(1.0, 1000.0) as u16, a.max.round().clamp(1.0, 1000.0) as u16])
        .unwrap_or([face.weight; 2]);
    let optical_size = axes.iter().find(|a| a.tag == "opsz").map(|a| a.default as f64);
    let name = vangogh_render::fonts::weight_name(weight[0]);
    let stem = vangogh_codegen::assets::font_stem(&u.family, weight, face.italic, name);
    let digest = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        h.finish()
    };
    let oversized_kerning = vangogh_render::fonts::oversized_kerning(&matched.face);
    let file = vangogh_codegen::FontFile {
        family: u.family.clone(),
        weight,
        italic: face.italic,
        stem,
        ext: ext.into(),
        optical_size,
        oversized_kerning,
    };
    Shipped::File(file, digest)
}

/// A face's file a download may include, with the face to ask [`font_file`] for.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ShareableFont {
    pub file: vangogh_codegen::FontFile,
    pub face: vangogh_codegen::FontUse,
}

/// `POST /api/fonts/shareable` `{ faces }`: which files a download may include and which
/// families it names instead.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ShareableFonts {
    pub files: Vec<ShareableFont>,
    pub notices: Vec<vangogh_codegen::FontNotice>,
}

#[derive(Deserialize)]
pub struct ShareableQuery {
    faces: Vec<vangogh_codegen::FontUse>,
}

/// Faces asked about at most per request.
const MAX_SHAREABLE_FACES: usize = 256;

/// `POST /api/fonts/shareable`: [`code_fonts`] for the faces a page uses (the SVG export
/// embeds the files).
pub async fn shareable_fonts(Json(q): Json<ShareableQuery>) -> ApiResult<Json<ShareableFonts>> {
    if q.faces.len() > MAX_SHAREABLE_FACES {
        return Err(ApiError::bad_request(format!("ask about at most {MAX_SHAREABLE_FACES} faces")));
    }
    let fonts = tokio::task::spawn_blocking(move || code_fonts(&q.faces))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let files = fonts.files.into_iter().map(|(file, face)| ShareableFont { file, face }).collect();
    Ok(Json(ShareableFonts { files, notices: fonts.notices }))
}

#[derive(Deserialize)]
pub struct FallbackQuery {
    text: String,
}

/// An installed face for characters other fonts lack.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fallback {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    /// The script it's the fallback for: a language tag (`und`: characters without a script).
    pub locale: String,
    /// The characters (of those asked) it has.
    pub text: String,
}

/// Characters asked about at most per request.
const MAX_FALLBACK_CHARS: usize = 256;

/// `GET /api/fonts/fallback?text=`: for each character, the installed family text layout falls
/// back to here when a run's fonts lack it (`vangogh_render::fonts::fallback_family`: by the
/// character's script, as native layout does, so the browser engine draws other scripts and emoji
/// the same), grouped by family and script. Characters no font has are left out.
pub async fn font_fallback(Query(q): Query<FallbackQuery>) -> Json<Vec<Fallback>> {
    let text: String = q.text.chars().take(MAX_FALLBACK_CHARS).collect();
    Json(tokio::task::spawn_blocking(move || fallbacks(&text)).await.unwrap_or_default())
}

/// [`font_fallback`]'s answer.
pub fn fallbacks(text: &str) -> Vec<Fallback> {
    let mut out: Vec<Fallback> = vec![];
    for c in text.chars() {
        let locale = script_locale(c);
        let Some(family) = fallback_family(locale, c) else { continue };
        let locale = locale.unwrap_or("und");
        match out.iter_mut().find(|f| f.family == family && f.locale == locale) {
            Some(f) => f.text.push(c),
            None => out.push(Fallback {
                family,
                weight: 400,
                italic: false,
                locale: locale.to_string(),
                text: c.to_string(),
            }),
        }
    }
    out
}

// --- Google Fonts (CAT.1) ---------------------------------------------------------------------

/// Where downloaded Google Fonts go: `$VANGOGH_FONTS_DIR`, else `~/.vangogh/fonts/google`.
pub fn google_dir() -> std::path::PathBuf {
    match std::env::var_os("VANGOGH_FONTS_DIR") {
        Some(dir) => dir.into(),
        None => {
            std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default().join(".vangogh/fonts/google")
        }
    }
}

/// The Google Fonts CSS API (`$VANGOGH_GOOGLE_FONTS_CSS` points tests at a local server).
fn google_css_url() -> String {
    std::env::var("VANGOGH_GOOGLE_FONTS_CSS").unwrap_or_else(|_| "https://fonts.googleapis.com/css2".into())
}

/// Where vanGogh Lens keeps the web fonts of captured codebases: `lens/` next to [`google_dir`]
/// (`~/.vangogh/fonts/lens`), one folder per file by its SHA-256, holding the file and
/// [`LENS_FACE`]. Not installed families: the Google Fonts list never counts them.
pub fn lens_dir() -> std::path::PathBuf {
    google_dir().with_file_name("lens")
}

/// A kept Lens face's description in its folder: `{family, origin, file}`.
pub const LENS_FACE: &str = "face.json";

fn downloaded_files() -> Vec<std::path::PathBuf> {
    let mut files = vec![];
    for dir in std::fs::read_dir(google_dir()).into_iter().flatten().flatten() {
        if dir.file_type().is_ok_and(|t| t.is_dir()) {
            files.extend(
                std::fs::read_dir(dir.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
                    .map(|f| f.path()),
            );
        }
    }
    files.sort();
    files
}

/// Replace disk downloads as one set, then admit saved capture fonts in original
/// ownership order. Live captures have independent lifetimes.
fn register_downloaded() {
    vangogh_render::fonts::replace_downloads(downloaded_files().into_iter().filter_map(|file| {
        let family = file.parent()?.file_name()?.to_str()?.to_owned();
        Some((family, std::fs::read(file).ok()?))
    }));
    let mut kept: Vec<(std::time::SystemTime, String, String, std::path::PathBuf)> = vec![];
    for dir in std::fs::read_dir(lens_dir()).into_iter().flatten().flatten() {
        let Ok(text) = std::fs::read(dir.path().join(LENS_FACE)) else { continue };
        let Ok(face) = serde_json::from_slice::<Value>(&text) else { continue };
        let (Some(family), Some(origin), Some(file)) =
            (face["family"].as_str(), face["origin"].as_str(), face["file"].as_str())
        else {
            continue;
        };
        let at =
            std::fs::metadata(dir.path().join(LENS_FACE)).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        kept.push((at, family.to_string(), origin.to_string(), dir.path().join(file)));
    }
    kept.sort();
    for (_, family, origin, file) in kept {
        if let Ok(bytes) = std::fs::read(&file) {
            let _ = vangogh_capture::fonts::admit(&family, &bytes, &origin);
        }
    }
}

/// `GET /api/fonts/google`: the Google Fonts catalog (bundled, so it lists offline), most popular
/// first, each with `installed` (downloaded already).
pub async fn google_fonts() -> Json<Value> {
    let installed = vangogh_render::fonts::downloaded_families();
    let families: Vec<Value> = google_catalog()
        .iter()
        .map(|f| {
            let mut v = serde_json::to_value(f).unwrap_or_default();
            v["installed"] = json!(installed.contains(&f.family));
            v
        })
        .collect();
    Json(json!({ "families": families }))
}

#[derive(Deserialize)]
pub struct InstallGoogle {
    family: String,
}

/// `POST /api/fonts/google/install {family}`: download the family's faces (TrueType) into
/// [`google_dir`], register them (text measures and draws with them right away, and the browser
/// engine gets them like any installed font), and rebuild the font list. 503 `offline` when
/// Google can't be reached.
pub async fn install_google(Json(body): Json<InstallGoogle>) -> ApiResult<Json<Value>> {
    let Some(entry) = google_catalog().iter().find(|f| f.family == body.family).cloned() else {
        return Err(ApiError::not_found(format!("{} isn't a Google Fonts family", body.family)));
    };
    let offline = |e: reqwest::Error| {
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "offline", format!("Google Fonts can't be reached: {e}"))
    };
    // `ital,wght@0,400;1,400;…`, sorted as the API wants.
    let mut tuples: Vec<(u8, u16)> = entry
        .styles
        .iter()
        .filter_map(|s| Some((s.ends_with('i') as u8, s.trim_end_matches('i').parse().ok()?)))
        .collect();
    tuples.sort();
    let spec = tuples.iter().map(|(i, w)| format!("{i},{w}")).collect::<Vec<_>>().join(";");
    let client = reqwest::Client::builder()
        // A plain client gets TrueType files (the engine's FreeType reads them; not WOFF2).
        .user_agent("vangogh-server")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let css = client
        .get(format!("{}?family={}:ital,wght@{spec}", google_css_url(), entry.family.replace(' ', "+")))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(offline)?
        .text()
        .await
        .map_err(offline)?;
    let faces = css_faces(&css);
    if faces.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "bad_gateway", "Google Fonts sent no font files"));
    }
    let dir = google_dir().join(&entry.family);
    tokio::fs::create_dir_all(&dir).await?;
    // Only direct children are scanned. No face is live while another is
    // downloading, and cancellation drops the private staging directory.
    let staging = blocking(move || tempfile::tempdir_in(dir)).await?;
    let mut files = Vec::with_capacity(faces.len());
    for face in &faces {
        let bytes = client
            .get(&face.url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(offline)?
            .bytes()
            .await
            .map_err(offline)?;
        let name = format!(
            "{}-{}{}.ttf",
            entry.family.replace(' ', ""),
            face.weight,
            if face.italic { "-italic" } else { "" }
        );
        if vangogh_render::fonts::face_from(&bytes, 0).is_none() {
            return Err(ApiError::bad_request(format!("not a font file for {}", entry.family)));
        }
        let path = staging.path().join(&name);
        files.push((name, blocking(move || vangogh_io::stage_existing(&path, &bytes)).await?));
    }
    let saved = files.len();
    blocking(move || publish_family(staging, files)).await?;
    let catalog = current(false, None).await?;
    tracing::info!("installed Google font {} ({saved} faces)", entry.family);
    Ok(Json(
        json!({ "family": entry.family, "faces": saved, "families": &*catalog.list, "revision": catalog.revision }),
    ))
}

/// Serialize the short publication with catalog scans. Keep unrelated
/// files in place and prepare every replacement before changing any name.
/// A failed rename or sync can then be undone, including on reinstall.
fn publish_family(staging: tempfile::TempDir, files: Vec<(String, vangogh_io::Staged)>) -> ApiResult<()> {
    let _guard = FONTS.blocking_lock();
    let dir = staging.path().parent().expect("staging lives in the family directory");
    let mut previous = Vec::with_capacity(files.len());
    for (name, _) in &files {
        let path = dir.join(name);
        let old = match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => Some(vangogh_io::stage_copy(&path, &staging.path().join(name))?),
            Ok(_) => return Err(ApiError::bad_request(format!("Expected a regular font file at {name}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        previous.push((path, old));
    }
    for (i, (_, face)) in files.into_iter().enumerate() {
        if let Err(error) = face.commit(&previous[i].0) {
            // commit can fail during the directory sync after the rename.
            for (path, old) in previous.into_iter().take(i + 1).rev() {
                if let Some(file) = old {
                    file.commit(&path)?;
                } else if path.try_exists()? {
                    std::fs::remove_file(path)?;
                }
            }
            return Err(error.into());
        }
    }
    Ok(())
}

/// One `@font-face` of a Google Fonts stylesheet.
#[derive(Debug, PartialEq)]
struct CssFace {
    weight: u16,
    italic: bool,
    url: String,
}

/// The faces of a Google Fonts stylesheet: weight, style and the TrueType file of each
/// `@font-face` (one per weight and style; subsets of the same face are the same file).
fn css_faces(css: &str) -> Vec<CssFace> {
    let mut out: Vec<CssFace> = vec![];
    for block in css.split("@font-face").skip(1) {
        let field = |name: &str| {
            let at = block.find(name)? + name.len();
            let rest = block[at..].trim_start_matches([':', ' ']);
            Some(rest[..rest.find(';')?].trim().to_string())
        };
        let (Some(weight), Some(src)) = (field("font-weight"), field("src")) else { continue };
        let Some(url) = src.split("url(").nth(1).and_then(|u| u.split(')').next()) else { continue };
        let face = CssFace {
            weight: weight.split_whitespace().next().and_then(|w| w.parse().ok()).unwrap_or(400),
            italic: field("font-style").is_some_and(|s| s == "italic"),
            url: url.trim_matches(['\'', '"']).to_string(),
        };
        if !out.iter().any(|f| f.url == face.url || (f.weight == face.weight && f.italic == face.italic)) {
            out.push(face);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_publish_failure_restores_replacements_and_removes_only_new_faces() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::write(dir.join("regular.ttf"), b"original").unwrap();
        std::fs::write(dir.join("other.otf"), b"keep").unwrap();
        let stage = tempfile::tempdir_in(dir).unwrap();
        let files: Vec<_> = ["regular.ttf", "new.ttf", "last.ttf"]
            .into_iter()
            .map(|name| {
                let file = vangogh_io::stage_existing(&stage.path().join(name), b"replacement").unwrap();
                (name.to_owned(), file)
            })
            .collect();
        // Force the final rename to fail after a replacement and an addition.
        std::fs::remove_file(files.last().unwrap().1.path()).unwrap();
        assert!(publish_family(stage, files).is_err());
        assert_eq!(std::fs::read(dir.join("regular.ttf")).unwrap(), b"original");
        assert_eq!(std::fs::read(dir.join("other.otf")).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 2);
    }

    #[test]
    fn stylesheets_give_one_file_per_face() {
        let css = "/* latin */\n@font-face {\n  font-family: 'Inter';\n  font-style: normal;\n  font-weight: 400;\n  src: url(https://x/a.ttf) format('truetype');\n}\n@font-face {\n  font-family: 'Inter';\n  font-style: italic;\n  font-weight: 700;\n  src: url(https://x/b.ttf) format('truetype');\n}\n@font-face {\n  font-style: normal;\n  font-weight: 400;\n  src: url(https://x/a.ttf) format('truetype');\n}";
        assert_eq!(
            css_faces(css),
            vec![
                CssFace { weight: 400, italic: false, url: "https://x/a.ttf".into() },
                CssFace { weight: 700, italic: true, url: "https://x/b.ttf".into() },
            ]
        );
        assert!(css_faces("nothing here").is_empty());
    }

    #[test]
    fn the_catalog_is_bundled_most_popular_first() {
        let catalog = google_catalog();
        assert!(catalog.len() > 1000, "{}", catalog.len());
        assert!(catalog.iter().take(20).any(|f| f.family == "Inter" || f.family == "Roboto"));
        assert!(catalog.iter().all(|f| !f.styles.is_empty()));
    }
}
