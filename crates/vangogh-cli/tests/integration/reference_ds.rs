//! The reference design system file (P5 5.15) is what its script makes: running
//! `fixtures/ds/build.vangogh-script` again gives the checked-in `fixtures/ds/reference-ds.vangogh`
//! byte for byte (the script's fonts are registered, so the machine's fonts don't matter).

#[path = "../reference_ds/modes.rs"]
mod modes;

use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::Command;

#[test]
fn the_reference_design_system_regenerates_byte_for_byte() {
    let ds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("reference-ds.vangogh");
    let run = Command::new(env!("CARGO_BIN_EXE_vangogh"))
        .arg("script")
        .arg(ds.join("build.vangogh-script"))
        .arg(&out)
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let made = std::fs::read(&out).unwrap();
    let checked_in = std::fs::read(ds.join("reference-ds.vangogh")).unwrap();
    assert!(made == checked_in, "fixtures/ds/reference-ds.vangogh is stale: regenerate it with `vangogh script`");

    // The exit numbers it is measured by: no lint errors or warnings (its notes are contrast
    // that only instances can verify: the mains are see-through), every colour bound, nothing
    // detached.
    let check = Command::new(env!("CARGO_BIN_EXE_vangogh"))
        .args(["ds-check", "--json", "--fonts"])
        .arg(ds.join("fonts"))
        .arg(&out)
        .output()
        .unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    let v: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!((v["lint"]["errors"].clone(), v["lint"]["warnings"].clone()), (0.into(), 0.into()), "{v}");
    assert_eq!(v["boundColorShare"], 1.0);
    assert_eq!(v["metrics"]["detached"], 0);
}

/// The 20 screens (P5 5.15) are what their script makes on the design system as a library, and
/// meet the exit: library share ≥ 95 %, every colour bound, no lint errors, nothing detached. The
/// one warning is explained: the first Python block of S06 is wider than the 38 rem reading
/// column, and code blocks scroll instead of wrapping (SPEC C29), so a still frame cuts it.
#[test]
fn the_twenty_screens_regenerate_byte_for_byte_and_meet_the_exit() {
    let ds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("app-20.vangogh");
    let run = Command::new(env!("CARGO_BIN_EXE_vangogh"))
        .arg("script")
        .arg(ds.join("app-20.vangogh-script"))
        .arg(&out)
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    // Keep the deterministic output check without tracking another 9 MiB of generated JSON.
    let digest = Sha256::digest(std::fs::read(&out).unwrap());
    assert_eq!(format!("{digest:x}"), "f7bc3297bf2cdfcdf9ce4f7351d5ab3a84169461ff38e1d0c22a2711f7b85e71");
    modes::check(&ds, &out);

    let check = Command::new(env!("CARGO_BIN_EXE_vangogh"))
        .args(["ds-check", "--json", "--fonts"])
        .arg(ds.join("fonts"))
        .arg(&out)
        .output()
        .unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    let v: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert!(v["libraryShare"].as_f64().unwrap() >= 0.95, "{}", v["libraryShare"]);
    assert_eq!(v["boundColorShare"], 1.0);
    assert_eq!((v["lint"]["errors"].clone(), v["lint"]["warnings"].clone()), (0.into(), 1.into()), "{}", v["lint"]);
    assert_eq!(v["metrics"]["detached"], 0);
    let screens =
        Command::new(env!("CARGO_BIN_EXE_vangogh")).args(["find", "--kind", "screen"]).arg(&out).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&screens.stdout).lines().count(), 20);
}
