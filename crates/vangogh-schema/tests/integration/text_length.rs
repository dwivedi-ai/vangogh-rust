//! `TextLength` (px or % of the font size) and the web's mirror (`lengthPx`, `lengthEq`,
//! `scaledLength`, `lineHeightPx` in `apps/web/src/editor/doc/richText.ts`) run the same cases:
//! `tests/fixtures/text-length.json` (H1.MIRR).

use serde_json::{Value, json};
use vangogh_schema::{TextData, TextLength};

fn fixture() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/text-length.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn length(v: &Value) -> TextLength {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"))
}

#[test]
fn shared_length_cases() {
    let f = fixture();
    for c in f["lengths"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let l = length(&c["length"]);
        let px = l.px(c["fontSize"].as_f64().unwrap());
        assert!((px - c["px"].as_f64().unwrap()).abs() < 1e-9, "{name}: {px}");
        assert_eq!(l.scaled(3.0), length(&c["scaledBy3"]), "{name}: scaled by 3");
    }
    for c in f["equal"].as_array().unwrap() {
        assert_eq!(length(&c["a"]) == length(&c["b"]), c["equal"].as_bool().unwrap(), "{c}");
    }
}

#[test]
fn shared_line_height_cases() {
    for c in fixture()["lineHeight"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let mut t = json!({"characters": "Hi", "fontFamily": "Geist", "fontWeight": 400, "fontSize": 16,
            "letterSpacing": 0, "align": "left", "resize": "autoWidth"});
        if !c["lineHeight"].is_null() {
            t["lineHeight"] = c["lineHeight"].clone();
        }
        let t: TextData = serde_json::from_value(t).unwrap();
        assert_eq!(t.line_height_px(c["fontSize"].as_f64().unwrap()), c["px"].as_f64(), "{name}");
    }
}
