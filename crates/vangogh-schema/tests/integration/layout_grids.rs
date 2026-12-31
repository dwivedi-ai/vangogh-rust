//! Layout grid bands shared with the web (P4.5b): where a frame's columns or rows fall. The web's
//! `canvas/LayoutGrids.tsx` `gridBands` runs the same cases (`tests/fixtures/layout-grids.json`);
//! `BLESS=1` rewrites the expected results from this side.

use serde_json::{Value, json};
use vangogh_schema::LayoutGrid;

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/layout-grids.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let grid: LayoutGrid = serde_json::from_value(c["grid"].clone()).unwrap();
        assert!(grid.problem().is_none(), "{c}");
        let got = json!(grid.bands(c["extent"].as_f64().unwrap()));
        if bless {
            c["expect"] = got;
        } else {
            assert_eq!(got, c["expect"], "{c}");
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}
