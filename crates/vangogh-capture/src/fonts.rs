//! Fonts: which family each CSS `font-family` stack drew with (Chrome's own answer, from
//! `CSS.getPlatformFontsForNode`), and the page's web fonts handed to vanGogh's text engine.

use crate::css;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

/// A web font file the driver downloaded (`<capture>/fonts/<file>`).
#[derive(Debug, Clone, Deserialize)]
pub struct FontFile {
    pub family: String,
    #[serde(default)]
    pub weight: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlatformFont {
    pub family: String,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub glyphs: u32,
}

/// A web font face: (weight, italic, typeface).
struct Face(i32, bool, vangogh_render::skia_safe::Typeface);

// SAFETY: a typeface is immutable once made and its reference count is atomic (SkRefCnt); Skia
// shares typefaces between threads (as `vangogh_render::fonts` shares its font manager).
unsafe impl Send for Face {}
unsafe impl Sync for Face {}

#[derive(Default)]
struct Faces {
    /// By lower-case family.
    by_family: HashMap<String, Vec<Arc<Face>>>,
    /// (family, SHA-256 of the file) already registered: a file is registered once per process,
    /// whichever run or thread meets it first.
    files: HashSet<(String, String)>,
    /// Lower-case family → the origin (a codebase) whose web fonts it names: the first one to
    /// register a family owns it, so two codebases' different "Inter"s never mix.
    owner: HashMap<String, String>,
}

/// What became of a web font file offered to vanGogh's text engine ([`admit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admitted {
    /// Registered now: text in its family draws with it from now on.
    New,
    /// Registered before (another run, another thread).
    Known,
    /// Not registered: a family of that name is installed (the person's own font, a Google
    /// Fonts download, vanGogh's bundled one), and it is never shadowed.
    Installed,
    /// Not registered: another codebase's web font registered that family name first.
    Clashed,
}

/// Whether a family is installed apart from Lens: the system's, a registered (downloaded) one,
/// the bundled one.
fn installed(family: &str) -> bool {
    family.eq_ignore_ascii_case(vangogh_render::fonts::BUNDLED_FAMILY)
        || vangogh_render::fonts::is_registered(family)
        || vangogh_render::fonts::font_mgr().family_names().any(|f| f.eq_ignore_ascii_case(family))
}

/// Offer one web font file of `origin` (the codebase it came from) to vanGogh's text engine, for
/// every thread and run of the process. Never shadows an installed family; the first origin to
/// register a family name owns it. `Err`: not a font file.
pub fn admit(family: &str, bytes: &[u8], origin: &str) -> Result<Admitted, String> {
    let key = (family.to_lowercase(), crate::assets::sha256_hex(bytes));
    let mut all = faces().write().map_err(|e| e.to_string())?;
    if all.files.contains(&key) {
        return Ok(Admitted::Known);
    }
    match all.owner.get(&key.0) {
        Some(o) if o != origin => return Ok(Admitted::Clashed),
        Some(_) => {}
        None if installed(family) => return Ok(Admitted::Installed),
        None => {}
    }
    vangogh_render::fonts::register(family, bytes, 0, None)?;
    let face = vangogh_render::fonts::font_mgr()
        .new_from_data(vangogh_render::skia_safe::Data::new_copy(bytes), None)
        .map(|tf| {
            let st = tf.font_style();
            let italic = st.slant() != vangogh_render::skia_safe::font_style::Slant::Upright;
            Arc::new(Face(*st.weight(), italic, tf))
        });
    if let Some(face) = face {
        all.by_family.entry(key.0.clone()).or_default().push(face);
    }
    all.owner.entry(key.0.clone()).or_insert_with(|| origin.to_string());
    all.files.insert(key);
    Ok(Admitted::New)
}

/// A web font file a [`FontResolver`] registered for the first time: (family, file, SHA-256).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFace {
    pub family: String,
    pub path: std::path::PathBuf,
    pub hash: String,
}

/// The web fonts registered by [`FontResolver::register_files`], for every thread and run of the
/// process (a capture converted on any thread measures text in them).
fn faces() -> &'static RwLock<Faces> {
    static FACES: OnceLock<RwLock<Faces>> = OnceLock::new();
    FACES.get_or_init(Default::default)
}

#[derive(Default)]
pub struct FontResolver {
    /// Families with a web font file (lower case): registered, or named by an installed family.
    custom: HashSet<String>,
    /// `"stack|weight|style"` → fonts Chrome used, most glyphs first.
    platform: HashMap<String, Vec<PlatformFont>>,
    /// Whose web fonts these are (a codebase; see [`admit`]). Default: no one else's.
    origin: String,
    /// Files registered for the first time, not taken yet ([`FontResolver::take_new`]).
    new: Vec<NewFace>,
    /// Families whose files weren't used, and why (one line each), not taken yet.
    notes: Vec<String>,
}

impl FontResolver {
    /// A resolver for the web fonts of `origin` (a codebase: its fonts own their family names
    /// against other codebases').
    pub fn for_origin(origin: impl Into<String>) -> FontResolver {
        FontResolver { origin: origin.into(), ..Default::default() }
    }

    /// Register the capture's web fonts with vanGogh's renderer ([`admit`]). Returns how many files
    /// text can draw with (registered now or before, or an installed family of their name).
    pub fn register_files(&mut self, dir: &Path, files: &[FontFile]) -> usize {
        if self.origin.is_empty() {
            self.origin = format!("capture:{}", dir.display());
        }
        let mut n = 0;
        for f in files {
            let Some(file) = &f.file else { continue };
            let path = dir.join(file);
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let lower = f.family.to_lowercase();
            let noted = |notes: &[String]| notes.iter().any(|x| x.contains(&format!("\u{201c}{}\u{201d}", f.family)));
            match admit(&f.family, &bytes, &self.origin) {
                Ok(Admitted::New) => {
                    let hash = crate::assets::sha256_hex(&bytes);
                    self.new.push(NewFace { family: f.family.clone(), path, hash });
                }
                Ok(Admitted::Known) => {}
                Ok(Admitted::Installed) => {
                    if !noted(&self.notes) {
                        self.notes.push(format!(
                            "Its font \u{201c}{}\u{201d} isn't used: a font of that name is installed, and text draws with that",
                            f.family
                        ));
                    }
                }
                Ok(Admitted::Clashed) => {
                    if !noted(&self.notes) {
                        self.notes.push(format!(
                            "Another codebase has a different font named \u{201c}{}\u{201d}: text in it draws with the one vanGogh kept first",
                            f.family
                        ));
                    }
                }
                Err(_) => continue,
            }
            n += 1;
            self.custom.insert(lower);
        }
        n
    }

    /// The files registered for the first time since the last call (to keep them for later runs).
    pub fn take_new(&mut self) -> Vec<NewFace> {
        std::mem::take(&mut self.new)
    }

    /// Why some web fonts weren't used, since the last call (for the run's details).
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Add one capture's platform-font answers.
    pub fn add_platform(&mut self, fonts: &HashMap<String, serde_json::Value>) {
        for (k, v) in fonts {
            if let Ok(list) = serde_json::from_value::<Vec<PlatformFont>>(v.clone()) {
                self.platform.entry(k.clone()).or_insert(list);
            }
        }
    }

    /// The family vanGogh should name for text in `stack` at `weight`/`style`: the web font's CSS
    /// family when Chrome drew a web font, else the system family Chrome picked.
    pub fn family(&self, stack: &str, weight: &str, style: &str) -> String {
        self.family_for(stack, weight, style, None)
    }

    /// [`FontResolver::family`] for a text node whose own fonts Chrome reported (`drawn`, most
    /// glyphs first): a fallback web font in the stack (e.g. a Devanagari face after a Latin
    /// one) is named when it drew most of the node.
    pub fn family_for(&self, stack: &str, weight: &str, style: &str, drawn: Option<&[PlatformFont]>) -> String {
        let fams = css::font_stack(stack);
        let key = format!("{stack}|{weight}|{style}");
        let used = drawn.filter(|d| !d.is_empty()).or_else(|| {
            self.platform.get(&key).map(Vec::as_slice).or_else(|| {
                let prefix = format!("{stack}|");
                self.platform.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(_, v)| v.as_slice()).next()
            })
        });
        let customs = || fams.iter().filter(|f| self.custom.contains(&f.to_lowercase()));
        match used.and_then(|u| u.first()) {
            Some(p) if p.custom => {
                // The stack's web font this face belongs to ("Merriweather" draws as "Merriweather Light").
                let name = p.family.to_lowercase();
                customs()
                    .find(|f| name == f.to_lowercase())
                    .or_else(|| customs().find(|f| name.starts_with(&f.to_lowercase())))
                    .or_else(|| customs().next())
                    .cloned()
                    .unwrap_or_else(|| p.family.clone())
            }
            Some(p) => p.family.clone(),
            None => customs()
                .next()
                .cloned()
                .or_else(|| fams.iter().find(|f| !is_generic(f)).cloned())
                .unwrap_or_else(|| vangogh_render::fonts::BUNDLED_FAMILY.to_string()),
        }
    }
}

fn is_generic(f: &str) -> bool {
    matches!(
        f,
        "serif"
            | "sans-serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "ui-sans-serif"
            | "ui-serif"
            | "ui-monospace"
            | "ui-rounded"
            | "-apple-system"
            | "BlinkMacSystemFont"
            | "emoji"
            | "math"
    )
}

/// The ascent (px, positive) of the face vanGogh's text engine draws `family` at `weight`/`italic`
/// with, at `size`: registered web fonts first, then the system's.
pub fn ascent(family: &str, weight: u16, italic: bool, size: f64) -> Option<f64> {
    use std::sync::Mutex;
    use vangogh_render::skia_safe::{FontMgr, FontStyle, font_style};
    type Key = (String, u16, bool, u64);
    static CACHE: Mutex<Option<HashMap<Key, Option<f64>>>> = Mutex::new(None);
    let key = (family.to_string(), weight, italic, size.to_bits());
    if let Some(v) = CACHE.lock().ok().and_then(|c| c.as_ref()?.get(&key).copied()) {
        return v;
    }
    let registered = faces().read().ok().and_then(|all| {
        all.by_family.get(&family.to_lowercase()).and_then(|list| {
            list.iter()
                .min_by_key(|f| (f.0 - weight as i32).abs() + if f.1 == italic { 0 } else { 10_000 })
                .map(|f| f.2.clone())
        })
    });
    let face = registered.or_else(|| {
        let slant = if italic { font_style::Slant::Italic } else { font_style::Slant::Upright };
        let style = FontStyle::new(font_style::Weight::from(weight as i32), font_style::Width::NORMAL, slant);
        vangogh_render::fonts::font_mgr().match_family_style(family, style)
    });
    let _ = FontMgr::new;
    let v = face.map(|tf| -vangogh_render::skia_safe::Font::from_typeface(tf, size as f32).metrics().1.ascent as f64);
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new).insert(key, v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A web font registered while converting on one thread (one run) is used on every other
    /// thread (a later run, a parallel conversion): its family resolves and text sits on its
    /// baseline, and the file isn't loaded again.
    #[test]
    fn web_fonts_registered_on_one_thread_serve_every_thread() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path().to_owned();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/fonts/Merriweather-Regular.ttf");
        std::fs::copy(&src, dir.join("m.ttf")).unwrap();
        let family = "Lens Thread Test Serif";
        let files = vec![FontFile {
            family: family.into(),
            weight: None,
            style: None,
            file: Some("m.ttf".into()),
            error: None,
        }];
        let want = {
            let tf = vangogh_render::fonts::font_mgr()
                .new_from_data(vangogh_render::skia_safe::Data::new_copy(&std::fs::read(&src).unwrap()), None)
                .unwrap();
            -vangogh_render::skia_safe::Font::from_typeface(tf, 16.0).metrics().1.ascent as f64
        };
        let (d, f) = (dir.clone(), files.clone());
        let resolver = std::thread::spawn(move || {
            let mut r = FontResolver::default();
            assert_eq!(r.register_files(&d, &f), 1);
            r
        })
        .join()
        .unwrap();
        std::thread::spawn(move || {
            // Converting on another thread with what the first one registered.
            assert_eq!(resolver.family(&format!("'{family}', serif"), "400", "normal"), family);
            assert_eq!(ascent(family, 400, false, 16.0), Some(want), "the web font's own baseline");
            // A later run meeting the same file doesn't load it again.
            let mut later = FontResolver::default();
            assert_eq!(later.register_files(&dir, &files), 1);
            assert!(later.take_new().is_empty(), "registered once per process");
        })
        .join()
        .unwrap();
    }

    /// A codebase's web font never shadows an installed family, and two codebases' different
    /// fonts under one family name don't mix: the first keeps it, the other is told.
    #[test]
    fn web_fonts_never_shadow_installed_ones_and_the_first_codebase_keeps_a_name() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/fonts");
        let serif = std::fs::read(fixtures.join("Merriweather-Regular.ttf")).unwrap();
        let mono = std::fs::read(fixtures.join("GeistMono.ttf")).unwrap();
        let bundled = vangogh_render::fonts::BUNDLED_FAMILY;
        assert_eq!(admit(bundled, &serif, "a").unwrap(), Admitted::Installed);
        assert!(!vangogh_render::fonts::is_registered(bundled), "not registered");
        let family = "Lens Clash Test";
        assert_eq!(admit(family, &serif, "site-a").unwrap(), Admitted::New);
        assert_eq!(admit(family, &mono, "site-a").unwrap(), Admitted::New, "its own other face");
        assert_eq!(admit(family, &serif, "site-b").unwrap(), Admitted::Known, "the very same file");
        let other = "Lens Clash Test Two";
        assert_eq!(admit(other, &serif, "site-a").unwrap(), Admitted::New);
        assert_eq!(admit(other, &mono, "site-b").unwrap(), Admitted::Clashed);
        assert!(admit("x", b"not a font", "a").is_err());
        // Through a resolver: the clash and the installed family are said once each, and text
        // still names the CSS family.
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        std::fs::write(dir.join("m.ttf"), &mono).unwrap();
        let file = |family: &str| FontFile {
            family: family.into(),
            weight: None,
            style: None,
            file: Some("m.ttf".into()),
            error: None,
        };
        let mut r = FontResolver::for_origin("site-b");
        assert_eq!(r.register_files(dir, &[file(other), file(other), file(bundled)]), 3);
        assert!(r.take_new().is_empty());
        let notes = r.take_notes();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[0].contains("Another codebase") && notes[1].contains("installed"), "{notes:?}");
        assert_eq!(r.family(&format!("'{other}', serif"), "400", "normal"), other);
        let mut r = FontResolver::for_origin("site-c");
        assert_eq!(r.register_files(dir, &[file("Lens Clash Test Three")]), 1);
        assert_eq!(r.take_new().iter().map(|f| f.family.as_str()).collect::<Vec<_>>(), ["Lens Clash Test Three"]);
    }
}
