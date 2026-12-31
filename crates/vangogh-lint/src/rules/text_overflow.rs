//! `structure/text-overflow`: text cut off by a clipping frame.

use super::{px, quoted};
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::heuristics::text_name;
use crate::index::{Ctx, LintNode};
use serde_json::json;
use vangogh_geometry::Rect;
use vangogh_schema::NodeKind;

pub const ID: &str = "structure/text-overflow";

pub struct TextOverflow;

/// Overflow smaller than this (px) is anti-aliasing noise.
const TOLERANCE: f64 = 0.5;

impl Rule for TextOverflow {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Clipped text",
            description: "Check text against clipping frames and their auto-layout padding. Use rendered glyphs when available. Let the text wrap or give it more room.",
            severity: Severity::Warning,
            category: Category::Layout,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for n in cx.nodes() {
            if !n.in_scope || !n.visible || n.opacity <= 0.0 || n.node.kind != NodeKind::Text || !n.axis_aligned() {
                continue;
            }
            let (Some(clip), Some(visible)) = (n.clip, n.clip_rect) else { continue };
            let Some(td) = n.node.text.as_ref() else { continue };
            let Some(label) = text_name(&td.characters) else { continue };
            // A line can draw outside its box (small line height, single
            // wide glyph). A large box can also contain just a short label.
            let rendered = cx.rendered_text(n.id());
            let ink = match &rendered {
                Some(r) => {
                    let Some(b) = r.bounds else { continue };
                    let m = n.world;
                    Rect::new(m.e + m.a * b.x, m.f + m.d * b.y, m.a * b.w, m.d * b.h)
                }
                None => n.bounds,
            };
            // The index already intersects all clips. Only look up the
            // responsible ancestor when the text crosses that intersection.
            if !visible.contains_rect(&ink)
                && let Some(c) = std::iter::successors(Some(clip), |&c| cx.node(c).clip)
                    .map(|c| cx.node(c))
                    .find(|c| c.axis_aligned() && exceeds(ink, c.bounds))
            {
                out.push(finding(n, c, &label, ink, c.bounds, rendered.is_some()));
                continue;
            }
            let frame = cx.node(clip);
            if !frame.axis_aligned() {
                continue;
            }
            if let Some(p) = cx.auto_layout(clip).map(|al| al.padding) {
                let b = frame.bounds;
                let content = Rect::new(
                    b.x + p.left * frame.world.a,
                    b.y + p.top * frame.world.d,
                    (b.w - (p.left + p.right) * frame.world.a).max(0.0),
                    (b.h - (p.top + p.bottom) * frame.world.d).max(0.0),
                );
                // Padding is a layout constraint on the line box. Normal
                // glyph overhang into padding is not a layout violation.
                if exceeds(n.bounds, content) {
                    out.push(finding(n, frame, &label, n.bounds, content, false));
                    continue;
                }
            }
            if !n.clipped_out() && (rendered.is_some() || crate::heuristics::has_visible_fill(n.node)) {
                out.passed(n.id());
            }
        }
    }
}

fn sides(t: Rect, b: Rect) -> impl Iterator<Item = (&'static str, f64)> {
    [("top", b.y - t.y), ("right", t.right() - b.right()), ("bottom", t.bottom() - b.bottom()), ("left", b.x - t.x)]
        .into_iter()
        .filter(|(_, v)| *v > TOLERANCE)
}

fn exceeds(t: Rect, b: Rect) -> bool {
    sides(t, b).next().is_some()
}

fn finding(n: &LintNode<'_>, frame: &LintNode<'_>, label: &str, ink: Rect, edge: Rect, measured: bool) -> Issue {
    let b = frame.bounds;
    let padding = edge != b;
    let hidden = ink.right() <= b.x || ink.x >= b.right() || ink.bottom() <= b.y || ink.y >= b.bottom();
    let mut overflow = serde_json::Map::new();
    let parts: Vec<_> = sides(ink, edge)
        .map(|(s, v)| {
            overflow.insert(s.to_string(), json!(super::round2(v)));
            format!("{} px on the {s}", px(v))
        })
        .collect();
    let (label, name, amount) = (quoted(label), quoted(&frame.node.name), parts.join(", "));
    let message = if hidden {
        format!("{label} is entirely outside the bounds of {name}, which clips it. Move it inside the frame.")
    } else if padding {
        format!("{label} extends into the padding of {name} by {amount}. Check the content spacing.")
    } else {
        format!("{label} overflows the bounds of {name} by {amount} and is cut off. Let it wrap or give it more room.")
    };
    Issue::new(
        n.id(),
        message,
        json!({
            "clippedBy": frame.id().to_string(),
            "overflow": overflow,
            "hidden": hidden,
            "padding": padding,
            "measuredGlyphs": measured,
        }),
    )
}
