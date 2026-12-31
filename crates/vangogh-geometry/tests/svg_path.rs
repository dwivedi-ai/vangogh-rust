//! SVG path data, parsed and formatted: the web's `parseSvgPath` / `toSvgD` / `pathBounds`
//! (`apps/web/src/editor/doc/vectorPath.ts`) run the same cases (`tests/fixtures/svg-path.json`;
//! H1 D12). `BLESS=1` rewrites the expected results from this side.

use serde_json::{Value, json};
use vangogh_geometry::path::{parse_svg_path, path_bounds, to_svg_d};

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/svg-path.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let d = c["d"].as_str().unwrap().to_string();
        // `svg`: the path formatted back (null: the data doesn't parse); `bounds`: [x, y, w, h].
        let got = match parse_svg_path(&d) {
            Ok(els) => {
                let b = path_bounds(&els).map(|b| json!([b.x, b.y, b.w, b.h]));
                json!({ "svg": to_svg_d(&els), "bounds": b })
            }
            Err(_) => json!({ "svg": null, "bounds": null }),
        };
        if bless {
            c["svg"] = got["svg"].clone();
            c["bounds"] = got["bounds"].clone();
            continue;
        }
        assert_eq!(got["svg"], c["svg"], "{d}");
        let (gb, wb) = (got["bounds"].as_array(), c["bounds"].as_array());
        assert_eq!(gb.is_some(), wb.is_some(), "{d}: bounds");
        for (g, w) in gb.into_iter().flatten().zip(wb.into_iter().flatten()) {
            assert!((g.as_f64().unwrap() - w.as_f64().unwrap()).abs() < 1e-6, "{d}: bounds {gb:?} vs {wb:?}");
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}
