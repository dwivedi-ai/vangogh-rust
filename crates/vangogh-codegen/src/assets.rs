//! The files a code download carries besides the code: the design's images, and the font files
//! it may share. The code refers to them by path ([`assets`]); whoever builds the download (the
//! server) finds their bytes, says which fonts may be shared ([`Options::fonts`],
//! [`Options::unshared_fonts`]) and gives each image's file type ([`Options::image_types`]).

use crate::ir::{IrDocument, IrNode, IrPaint};
use crate::names::css_string;
use crate::{Options, Target};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use ts_rs::TS;

/// A face the code's text uses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FontUse {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

/// A font file the download includes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FontFile {
    pub family: String,
    /// The weights it covers: `[w, w]` for a static face, the weight axis's range for a
    /// variable one.
    pub weight: [u16; 2],
    pub italic: bool,
    /// File name without its extension (`Geist-Regular`): letters, digits and `-`.
    pub stem: String,
    /// `ttf`, `otf`, `woff2` or `woff`.
    pub ext: String,
    /// The default of its optical-size axis (`opsz`), when it has one. The canvas keeps it there;
    /// apps and browsers would follow the text's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub optical_size: Option<f64>,
    /// The pairs in its old-style kerning table's largest part, when more than such a part can
    /// hold (10,922): Chrome drops that table from a font it downloads, so a page isn't kerned
    /// with this file where the canvas is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub oversized_kerning: Option<usize>,
}

impl FontFile {
    /// Said beside the file's `@font-face` when its kerning is lost in a browser.
    pub fn kerning_note(&self) -> Option<String> {
        self.oversized_kerning.map(|pairs| {
            format!(
                "Chrome sets {} without kerning from this file: its kerning table holds {pairs} pairs in one \
                 part, more than the 10922 a part can hold, and Chrome drops it. The canvas kerns it.",
                self.family
            )
        })
    }
}

/// A font the design uses that the download doesn't include.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FontNotice {
    pub family: String,
    /// Why, as a clause: "its licence doesn't allow sharing".
    pub reason: String,
    /// Where to get it (a web address), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
}

/// What an asset's bytes are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AssetSource {
    /// An image by its blob hash.
    Image { hash: String },
    /// [`Options::fonts`]`[index]`.
    Font { index: usize },
}

/// A file the code refers to, and where it goes in the download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub path: String,
    pub source: AssetSource,
}

/// Every node of the document: its tree and its component definitions.
fn nodes(ir: &IrDocument) -> Vec<&IrNode> {
    let mut out = vec![];
    let roots = std::iter::once(&ir.root).chain(ir.components.iter().flat_map(|d| d.variants.iter().map(|v| &v.root)));
    for root in roots {
        root.walk(&mut |n| out.push(n));
    }
    out
}

/// The faces the text uses (each layer's and each run's), sorted.
pub fn font_uses(ir: &IrDocument) -> Vec<FontUse> {
    let mut out = BTreeSet::new();
    for n in nodes(ir) {
        let (Some(t), Some(text)) = (&n.style.text, &n.text) else { continue };
        let base = FontUse { family: t.font_family.clone(), weight: t.font_weight, italic: t.italic };
        if text.pieces().iter().any(|(_, s)| s.is_none()) {
            out.insert(base.clone());
        }
        for r in &text.runs {
            let s = &r.style;
            out.insert(FontUse {
                family: s.font_family.clone().unwrap_or_else(|| base.family.clone()),
                weight: s.font_weight.unwrap_or(base.weight),
                italic: s.italic.unwrap_or(base.italic),
            });
        }
    }
    out.into_iter().collect()
}

/// The images the design shows (image layers, image fills and strokes), by hash, sorted.
pub fn image_hashes(ir: &IrDocument) -> Vec<String> {
    let mut out = BTreeSet::new();
    let paints = |ps: &[IrPaint], out: &mut BTreeSet<String>| {
        for p in ps {
            if let IrPaint::Image { hash, .. } = p {
                out.insert(hash.clone());
            }
        }
    };
    for n in nodes(ir) {
        if let Some(i) = &n.image {
            out.insert(i.hash.clone());
        }
        paints(&n.style.fills, &mut out);
        if let Some(s) = &n.style.stroke {
            paints(&s.paints, &mut out);
        }
        for r in n.text.iter().flat_map(|t| &t.runs) {
            paints(r.style.fills.as_deref().unwrap_or_default(), &mut out);
        }
    }
    out.into_iter().collect()
}

/// The files `target`'s code refers to (as [`crate::emit_files`] writes it with `opts`).
pub fn assets(ir: &IrDocument, target: Target, opts: &Options) -> Vec<Asset> {
    if target == Target::Ir {
        return vec![];
    }
    let images = image_hashes(ir)
        .into_iter()
        .map(|hash| Asset { path: image_path(target, &hash, opts), source: AssetSource::Image { hash } });
    let fonts = (0..opts.fonts.len())
        .filter(|&index| loads(target, &opts.fonts[index]))
        .map(|index| Asset { path: font_path(target, &opts.fonts[index]), source: AssetSource::Font { index } });
    images.chain(fonts).collect()
}

/// Whether `target` can load the font file: iOS (`UIAppFonts`) and Android font resources take
/// TrueType and OpenType files, not WOFF.
fn loads(target: Target, f: &FontFile) -> bool {
    !matches!(target, Target::SwiftUi | Target::Compose) || matches!(f.ext.as_str(), "ttf" | "otf")
}

/// The options as `target` sees them: a font file it can't load is named instead of shipped.
pub(crate) fn for_target(target: Target, opts: &Options) -> std::borrow::Cow<'_, Options> {
    if opts.fonts.iter().all(|f| loads(target, f)) {
        return std::borrow::Cow::Borrowed(opts);
    }
    let mut o = opts.clone();
    let (kept, left): (Vec<FontFile>, Vec<FontFile>) = o.fonts.drain(..).partition(|f| loads(target, f));
    o.fonts = kept;
    for f in left {
        if !o.unshared_fonts.iter().any(|n| n.family == f.family) && !o.fonts.iter().any(|k| k.family == f.family) {
            o.unshared_fonts.push(FontNotice {
                family: f.family,
                reason: format!("its file is {}, which apps can't load (they take TTF or OTF)", f.ext.to_uppercase()),
                source: None,
            });
        }
    }
    std::borrow::Cow::Owned(o)
}

/// An image's file name: its hash and type (`<hash>.png`; the hash alone when the type is unknown).
fn image_file(hash: &str, opts: &Options) -> String {
    match opts.image_types.get(hash) {
        Some(ext) => format!("{hash}.{ext}"),
        None => hash.to_string(),
    }
}

/// Where an image goes: next to the code under [`Options::asset_base`] on the web, under
/// `Assets/` for SwiftUI (to add to the asset catalog), as an Android drawable for Compose.
pub(crate) fn image_path(target: Target, hash: &str, opts: &Options) -> String {
    match target {
        Target::Compose => {
            let ext = opts.image_types.get(hash).map_or(String::new(), |e| format!(".{e}"));
            format!("res/drawable/{}{ext}", drawable(hash))
        }
        Target::SwiftUi => format!("Assets/{}", image_file(hash, opts)),
        _ => format!("{}{}", opts.asset_base, image_file(hash, opts)),
    }
}

/// An image's Android resource name (`R.drawable.<name>`).
pub(crate) fn drawable(hash: &str) -> String {
    format!("image_{}", hash.get(..12).unwrap_or(hash))
}

/// Where a font file goes: `fonts/` on the web, `Fonts/` for SwiftUI, an Android font resource
/// for Compose.
pub(crate) fn font_path(target: Target, f: &FontFile) -> String {
    match target {
        Target::Compose => format!("res/font/{}.{}", font_resource(f), f.ext),
        Target::SwiftUi => format!("Fonts/{}.{}", f.stem, f.ext),
        _ => format!("fonts/{}.{}", f.stem, f.ext),
    }
}

/// A font file's Android resource name (`R.font.<name>`): lowercase letters, digits and `_`,
/// starting with a letter.
pub(crate) fn font_resource(f: &FontFile) -> String {
    let name: String =
        f.stem.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if name.starts_with(|c: char| c.is_ascii_lowercase()) { name } else { format!("font_{name}") }
}

/// A font file's name stem: the family without spaces and its style (`Geist-Regular`,
/// `Inter-BoldItalic`, `Geist-Variable`).
pub fn font_stem(family: &str, weight: [u16; 2], italic: bool, weight_name: &str) -> String {
    let family: String = family.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let family = if family.is_empty() { "Font".to_string() } else { family };
    let style = if weight[0] != weight[1] {
        if italic { "VariableItalic".to_string() } else { "Variable".to_string() }
    } else {
        let w: String = weight_name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        match (w.as_str(), italic) {
            ("Regular", true) => "Italic".to_string(),
            (w, true) => format!("{w}Italic"),
            (w, false) => w.to_string(),
        }
    };
    format!("{family}-{style}")
}

/// The `@font-face` rules for the shipped fonts, `indent` spaces deep, after comments naming the
/// fonts left out; each block ends in a newline, blocks are a blank line apart, and the result is
/// empty when there are neither.
pub(crate) fn font_faces_css(opts: &Options, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut blocks = vec![];
    let notes: String = opts
        .unshared_fonts
        .iter()
        .map(|n| format!("{pad}/* {} */\n", crate::names::block_comment(&notice(n))))
        .collect();
    if !notes.is_empty() {
        blocks.push(notes);
    }
    for f in &opts.fonts {
        let format = match f.ext.as_str() {
            "otf" => "opentype",
            "ttf" => "truetype",
            other => other,
        };
        let weight = if f.weight[0] == f.weight[1] {
            f.weight[0].to_string()
        } else {
            format!("{} {}", f.weight[0], f.weight[1])
        };
        let src = font_path(Target::Html, f);
        let note =
            f.kerning_note().map(|n| format!("{pad}/* {} */\n", crate::names::block_comment(&n))).unwrap_or_default();
        blocks.push(format!(
            "{note}{pad}@font-face {{\n{pad}  font-family: {};\n{pad}  src: url({}) format({});\n{pad}  font-weight: {weight};\n{pad}  font-style: {};\n{pad}  font-display: swap;\n{pad}}}\n",
            css_string(&f.family),
            css_string(&src),
            css_string(format),
            if f.italic { "italic" } else { "normal" },
        ));
    }
    blocks.join("\n")
}

/// A sentence naming a font the download leaves out, and where to get it.
pub(crate) fn notice(n: &FontNotice) -> String {
    match &n.source {
        Some(s) => format!("Font \"{}\" is not included: {}. Get it from {s}.", n.family, n.reason),
        None => format!("Font \"{}\" is not included: {}.", n.family, n.reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(stem: &str, weight: [u16; 2]) -> FontFile {
        FontFile {
            family: "Geist".into(),
            weight,
            italic: false,
            stem: stem.into(),
            ext: "ttf".into(),
            optical_size: None,
            oversized_kerning: None,
        }
    }

    #[test]
    fn names_follow_each_platform() {
        assert_eq!(font_stem("Geist", [400, 400], false, "Regular"), "Geist-Regular");
        assert_eq!(font_stem("IBM Plex Sans", [700, 700], true, "Bold"), "IBMPlexSans-BoldItalic");
        assert_eq!(font_stem("Inter", [400, 400], true, "Regular"), "Inter-Italic");
        assert_eq!(font_stem("Geist", [100, 900], false, "Regular"), "Geist-Variable");
        assert_eq!(font_stem("Semi Bold", [600, 600], false, "Semi Bold"), "SemiBold-SemiBold");
        let f = file("Geist-Regular", [400, 400]);
        assert_eq!(font_path(Target::Html, &f), "fonts/Geist-Regular.ttf");
        assert_eq!(font_path(Target::SwiftUi, &f), "Fonts/Geist-Regular.ttf");
        assert_eq!(font_path(Target::Compose, &f), "res/font/geist_regular.ttf");
        assert_eq!(font_resource(&file("3D-Bold", [700, 700])), "font_3d_bold");
        let mut opts = Options::default();
        let hash = "ab".repeat(32);
        assert_eq!(image_path(Target::React, &hash, &opts), format!("assets/{hash}"));
        opts.image_types.insert(hash.clone(), "png".into());
        assert_eq!(image_path(Target::React, &hash, &opts), format!("assets/{hash}.png"));
        assert_eq!(image_path(Target::Compose, &hash, &opts), "res/drawable/image_abababababab.png");
        assert_eq!(image_path(Target::SwiftUi, &hash, &opts), format!("Assets/{hash}.png"));
    }

    #[test]
    fn font_faces_cover_weights_and_name_what_is_left_out() {
        let opts = Options {
            fonts: vec![file("Geist-Variable", [100, 900])],
            unshared_fonts: vec![FontNotice {
                family: "Brand Sans".into(),
                reason: "its licence doesn't allow sharing".into(),
                source: Some("https://example.com/brand".into()),
            }],
            ..Options::default()
        };
        let css = font_faces_css(&opts, 0);
        assert!(!css.contains("kerning"), "{css}");
        let mut kerned = opts.clone();
        kerned.fonts[0].oversized_kerning = Some(18_694);
        let note = "/* Chrome sets Geist without kerning from this file: its kerning table holds 18694 pairs in one \
                    part, more than the 10922 a part can hold, and Chrome drops it. The canvas kerns it. */\n@font-face {";
        assert!(font_faces_css(&kerned, 0).contains(note), "{}", font_faces_css(&kerned, 0));
        assert!(css.contains("@font-face {\n  font-family: \"Geist\";\n  src: url(\"fonts/Geist-Variable.ttf\") format(\"truetype\");\n  font-weight: 100 900;\n  font-style: normal;"), "{css}");
        assert!(css.contains("/* Font \"Brand Sans\" is not included: its licence doesn't allow sharing. Get it from https://example.com/brand. */"), "{css}");
    }
}
