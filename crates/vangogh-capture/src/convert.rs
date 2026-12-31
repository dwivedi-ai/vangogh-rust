//! One screen at a time (Slice A streaming): a capture the driver just finished (`--stream`'s
//! `capture` event) → the layers of one screen, ready to be added to a file by a command, with
//! the images and fonts it uses. [`project::build`](crate::project::build) does the same for a
//! whole capture folder at once (the CLI).
//!
//! A [`Converter`] keeps what screens share (registered web fonts, the fonts Chrome reported,
//! image sizes); it registers fonts with the renderer, so a run's screens are converted on one
//! thread (font faces for baseline placement are kept per thread).

use crate::assets::Assets;
use crate::build::{Builder, Options};
use crate::doc::{Emitter, ScreenSpec, device_for, subtree};
use crate::fonts::{FontFile, FontResolver};
use crate::snapshot::Page;
use std::path::{Path, PathBuf};
use std::time::Instant;
use vangogh_schema::{Device, Node};

pub struct Converter {
    dir: PathBuf,
    fonts: FontResolver,
    assets: Assets,
    pub auto_layout: bool,
}

/// A converted screen.
pub struct Screen {
    /// The screen frame first, then every layer under it (parents before children); the frame's
    /// transform is page-space at (0, 0), its `screen.device` set from the width.
    pub nodes: Vec<Node>,
    pub device: Device,
    pub width: f64,
    pub height: f64,
    /// Image blobs it uses (hashes; the bytes are in the capture's `blobs/`).
    pub images: Vec<String>,
    /// Font families its text uses.
    pub fonts: Vec<String>,
    /// Flex/grid/flow containers kept as auto layout, of those inferred.
    pub auto_layout: Option<(usize, usize)>,
    /// Converting it (parse, box tree, auto layout inference and verification, layout), ms.
    pub ms: f64,
}

/// `"Home"`, `"pricing"`, `"blog/hello"`: the screen's name for a route.
pub fn route_name(route: &str) -> String {
    let t = route.trim_matches('/');
    if t.is_empty() { "Home".into() } else { t.to_string() }
}

impl Converter {
    /// For the capture folder `dir` (`--out` of the driver).
    pub fn new(dir: impl Into<PathBuf>, auto_layout: bool) -> Converter {
        crate::project::install_text_measurer();
        let dir = dir.into();
        let assets = Assets::new(dir.join("blobs"));
        Converter { dir, fonts: FontResolver::default(), assets, auto_layout }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whose capture this is (a codebase): its web fonts own their family names against other
    /// codebases' (see [`crate::fonts::admit`]).
    pub fn set_origin(&mut self, origin: impl Into<String>) {
        self.fonts = FontResolver::for_origin(origin);
    }

    /// The web font files registered for the first time, and why others weren't used, since the
    /// last call.
    pub fn take_fonts(&mut self) -> (Vec<crate::fonts::NewFace>, Vec<String>) {
        (self.fonts.take_new(), self.fonts.take_notes())
    }

    /// Register web font files the driver downloaded (`<dir>/fonts/`); returns how many.
    pub fn add_fonts(&mut self, files: &[FontFile]) -> usize {
        self.fonts.register_files(&self.dir.join("fonts"), files)
    }

    /// Convert the capture `file` (relative to the folder) of `route` at `width`.
    pub fn screen(&mut self, route: &str, width: f64, file: &str) -> anyhow::Result<Screen> {
        let t0 = Instant::now();
        let page = Page::parse(&std::fs::read_to_string(self.dir.join(file))?)?;
        self.fonts.add_platform(&page.file.fonts);
        let mut b = Builder::new(
            &page,
            &mut self.assets,
            &self.fonts,
            Options { keep_structure: self.auto_layout, ..Default::default() },
        );
        let mut tree = b.screen();
        let al = self.auto_layout.then(|| crate::autolayout::infer(&page, &mut tree));
        let device = device_for(width);
        let mut em = Emitter::new("Screens");
        let name = format!("{} · {}", route_name(route), device_label(device));
        let id = em.screen(ScreenSpec { name, tree: &tree, at: (0.0, 0.0), device, variant_of: None });
        let doc = em.finish()?;
        let mut images = vec![];
        let mut fonts = vec![];
        for (r, _) in doc.refs() {
            match r {
                vangogh_doc::Ref::Image(h) if !images.contains(h) => images.push(h.clone()),
                vangogh_doc::Ref::Font(f) if !fonts.contains(f) => fonts.push(f.clone()),
                _ => {}
            }
        }
        let nodes: Vec<Node> = subtree(&doc, id).into_iter().filter_map(|n| doc.get(n).cloned()).collect();
        let root = &nodes[0];
        Ok(Screen {
            device,
            width: root.size.w,
            height: root.size.h,
            images,
            fonts,
            auto_layout: al.map(|a| (a.kept, a.containers)),
            ms: t0.elapsed().as_secs_f64() * 1000.0,
            nodes,
        })
    }

    /// The bytes of a blob the capture saved.
    pub fn blob(&self, hash: &str) -> Option<Vec<u8>> {
        self.assets.read(hash)
    }
}

pub fn device_label(d: Device) -> &'static str {
    match d {
        Device::Desktop => "Desktop",
        Device::Tablet => "Tablet",
        Device::Phone => "Phone",
        Device::Custom => "Custom",
    }
}
