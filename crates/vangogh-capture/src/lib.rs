//! vanGogh Lens (docs/research/codebase-to-design.md): turn a running web app's screens into an
//! editable vanGogh design.
//!
//! The capture driver (`tools/vangogh-lens/lens.mjs`, headless Chrome) writes one CDP DOM snapshot
//! per route × breakpoint. This crate converts them: [`snapshot`] indexes a capture, [`build`]
//! makes a box tree (frames, shapes, images, text with fonts), [`autolayout`] infers auto layout
//! from flex/grid and keeps it only where `vangogh-layout` reproduces Chrome's boxes, [`doc`] emits
//! the vanGogh document, [`diff`] renders it with `vangogh-render` and compares it with Chrome's
//! screenshot.

mod adapters;
pub mod assets;
pub mod autolayout;
pub mod build;
pub mod convert;
pub mod css;
pub mod diff;
pub mod doc;
pub mod fonts;
pub mod probe;
pub mod project;
pub mod roundtrip;
pub mod run;
pub mod snapshot;

/// The capture driver script (`VANGOGH_LENS_DRIVER` overrides): `tools/vangogh-lens/lens.mjs`.
pub fn driver_path() -> std::path::PathBuf {
    std::env::var_os("VANGOGH_LENS_DRIVER")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/vangogh-lens/lens.mjs"))
}
