//! `structure/invisible-separator`: lines, dividers and borders too faint to see against what is
//! behind them.

use super::{px, quoted, round2};
use crate::backdrop::{Ground, ground, stack};
use crate::color::{Rgb, contrast};
use crate::config::Config;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::heuristics::has_visible_effects;
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{NodeKind, Paint};

pub const ID: &str = "structure/invisible-separator";

pub struct InvisibleSeparator;

/// Solid paints as one color + alpha; `None` when nothing shows or a paint isn't solid
/// (gradients and images aren't judged).
fn solid(paints: &[Paint]) -> Option<(Rgb, f64)> {
    stack(paints).ok().flatten()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A line layer's stroke.
    Line,
    /// A thin filled rectangle.
    Divider,
    /// A box's stroke.
    Border,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Line => "line",
            Kind::Divider => "divider",
            Kind::Border => "border",
        }
    }
}

impl Rule for InvisibleSeparator {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Invisible separator",
            description: "A line or border either can be seen or shouldn't be there: one near 1:1 contrast with \
                          what is behind it is noise, and the grouping it was meant to show doesn't happen. A \
                          hint for line layers, thin filled rectangles (dividers, at most 2 px thick) and box \
                          borders whose solid color has less than 1.1:1 contrast with the solid background \
                          really under them (a judgement threshold, `separators.minContrast`: 1.06:1 is a ghost, \
                          while Tailwind's gray-200 on gray-100 at 1.14:1 is a common, deliberate subtle line). A border is \
                          flagged only when it also can't be told from the box's own fill, and not when the box \
                          has a shadow or children without a fill of its own. Separators on gradients or images \
                          aren't judged.",
            severity: Severity::Info,
            category: Category::Structure,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "separators": config.separators })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let min = cx.config.separators.min_contrast;
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            if !n.in_scope || !n.visible || n.opacity <= 0.0 || cx.is_screen(i) {
                continue;
            }
            let (w, h) = (node.size.w, node.size.h);
            let stroked = node.stroke_weight > 0.0;
            let (kind, paint) = match node.kind {
                NodeKind::Line if stroked => (Kind::Line, solid(&node.strokes)),
                NodeKind::Rectangle if w.min(h) <= 2.0 && w.max(h) >= 16.0 => (Kind::Divider, solid(&node.fills)),
                k if (k.is_frame_like() || matches!(k, NodeKind::Rectangle | NodeKind::Ellipse))
                    && stroked
                    && w.min(h) > 2.0
                    && !has_visible_effects(node) =>
                {
                    // A frame's children may fill it: judge its border only against a fill of its own.
                    let has_kids = cx.children(i).any(|c| cx.node(c).visible);
                    if has_kids && solid(&node.fills).is_none() {
                        continue;
                    }
                    (Kind::Border, solid(&node.strokes))
                }
                _ => continue,
            };
            let Some((color, alpha)) = paint else { continue };
            let Ok(Ground::Uniform { seen, layers }) = ground(cx, i) else { continue };
            let (bg, own) = (seen.bg, node.opacity as f64);
            let shown = seen.show(color, alpha * own);
            let ratio = contrast(shown, bg);
            if ratio + 1e-9 >= min {
                continue;
            }
            // A border also shows against the box's own fill (drawn inside it).
            let inside = if kind == Kind::Border {
                // The stroke is drawn over the fill in the same layer: one paint for the edge.
                let (fill, edge) = match solid(&node.fills) {
                    Some((fc, fa)) => {
                        let a = alpha + fa * (1.0 - alpha);
                        let c = if a > 0.0 { color.over(alpha / a, fc) } else { fc };
                        (seen.show(fc, fa * own), seen.show(c, a * own))
                    }
                    None => (bg, shown),
                };
                let r = contrast(edge, fill);
                if r + 1e-9 >= min {
                    continue;
                }
                Some((fill, r))
            } else {
                None
            };
            let what = match kind {
                Kind::Line => format!("Line {}", quoted(&node.name)),
                Kind::Divider => format!("Divider {}", quoted(&node.name)),
                Kind::Border => format!("The border of {}", quoted(&node.name)),
            };
            let message = match inside {
                Some((fill, r)) => format!(
                    "{what} ({}) has {ratio:.2}:1 contrast with the background outside ({}) and {r:.2}:1 with its \
                     fill ({}): the edge may be hard to see. If it marks a boundary, try at least {}:1.",
                    shown.to_hex(),
                    bg.to_hex(),
                    fill.to_hex(),
                    px(min)
                ),
                None => format!(
                    "{what} ({}) has {ratio:.2}:1 contrast with its background ({}). If the boundary \
                     can't be seen at the intended size, try at least {}:1.",
                    shown.to_hex(),
                    bg.to_hex(),
                    px(min)
                ),
            };
            let layers: Vec<_> = layers.iter().map(|l| cx.node(*l).id()).collect();
            let data = json!({
                "kind": kind.as_str(),
                "ratio": round2(ratio),
                "insideRatio": inside.map(|(_, r)| round2(r)),
                "fill": inside.map(|(f, _)| f.to_hex()),
                "minContrast": min,
                "color": shown.to_hex(),
                "background": bg.to_hex(),
                "backgroundLayers": layers.iter().map(|l| l.to_string()).collect::<Vec<_>>(),
                "skillRule": "grp-rule",
            });
            out.push(Issue::new(n.id(), message, data));
        }
    }
}
