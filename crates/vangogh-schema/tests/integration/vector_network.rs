//! Vector networks from SVG path data, shared with the web (`apps/web/src/editor/doc/vector.ts`
//! `networkFromPath`, `strokeD`, `fillPaths`; H1.MIRR): both run `tests/fixtures/vector-network.json`.
//! `BLESS=1` rewrites the expected results from this side.

use serde_json::{Value, json};
use vangogh_geometry::path::{parse_svg_path, to_svg_d};
use vangogh_schema::{VectorNetwork, WindingRule};

#[test]
fn shared_vector_network_cases() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/vector-network.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let rule: WindingRule = serde_json::from_value(c["rule"].clone()).unwrap();
        let net = VectorNetwork::from_path(&parse_svg_path(c["d"].as_str().unwrap()).unwrap(), rule);
        let fills: Vec<Value> =
            net.fill_paths().iter().map(|(r, els)| json!({ "rule": r, "d": to_svg_d(els) })).collect();
        let got = json!({ "network": net, "stroke": to_svg_d(&net.stroke_path()), "fills": fills });
        if bless {
            c["expect"] = got;
        } else {
            assert_eq!(got, c["expect"], "{}", c["name"]);
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}
