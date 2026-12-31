//! `consistency/off-scale-spacing`: gaps and padding should come from the spacing scale.

use super::{px, quoted, round2};
use crate::config::{Config, nearest_on_scale, on_scale, scale_neighbors};
use crate::ds::{Prop, Side, scale_values};
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::index::Ctx;
use serde_json::json;
use std::collections::HashMap;
use std::rc::Rc;
use vangogh_doc::layout::FreeStack;
use vangogh_layout::{Gap, LayoutMode, MainAlign};
use vangogh_schema::{NodeKind, VariableScope};

pub const ID: &str = "consistency/off-scale-spacing";

pub struct OffScaleSpacing;

/// The spacing scale in effect: the file's gap variables (in the layer's modes), or the config's
/// base + values.
pub(crate) struct Scale {
    base: f64,
    values: Vec<f64>,
    from_tokens: bool,
    /// The design has a scale: spacing variables, or a configured base or values.
    declared: bool,
}

impl Scale {
    /// The scale at entry `i`, shared by every layer of its mode context.
    fn at(cx: &Ctx, i: usize, cache: &mut HashMap<u32, Rc<Scale>>) -> Rc<Scale> {
        cache.entry(cx.node(i).modes).or_insert_with(|| Rc::new(Scale::of(cx, i))).clone()
    }

    fn of(cx: &Ctx, i: usize) -> Scale {
        let cfg = &cx.config.spacing;
        let tokens = if cfg.use_tokens { scale_values(cx, i, VariableScope::Gap) } else { vec![] };
        if !tokens.is_empty() {
            Scale { base: 0.0, values: tokens, from_tokens: true, declared: true }
        } else {
            let declared = cfg.base > 0.0 || !cfg.values.is_empty();
            Scale { base: cfg.base, values: cfg.values.clone(), from_tokens: false, declared }
        }
    }

    /// Whether `v` is on the scale; no spacing (0) always is, and every value is when the design
    /// declares no scale.
    fn contains(&self, v: f64) -> bool {
        !self.declared || v.abs() < 1e-9 || on_scale(v, self.base, &self.values)
    }

    fn nearest(&self, v: f64) -> Option<f64> {
        nearest_on_scale(v, self.base, &self.values)
    }

    /// "12 or 16".
    fn choices(&self, v: f64) -> String {
        match scale_neighbors(v, self.base, &self.values) {
            (Some(b), Some(a)) => format!("{} or {}", px(b), px(a)),
            (Some(x), None) | (None, Some(x)) => px(x),
            (None, None) => "a scale value".into(),
        }
    }

    fn describe(&self) -> String {
        if self.from_tokens {
            "the spacing variables".into()
        } else if self.base > 0.0 {
            format!("the {} px project scale", px(self.base))
        } else {
            "the project spacing scale".into()
        }
    }

    fn json(&self) -> serde_json::Value {
        json!({ "base": self.base, "values": self.values, "fromTokens": self.from_tokens })
    }
}

impl Rule for OffScaleSpacing {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Off-scale spacing",
            description: "Spacing should come from the spacing scale the design declares (the file's spacing \
                          tokens, or the project's configured base and values) so layouts feel even and map to \
                          code. Without a declared scale, spacing is not checked. Checks auto-layout gaps and \
                          padding, and the gaps between layers in clear stacks: three or more siblings in a row or \
                          column, aligned on an edge or center, not overlapping. The fix moves the layers after \
                          the gap so it lands on the nearest scale value.",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "spacing": config.spacing })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let mut scales = HashMap::new();
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            // An instance's layers are its main's: findings (and fixes) belong there.
            if !n.visible || n.in_instance || !(n.node.kind.is_frame_like() || n.node.kind == NodeKind::Group) {
                continue;
            }
            match cx.auto_layout(i) {
                // An instance's spacing is its main's (reported there once) unless it overrides it.
                Some(_) if n.is_instance && !overrides_auto_layout(n.node) => {}
                // A component set's layout arranges its variants for the designer (chrome).
                Some(_) if n.node.kind == NodeKind::ComponentSet => {}
                Some(al) => {
                    if n.in_scope {
                        check_auto_layout(cx, i, &al, &Scale::at(cx, i, &mut scales), out);
                    }
                }
                // Layers in an instance can't be moved (they follow the main); a component set's
                // variants are laid out for the designer, not in the design.
                None if !n.is_instance && n.node.kind != NodeKind::ComponentSet => {
                    check_stack(cx, i, &Scale::at(cx, i, &mut scales), out)
                }
                None => {}
            }
        }
    }
}

/// Whether instance `node` overrides its own auto layout (gap, padding…) on itself.
fn overrides_auto_layout(node: &vangogh_schema::Node) -> bool {
    node.instance
        .as_ref()
        .and_then(|i| i.overrides.get(""))
        .is_some_and(|units| units.iter().any(|u| u.starts_with("autoLayout")))
}

fn check_auto_layout(cx: &Ctx, i: usize, al: &vangogh_layout::AutoLayout, scale: &Scale, out: &mut Sink) {
    let node = cx.node(i).node;
    let unbound = |p: Prop| !p.is_bound(node);
    // (property label, args key, value)
    let mut off: Vec<(String, &'static str, f64)> = vec![];
    if al.mode == LayoutMode::Grid {
        for (label, key, prop, v) in [
            ("column gap", "columnGap", Prop::GridColumnGap, al.grid.column_gap),
            ("row gap", "rowGap", Prop::GridRowGap, al.grid.row_gap),
        ] {
            if unbound(prop) && !scale.contains(v) {
                off.push((label.into(), key, v));
            }
        }
    } else {
        if let Gap::Fixed(g) = al.gap
            && unbound(Prop::Gap)
            && !scale.contains(g)
        {
            off.push(("gap".into(), "gap", g));
        }
        if al.wrap && unbound(Prop::CrossGap) && !scale.contains(al.cross_gap) {
            off.push(("line gap".into(), "crossGap", al.cross_gap));
        }
    }
    let p = &al.padding;
    // `autoLayout.set`'s padding: [top, right, bottom, left].
    let mut padding = [p.top, p.right, p.bottom, p.left];
    let mut padding_off = false;
    let sides = [Side::Top, Side::Right, Side::Bottom, Side::Left];
    for (k, side) in sides.into_iter().enumerate() {
        let v = padding[k];
        if unbound(Prop::Padding(side)) && !scale.contains(v) {
            off.push((format!("padding {}", side.as_str()), side.as_str(), v));
            padding[k] = scale.nearest(v).unwrap_or(v);
            padding_off = true;
        }
    }
    if off.is_empty() {
        return;
    }
    let parts: Vec<String> =
        off.iter().map(|(l, _, v)| format!("{l} {} px (use {})", px(*v), scale.choices(*v))).collect();
    let message =
        format!("Auto layout in {} uses spacing off {}: {}.", quoted(&node.name), scale.describe(), parts.join(", "));
    let snapped = |key: &str| off.iter().find(|o| o.1 == key).map(|o| scale.nearest(o.2).unwrap_or(o.2));
    let mut args = json!({ "ids": [node.id] });
    for key in ["gap", "crossGap", "columnGap", "rowGap"] {
        if let Some(v) = snapped(key) {
            args[key] = json!(v);
        }
    }
    // Snapping a wrapped minimum must not switch distribution to fixed spacing.
    if args.get("gap").is_some() && al.main_align == MainAlign::SpaceBetween {
        args["mainAlign"] = json!("spaceBetween");
    }
    if args.get("crossGap").is_some() && al.wrap_content_align == MainAlign::SpaceBetween {
        args["wrapAlign"] = json!("spaceBetween");
    }
    if padding_off {
        args["padding"] = json!(padding);
    }
    let values: Vec<serde_json::Value> = off
        .iter()
        .map(|(l, _, v)| json!({ "property": l, "value": round2(*v), "suggested": scale.nearest(*v) }))
        .collect();
    let data = json!({ "source": "autoLayout", "values": values, "scale": scale.json() });
    let fix = SuggestedFix::new("Snap spacing to the scale", "autoLayout.set", args);
    out.push(Issue::new(node.id, message, data).with_fix(Some(fix)));
}

/// Gaps between the children of `i` when they form a clear row or column.
fn check_stack(cx: &Ctx, i: usize, scale: &Scale, out: &mut Sink) {
    let parent = cx.node(i);
    if cx.doc.children(parent.id()).len() < 3 || !cx.children(i).any(|c| cx.node(c).in_scope) {
        return;
    }
    let children = cx.children(i).map(|c| {
        let n = cx.node(c);
        (n.node, n.world, n.bounds)
    });
    let Some(stack) = FreeStack::measure(parent.node, parent.world, children) else { return };
    // Negative spacing can be intentional in auto layout. Applying it to a
    // measured free stack would make the layers overlap.
    let nonnegative;
    let scale = if scale.values.iter().any(|v| *v < 0.) {
        nonnegative = Scale { values: scale.values.iter().copied().filter(|v| *v >= 0.).collect(), ..*scale };
        &nonnegative
    } else {
        scale
    };
    let items = &stack.items;
    let layer = |k: usize| cx.node(cx.index_of(items[k].0).expect("stack child in scene"));
    let mut gaps = Vec::new();
    let mut start = 0;
    let mut movable = 0;
    for k in 0..items.len() {
        let n = layer(k);
        if n.node.locked {
            movable = k + 1;
        }
        if !n.in_scope {
            start = k + 1;
        } else if k > 0 {
            let gap = stack.gap(k - 1);
            if gap > 0.01 && gap <= cx.config.spacing.max_stack_gap && !scale.contains(gap) {
                gaps.push((k, gap, scale.nearest(gap)));
            }
        }
    }
    if gaps.is_empty() {
        return;
    }
    let locked = vangogh_doc::layout::spacing_locked(cx.doc, parent.id());
    // Both neighbors must be in scope, and every following sibling would move.
    let can_fix = |k: usize| !locked && k > start && k >= movable && stack.unit.is_some();
    let mut order = None;
    for (k, gap, target) in gaps {
        let (a, b) = (layer(k - 1), layer(k));
        let message = if a.in_scope && target.is_none() {
            format!(
                "The {} px gap between {} and {} is off {}. The scale has no non-negative gap.",
                px(gap),
                quoted(&a.node.name),
                quoted(&b.node.name),
                scale.describe()
            )
        } else if a.in_scope {
            format!(
                "The {} px gap between {} and {} is off {} (use {}).",
                px(gap),
                quoted(&a.node.name),
                quoted(&b.node.name),
                scale.describe(),
                scale.choices(gap)
            )
        } else {
            format!(
                "The gap before {} is off {}. Check the adjacent layers together.",
                quoted(&b.node.name),
                scale.describe()
            )
        };
        let fix = target.filter(|_| can_fix(k)).map(|target| {
            let delta = target - gap;
            let count = items.len() - k;
            let dir = match (stack.vertical, delta < 0.0) {
                (true, true) => "up",
                (true, false) => "down",
                (false, true) => "left",
                (false, false) => "right",
            };
            let label = format!(
                "Set gap to {} px (moves {} layer{} {dir} {} px)",
                px(target),
                count,
                if count == 1 { "" } else { "s" },
                px(delta.abs())
            );
            let order = order.get_or_insert_with(|| stack.order(start));
            SuggestedFix::new(
                label,
                "node.setStackGaps",
                json!({
                    "start": items[start].0, "order": order,
                    "gaps": [{ "before": a.id(), "after": b.id(), "from": gap, "to": target }],
                }),
            )
        });
        let data = json!({
            "source": "stack",
            "axis": if stack.vertical { "vertical" } else { "horizontal" },
            "gap": a.in_scope.then(|| round2(gap)),
            "suggested": a.in_scope.then_some(target),
            "previous": a.in_scope.then(|| a.id()),
            "parent": parent.in_scope.then(|| parent.id()),
            "scale": scale.json(),
        });
        out.push(Issue::new(b.id(), message, data).with_fix(fix));
    }
}
