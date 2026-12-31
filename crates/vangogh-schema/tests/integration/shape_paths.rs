//! Shape geometry shared with the web (P3.1b, P3.2b–d, P3.7a): smoothed corners, ellipse arcs,
//! end caps, per-point corner radii, open-end directions and dashed per-side strokes. The web's
//! `doc/shapePaths.ts` and `doc/vector.ts` run the same cases (`tests/fixtures/shape-paths.json`);
//! `BLESS=1` rewrites the expected results from this side.

use serde_json::{Value, json};
use vangogh_geometry::path::{parse_svg_path, to_svg_d};
use vangogh_schema::{
    ArcData, LineCap, RingRect, Size, StrokeWeights, VectorNetwork, WindingRule, cap_path, ellipse_arc_path,
    side_dash_lines, smooth_rect_path,
};

fn result(c: &Value) -> Value {
    let size = |c: &Value| Size::new(c["w"].as_f64().unwrap(), c["h"].as_f64().unwrap());
    match c["kind"].as_str().unwrap() {
        "smoothRect" => {
            let els = smooth_rect_path(size(c), c["radius"].as_f64().unwrap(), c["smoothing"].as_f64().unwrap());
            json!(els.map(|e| to_svg_d(&e)))
        }
        "ellipseArc" => {
            let arc: ArcData = serde_json::from_value(c["arc"].clone()).unwrap();
            json!(ellipse_arc_path(size(c), &arc).map(|e| to_svg_d(&e)))
        }
        "cap" => {
            let cap: LineCap = serde_json::from_value(c["cap"].clone()).unwrap();
            json!(cap_path(cap, c["weight"].as_f64().unwrap()).map(|(e, filled)| json!([to_svg_d(&e), filled])))
        }
        "network" => {
            // A path with per-point radii (`radii`, by vertex) and caps (`caps`, by vertex).
            let mut net =
                VectorNetwork::from_path(&parse_svg_path(c["d"].as_str().unwrap()).unwrap(), WindingRule::Nonzero);
            for (i, r) in c["radii"].as_array().into_iter().flatten().enumerate() {
                net.vertices[i].corner_radius = r.as_f64();
            }
            for (i, cap) in c["caps"].as_array().into_iter().flatten().enumerate() {
                net.vertices[i].cap = serde_json::from_value(cap.clone()).unwrap();
            }
            let r = net.rounded();
            let caps: Vec<Value> = r
                .end_caps()
                .iter()
                .map(|(p, d, cap)| json!([round(p.x), round(p.y), round(d.x), round(d.y), cap]))
                .collect();
            let fills: Vec<String> = r.fill_paths().iter().map(|(_, e)| to_svg_d(e)).collect();
            json!({"stroke": r.to_svg_d(), "fills": fills, "caps": caps})
        }
        "sideDashes" => {
            let outer: [f64; 4] = serde_json::from_value(c["outer"].clone()).unwrap();
            let w: StrokeWeights = serde_json::from_value(c["weights"].clone()).unwrap();
            let rect = RingRect { x: outer[0], y: outer[1], w: outer[2], h: outer[3], radii: [[0.0; 2]; 4] };
            json!(
                side_dash_lines(&rect, &w)
                    .iter()
                    .map(|(a, b, wt)| json!([round(a.x), round(a.y), round(b.x), round(b.y), round(*wt)]))
                    .collect::<Vec<_>>()
            )
        }
        k => panic!("unknown case kind {k}"),
    }
}

fn round(v: f64) -> f64 {
    let r = (v * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/shape-paths.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let got = result(c);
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

#[test]
fn smoothing_spreads_the_corner_and_keeps_the_box() {
    let plain = smooth_rect_path(Size::new(100.0, 100.0), 20.0, 0.0);
    assert!(plain.is_none(), "no smoothing: a plain rounded rect");
    let els = smooth_rect_path(Size::new(100.0, 100.0), 20.0, 0.6).unwrap();
    let b = vangogh_geometry::path::path_bounds(&els).unwrap();
    assert!((b.x).abs() < 1e-9 && (b.w - 100.0).abs() < 1e-9 && (b.h - 100.0).abs() < 1e-9, "{b:?}");
    // The curve starts (1 + 0.6) × 20 = 32 px from the corner along the top edge.
    let d = to_svg_d(&els);
    assert!(d.starts_with("M0 32 "), "{d}");
    // A radius that uses the whole side gives up smoothing first.
    assert!(smooth_rect_path(Size::new(100.0, 40.0), 20.0, 0.6).is_none());
}

#[test]
fn arcs_make_pies_and_rings() {
    let size = Size::new(100.0, 100.0);
    let full = ArcData { starting_angle: 0.0, ending_angle: std::f64::consts::TAU, inner_radius: 0.0 };
    assert!(ellipse_arc_path(size, &full).is_none());
    let pie = ArcData { ending_angle: std::f64::consts::FRAC_PI_2, ..full };
    let d = to_svg_d(&ellipse_arc_path(size, &pie).unwrap());
    // From 3 o'clock clockwise to 6 o'clock, then to the centre.
    assert!(d.starts_with("M100 50 C") && d.ends_with("L50 50 Z"), "{d}");
    let ring = ArcData { inner_radius: 0.5, ..full };
    let d = to_svg_d(&ellipse_arc_path(size, &ring).unwrap());
    assert_eq!(d.matches('M').count(), 2, "outer and inner ellipse: {d}");
}

#[test]
fn rounded_corners_insert_arcs_into_loops() {
    let mut net = VectorNetwork::from_path(&parse_svg_path("M0 0 L100 0 L100 100 Z").unwrap(), WindingRule::Nonzero);
    net.vertices[1].corner_radius = Some(10.0);
    net.validate().unwrap();
    let r = net.rounded();
    r.validate().unwrap();
    assert_eq!((r.vertices.len(), r.segments.len()), (4, 4));
    assert_eq!(r.regions[0].loops[0].len(), 4, "the arc joins the loop");
    // A 90° corner: the arc meets each side 10 px from the corner.
    assert_eq!((r.vertices[1].x, r.vertices[1].y), (90.0, 0.0));
    assert!((r.vertices[3].x - 100.0).abs() < 1e-9 && (r.vertices[3].y - 10.0).abs() < 1e-9);
    // Too big a radius is held to half of each side.
    net.vertices[1].corner_radius = Some(1000.0);
    let r = net.rounded();
    assert!((r.vertices[1].x - 50.0).abs() < 1e-9);
    // Invalid radii are refused.
    net.vertices[1].corner_radius = Some(-1.0);
    assert!(net.validate().is_err());
}
