//! Image paint maths shared with the web (P3.4b, CAT.3): where a (turned) picture lands for each
//! scale mode, and the adjustments' colour matrix and tone curve. The web's `editor/images.ts`
//! runs the same cases (`tests/fixtures/image-paint.json`); `BLESS=1` rewrites the expected
//! results from this side.

use serde_json::{Value, json};
use vangogh_schema::{ImageFilters, ImageScaleMode, Rect, image_placement};

fn round(v: f64) -> f64 {
    let r = (v * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

fn result(c: &Value) -> Value {
    match c["kind"].as_str().unwrap() {
        "placement" => {
            let mode: ImageScaleMode = serde_json::from_value(c["mode"].clone()).unwrap();
            let f = |k: &str| c[k].as_f64().unwrap();
            let crop: Option<Rect> = serde_json::from_value(c["crop"].clone()).unwrap();
            let t = image_placement(mode, (f("iw"), f("ih")), (f("w"), f("h")), f("scale"), crop, f("rotation"));
            json!([t.a, t.b, t.c, t.d, t.e, t.f].map(round))
        }
        "filters" => {
            let f: ImageFilters = serde_json::from_value(c["filters"].clone()).unwrap();
            let m: Vec<f64> = f.color_matrix().iter().map(|v| round(*v as f64)).collect();
            let t: Vec<f64> = f.tone_table(9).into_iter().map(round).collect();
            json!({"matrix": m, "tone": t})
        }
        k => panic!("unknown case kind {k}"),
    }
}

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/image-paint.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let got = result(c);
        if bless {
            c["expect"] = got;
        } else {
            // f32 matrices: compare to 1e-5.
            let close = |a: &Value, b: &Value| -> bool {
                match (a, b) {
                    (Value::Array(x), Value::Array(y)) => {
                        x.len() == y.len() && x.iter().zip(y).all(|(p, q)| close_num(p, q))
                    }
                    (Value::Object(_), Value::Object(_)) => ["matrix", "tone"].iter().all(|k| {
                        a[k].as_array().unwrap().iter().zip(b[k].as_array().unwrap()).all(|(p, q)| close_num(p, q))
                    }),
                    _ => a == b,
                }
            };
            assert!(close(&got, &c["expect"]), "{c}: got {got}");
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}

fn close_num(a: &Value, b: &Value) -> bool {
    (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-5
}

#[test]
fn adjustments_behave() {
    let neutral = ImageFilters::default();
    assert!(neutral.is_neutral());
    let id = neutral.color_matrix();
    assert_eq!(id[0], 1.0);
    assert_eq!(id[4], 0.0);
    assert_eq!(neutral.tone(0.3), 0.3);
    // Exposure +1 doubles; contrast −1 flattens to mid-grey; saturation −1 is grey.
    assert_eq!(ImageFilters { exposure: 1.0, ..neutral }.color_matrix()[0], 2.0);
    let flat = ImageFilters { contrast: -1.0, ..neutral }.color_matrix();
    assert_eq!((flat[0], flat[4]), (0.0, 0.5));
    let grey = ImageFilters { saturation: -1.0, ..neutral }.color_matrix();
    assert!((grey[0] - 0.2126).abs() < 1e-6 && (grey[5] - 0.2126).abs() < 1e-6);
    // Shadows lift the darks, black and white stay.
    let lifted = ImageFilters { shadows: 1.0, ..neutral };
    assert!(lifted.tone(0.25) > 0.3);
    assert_eq!((lifted.tone(0.0), lifted.tone(1.0)), (0.0, 1.0));
    assert!(!ImageFilters { tint: 1.5, ..neutral }.is_valid());
}
