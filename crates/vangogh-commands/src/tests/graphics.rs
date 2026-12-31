//! Graphics features (WP-D: P3.1b–d, P3.2b–d): converting shapes on edit, per-point radii and
//! caps, corner smoothing, ellipse arcs, and their markup. `T::run` checks exact undo and redo.

use super::*;
use vangogh_schema::LineCap;

#[test]
fn editing_a_shapes_points_makes_it_a_vector_in_place() {
    let mut t = T::new();
    let r = t.rect(t.page(), 10.0, 20.0, 100.0, 50.0);
    t.run("node.setCornerRadius", json!({"ids": [r.to_string()], "radius": 8}));
    t.run("vector.setNetwork", json!({"id": r.to_string(), "path": "M0 0 L100 0 L100 50 Z"}));
    let n = t.doc.get(r).unwrap();
    assert_eq!(n.kind, NodeKind::Vector, "same id, now a vector");
    assert_eq!(n.corner_radius, 0.0);
    assert_eq!((n.transform.e, n.transform.f, n.size), (10.0, 20.0, Size::new(100.0, 50.0)));
    let e = t.run("shape.createEllipse", json!({"w": 40, "h": 40}))[0];
    t.run("ellipse.setArc", json!({"ids": [e.to_string()], "endingAngle": 180}));
    t.run("vector.setNetwork", json!({"id": e.to_string(), "path": "M0 0 L40 0 L20 20 Z"}));
    assert!(t.doc.get(e).unwrap().arc.is_none(), "the arc doesn't stay on the vector");
    let f = t.run("frame.create", json!({"x": 300, "w": 50, "h": 50}))[0];
    assert_eq!(t.err("vector.setNetwork", json!({"id": f.to_string(), "path": "M0 0 L1 1"})), "invalid_args");
}

#[test]
fn corner_smoothing_is_for_rectangles_and_frames() {
    let mut t = T::new();
    let r = t.rect(t.page(), 0.0, 0.0, 100.0, 100.0);
    t.run("node.setCornerSmoothing", json!({"ids": [r.to_string()], "smoothing": 0.6}));
    assert_eq!(t.doc.get(r).unwrap().corner_smoothing, Some(0.6));
    assert_eq!(t.err("node.setCornerSmoothing", json!({"ids": [r.to_string()], "smoothing": 0.6})), "no_op");
    assert_eq!(t.err("node.setCornerSmoothing", json!({"ids": [r.to_string()], "smoothing": 1.5})), "invalid_args");
    t.run("node.setCornerSmoothing", json!({"ids": [r.to_string()], "smoothing": 0}));
    assert_eq!(t.doc.get(r).unwrap().corner_smoothing, None, "0 is stored as no smoothing");
    let e = t.run("shape.createEllipse", json!({"w": 40, "h": 40}))[0];
    assert_eq!(t.err("node.setCornerSmoothing", json!({"ids": [e.to_string()], "smoothing": 0.6})), "invalid_args");
}

#[test]
fn ellipse_arcs_take_degrees_and_vanish_when_whole() {
    let mut t = T::new();
    let e = t.run("shape.createEllipse", json!({"w": 40, "h": 40}))[0];
    t.run(
        "ellipse.setArc",
        json!({"ids": [e.to_string()], "startingAngle": -90, "endingAngle": 180, "innerRadius": 0.5}),
    );
    let a = t.doc.get(e).unwrap().arc.unwrap();
    assert!((a.starting_angle + std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    assert!((a.ending_angle - std::f64::consts::PI).abs() < 1e-12);
    assert_eq!(a.inner_radius, 0.5);
    // Omitted values stay; a sweep is at most one turn.
    t.run("ellipse.setArc", json!({"ids": [e.to_string()], "endingAngle": 900}));
    let a = t.doc.get(e).unwrap().arc.unwrap();
    assert!((a.ending_angle - a.starting_angle - std::f64::consts::TAU).abs() < 1e-12 && a.inner_radius == 0.5);
    t.run("ellipse.setArc", json!({"ids": [e.to_string()], "innerRadius": 0}));
    assert_eq!(t.doc.get(e).unwrap().arc, None, "a whole turn without a hole is the plain ellipse");
    assert_eq!(t.err("ellipse.setArc", json!({"ids": [e.to_string()], "innerRadius": 1})), "invalid_args");
    let r = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    assert_eq!(t.err("ellipse.setArc", json!({"ids": [r.to_string()], "endingAngle": 90})), "invalid_args");
}

#[test]
fn markup_writes_arcs_smoothing_caps_and_point_radii() {
    let mut t = T::new();
    let ids = t.run(
        "markup.apply",
        json!({"markup": "<Ellipse w=100 h=100 start=-90 sweep=270 ratio=\"50%\"/>\
                          <Rect w=100 h=100 radius=20 smoothing=\"60%\"/>\
                          <Vector d=\"M0 0 L40 0 L40 40\" radius=6 startCap=\"triangleArrow\" endCap=\"arrow\"/>\
                          <Line x1=0 y1=0 x2=50 y2=0 endCap=\"circleArrow\"/>"}),
    );
    let get = |i: usize| t.doc.get(ids[i]).unwrap().clone();
    let arc = get(0).arc.unwrap();
    assert!((arc.ending_angle - arc.starting_angle - 1.5 * std::f64::consts::PI).abs() < 1e-12);
    assert_eq!(arc.inner_radius, 0.5);
    assert_eq!(get(1).corner_smoothing, Some(0.6));
    let v = get(2);
    let net = v.vector.as_ref().unwrap();
    assert_eq!(v.corner_radius, 0.0, "a vector's radius goes to its points");
    assert!(net.vertices.iter().all(|p| p.corner_radius == Some(6.0)));
    assert_eq!((net.vertices[0].cap, net.vertices[2].cap), (Some(LineCap::TriangleArrow), Some(LineCap::Arrow)));
    assert_eq!(get(3).line.unwrap().end_cap, LineCap::CircleArrow);
    // Patching changes only what is given.
    t.run("markup.apply", json!({"markup": format!("<Ellipse id=\"{}\" sweep=360 ratio=0/>", ids[0])}));
    assert_eq!(t.doc.get(ids[0]).unwrap().arc, None);
    for bad in ["<Rect w=1 h=1 smoothing=2/>", "<Ellipse w=1 h=1 ratio=1/>", "<Line endCap=\"wavy\"/>"] {
        assert_eq!(t.err("markup.apply", json!({"markup": bad})), "invalid_args", "{bad}");
    }
}

#[test]
fn scaling_scales_point_radii() {
    let mut t = T::new();
    let v = t.run("markup.apply", json!({"markup": "<Vector d=\"M0 0 L40 0 L40 40 Z\" radius=4/>"}))[0];
    t.run("node.scale", json!({"ids": [v.to_string()], "factor": 2}));
    let net = t.doc.get(v).unwrap().vector.clone().unwrap();
    assert!(net.vertices.iter().all(|p| p.corner_radius == Some(8.0)));
}
