//! `accessibility/tap-target`: interactive elements on touch screens must be big enough to hit.

use super::{px, quoted};
use crate::config::Config;
use crate::ds::RoleExt;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::heuristics::interactive;
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{Device, NodeKind};

pub const ID: &str = "accessibility/tap-target";

pub struct TapTarget;

impl Rule for TapTarget {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Tap target size",
            description: "On phone and tablet screens, anything people tap (buttons, links, tabs, toggles, fields) \
                          should be at least 44×44 px (Apple HIG; Material uses 48) so it can be hit reliably. An \
                          element counts as interactive when its semantics role says so, when its name or \
                          component name says button / btn / link / tab / toggle / switch / checkbox / radio / \
                          field, or when it looks like a button (a filled or outlined box around one short \
                          label). The fix grows the element around its center and keeps its content in place.",
            severity: Severity::Warning,
            category: Category::Accessibility,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "tapTarget": config.tap_target })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let cfg = &cx.config.tap_target;
        let min = cfg.min_size;
        for s in cx.screens().collect::<Vec<_>>() {
            let device = cx.device(s);
            if !cfg.devices.contains(&device) || cx.node(s).end == s + 1 {
                continue;
            }
            let mut skip_until = 0;
            for i in s + 1..cx.node(s).end {
                let n = cx.node(i);
                if i < skip_until || !n.visible || n.in_instance {
                    continue;
                }
                let Some(why) = interactive(cx, i, true) else { continue };
                // The outermost interactive element is the target; its parts aren't separate ones.
                skip_until = n.end;
                let (w, h) = (n.bounds.w, n.bounds.h);
                if !n.in_scope || (w >= min - 0.01 && h >= min - 0.01) {
                    continue;
                }
                let device_name = match device {
                    Device::Phone => "phone",
                    Device::Tablet => "tablet",
                    Device::Desktop => "desktop",
                    Device::Custom => "custom",
                };
                let (nw, nh) = (w.max(min).ceil(), h.max(min).ceil());
                let message = format!(
                    "{} is {}×{} px; tap targets on {device_name} screens need at least {}×{} px. Enlarge its hit \
                     area (padding around the content) to {}×{} px.",
                    quoted(&n.node.name),
                    px(w),
                    px(h),
                    px(min),
                    px(min),
                    px(nw),
                    px(nh)
                );
                let data = json!({
                    "width": super::round2(w),
                    "height": super::round2(h),
                    "minSize": min,
                    "device": device_name,
                    "role": why.role().as_str(),
                    "detectedBy": why.reason(),
                });
                out.push(Issue::new(n.id(), message, data).with_fix(grow_fix(cx, i, nw, nh)));
            }
        }
    }
}

/// Grow a frame (moving its children so they stay put) or a plain shape to `w × h` around its
/// center, in one `node.setGeometry` step. Offsets are whole pixels so nothing lands off-pixel.
fn grow_fix(cx: &Ctx, i: usize, w: f64, h: f64) -> Option<SuggestedFix> {
    let n = cx.node(i);
    let node = n.node;
    // Only where local and page sizes agree (no rotation or scaling up the chain).
    if !node.transform.is_translation_only() || !n.world.is_translation_only() {
        return None;
    }
    // An instance's layers follow its main: growing one would move them (refused), so no fix.
    let frame = matches!(node.kind, NodeKind::Frame | NodeKind::Component);
    if !(frame || matches!(node.kind, NodeKind::Rectangle | NodeKind::Ellipse)) {
        return None;
    }
    let (dw, dh) = ((w - node.size.w).max(0.0), (h - node.size.h).max(0.0));
    let (sx, sy) = ((dw / 2.0).floor(), (dh / 2.0).floor());
    let mut t = node.transform;
    t.e -= sx;
    t.f -= sy;
    let mut items = vec![json!({ "id": node.id, "transform": t, "size": { "w": w, "h": h } })];
    if frame {
        for c in cx.children(i) {
            let mut ct = cx.node(c).node.transform;
            ct.e += sx;
            ct.f += sy;
            items.push(json!({ "id": cx.node(c).id(), "transform": ct }));
        }
    }
    let label = if frame {
        format!("Grow to {}×{} px (content stays put)", px(w), px(h))
    } else {
        format!("Grow to {}×{} px", px(w), px(h))
    };
    Some(SuggestedFix::new(label, "node.setGeometry", json!({ "items": items })))
}
