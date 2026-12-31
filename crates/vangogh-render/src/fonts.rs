//! The fonts text can use (docs/09): Geist (embedded, variable) and, natively, the system's fonts
//! through Skia's font manager — the same set `measure_text` and the renderer resolve against.
//! The local server lists them for the font picker; the browser draws them by family name.
//! Built for every target: text layout reads the font [`generation`] in the browser engine too
//! (where the system scan finds nothing and only the bundled family is listed).

use serde::Serialize;
use skia_safe::{FontMgr, font_style::Slant};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The bundled family: always available, the fallback of every font stack.
pub use vangogh_schema::text::BUNDLED_FONT_FAMILY as BUNDLED_FAMILY;

/// Bumped whenever the fonts text can use change (installed, removed or [`register`]ed): text
/// layout drops its font collection and the next measurement or render sees the new set.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Bumped when the system's fonts change ([`invalidate`]): the next [`font_mgr`] is a fresh one,
/// which rescans fontconfig.
static SYSTEM_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The current font generation (see [`invalidate`]).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Fonts were installed or removed: rebuild font collections on next use (UF1.3).
pub fn invalidate() {
    SYSTEM_GENERATION.fetch_add(1, Ordering::AcqRel);
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// A font manager shared between threads.
struct SharedMgr(FontMgr);

// SAFETY: Skia's font managers are made to be shared: their methods are const, and the system
// ones guard their state (the fontconfig manager locks around fontconfig and its typeface cache),
// as Chrome uses one manager from every thread. The reference count is atomic (SkRefCnt).
unsafe impl Send for SharedMgr {}
unsafe impl Sync for SharedMgr {}

/// The system's font manager: one for the process, made again only when the system's fonts
/// change ([`invalidate`]). Making one rescans the installed fonts (~0.1 s with fontconfig), so
/// every caller shares it.
pub fn font_mgr() -> FontMgr {
    static MGR: Mutex<Option<(u64, SharedMgr)>> = Mutex::new(None);
    let system = SYSTEM_GENERATION.load(Ordering::Acquire);
    let mut mgr = MGR.lock().unwrap_or_else(|e| e.into_inner());
    if mgr.as_ref().is_none_or(|(g, _)| *g != system) {
        *mgr = Some((system, SharedMgr(FontMgr::new())));
    }
    mgr.as_ref().expect("made above").1.0.clone()
}

/// A font file handed to the renderer at run time (P3.6b, D22: the browser engine has no system
/// fonts; the page fetches the faces a document uses from the local server).
#[derive(Clone, PartialEq, Hash)]
pub(crate) struct Registered {
    /// The family the face is known by (what documents name).
    pub family: String,
    pub data: Arc<[u8]>,
    /// The face's index in a collection file (.ttc).
    pub index: u32,
    /// A fallback for the characters of one script (its language tag, [`script_locale`]; `und`
    /// for characters without one): tried for what a run's own family and Geist don't have.
    pub fallback: Option<String>,
}

/// Disk-backed downloads are replaced atomically on rescan. Live registrations
/// (including capture fonts and CLI inputs) have their own lifetime.
static DOWNLOADS: Mutex<Vec<Registered>> = Mutex::new(Vec::new());
static REGISTERED: Mutex<Vec<Registered>> = Mutex::new(Vec::new());

pub fn replace_downloads(files: impl IntoIterator<Item = (String, Vec<u8>)>) {
    let mut next: Vec<Registered> = Vec::new();
    for (family, data) in files {
        if face_from(&data, 0).is_none() || next.iter().any(|r| r.family == family && *r.data == data) {
            continue;
        }
        next.push(Registered { family, data: data.into(), index: 0, fallback: None });
    }
    let mut downloads = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
    if *downloads != next {
        *downloads = next;
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

/// A browser engine's registrations came from the previous server catalog.
#[cfg(target_os = "emscripten")]
pub fn clear_registered() {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Register a font file under `family` (`index`: the face in a .ttc). Text drawn from then on
/// uses it; a `fallback` face is also tried for the characters of that script (a language tag;
/// `und` for characters without a script) that other fonts lack. A file already registered the
/// same way is ignored (`Ok(false)`); one that isn't a font is an error.
pub fn register(family: &str, data: &[u8], index: u32, fallback: Option<&str>) -> Result<bool, String> {
    if face_from(data, index).is_none() {
        return Err(format!("not a font file for {family}"));
    }
    let mut all = REGISTERED.lock().map_err(|e| e.to_string())?;
    let same = |r: &Registered| r.family == family && r.index == index && r.fallback.as_deref() == fallback;
    if all.iter().any(|r| same(r) && *r.data == *data) {
        return Ok(false);
    }
    // The same file as another family's or script's shares its bytes.
    let data: Arc<[u8]> = all.iter().find(|r| *r.data == *data).map_or_else(|| data.into(), |r| r.data.clone());
    all.push(Registered { family: family.to_string(), data, index, fallback: fallback.map(str::to_string) });
    GENERATION.fetch_add(1, Ordering::AcqRel);
    Ok(true)
}

/// The language tag font fallback asks the platform with for a character's script (like a
/// browser: Arabic text falls back to an Arabic font, not to whatever font has the letters), or
/// `None` for Latin, common punctuation and other characters Geist covers or no script claims.
pub fn script_locale(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => "he",
        0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => "ar",
        0x0700..=0x074F => "syr",
        0x0780..=0x07BF => "dv",
        0x0900..=0x097F | 0xA8E0..=0xA8FF => "hi",
        0x0980..=0x09FF => "bn",
        0x0A00..=0x0A7F => "pa",
        0x0A80..=0x0AFF => "gu",
        0x0B00..=0x0B7F => "or",
        0x0B80..=0x0BFF => "ta",
        0x0C00..=0x0C7F => "te",
        0x0C80..=0x0CFF => "kn",
        0x0D00..=0x0D7F => "ml",
        0x0D80..=0x0DFF => "si",
        0x0E00..=0x0E7F => "th",
        0x0E80..=0x0EFF => "lo",
        0x0F00..=0x0FFF => "bo",
        0x1000..=0x109F => "my",
        0x10A0..=0x10FF => "ka",
        0x1200..=0x139F => "am",
        0x1780..=0x17FF => "km",
        0x3040..=0x30FF | 0x31F0..=0x31FF => "ja",
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => "ko",
        0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => {
            "zh"
        }
        0x20000..=0x3134F => "zh",
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF => "und-Zsye",
        _ => return None,
    })
}

/// Characters that take the script of the text around them: joiners, variation selectors and
/// emoji modifiers (a family emoji or a skin tone stays one emoji).
pub(crate) fn joins_script(c: char) -> bool {
    matches!(c as u32, 0x200C | 0x200D | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F)
}

/// The installed family text falls back to for `c` (its script's language tag `locale`): the
/// platform's choice for a run in Geist, as long as this renderer can draw the glyph — a color
/// font it can't draw (COLRv1 emoji natively) gives way to the next choice without the language
/// (a monochrome emoji font). Both the native text layout and the browser engine's fallbacks
/// (`GET /api/fonts/fallback`) use this, so they agree. Remembered per script and character.
pub fn fallback_family(locale: Option<&str>, c: char) -> Option<String> {
    /// Script and character → the family chosen (or none).
    type Chosen = HashMap<(Option<String>, char), Option<String>>;
    static CHOSEN: Mutex<Option<(u64, Chosen)>> = Mutex::new(None);
    let generation = SYSTEM_GENERATION.load(Ordering::Acquire);
    let key = (locale.map(str::to_string), c);
    if let Ok(cache) = CHOSEN.lock()
        && let Some((g, entries)) = cache.as_ref()
        && *g == generation
        && let Some(found) = entries.get(&key)
    {
        return found.clone();
    }
    let mgr = font_mgr();
    let pick = |bcp47: &[&str]| {
        mgr.match_family_style_character(BUNDLED_FAMILY, skia_safe::FontStyle::normal(), bcp47, c as i32)
            .filter(|tf| draws(tf, c))
    };
    let found = pick(locale.as_slice()).or_else(|| locale.and_then(|_| pick(&[]))).map(|tf| tf.family_name());
    if let Ok(mut cache) = CHOSEN.lock()
        && generation == SYSTEM_GENERATION.load(Ordering::Acquire)
    {
        let (g, entries) = cache.get_or_insert_default();
        if *g != generation {
            *g = generation;
            entries.clear();
        }
        entries.insert(key, found.clone());
    }
    found
}

/// Whether this renderer draws anything for `c` in `face` (a glyph whose format the build can't
/// render draws nothing).
fn draws(face: &skia_safe::Typeface, c: char) -> bool {
    let font = skia_safe::Font::from_typeface(face.clone(), 24.0);
    if font.unichar_to_glyph(c as i32) == 0 {
        return false;
    }
    let Some(mut surface) = skia_safe::surfaces::raster_n32_premul((32, 32)) else { return false };
    surface.canvas().clear(skia_safe::Color::TRANSPARENT);
    surface.canvas().draw_str(c.to_string(), (2.0, 26.0), &font, &skia_safe::Paint::default());
    let info = skia_safe::ImageInfo::new_n32_premul((32, 32), None);
    let mut px = vec![0u8; 32 * 32 * 4];
    surface.read_pixels(&info, &mut px, 32 * 4, (0, 0)) && px.chunks(4).any(|p| p[3] != 0)
}

/// The face at `index` in a font file (`None` when it isn't one).
pub fn face_from(data: &[u8], index: u32) -> Option<skia_safe::Typeface> {
    font_mgr().new_from_data(skia_safe::Data::new_copy(data), Some(index))
}

/// An explicit registration (Google download, Lens face or web registration).
pub fn is_registered(family: &str) -> bool {
    [&DOWNLOADS, &REGISTERED].into_iter().any(|registry| {
        registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|r| r.fallback.is_none() && r.family.eq_ignore_ascii_case(family))
    })
}

/// Families owned by the user's downloaded catalog. Lens registrations
/// have a separate lifetime and never count as a Google Fonts install.
pub fn downloaded_families() -> std::collections::HashSet<String> {
    DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|r| r.family.clone()).collect()
}

/// List names without opening every installed file to enumerate its styles.
pub fn family_names() -> Vec<String> {
    let mut names = vec![BUNDLED_FAMILY.to_owned()];
    names.extend(registered().into_iter().filter(|r| r.fallback.is_none()).map(|r| r.family));
    names.extend(system_names(&font_mgr()));
    names.sort_by_cached_key(|f| f.to_ascii_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

fn system_names(mgr: &FontMgr) -> Vec<String> {
    mgr.family_names().filter(|f| !f.is_empty() && !f.starts_with('.')).collect()
}

/// Match the authored face in the same collection that lays out the text.
/// An alias supplied when registering a captured/downloaded file is a real
/// family even if the file carries a different internal name.
pub fn resolve(r: &vangogh_schema::text::ResolvedStyle) -> Option<Match> {
    let face = crate::text::resolve_face(r)?;
    let available = face.family_name().eq_ignore_ascii_case(r.font_family)
        || crate::text::asset_family(r.font_family)
        || face.new_family_name_iterator().any(|n| n.string.eq_ignore_ascii_case(r.font_family));
    Some(Match { face, available })
}

pub struct Match {
    pub face: skia_safe::Typeface,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Face {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub variations: std::collections::BTreeMap<String, f32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub synthetic_bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub synthetic_italic: bool,
}

impl Face {
    pub fn from_typeface(face: &skia_safe::Typeface) -> Self {
        let style = face.font_style();
        let mut weight = (*style.weight()).clamp(1, 1000) as u16;
        let mut variations = std::collections::BTreeMap::new();
        for coord in face.variation_design_position().unwrap_or_default() {
            let a = coord.axis;
            let tag = String::from_utf8_lossy(&[a.a(), a.b(), a.c(), a.d()]).into_owned();
            if tag == "wght" {
                weight = coord.value.round() as u16;
            } else {
                variations.insert(tag, coord.value);
            }
        }
        Self {
            family: face.family_name(),
            weight,
            italic: style.slant() != Slant::Upright,
            variations,
            synthetic_bold: false,
            synthetic_italic: false,
        }
    }

    pub(crate) fn drawn(font: &skia_safe::Font) -> Self {
        Self {
            synthetic_bold: font.is_embolden(),
            synthetic_italic: font.skew_x() != 0.0,
            ..Self::from_typeface(&font.typeface())
        }
    }
}

/// Shape plain text in the requested face and inspect the actual painted runs.
pub fn sample(style: &vangogh_schema::TextData) -> Coverage {
    let t = vangogh_schema::TextData {
        characters: style.characters.clone(),
        font_family: style.font_family.clone(),
        font_weight: style.font_weight,
        italic: style.italic,
        variations: style.variations.clone(),
        ..Default::default()
    };
    crate::text::sample(&t)
}

#[derive(Default, Serialize)]
pub struct Coverage {
    pub drawn: Vec<Face>,
    pub missing: Vec<String>,
}

/// The fonts registered so far.
pub(crate) fn registered() -> Vec<Registered> {
    let mut fonts = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    fonts.extend(REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    fonts
}

/// Content versions shared by all snapshots from one catalog. A system
/// rescan or script fallback change can affect any family. An ordinary
/// managed face only affects text that requested its registered name.
#[cfg(not(target_os = "emscripten"))]
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct FontResources {
    pub generation: u64,
    common: u64,
    families: std::collections::BTreeMap<String, u64>,
}

#[cfg(not(target_os = "emscripten"))]
impl FontResources {
    pub fn changed(&self, before: &Self, family: &str) -> bool {
        if self.common != before.common {
            return true;
        }
        let key = family.to_ascii_lowercase();
        self.families.get(&key) != before.families.get(&key)
    }
}

/// Hash the managed files once per generation. In-flight evidence never
/// keeps the original bytes alive.
#[cfg(not(target_os = "emscripten"))]
pub fn resources() -> Arc<FontResources> {
    static CACHE: Mutex<Option<Arc<FontResources>>> = Mutex::new(None);
    let mut cached = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let generation = generation();
    if let Some(previous) = cached.as_ref().filter(|p| p.generation == generation) {
        return previous.clone();
    }
    let mut versions =
        FontResources { generation, common: SYSTEM_GENERATION.load(Ordering::Acquire), families: Default::default() };
    for face in registered() {
        if face.family.eq_ignore_ascii_case(BUNDLED_FAMILY) {
            continue;
        }
        let version = if face.fallback.is_some() {
            &mut versions.common
        } else {
            versions.families.entry(face.family.to_ascii_lowercase()).or_default()
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        version.hash(&mut hash);
        face.hash(&mut hash);
        *version = hash.finish();
    }
    let current = Arc::new(versions);
    *cached = Some(current.clone());
    current
}

/// Persistent render caches need to distinguish two machines (and two
/// different sets of downloaded bytes) even when their generations match.
/// Compute on first use per generation, off the interactive drawing path.
#[cfg(not(target_os = "emscripten"))]
pub fn render_fingerprint() -> u64 {
    static CACHED: Mutex<Option<(u64, u64)>> = Mutex::new(None);
    let mut cached = CACHED.lock().unwrap_or_else(|e| e.into_inner());
    let epoch = generation();
    if let Some((previous, key)) = *cached
        && epoch == previous
    {
        return key;
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    resources().hash(&mut hash);
    fingerprint().hash(&mut hash);
    let key = hash.finish();
    *cached = Some((epoch, key));
    key
}

/// Where fonts get installed (fontconfig's usual directories, macOS and Windows font folders).
pub fn font_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        ["/usr/share/fonts", "/usr/local/share/fonts", "/Library/Fonts", "/System/Library/Fonts"]
            .map(PathBuf::from)
            .into();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.extend([home.join(".fonts"), home.join(".local/share/fonts"), home.join("Library/Fonts")]);
    }
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        dirs.push(data.join("fonts"));
    }
    if let Some(win) = std::env::var_os("WINDIR").map(PathBuf::from) {
        dirs.push(win.join("Fonts"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("Microsoft/Windows/Fonts"));
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

/// A cheap fingerprint of the installed fonts: every font directory's path and modification
/// time (adding or removing a file changes its directory's), without opening a font. A few
/// milliseconds for a typical system; capped at 20k directories.
pub fn fingerprint() -> u64 {
    fingerprint_of(font_dirs())
}

/// [`fingerprint`] of these directories (and the directories inside them).
pub fn fingerprint_of(dirs: Vec<PathBuf>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut stack = dirs;
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(meta) = std::fs::metadata(&dir) else { continue };
        seen += 1;
        if seen > 20_000 {
            break;
        }
        dir.hash(&mut h);
        meta.modified().ok().hash(&mut h);
        if let Ok(entries) = std::fs::read_dir(&dir) {
            stack.extend(entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
        }
    }
    h.finish()
}

/// One picker option, including presets on a variable face.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontStyleInfo {
    pub weight: u16,
    pub italic: bool,
    /// Display name ("Semibold Italic").
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontFamilyInfo {
    pub family: String,
    /// Styles, by weight then upright before italic.
    pub styles: Vec<FontStyleInfo>,
    /// Bundled with vanGogh (always available, also in exports and the browser engine).
    pub bundled: bool,
    /// A runtime registration. The browser's text editor needs the served
    /// font even when the platform has a family with the same name.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub managed: bool,
    /// The OpenType features its regular face has (GSUB and GPOS feature tags, sorted): what the
    /// Type settings offer as toggles (P3.6e).
    pub features: Vec<String>,
    /// Its variable axes (the regular face's), weight included: what Type settings offer as
    /// sliders (CAT.5).
    pub axes: Vec<FontAxis>,
}

/// A variable font axis.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontAxis {
    pub tag: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

/// The variable axes of a face (none for a static font).
pub fn font_axes(face: &skia_safe::Typeface) -> Vec<FontAxis> {
    face.variation_design_parameters()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !a.is_hidden())
        .map(|a| FontAxis {
            tag: String::from_utf8_lossy(&[a.tag.a(), a.tag.b(), a.tag.c(), a.tag.d()]).into_owned(),
            min: a.min,
            max: a.max,
            default: a.def,
        })
        .collect()
}

/// The OpenType feature tags a face's GSUB and GPOS tables list, sorted and without repeats.
pub fn feature_tags(face: &skia_safe::Typeface) -> Vec<String> {
    let mut tags: Vec<String> = vec![];
    for table in [b"GSUB", b"GPOS"] {
        let Some(data) = face.copy_table_data(u32::from_be_bytes(*table)) else { continue };
        tags.extend(layout_table_features(data.as_bytes()));
    }
    tags.sort();
    tags.dedup();
    tags
}

/// The pairs in the largest part of the face's old-style kerning table (`kern`) when that is
/// more than one part can hold: 10,922 six-byte pairs fill its 16-bit length. The canvas kerns
/// with them; Chrome drops such a table from a font it downloads, so a page using the file
/// isn't kerned (measured: an old Open Sans with 18,694 pairs in one part).
pub fn oversized_kerning(face: &skia_safe::Typeface) -> Option<usize> {
    kern_pairs(face.copy_table_data(u32::from_be_bytes(*b"kern"))?.as_bytes()).filter(|n| *n > 10_922)
}

/// The most pairs in one format-0 part of a `kern` table (version 0). A part's stored length
/// may have wrapped past 65,535, so a format-0 part is stepped over by its pairs instead.
fn kern_pairs(t: &[u8]) -> Option<usize> {
    let u16_at = |at: usize| t.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize);
    if u16_at(0)? != 0 {
        return None;
    }
    let (mut at, mut most) = (4, 0);
    for _ in 0..u16_at(2)? {
        let (length, coverage) = (u16_at(at + 2)?, u16_at(at + 4)?);
        if coverage >> 8 == 0 {
            let pairs = u16_at(at + 6)?;
            most = most.max(pairs);
            at += 14 + 6 * pairs;
        } else {
            at += length;
        }
    }
    Some(most)
}

/// Feature tags in an OpenType layout table (GSUB/GPOS): the header's FeatureList offset at
/// byte 6, then a count and 6-byte records starting with each tag. Malformed tables give none.
fn layout_table_features(t: &[u8]) -> Vec<String> {
    let u16_at = |at: usize| t.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize);
    let Some(list) = u16_at(6) else { return vec![] };
    let Some(count) = u16_at(list) else { return vec![] };
    (0..count)
        .filter_map(|i| t.get(list + 2 + i * 6..list + 6 + i * 6))
        .filter(|tag| tag.iter().all(|b| b.is_ascii_graphic() || *b == b' '))
        .map(|tag| String::from_utf8_lossy(tag).into_owned())
        .collect()
}

/// What a face's `name` table says about its licence and makers (OpenType name IDs 13, 14, 11
/// and 12), in English where the font has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FontLicence {
    pub description: Option<String>,
    pub url: Option<String>,
    pub vendor_url: Option<String>,
    pub designer_url: Option<String>,
}

impl FontLicence {
    /// The licence lets anyone share the font file: the SIL Open Font License or the Apache
    /// License, named in its description or address.
    pub fn open(&self) -> bool {
        let text = [&self.description, &self.url].into_iter().flatten().map(|s| s.to_ascii_lowercase());
        text.into_iter().any(|t| {
            t.contains("open font license")
                || t.contains("openfontlicense.org")
                || t.contains("scripts.sil.org/ofl")
                || t.contains("apache license")
                || t.contains("apache.org/licenses")
        })
    }
}

/// [`FontLicence`] of a face.
pub fn licence(face: &skia_safe::Typeface) -> FontLicence {
    let Some(data) = face.copy_table_data(u32::from_be_bytes(*b"name")) else { return FontLicence::default() };
    let t = data.as_bytes();
    FontLicence {
        description: name_string(t, 13),
        url: name_string(t, 14),
        vendor_url: name_string(t, 11),
        designer_url: name_string(t, 12),
    }
}

/// A `name` table string: Windows Unicode English (US) first, then any Windows Unicode, Unicode
/// or Macintosh Roman record. Malformed tables give none.
fn name_string(t: &[u8], id: u16) -> Option<String> {
    let u16_at = |at: usize| t.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let (count, strings) = (u16_at(2)? as usize, u16_at(4)? as usize);
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let r = 6 + i * 12;
        let (platform, encoding, language, name) = (u16_at(r)?, u16_at(r + 2)?, u16_at(r + 4)?, u16_at(r + 6)?);
        if name != id {
            continue;
        }
        let (len, off) = (u16_at(r + 8)? as usize, u16_at(r + 10)? as usize);
        let Some(bytes) = t.get(strings + off..strings + off + len) else { continue };
        let utf16 = || {
            let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        };
        let (rank, text) = match (platform, encoding) {
            (3, 1 | 10) if language == 0x409 => (0, utf16()),
            (3, 1 | 10) => (1, utf16()),
            (0, _) => (2, utf16()),
            (1, 0) => (3, bytes.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect()),
            _ => continue,
        };
        let text = text.trim().to_string();
        if !text.is_empty() && best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, s)| s)
}

const WEIGHT_NAMES: [(u16, &str); 9] = [
    (100, "Thin"),
    (200, "Extra Light"),
    (300, "Light"),
    (400, "Regular"),
    (500, "Medium"),
    (600, "Semibold"),
    (700, "Bold"),
    (800, "Extra Bold"),
    (900, "Black"),
];

/// The standard name of a weight (Figma's style names).
pub fn weight_name(w: u16) -> &'static str {
    WEIGHT_NAMES.iter().min_by_key(|(v, _)| v.abs_diff(w)).map(|(_, n)| *n).unwrap_or("Regular")
}

impl FontFamilyInfo {
    fn asset(family: String, bundled: bool) -> Self {
        Self { family, bundled, managed: !bundled, styles: vec![], features: vec![], axes: vec![] }
    }

    /// Offer the actual face and standard weights within its variable range.
    /// Keep the bundled family's synthesized italic choices in the picker.
    fn add_face(&mut self, face: &skia_safe::Typeface) {
        let style = face.font_style();
        let weight = (*style.weight()).clamp(1, 1000) as u16;
        let italic = style.slant() != Slant::Upright;
        let axes = font_axes(face);
        let regular = self.styles.is_empty() || (weight == 400 && !italic);
        let mut add = |weight| {
            let name = weight_name(weight);
            if !italic {
                self.styles.push(FontStyleInfo { weight, italic: false, name: name.into() });
            }
            if italic || self.bundled {
                let name = if weight == 400 { "Italic".into() } else { format!("{name} Italic") };
                self.styles.push(FontStyleInfo { weight, italic: true, name });
            }
        };
        add(weight);
        if let Some(axis) = axes.iter().find(|a| a.tag == "wght") {
            for (w, _) in WEIGHT_NAMES {
                if w != weight && (axis.min..=axis.max).contains(&f32::from(w)) {
                    add(w);
                }
            }
        }
        if regular {
            self.features = feature_tags(face);
            self.axes = axes;
        }
    }
}

fn sort_styles(styles: &mut Vec<FontStyleInfo>) {
    styles.sort_by_key(|s| (s.weight, s.italic));
    styles.dedup_by_key(|s| (s.weight, s.italic));
}

fn bundled() -> Option<FontFamilyInfo> {
    let face = face_from(crate::text::BUNDLED_FONT, 0)?;
    let mut family = FontFamilyInfo::asset(BUNDLED_FAMILY.into(), true);
    family.add_face(&face);
    sort_styles(&mut family.styles);
    Some(family)
}

/// Bundled and installed families only. Enumerating installed styles can
/// take seconds. Callers may stop between families and reuse a complete scan
/// when only the runtime-registered faces change.
pub fn system_fonts() -> impl Iterator<Item = FontFamilyInfo> {
    let first = bundled();
    let mgr = font_mgr();
    let mut families = system_names(&mgr);
    families.sort_by_cached_key(|f| f.to_ascii_lowercase());
    families.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    first.into_iter().chain(families.into_iter().filter_map(move |family| {
        if family.eq_ignore_ascii_case(BUNDLED_FAMILY) {
            return None;
        }
        let mut set = mgr.match_family(&family);
        let mut styles: Vec<FontStyleInfo> = (0..set.count())
            .map(|i| {
                let (style, name) = set.style(i);
                FontStyleInfo {
                    weight: (*style.weight()).clamp(1, 1000) as u16,
                    italic: style.slant() != Slant::Upright,
                    name: name.unwrap_or_default(),
                }
            })
            .collect();
        sort_styles(&mut styles);
        if styles.is_empty() {
            return None;
        }
        for s in &mut styles {
            if s.name.is_empty() {
                let n = weight_name(s.weight);
                s.name = if s.italic { format!("{n} Italic") } else { n.into() };
            }
        }
        let face = set.new_typeface(0);
        let features = face.as_ref().map(feature_tags).unwrap_or_default();
        let axes = face.as_ref().map(font_axes).unwrap_or_default();
        Some(FontFamilyInfo { family, styles, bundled: false, managed: false, features, axes })
    }))
}

/// A static face can win a weight inside another face's variable range.
/// Ask Skia only for inferred presets with competing faces of the same slant.
fn selectable(family: &str, faces: &[skia_safe::FontStyle], option: &FontStyleInfo) -> bool {
    let mut candidates = faces.iter().filter(|f| (f.slant() != Slant::Upright) == option.italic);
    if candidates.clone().count() < 2 || candidates.any(|f| *f.weight() == i32::from(option.weight)) {
        return true;
    }
    let text = vangogh_schema::TextData {
        font_family: family.into(),
        font_weight: option.weight,
        italic: option.italic,
        ..Default::default()
    };
    crate::text::resolve_face(&text.resolve(None)).is_some_and(|f| Face::from_typeface(&f).weight == option.weight)
}

/// Match the text collection's priority and casing: bundled, registered, then system.
pub fn with_registered_fonts(mut out: Vec<FontFamilyInfo>) -> Vec<FontFamilyInfo> {
    let mut aliases = HashMap::new();
    for r in registered() {
        if r.fallback.is_some() || r.family.eq_ignore_ascii_case(BUNDLED_FAMILY) {
            continue;
        }
        let Some(face) = face_from(&r.data, r.index) else { continue };
        let (family, faces) = aliases
            .entry(r.family.to_ascii_lowercase())
            .or_insert_with(|| (FontFamilyInfo::asset(r.family, false), Vec::new()));
        // Skia takes the first face on a style tie. Compare actual styles
        // before expanding variable presets, which aren't separate faces.
        let style = face.font_style();
        if !faces.contains(&style) {
            faces.push(style);
            family.add_face(&face);
        }
    }
    if aliases.is_empty() {
        return out;
    }
    out.retain(|f| !aliases.contains_key(&f.family.to_ascii_lowercase()));
    for (mut family, faces) in aliases.into_values() {
        sort_styles(&mut family.styles);
        family.styles.retain(|s| selectable(&family.family, &faces, s));
        out.push(family);
    }
    let first = usize::from(out.first().is_some_and(|f| f.bundled));
    out[first..].sort_by_cached_key(|f| f.family.to_ascii_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kerning_part_past_its_length_is_counted_by_its_pairs() {
        // Version 0, two parts: a format-2 part stepped over by its length, then a format-0 part
        // of 18,694 pairs whose length wrapped (14 + 6 × 18,694 = 112,178 → 46,642).
        let part = |length: u16, coverage: u16, pairs: u16| {
            [0u16, length, coverage, pairs, 0, 0, 0].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>()
        };
        let mut t: Vec<u8> = [0u16, 2].iter().flat_map(|v| v.to_be_bytes()).collect();
        t.extend(part(20, 0x0201, 0));
        t.extend([0; 6]);
        t.extend(part(46_642, 0x0001, 18_694));
        t.resize(t.len() + 6 * 18_694, 0);
        assert_eq!(kern_pairs(&t), Some(18_694));
        assert_eq!(kern_pairs(&t[..t.len() - 6 * 18_694 - 14]), None, "cut short");
        assert_eq!(kern_pairs(&[0, 1, 0, 0]), None, "not version 0");
        // The bundled Geist kerns in GPOS: no old table.
        assert_eq!(oversized_kerning(&face_from(crate::text::BUNDLED_FONT, 0).unwrap()), None);
    }

    #[test]
    fn lists_geist_first_with_every_weight() {
        let embedded = face_from(crate::text::BUNDLED_FONT, 0).expect("decodable embedded typeface");
        assert_eq!(embedded.family_name(), BUNDLED_FAMILY);
        let fonts = with_registered_fonts(system_fonts().collect());
        assert_eq!(fonts[0].family, "Geist");
        assert!(fonts[0].bundled);
        assert!(serde_json::to_value(&fonts[0]).unwrap().get("managed").is_none());
        assert_eq!(fonts[0].styles.len(), 18);
        assert_eq!(fonts[0].styles[7].name, "Italic");
        assert!(fonts.iter().skip(1).all(|f| !f.styles.is_empty() && f.family != "Geist"));
        assert_eq!(weight_name(650), "Semibold");
        // P3.6e: the features each family has, for the Type settings' toggles.
        let geist = &fonts[0].features;
        assert!(geist.iter().any(|t| t == "kern") && geist.iter().any(|t| t == "tnum"), "{geist:?}");
        assert!(geist.windows(2).all(|w| w[0] < w[1]), "sorted, no repeats");
        // CAT.5: Geist is variable in weight only.
        assert_eq!(fonts[0].axes.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wght"]);
        assert_eq!((fonts[0].axes[0].min, fonts[0].axes[0].max), (100.0, 900.0));
    }

    #[test]
    fn reads_the_licence_a_font_names() {
        let geist = face_from(crate::text::BUNDLED_FONT, 0).expect("decodable embedded typeface");
        let l = licence(&geist);
        assert!(l.open(), "Geist is under the SIL Open Font License: {l:?}");
        assert!(l.description.as_deref().is_some_and(|d| d.contains("Open Font License")), "{l:?}");
        let closed = FontLicence {
            description: Some("All rights reserved. Not for redistribution.".into()),
            ..Default::default()
        };
        assert!(!closed.open());
        let apache =
            FontLicence { url: Some("http://www.apache.org/licenses/LICENSE-2.0".into()), ..Default::default() };
        assert!(apache.open());
        // Malformed tables give nothing rather than garbage.
        assert_eq!(name_string(&[0, 0, 0, 9, 0, 6], 13), None);
        assert_eq!(name_string(&[], 13), None);
    }

    #[test]
    fn registered_alias_replaces_system_metadata_and_combines_faces_regardless_of_case() {
        let mono = include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf");
        let italic = include_bytes!("../../../fixtures/ds/fonts/InstrumentSerif-Italic.ttf");
        register("Catalog Alias", italic, 0, None).unwrap();
        register("CATALOG ALIAS", mono, 0, None).unwrap();
        register("Catalog Alias", crate::text::BUNDLED_FONT, 0, None).unwrap();
        let installed = FontFamilyInfo {
            family: "catalog alias".into(),
            styles: vec![FontStyleInfo { weight: 900, italic: false, name: "Black".into() }],
            bundled: false,
            managed: false,
            features: vec!["fake".into()],
            axes: vec![],
        };
        assert!(serde_json::to_value(&installed).unwrap().get("managed").is_none());
        let fonts = with_registered_fonts(vec![installed]);
        let mut matches = fonts.iter().filter(|f| f.family.eq_ignore_ascii_case("catalog alias"));
        let alias = matches.next().unwrap();
        assert!(matches.next().is_none());
        assert_eq!(alias.family, "Catalog Alias");
        assert_eq!(serde_json::to_value(alias).unwrap()["managed"], true);
        let regular = face_from(mono, 0).unwrap();
        assert_eq!(alias.axes, font_axes(&regular));
        assert_eq!(alias.features, feature_tags(&regular));
        assert_eq!(
            alias.styles.iter().map(|s| (s.weight, s.italic)).collect::<Vec<_>>(),
            [
                (100, false),
                (200, false),
                (300, false),
                (400, false),
                (400, true),
                (500, false),
                (600, false),
                (700, false),
                (800, false)
            ]
        );
    }

    #[test]
    fn variable_presets_respect_a_competing_static_face() {
        let family = "Catalog Variable Plus Bold";
        register(family, include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf"), 0, None).unwrap();
        register(family, include_bytes!("../../../fixtures/ds/fonts/Merriweather-Bold.ttf"), 0, None).unwrap();
        let alias = with_registered_fonts(vec![]).into_iter().find(|f| f.family == family).unwrap();
        // The static 700 face also wins for 600 and 800. Neither weight is reachable.
        assert_eq!(alias.styles.iter().map(|s| s.weight).collect::<Vec<_>>(), [100, 200, 300, 400, 500, 700]);
    }

    #[test]
    fn layout_tables_list_their_feature_tags() {
        // GSUB header (FeatureList at 10), then 2 records: liga, ss01; malformed tables give none.
        let mut t = vec![0, 1, 0, 0, 0, 0, 0, 10, 0, 0, 0, 2];
        t.extend(b"liga\0\0ss01\0\0");
        assert_eq!(layout_table_features(&t), vec!["liga", "ss01"]);
        assert!(layout_table_features(&t[..5]).is_empty());
        assert!(layout_table_features(&[0, 1, 0, 0, 0, 0, 0xff, 0xff]).is_empty());
    }

    #[test]
    fn the_fingerprint_changes_when_fonts_are_added_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let fonts = dir.path().join("fonts");
        std::fs::create_dir_all(fonts.join("google")).unwrap();
        let fp = || fingerprint_of(vec![fonts.clone()]);
        let empty = fp();
        assert_eq!(fp(), empty, "stable while nothing changes");
        // Directory times have whole-second resolution on some filesystems.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(fonts.join("google/New.ttf"), b"not really a font").unwrap();
        let added = fp();
        assert_ne!(added, empty, "a font file in a subfolder");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::remove_file(fonts.join("google/New.ttf")).unwrap();
        assert_ne!(fp(), added, "removing it");
        assert_eq!(
            fingerprint_of(vec![dir.path().join("missing")]),
            fingerprint_of(vec![]),
            "missing folders count as empty"
        );
    }

    #[test]
    fn one_font_manager_serves_every_call_until_the_system_fonts_change() {
        // The same native manager (`RCHandle` is a transparent pointer to it).
        let same = |a: &FontMgr, b: &FontMgr| unsafe {
            std::mem::transmute_copy::<FontMgr, usize>(a) == std::mem::transmute_copy::<FontMgr, usize>(b)
        };
        // Other tests may invalidate meanwhile: compare only within one system generation.
        let system = || SYSTEM_GENERATION.load(Ordering::Acquire);
        let g = system();
        let a = font_mgr();
        let fonts = generation();
        // Registering a font changes what text uses, but not the system's fonts.
        register("Shared Manager Test", crate::text::BUNDLED_FONT, 0, None).unwrap();
        assert!(generation() > fonts);
        let b = font_mgr();
        if system() == g {
            assert!(same(&a, &b), "one manager for registering, measuring and drawing");
        }
        invalidate();
        assert!(!same(&a, &font_mgr()), "installed fonts: a fresh manager rescans them");
    }

    #[test]
    fn invalidating_moves_the_generation() {
        let g = generation();
        invalidate();
        assert!(generation() > g);
    }
}
