//! `structure/off-pixel`: fractional positions and sizes inside screens.

use super::{px, quoted};
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::index::Ctx;
use serde_json::json;
use vangogh_geometry::snap::{PIXEL, on_grid, round_to_grid};
use vangogh_schema::{NodeKind, TextResize};

pub const ID: &str = "structure/off-pixel";

pub struct OffPixel;

/// Smaller fractions are float noise.
const EPS: f64 = 0.01;

fn fractional(v: f64) -> bool {
    !on_grid(v, PIXEL, EPS)
}

impl Rule for OffPixel {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Off-pixel geometry",
            description: "Layers in screens at fractional positions or sizes (x 10.5, width 99.75) render with \
                          blurry, anti-aliased edges and hand off odd values to code. Checked where the value is \
                          set: a layer's position in its parent and its size; rotated layers, lines and sizes that \
                          follow content (auto-sized text, groups, vectors) are skipped. The fix rounds them.",
            severity: Severity::Info,
            category: Category::Layout,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            if !n.in_scope || !n.visible || n.screen.is_none() || n.in_instance || node.kind == NodeKind::Line {
                continue;
            }
            let t = node.transform;
            if t.b.abs() > 1e-9 || t.c.abs() > 1e-9 {
                continue;
            }
            // A flow child of an auto layout is placed (and, unless fixed, sized) by it: its
            // fractions come from the layout (centering, fill), and moving it changes nothing.
            let parent_lays_out = n.parent.is_some_and(|p| cx.auto_layout(p).is_some());
            let own = vangogh_doc::layout::layout_style(node);
            let in_flow = parent_lays_out && !own.absolute;
            let fixed = |axis: fn(&vangogh_layout::LayoutStyle) -> vangogh_layout::Sizing| {
                !in_flow || axis(&own) == vangogh_layout::Sizing::Fixed
            };
            // A screen's position on the canvas doesn't reach code or exports.
            let pos_off = !in_flow && !cx.is_screen(i) && (fractional(t.e) || fractional(t.f));
            let (check_w, check_h) = match node.kind {
                k if k.is_frame_like()
                    || matches!(k, NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Polygon | NodeKind::Star) =>
                {
                    (true, true)
                }
                NodeKind::Text => match node.text.as_ref().map(|t| t.resize) {
                    Some(TextResize::Fixed) => (true, true),
                    Some(TextResize::AutoHeight) => (true, false),
                    _ => (false, false),
                },
                _ => (false, false),
            };
            let (check_w, check_h) = (check_w && fixed(|s| s.sizing.x), check_h && fixed(|s| s.sizing.y));
            let (w, h) = (node.size.w, node.size.h);
            let size_off = (check_w && fractional(w)) || (check_h && fractional(h));
            if !pos_off && !size_off {
                continue;
            }
            let (x, y) = (round_to_grid(t.e, PIXEL), round_to_grid(t.f, PIXEL));
            // Never round a visible size down to nothing.
            let snap = |v: f64, check: bool| {
                if !check {
                    v
                } else if v > 0.0 {
                    round_to_grid(v, PIXEL).max(PIXEL)
                } else {
                    0.0
                }
            };
            let (nw, nh) = (snap(w, check_w), snap(h, check_h));
            let mut parts = vec![];
            if pos_off {
                parts.push(format!("position {}, {}", px(t.e), px(t.f)));
            }
            if size_off {
                parts.push(format!("size {}×{}", px(w), px(h)));
            }
            let mut to = vec![];
            if pos_off {
                to.push(format!("{}, {}", px(x), px(y)));
            }
            if size_off {
                to.push(format!("{}×{}", px(nw), px(nh)));
            }
            let message = format!(
                "{} has a fractional {}, so its edges render blurry. Snap it to {}.",
                quoted(&node.name),
                parts.join(" and "),
                to.join(" and ")
            );
            let (command, args) = match (pos_off, size_off) {
                (true, false) => ("node.setPosition", json!({ "id": node.id, "x": x, "y": y })),
                (false, true) => ("node.resize", json!({ "ids": [node.id], "w": nw, "h": nh })),
                _ => {
                    let mut nt = t;
                    nt.e = x;
                    nt.f = y;
                    (
                        "node.setGeometry",
                        json!({ "items": [{ "id": node.id, "transform": nt, "size": { "w": nw, "h": nh } }] }),
                    )
                }
            };
            let data = json!({
                "x": t.e, "y": t.f, "w": w, "h": h,
                "positionOff": pos_off, "sizeOff": size_off,
                "suggested": { "x": x, "y": y, "w": nw, "h": nh },
            });
            let fix = SuggestedFix::new(format!("Snap to {}", to.join(", ")), command, args);
            out.push(Issue::new(node.id, message, data).with_fix(Some(fix)));
        }
    }
}
