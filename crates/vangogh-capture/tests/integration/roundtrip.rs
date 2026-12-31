//! The spike-2 oracle end to end (needs Node, the repo's playwright-core and Playwright's
//! cached Chromium, so it's ignored by default):
//! `cargo test -p vangogh-capture --release --test integration roundtrip:: -- --ignored --nocapture`
//! (`vangogh-lens roundtrip --cases 10000` runs the long version.)

#[test]
#[ignore]
fn random_auto_layout_trees_round_trip_through_chrome() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("lens-roundtrip");
    let r = vangogh_capture::roundtrip::run(500, 125, 7, &dir, 4, &[]).expect("round trip runs");
    eprintln!("{r:?}");
    assert_eq!(r.total, 500);
    // 1 in 10 000 known: a wrapping row whose item overflows (see the spike results).
    assert!(r.ok as f64 >= r.total as f64 * 0.998, "{r:?}");
}
