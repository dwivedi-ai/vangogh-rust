use super::*;

/// `arrow` on a <Line>: start, end, both or none.
pub(super) fn line_caps(a: &Attrs) -> Result<Option<LineData>, CommandError> {
    let Some(arrow) = a.str("arrow")? else { return Ok(None) };
    if !matches!(arrow.as_str(), "" | "start" | "end" | "both" | "none") {
        return Err(err(a.pos_of("arrow"), "arrow is start, end, both or none"));
    }
    let cap = |on: bool| if on { LineCap::Arrow } else { LineCap::None };
    Ok(Some(LineData {
        start_cap: cap(arrow == "start" || arrow == "both"),
        end_cap: cap(arrow == "end" || arrow == "both"),
    }))
}

/// `op` on a <Boolean>: union, subtract, intersect or exclude.
pub(super) fn boolean_op(a: &Attrs) -> Result<Option<vangogh_schema::BooleanOperation>, CommandError> {
    a.keyword("op", "union, subtract, intersect or exclude")
}

/// `d` and `fillRule` on a <Vector>: the path is in the layer's own coordinates with its origin
/// at x/y, so the layer moves to the path's bounds and takes their size (unless w/h are given).
pub(super) fn vector_attrs(a: &Attrs, n: &mut Node, source: &str) -> Result<(), CommandError> {
    let rule = match a.str("fillRule")?.as_deref() {
        None => None,
        Some("nonzero") => Some(vangogh_schema::WindingRule::Nonzero),
        Some("evenodd") => Some(vangogh_schema::WindingRule::Evenodd),
        Some(other) => {
            return Err(err(a.pos_of("fillRule"), format!("fillRule is nonzero or evenodd (not {other:?})")));
        }
    };
    // The outline summarizes long paths as counts: echoing them back keeps the path.
    for (name, count) in [
        ("vertices", n.vector.as_ref().map(|v| v.vertices.len())),
        ("segments", n.vector.as_ref().map(|v| v.segments.len())),
    ] {
        if let Some(c) = a.num(name)?
            && Some(c) != count.map(|c| c as f64)
        {
            return Err(err(a.pos_of(name), format!("{name} only summarizes the path; give d to change it")));
        }
    }
    if let Some(d) = a.str("d")? {
        let net = crate::vector::network_from_d(&d, rule.unwrap_or_default())
            .map_err(|e| parser::path_error(source, a.pos_of("d"), e))?;
        let (net, b) = net.normalized();
        n.vector = Some(net);
        n.transform = n.transform.mul(&Affine::translate(b.x, b.y));
        n.size = Size::new(a.dim("w")?.0.unwrap_or(b.w), a.dim("h")?.0.unwrap_or(b.h));
    } else if let (Some(r), Some(v)) = (rule, n.vector.as_mut()) {
        v.regions.iter_mut().for_each(|g| g.winding_rule = r);
    }
    Ok(())
}

/// Shape geometry attributes: `smoothing` (rect/frame corner smoothing, 0–1 or a percentage),
/// `start`/`sweep` (degrees) and `ratio` (0–1) on an <Ellipse> arc, `startCap`/`endCap` on
/// lines and vectors (a vector's start and end are the first and last points of its path), and
/// `radius` on a <Vector> (every point's corner radius).
pub(super) fn shape_attrs(a: &Attrs, n: &mut Node) -> Result<(), CommandError> {
    let share = |name: &str| -> Result<Option<f64>, CommandError> {
        let v = match a.str(name)? {
            Some(s) if s.trim_end().ends_with('%') => {
                s.trim_end().trim_end_matches('%').trim().parse::<f64>().ok().map(|p| p / 100.0)
            }
            Some(_) => a.num(name).ok().flatten(),
            None => return Ok(None),
        };
        match v {
            Some(v) if (0.0..=1.0).contains(&v) => Ok(Some(v)),
            _ => Err(err(a.pos_of(name), format!("{name} is 0–1 or a percentage like \"60%\""))),
        }
    };
    if let Some(s) = share("smoothing")? {
        n.corner_smoothing = (s > 0.0).then_some(s);
    }
    if let Some(v) = a.str("layoutGrid")? {
        let grids = vangogh_schema::parse_grids_css(&v).map_err(|m| err(a.pos_of("layoutGrid"), m))?;
        n.layout_grids = (!grids.is_empty()).then_some(grids);
    }
    if n.kind == NodeKind::Ellipse && (a.has("start") || a.has("sweep") || a.has("ratio")) {
        let cur = n.arc.unwrap_or(vangogh_schema::ArcData {
            starting_angle: 0.0,
            ending_angle: std::f64::consts::TAU,
            inner_radius: 0.0,
        });
        let start = a.num("start")?.map_or(cur.starting_angle, f64::to_radians);
        let sweep = a.num("sweep")?.map_or(cur.ending_angle - cur.starting_angle, f64::to_radians);
        if sweep.abs() > std::f64::consts::TAU + 1e-9 {
            return Err(err(a.pos_of("sweep"), "sweep is at most 360 degrees either way"));
        }
        let ratio = share("ratio")?.unwrap_or(cur.inner_radius);
        if ratio >= 1.0 {
            return Err(err(a.pos_of("ratio"), "ratio is below 1"));
        }
        let arc = vangogh_schema::ArcData { starting_angle: start, ending_angle: start + sweep, inner_radius: ratio };
        n.arc = (!arc.is_full()).then_some(arc);
    }
    let caps = "none, arrow, triangleArrow, reversedTriangle, circleArrow, diamondArrow, round or square";
    let (start, end) = (a.keyword("startCap", caps)?, a.keyword("endCap", caps)?);
    if let Some(l) = n.line.as_mut() {
        l.start_cap = start.unwrap_or(l.start_cap);
        l.end_cap = end.unwrap_or(l.end_cap);
    }
    if let Some(v) = n.vector.as_mut() {
        let last = v.vertices.len().saturating_sub(1);
        for (i, c) in [(0, start), (last, end)] {
            if let (Some(c), Some(p)) = (c, v.vertices.get_mut(i)) {
                p.cap = (c != LineCap::None).then_some(c);
            }
        }
        // A vector's radius rounds its points (Figma's vector corner radius).
        if n.corner_radius > 0.0 || a.has("radius") {
            let r = std::mem::take(&mut n.corner_radius);
            v.vertices.iter_mut().for_each(|p| p.corner_radius = (r > 0.0).then_some(r));
        }
    }
    Ok(())
}

/// `points` and `inner` on a <Polygon>/<Star>.
pub(super) fn polygon_attrs(
    a: &Attrs,
    kind: NodeKind,
    current: Option<vangogh_schema::PolygonData>,
) -> Result<vangogh_schema::PolygonData, CommandError> {
    let points = match a.num("points")? {
        Some(p) if p.fract() == 0.0 && p >= 0.0 => Some(p as u32),
        Some(_) => return Err(err(a.pos_of("points"), "points is a whole number")),
        None => None,
    };
    let inner = a.num("inner")?;
    crate::polygon::polygon_data(kind, current, points, inner).map_err(|m| {
        let at = a.pos_of(if inner.is_some() && !m.starts_with("point") { "inner" } else { "points" });
        err(at, m)
    })
}
