//! Emscripten link settings for the browser module (ignored for native builds).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/sjlj_shim.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("emscripten") {
        return;
    }
    // Trampolines the prebuilt Skia's setjmp code imports (see the file's comment).
    cc::Build::new().file("src/sjlj_shim.c").compile("vangogh_sjlj_shim");
    let exports = [
        "_main",
        "_malloc",
        "_free",
        "_vangogh_init_gl",
        "_vangogh_resize",
        "_vangogh_load",
        "_vangogh_apply",
        "_vangogh_set_page",
        "_vangogh_set_view",
        "_vangogh_set_overrides",
        "_vangogh_set_suggestion",
        "_vangogh_suggestion_current",
        "_vangogh_set_preview",
        "_vangogh_set_outline",
        "_vangogh_set_canvas_color",
        "_vangogh_set_pixel_preview",
        "_vangogh_set_motion",
        "_vangogh_read_pixels",
        "_vangogh_frame",
        "_vangogh_last_error",
        "_vangogh_stats",
        "_vangogh_put_image",
        "_vangogh_missing_images",
        "_vangogh_text_geometry",
        "_vangogh_put_font",
        "_vangogh_reset_fonts",
        "_vangogh_missing_fonts",
        "_vangogh_missing_chars",
    ];
    for arg in [
        // Skia's prebuilt archive is C++: link libc++ (emcc only does that by default for em++).
        "-sDEFAULT_TO_CXX".to_string(),
        "-sMODULARIZE=1".to_string(),
        "-sEXPORT_ES6=1".to_string(),
        "-sEXPORT_NAME=createVanGoghEngine".to_string(),
        "-sENVIRONMENT=web".to_string(),
        "-sALLOW_MEMORY_GROWTH=1".to_string(),
        // Drawing recurses the layer tree (≤ vangogh_doc::MAX_TREE_DEPTH levels); Emscripten's 64 KB
        // default stack is far too small for that (H1 R2).
        "-sSTACK_SIZE=4MB".to_string(),
        "-sMAX_WEBGL_VERSION=2".to_string(),
        "-sMIN_WEBGL_VERSION=2".to_string(),
        "-sINVOKE_RUN=0".to_string(),
        format!("-sEXPORTED_FUNCTIONS=[{}]", exports.map(|e| format!("'{e}'")).join(",")),
        "-sEXPORTED_RUNTIME_METHODS=['GL','HEAPU8','UTF8ToString']".to_string(),
    ] {
        println!("cargo:rustc-link-arg={arg}");
    }
}
