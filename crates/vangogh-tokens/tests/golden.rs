//! Golden (snapshot) tests: the fixture through every exporter, and the import fixtures in
//! `tests/fixtures/` through their importer, compared byte for byte with `tests/golden/*`. After an intended change, regenerate with
//!
//! ```sh
//! VANGOGH_UPDATE_GOLDEN=1 cargo test -p vangogh-tokens --test golden
//! ```
//!
//! and review the diff.

mod common;

use std::path::PathBuf;

use vangogh_tokens::*;

fn fixture(file: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(file)).unwrap()
}

fn outputs() -> Vec<(&'static str, String)> {
    let set = common::fixture();
    // The user's site theme (ankit-site `src/styles/global.css`, copied 2026-10-15; not modified).
    let site = from_css(&fixture("ankit-site.css"));
    let modes = from_css(&fixture("theme-modes.css"));
    let figma = from_figma_variables(&fixture("figma-variables.json"));
    let dark: ModeSelection = [("c:theme".to_string(), "2:1".to_string()), ("c:density".into(), "3:1".into())].into();
    let ok = |r: Result<String, Vec<Error>>| r.unwrap_or_else(|e| panic!("{}", join_errors(&e)));
    vec![
        ("tokens.json", ok(to_dtcg(&set))),
        ("tokens.css", ok(to_css(&set))),
        ("tailwind.css", ok(to_tailwind_v4(&set))),
        ("tailwind.config.js", ok(to_tailwind_v3(&set))),
        ("Tokens.swift", ok(to_swiftui(&set, &ModeSelection::new()))),
        ("TokensDark.swift", ok(to_swiftui(&set, &dark))),
        ("Theme.kt", ok(to_compose(&set, &ModeSelection::new(), "VanGoghTheme"))),
        ("ThemeDark.kt", ok(to_compose(&set, &dark, "VanGoghTheme"))),
        ("ankit-site.tokens.json", ok(site.clone().and_then(|s| to_dtcg(&s)))),
        ("theme-modes.tokens.json", ok(modes.clone().and_then(|s| to_dtcg(&s)))),
        ("theme-modes.css", ok(modes.and_then(|s| to_css(&s)))),
        ("figma-variables.tokens.json", ok(figma.and_then(|s| to_dtcg(&s)))),
    ]
}

#[test]
fn golden_outputs_match() {
    let update = std::env::var("VANGOGH_UPDATE_GOLDEN").is_ok_and(|v| v == "1");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut failures = Vec::new();
    for (file, contents) in outputs() {
        let path = dir.join(file);
        if update {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &contents).unwrap();
            continue;
        }
        match std::fs::read_to_string(&path) {
            Err(_) => failures.push(format!("{file}: missing (run with VANGOGH_UPDATE_GOLDEN=1)")),
            Ok(expected) if expected != contents => {
                let line = expected.lines().zip(contents.lines()).position(|(a, b)| a != b).map_or(0, |i| i + 1);
                failures.push(format!("{file}: differs from line {line}"));
            }
            Ok(_) => {}
        }
    }
    assert!(failures.is_empty(), "golden mismatches:\n{}", failures.join("\n"));
}

/// The golden DTCG file imports back to exactly the fixture (ids, modes, aliases, composites,
/// `$root`, code syntax, scopes, descriptions): DTCG export is lossless.
#[test]
fn golden_dtcg_imports_to_the_fixture() {
    let text =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/tokens.json")).unwrap();
    let set = from_dtcg(&text).unwrap_or_else(|e| panic!("{}", join_errors(&e)));
    assert_eq!(set, common::fixture());
}
