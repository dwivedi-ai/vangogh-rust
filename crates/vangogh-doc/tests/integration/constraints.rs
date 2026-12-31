//! Where a child goes when its frame is resized, by its constraints: the web's `constrainedBox`
//! (`apps/web/src/editor/doc/layout.ts`, live previews) runs the same cases
//! (`tests/fixtures/constraints.json`; H1 D12). `BLESS=1` rewrites the expected boxes.

use serde_json::{Value, json};
use vangogh_doc::layout::constrained_box;
use vangogh_geometry::{Rect, Size};
use vangogh_schema::Constraints;

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/constraints.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let old: Size = serde_json::from_value(c["old"].clone()).unwrap();
        let new: Size = serde_json::from_value(c["new"].clone()).unwrap();
        let bx: Rect = serde_json::from_value(c["box"].clone()).unwrap();
        let k: Constraints = serde_json::from_value(c["constraints"].clone()).unwrap();
        let r = constrained_box(old, new, bx, k);
        if bless {
            c["expect"] = json!(r);
        } else {
            let want: Rect = serde_json::from_value(c["expect"].clone()).unwrap();
            let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
            assert!(close(r.x, want.x) && close(r.y, want.y) && close(r.w, want.w) && close(r.h, want.h), "{c}: {r:?}");
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}
