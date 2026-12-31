// Bundle only the production editor. No source maps, directory serving or runtime disk access.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_BUNDLED_WEB").is_none() {
        return;
    }
    println!("cargo:rerun-if-env-changed=VANGOGH_WEB_DIST");
    let root = env::var_os("VANGOGH_WEB_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../apps/web/dist"));
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = vec![
        "index.html".to_owned(),
        "engine/vangogh_engine.wasm".into(),
        "engine/vangogh-engine.js".into(),
        "layout/vangogh_layout_bg.wasm".into(),
        "layout/vangogh_layout.js".into(),
    ];
    let assets = root.join("assets");
    assert!(!assets.is_symlink(), "Expected a Vite output directory");
    for item in fs::read_dir(assets).expect("Build the web app before enabling bundled-web") {
        let item = item.unwrap();
        let name = item.file_name().into_string().unwrap();
        if item.file_type().unwrap().is_file() && !name.starts_with('.') && !name.ends_with(".map") {
            files.push(format!("assets/{name}"));
        }
    }
    files.sort();
    let mut source = String::from("match path {\n");
    for name in files {
        let mime = match name.rsplit('.').next().unwrap() {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript",
            "css" => "text/css",
            "woff2" => "font/woff2",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "wasm" => "application/wasm",
            _ => panic!("Unknown production asset type: {name}"),
        };
        let path = root.join(&name);
        assert!(path.is_file() && !path.is_symlink(), "Missing or linked production asset {name}");
        source.push_str(&format!("{:?} => Some(({mime:?}, include_bytes!({path:?}))),\n", format!("/{name}")));
    }
    source.push_str("_ => None,\n}");
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("editor.rs"), source).unwrap();
}
