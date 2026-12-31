//! The 10k-layer benchmark document: the planted problems are all found (and only those), and
//! linting a screen alone reports exactly what the whole-file run reports for it.

#[path = "../../benches/common/scene.rs"]
mod scene;

use std::collections::BTreeMap;
use vangogh_lint::lint_report;

#[test]
fn ten_thousand_layers_with_planted_problems() {
    let doc = scene::with_system(scene::document(47));
    assert!(doc.len() >= 10_000, "{}", doc.len());
    let r = lint_report(&doc, None, &crate::common::scales(), &());
    let got: BTreeMap<&str, usize> = r.summary.by_rule.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    let screens = 47;
    let expected: BTreeMap<&str, usize> = [
        // Gray captions on cards 0, 9 and 18 of every screen.
        ("contrast/text", 3 * screens),
        // The close button and the 28 px reply buttons (cards 5, 11, 17).
        ("accessibility/tap-target", 4 * screens),
        // The close button has no role once the file has semantics.
        ("accessibility/missing-semantics", screens),
        // Card 3 is nudged down 1 px: the gaps around it become 13 and 11.
        ("consistency/off-scale-spacing", 2 * screens),
        // Card 7's 15 px caption.
        ("consistency/type-scale", screens),
        // Fills in token colors left unbound (every tenth layer by id).
        ("consistency/unbound-color", 338),
        // Card 4 at x 16.5.
        ("structure/off-pixel", screens),
        // Card 10's hidden highlight.
        ("structure/empty-or-hidden", screens),
        // "Frame 0", "Frame 10" and "Rectangle 1".
        ("naming/default-names", 3 * screens),
    ]
    .into_iter()
    .collect();
    assert_eq!(got, expected);
}

#[test]
fn a_scoped_run_matches_the_whole_file_run() {
    let doc = scene::with_system(scene::document(3));
    let p = ();
    let all = lint_report(&doc, None, &crate::common::scales(), &p).findings;
    for &screen in doc.children(doc.pages()[0]) {
        let scoped = lint_report(&doc, Some(&[screen]), &crate::common::scales(), &p).findings;
        let expected: Vec<_> = all.iter().filter(|f| f.screen_id == Some(screen)).cloned().collect();
        assert!(!scoped.is_empty());
        assert_eq!(scoped, expected);
    }
}
