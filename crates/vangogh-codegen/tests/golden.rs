//! Golden (snapshot) tests: every fixture × every target, compared byte for byte with the files
//! under `tests/golden/<fixture>/<target>/`. After an intended change, regenerate with
//!
//! ```sh
//! VANGOGH_UPDATE_GOLDEN=1 cargo test -p vangogh-codegen --test golden
//! ```
//!
//! and review the diff.

mod common;

use std::path::PathBuf;

use vangogh_codegen::{Options, Target, emit_files, lower};

#[test]
fn golden_outputs_match() {
    let update = std::env::var("VANGOGH_UPDATE_GOLDEN").is_ok_and(|v| v == "1");
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut failures = Vec::new();
    let mut checked = 0;
    for f in common::all() {
        let ir = lower(&f.doc, f.root, &f.provider).unwrap_or_else(|e| panic!("{}: {e}", f.name));
        for t in Target::ALL {
            let dir = base.join(f.name).join(t.name());
            for file in emit_files(&ir, t, &Options::default()) {
                let path = dir.join(&file.path);
                checked += 1;
                if update {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(&path, &file.contents).unwrap();
                    continue;
                }
                match std::fs::read_to_string(&path) {
                    Err(_) => failures.push(format!("{}: missing (run with VANGOGH_UPDATE_GOLDEN=1)", path.display())),
                    Ok(expected) if expected != file.contents => {
                        let line = expected
                            .lines()
                            .zip(file.contents.lines())
                            .position(|(a, b)| a != b)
                            .map(|i| i + 1)
                            .unwrap_or_else(|| expected.lines().count().min(file.contents.lines().count()) + 1);
                        failures.push(format!("{}: differs from line {line}", path.display()));
                    }
                    Ok(_) => {}
                }
            }
        }
    }
    assert!(checked >= 7 * 7, "every fixture × target emits files ({checked})");
    assert!(failures.is_empty(), "golden mismatches:\n{}", failures.join("\n"));
}
