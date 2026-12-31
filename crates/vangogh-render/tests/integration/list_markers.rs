//! List markers: the web's `listMarkers` (`apps/web/src/editor/doc/richText.ts`) runs the same
//! cases (`tests/fixtures/list-markers.json`; H1 D12). `BLESS=1` rewrites the expected markers.

use serde_json::{Value, json};
use vangogh_schema::{ParagraphStyle, TextData};

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/list-markers.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let paragraphs: Vec<ParagraphStyle> = serde_json::from_value(c["paragraphs"].clone()).unwrap();
        let t = TextData { characters: c["characters"].as_str().unwrap().into(), paragraphs, ..TextData::default() };
        let got = json!(vangogh_render::list_markers(&t));
        if bless {
            c["markers"] = got;
        } else {
            assert_eq!(got, c["markers"], "{}", c["name"]);
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}
