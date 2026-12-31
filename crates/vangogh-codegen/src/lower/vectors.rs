//! Lower vector layers and the outlines used as operands of boolean groups.

use super::{Lowerer, MAX_DEPTH, nonneg};
use crate::CodegenError;
use crate::ir::*;
use vangogh_geometry::path::{PathEl, to_svg_d};
use vangogh_schema::{BooleanOperation, Node, NodeKind, Vec2, WindingRule, polygon_points};

impl Lowerer<'_> {
    /// A boolean group as one vector: its operands' outlines in its local space.
    pub(super) fn boolean(&self, n: &Node, notes: &mut Vec<IrNote>, depth: usize) -> Result<IrVector, CodegenError> {
        let op = n.boolean.map(|b| b.op).unwrap_or_default();
        let els = self.outline(n, depth)?;
        let d = Some(to_svg_d(&els)).filter(|d| !d.is_empty());
        let mut v = IrVector {
            source: IrVectorSource::Boolean,
            fill_path: d.clone(),
            fill_rule: if op == BooleanOperation::Union { IrFillRule::Nonzero } else { IrFillRule::Evenodd },
            stroke_path: d,
            width: nonneg(n.size.w),
            height: nonneg(n.size.h),
            caps: Vec::new(),
        };
        match op {
            BooleanOperation::Union | BooleanOperation::Exclude => {}
            BooleanOperation::Subtract => notes.push(IrNote {
                code: IrNoteCode::Approximation,
                message: "Boolean subtract exported with the even-odd rule: exact when the subtracted shapes lie \
                          inside the first one and do not overlap each other."
                    .into(),
            }),
            BooleanOperation::Intersect => {
                v.fill_path = None;
                v.stroke_path = None;
                notes.push(IrNote {
                    code: IrNoteCode::Placeholder,
                    message: "TODO: boolean intersect is not exported; a placeholder box stands in. Flatten it in \
                              vanGogh or export it as SVG."
                        .into(),
                });
            }
        }
        if v.fill_path.is_none() && op != BooleanOperation::Intersect {
            notes.push(IrNote {
                code: IrNoteCode::Placeholder,
                message: "TODO: this boolean group has no geometry to export; a placeholder box stands in.".into(),
            });
        }
        Ok(v)
    }

    /// The closed outline of a shape in its local pixels (clockwise subpaths), for booleans.
    fn outline(&self, n: &Node, depth: usize) -> Result<Vec<PathEl>, CodegenError> {
        if depth > MAX_DEPTH {
            return Err(CodegenError::TooDeep(n.id));
        }
        let (w, h) = (nonneg(n.size.w), nonneg(n.size.h));
        Ok(match n.kind {
            k if k == NodeKind::Rectangle || k.is_frame_like() => vangogh_schema::smooth_rect_path(
                vangogh_schema::Size::new(w, h),
                n.corner_radius,
                n.corner_smoothing.unwrap_or(0.0),
            )
            .unwrap_or_else(|| rounded_rect(w, h, nonneg(n.corner_radius).min(w / 2.0).min(h / 2.0))),
            NodeKind::Ellipse => ellipse_outline(n, w, h),
            NodeKind::Polygon | NodeKind::Star => polygon_outline(n, w, h),
            NodeKind::Vector => n
                .vector
                .as_ref()
                .filter(|v| v.validate().is_ok())
                .map(|v| {
                    filled_paths(&v.drawn(vangogh_schema::Size::new(w, h))).into_iter().flat_map(|(_, e)| e).collect()
                })
                .unwrap_or_default(),
            NodeKind::BooleanOp => {
                let mut out = Vec::new();
                for c in self.visible_children(n) {
                    let t = c.transform;
                    let mut els: Vec<PathEl> =
                        self.outline(c, depth + 1)?.into_iter().map(|e| transform_el(e, &t)).collect();
                    if t.determinant() < 0.0 {
                        els = reverse_subpaths(&els);
                    }
                    out.extend(els);
                }
                out
            }
            _ => Vec::new(),
        })
    }
}

fn ellipse_outline(n: &Node, w: f64, h: f64) -> Vec<PathEl> {
    n.arc
        .as_ref()
        .and_then(|a| vangogh_schema::ellipse_arc_path(vangogh_schema::Size::new(w, h), a))
        .unwrap_or_else(|| ellipse(w, h))
}

fn polygon_outline(n: &Node, w: f64, h: f64) -> Vec<PathEl> {
    let pts = polygon_points(n.kind, n.polygon, vangogh_schema::Size::new(w, h));
    let mut els = Vec::with_capacity(pts.len() + 1);
    for (i, p) in pts.into_iter().enumerate() {
        els.push(if i == 0 { PathEl::MoveTo(p) } else { PathEl::LineTo(p) });
    }
    els.push(PathEl::Close);
    els
}

pub(super) fn vector(n: &Node, notes: &mut Vec<IrNote>) -> IrVector {
    let (w, h) = (nonneg(n.size.w), nonneg(n.size.h));
    let mut out = IrVector {
        source: IrVectorSource::Network,
        fill_path: None,
        fill_rule: IrFillRule::Nonzero,
        stroke_path: None,
        width: w,
        height: h,
        caps: caps(n),
    };
    match n.kind {
        NodeKind::Line => {
            out.source = IrVectorSource::Line;
            out.stroke_path = Some(to_svg_d(&[PathEl::MoveTo(Vec2::new(0.0, 0.0)), PathEl::LineTo(Vec2::new(w, 0.0))]));
        }
        NodeKind::Polygon | NodeKind::Star | NodeKind::Ellipse => {
            let els = if n.kind == NodeKind::Ellipse {
                // Arc outlines retain the network source, as in earlier IR versions.
                ellipse_outline(n, w, h)
            } else {
                out.source = if n.kind == NodeKind::Star { IrVectorSource::Star } else { IrVectorSource::Polygon };
                polygon_outline(n, w, h)
            };
            let d = to_svg_d(&els);
            out.fill_path = Some(d.clone());
            out.stroke_path = Some(d);
        }
        _ => {
            let net =
                n.vector.as_ref().filter(|v| v.validate().is_ok()).map(|v| v.drawn(vangogh_schema::Size::new(w, h)));
            if net.as_ref().is_some_and(|v| v.regions.iter().any(|r| r.fills.as_ref().is_some_and(|f| !f.is_empty()))) {
                notes.push(IrNote {
                    code: IrNoteCode::Approximation,
                    message: "Areas with their own fills are exported with the layer's fill.".into(),
                });
            }
            let fills = net.as_ref().map(filled_paths).unwrap_or_default();
            let stroke = net.as_ref().map(|v| v.stroke_path()).unwrap_or_default();
            if !fills.is_empty() {
                let els: Vec<PathEl> = fills.iter().flat_map(|(_, e)| e.iter().copied()).collect();
                out.fill_path = Some(to_svg_d(&els)).filter(|d| !d.is_empty());
                if fills.iter().any(|(r, _)| *r == WindingRule::Evenodd) {
                    out.fill_rule = IrFillRule::Evenodd;
                }
            }
            out.stroke_path = Some(to_svg_d(&stroke)).filter(|d| !d.is_empty());
            if out.fill_path.is_none() && out.stroke_path.is_none() {
                notes.push(IrNote {
                    code: IrNoteCode::Placeholder,
                    message: "TODO: this vector has no geometry to export; a placeholder box stands in. Export it \
                              as SVG from vanGogh."
                        .into(),
                });
            }
        }
    }
    out
}

/// The end caps a stroked line or open path draws (vangogh-render's `cap_paths`), placed.
fn caps(n: &Node) -> Vec<IrCap> {
    if n.stroke_weight <= 0.0 || !n.stroke_weight.is_finite() {
        return Vec::new();
    }
    n.end_caps()
        .into_iter()
        .filter_map(|cap| {
            let (els, filled) = vangogh_schema::cap_path(cap.kind, n.stroke_weight)?;
            let placed: Vec<PathEl> = els.into_iter().map(|e| transform_el(e, &cap.transform)).collect();
            Some(IrCap { path: to_svg_d(&placed), filled })
        })
        .collect()
}

/// A vector's fill areas without the ones the paint bucket emptied.
fn filled_paths(net: &vangogh_schema::VectorNetwork) -> Vec<(WindingRule, Vec<PathEl>)> {
    net.fill_paths()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| net.regions.get(*i).is_none_or(|r| !r.unfilled()))
        .map(|(_, f)| f)
        .collect()
}

/// A rectangle with uniform corner radius `r` (cubic corners), clockwise from the top-left.
fn rounded_rect(w: f64, h: f64, r: f64) -> Vec<PathEl> {
    let p = Vec2::new;
    if r <= 0.0 {
        return vec![
            PathEl::MoveTo(p(0.0, 0.0)),
            PathEl::LineTo(p(w, 0.0)),
            PathEl::LineTo(p(w, h)),
            PathEl::LineTo(p(0.0, h)),
            PathEl::Close,
        ];
    }
    let k = r * KAPPA;
    vec![
        PathEl::MoveTo(p(r, 0.0)),
        PathEl::LineTo(p(w - r, 0.0)),
        PathEl::CubicTo(p(w - r + k, 0.0), p(w, r - k), p(w, r)),
        PathEl::LineTo(p(w, h - r)),
        PathEl::CubicTo(p(w, h - r + k), p(w - r + k, h), p(w - r, h)),
        PathEl::LineTo(p(r, h)),
        PathEl::CubicTo(p(r - k, h), p(0.0, h - r + k), p(0.0, h - r)),
        PathEl::LineTo(p(0.0, r)),
        PathEl::CubicTo(p(0.0, r - k), p(r - k, 0.0), p(r, 0.0)),
        PathEl::Close,
    ]
}

/// Cubic Bézier circle constant.
const KAPPA: f64 = 0.552_284_749_830_793_4;

/// An ellipse filling `w × h`, clockwise from the top.
fn ellipse(w: f64, h: f64) -> Vec<PathEl> {
    let (rx, ry) = (w / 2.0, h / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    let p = Vec2::new;
    vec![
        PathEl::MoveTo(p(rx, 0.0)),
        PathEl::CubicTo(p(rx + kx, 0.0), p(w, ry - ky), p(w, ry)),
        PathEl::CubicTo(p(w, ry + ky), p(rx + kx, h), p(rx, h)),
        PathEl::CubicTo(p(rx - kx, h), p(0.0, ry + ky), p(0.0, ry)),
        PathEl::CubicTo(p(0.0, ry - ky), p(rx - kx, 0.0), p(rx, 0.0)),
        PathEl::Close,
    ]
}

fn transform_el(e: PathEl, t: &vangogh_geometry::Affine) -> PathEl {
    match e {
        PathEl::MoveTo(p) => PathEl::MoveTo(t.apply(p)),
        PathEl::LineTo(p) => PathEl::LineTo(t.apply(p)),
        PathEl::CubicTo(a, b, p) => PathEl::CubicTo(t.apply(a), t.apply(b), t.apply(p)),
        PathEl::Close => PathEl::Close,
    }
}

/// The same subpaths traversed backwards (mirrored operands keep the union's winding).
fn reverse_subpaths(els: &[PathEl]) -> Vec<PathEl> {
    let mut out = Vec::with_capacity(els.len());
    let mut i = 0;
    while i < els.len() {
        let PathEl::MoveTo(start) = els[i] else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < els.len() && !matches!(els[j], PathEl::MoveTo(_)) {
            j += 1;
        }
        let sub = &els[i + 1..j];
        let closed = matches!(sub.last(), Some(PathEl::Close));
        let segs: Vec<&PathEl> = sub.iter().filter(|e| !matches!(e, PathEl::Close)).collect();
        // Points: start, then each segment's end.
        let mut pts = vec![start];
        for s in &segs {
            pts.push(match s {
                PathEl::LineTo(p) | PathEl::CubicTo(_, _, p) | PathEl::MoveTo(p) => *p,
                PathEl::Close => start,
            });
        }
        out.push(PathEl::MoveTo(*pts.last().expect("at least the start")));
        for (k, s) in segs.iter().enumerate().rev() {
            let to = pts[k];
            out.push(match s {
                PathEl::CubicTo(a, b, _) => PathEl::CubicTo(*b, *a, to),
                _ => PathEl::LineTo(to),
            });
        }
        if closed {
            out.push(PathEl::Close);
        }
        i = j;
    }
    out
}
