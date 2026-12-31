//! `contrast/text`: WCAG 2.x contrast of text against what is actually drawn under it.

use super::{px, quoted, round2};
use crate::backdrop::{Ground, Sample, Seen, Unknown, ground, stack};
use crate::color::{Rgb, contrast, luminance, nearest_accessible};
use crate::config::Config;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::heuristics::{inactive, text_name};
use crate::index::Ctx;
use serde_json::json;
use std::collections::HashMap;
use vangogh_schema::text::slice16;
use vangogh_schema::{NodeId, NodeKind, Paint};

pub const ID: &str = "contrast/text";

/// Text must stand out from its background (WCAG 1.4.3).
pub struct TextContrast;

impl Rule for TextContrast {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Text contrast",
            description: "Text needs enough contrast with what is drawn behind it to be readable: 4.5:1 for body \
                          text and 3:1 for large text (24 px, or 18.66 px bold), per WCAG AA. The background is \
                          what is really under the text: the fills of the frames it sits in and of the shapes \
                          below it, stacked and blended by their opacity, down to the page. When the text sits \
                          across backgrounds that differ (a card under part of it, a gradient), the background \
                          is sampled across the text's box: failing everywhere is an error, failing over part of \
                          it is a hint (the glyphs may or may not reach that part). Text on an image or a blend \
                          mode can't be checked automatically and is reported as info. Inside a main component \
                          the background is the main's own fills (not the canvas under it); where the main is \
                          see-through, its instances are checked where they are placed and the main reports \
                          info. Text of a disabled control is exempt (WCAG 1.4.3 exempts inactive components): \
                          a layer in a variant whose values say Disabled (State=Disabled, Disabled=true), or in \
                          an instance of one. The fix picks the closest color (same hue) that passes.",
            severity: Severity::Error,
            category: Category::Accessibility,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "contrast": config.contrast })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let mut fixes = FixCache::new();
        for t in 0..cx.nodes().len() {
            let n = cx.node(t);
            if n.in_scope
                && n.visible
                && n.opacity > 0.0
                && n.node.kind == NodeKind::Text
                && !n.clipped_out()
                && !inactive(cx, t)
            {
                check_text(cx, &mut fixes, t, out);
            }
        }
    }
}

/// One styled range of the text.
struct Span {
    start: usize,
    end: usize,
    /// Uses the layer's fills (vs. its own run fills).
    layer_fills: bool,
    color: Rgb,
    /// Its paint's alpha times the layer's own opacity (its groups' opacity is in the [`Seen`]).
    alpha: f64,
    required: f64,
    large: bool,
    size: f64,
    weight: u16,
}

impl Span {
    fn ratio(&self, seen: &Seen) -> f64 {
        contrast(seen.show(self.color, self.alpha), seen.bg)
    }
}

/// Nearest accessible colors already computed, by (color, alpha, under, background, target)
/// bits: repeated styles (every placeholder of a form) are solved once.
type FixCache = HashMap<[u64; 11], Option<Rgb>>;

/// The nearest color that passes as a paint at `alpha` (within the layer) on `seen`.
fn nearest(fixes: &mut FixCache, c: Rgb, alpha: f64, seen: &Seen, target: f64) -> Option<Rgb> {
    let (alpha, under) = seen.paint(alpha);
    let bg = seen.bg;
    let key = [c.r, c.g, c.b, alpha, under.r, under.g, under.b, bg.r, bg.g, bg.b, target].map(f64::to_bits);
    *fixes.entry(key).or_insert_with(|| nearest_accessible(c, alpha, under, bg, target))
}

fn check_text(cx: &Ctx, fixes: &mut FixCache, t: usize, out: &mut Sink) {
    let n = cx.node(t);
    let Some(td) = n.node.text.as_ref() else { return };
    let Some(label) = text_name(&td.characters) else { return };
    let cfg = &cx.config.contrast;
    let id = n.id();
    let unknown = |what: Unknown, by: Option<usize>, out: &mut Sink| {
        let (msg, by_id) = match by {
            Some(b) if what == Unknown::SeeThroughMain => {
                let bn = cx.node(b).node;
                (
                    format!(
                        "Can't verify the contrast of {} here: its main component ({}) is see-through behind it, \
                         so what shows there depends on where each instance is placed. Instances are checked \
                         where they are; give the main a solid fill to check it here.",
                        quoted(&label),
                        quoted(&bn.name)
                    ),
                    Some(bn.id.to_string()),
                )
            }
            Some(b) => {
                let bn = cx.node(b).node;
                (
                    format!(
                        "Can't verify the contrast of {}: it sits on {} ({}). Check it by eye, or put a solid \
                         backdrop behind the text.",
                        quoted(&label),
                        what.phrase(),
                        quoted(&bn.name)
                    ),
                    Some(bn.id.to_string()),
                )
            }
            None => (
                format!(
                    "Can't verify the contrast of {}: its color is {}. Check it by eye against its background.",
                    quoted(&label),
                    what.phrase()
                ),
                None,
            ),
        };
        out.push(
            Issue::new(id, msg, json!({ "verifiable": false, "reason": what.code(), "backgroundNode": by_id }))
                .with_severity(Severity::Info),
        );
    };
    let ground = match ground(cx, t) {
        Ok(g) => g,
        Err((what, by)) => return unknown(what, Some(by), out),
    };
    let mut spans: Vec<Span> = vec![];
    let mut painted = true;
    for span in td.nonblank_spans() {
        let style = td.resolve(span.style);
        let run_fills = style.fills.filter(|f| !f.is_empty());
        let fills = run_fills.unwrap_or(&n.node.fills);
        let (color, alpha) = match stack(fills) {
            Ok(Some(c)) => c,
            Ok(None) => {
                painted = false;
                continue;
            }
            Err(what) => return unknown(what, None, out),
        };
        let size = style.font_size;
        let large = size >= cfg.large_size || (style.font_weight >= cfg.bold_weight && size >= cfg.large_bold_size);
        spans.push(Span {
            start: span.start,
            end: span.end,
            layer_fills: run_fills.is_none(),
            color,
            alpha: alpha * n.node.opacity as f64,
            required: if large { cfg.large } else { cfg.normal },
            large,
            size,
            weight: style.font_weight,
        });
    }
    let layers: Vec<NodeId> = ground.layers().iter().map(|l| cx.node(*l).id()).collect();
    let passed = match ground {
        Ground::Uniform { seen, .. } => uniform(cx, fixes, t, &label, &spans, &seen, layers, out),
        Ground::Mixed(samples) => mixed(cx, fixes, t, &label, &spans, &samples, layers, out),
    };
    if painted && !spans.is_empty() && passed {
        out.passed(id);
    }
}

/// "Part of “Total” (“12”)" for a range of a styled text, else the quoted label.
fn subject(cx: &Ctx, t: usize, label: &str, span: &Span, whole: bool) -> String {
    if whole {
        return quoted(label);
    }
    let td = cx.node(t).node.text.as_ref().expect("a text layer");
    let part = text_name(slice16(&td.characters, span.start, span.end)).unwrap_or_default();
    format!("Part of {} ({})", quoted(label), quoted(&part))
}

fn kind(span: &Span) -> &'static str {
    if span.large { "large text" } else { "body text" }
}

/// One exact background color under the whole text.
#[allow(clippy::too_many_arguments)]
fn uniform(
    cx: &Ctx,
    fixes: &mut FixCache,
    t: usize,
    label: &str,
    spans: &[Span],
    seen: &Seen,
    layers: Vec<NodeId>,
    out: &mut Sink,
) -> bool {
    let n = cx.node(t);
    let id = n.id();
    let bg = seen.bg;
    let failing: Vec<(&Span, f64)> =
        spans.iter().map(|s| (s, s.ratio(seen))).filter(|(s, r)| r + 1e-9 < s.required).collect();
    let Some(&(worst, ratio)) = failing.iter().min_by(|a, b| (a.1 / a.0.required).total_cmp(&(b.1 / b.0.required)))
    else {
        return true;
    };
    let effective = seen.show(worst.color, worst.alpha);
    // The fix writes one opaque paint, so only the layer's own opacity (and its groups') remains.
    let own = n.node.opacity as f64;
    let shown = |c: Rgb| seen.show(c, own);
    // A hair above the target so float rounding on the way back can't fail it again.
    let suggestion = nearest(fixes, worst.color, own, seen, worst.required + 0.01);
    let mut message = format!(
        "{} has {ratio:.2}:1 contrast on {}; {} needs {}:1.",
        subject(cx, t, label, worst, spans.len() == 1),
        bg.to_hex(),
        kind(worst),
        px(worst.required)
    );
    let fix = match suggestion {
        Some(c) => {
            let ratio = contrast(shown(c), bg);
            let dir = if luminance(c) < luminance(worst.color) { "darker" } else { "lighter" };
            message.push_str(&format!(" Use {} ({ratio:.2}:1) or {dir}.", c.to_hex()));
            Some(color_fix(id, worst, c, format!("Use {} ({ratio:.2}:1)", c.to_hex()), None))
        }
        None => {
            let best = [Rgb::BLACK, Rgb::WHITE]
                .into_iter()
                .max_by(|a, b| contrast(shown(*a), bg).total_cmp(&contrast(shown(*b), bg)))
                .unwrap_or(Rgb::BLACK);
            let reason = format!(
                "At {}% layer opacity no text color reaches {}:1 on {}; raise the layer's opacity or change the \
                 background.",
                (seen.paint(own).0 * 100.0).round(),
                px(worst.required),
                bg.to_hex()
            );
            message.push(' ');
            message.push_str(&reason);
            Some(color_fix(id, worst, best, format!("Use {}", best.to_hex()), Some(reason)))
        }
    };
    if failing.len() > 1 {
        message.push_str(&format!(" {} other ranges of this text also fail.", failing.len() - 1));
    }
    let mut data = json!({
        "ratio": round2(ratio),
        "required": worst.required,
        "largeText": worst.large,
        "fontSize": worst.size,
        "fontWeight": worst.weight,
        "textColor": worst.color.to_hex(),
        "textOpacity": round2(seen.paint(worst.alpha).0),
        "effectiveColor": effective.to_hex(),
        "background": bg.to_hex(),
        "backgroundLayers": layers.iter().map(|l| l.to_string()).collect::<Vec<_>>(),
        "failingRanges": failing.len(),
        "suggestedColor": suggestion.map(Rgb::to_hex),
    });
    if spans.len() > 1 {
        data["range"] = json!({ "start": worst.start, "end": worst.end });
    }
    out.push(Issue::new(id, message, data).with_fix(fix));
    false
}

/// How one range fares across the samples of a mixed background.
struct Across<'s> {
    span: &'s Span,
    /// Lowest ratio and the sample it is at.
    min: f64,
    at: usize,
    max: f64,
    failing: usize,
}

/// A background that varies under the text (a shape under part of it, a gradient): failing at
/// every sample is an error like any other; failing over part of the box is a hint, since the
/// glyphs may not reach that part (`contrast.mixedBackgrounds` turns these hints off).
#[allow(clippy::too_many_arguments)]
fn mixed(
    cx: &Ctx,
    fixes: &mut FixCache,
    t: usize,
    label: &str,
    spans: &[Span],
    samples: &[Sample],
    layers: Vec<NodeId>,
    out: &mut Sink,
) -> bool {
    let n = cx.node(t);
    let id = n.id();
    let across: Vec<Across> = spans
        .iter()
        .map(|span| {
            let ratios: Vec<f64> = samples.iter().map(|s| span.ratio(&s.seen)).collect();
            let (at, min) = ratios.iter().copied().enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 21.0));
            Across {
                span,
                min,
                at,
                max: ratios.iter().copied().fold(1.0, f64::max),
                failing: ratios.iter().filter(|r| **r + 1e-9 < span.required).count(),
            }
        })
        .collect();
    let everywhere = |a: &Across| a.failing == samples.len();
    // A range failing everywhere comes first, then the lowest ratio for its threshold.
    let Some(worst) = across.iter().filter(|a| a.failing > 0).min_by(|a, b| {
        everywhere(b).cmp(&everywhere(a)).then((a.min / a.span.required).total_cmp(&(b.min / b.span.required)))
    }) else {
        return !samples.is_empty();
    };
    let all = everywhere(worst);
    if !all && !cx.config.contrast.mixed_backgrounds {
        return false;
    }
    let span = worst.span;
    let at = &samples[worst.at].seen;
    let bg = at.bg;
    let mut distinct: Vec<String> = vec![];
    for s in samples {
        let h = s.seen.bg.to_hex();
        if !distinct.contains(&h) {
            distinct.push(h);
        }
    }
    let share = worst.failing as f64 / samples.len() as f64;
    let who = subject(cx, t, label, span, spans.len() == 1);
    let mut message = if all {
        format!(
            "{who} sits on a background that varies ({} colors) and has at most {:.2}:1 contrast on it (lowest on \
             {}); {} needs {}:1.",
            distinct.len(),
            worst.max,
            bg.to_hex(),
            kind(span),
            px(span.required)
        )
    } else {
        format!(
            "{who} sits across backgrounds that differ: over {}% of its box the contrast drops to {:.2}:1 (on {}), \
             below the {}:1 {} needs; elsewhere it reaches {:.2}:1. Keep it on one background, or use a color that \
             reads on both.",
            (share * 100.0).round(),
            worst.min,
            bg.to_hex(),
            px(span.required),
            kind(span),
            worst.max
        )
    };
    let mut fix = None;
    let mut suggestion = None;
    if all {
        // The color that passes on the worst sample, offered only if it passes on every one.
        let own = n.node.opacity as f64;
        suggestion = nearest(fixes, span.color, own, at, span.required + 0.01)
            .filter(|c| samples.iter().all(|s| contrast(s.seen.show(*c, own), s.seen.bg) + 1e-9 >= span.required));
        match suggestion {
            Some(c) => {
                message.push_str(&format!(" Use {} or put a solid backdrop behind it.", c.to_hex()));
                fix = Some(color_fix(id, span, c, format!("Use {}", c.to_hex()), None));
            }
            None => message.push_str(" No single text color passes on all of it: put a solid backdrop behind it."),
        }
    }
    let mut data = json!({
        "ratio": round2(worst.min),
        "maxRatio": round2(worst.max),
        "required": span.required,
        "largeText": span.large,
        "fontSize": span.size,
        "fontWeight": span.weight,
        "textColor": span.color.to_hex(),
        "textOpacity": round2(at.paint(span.alpha).0),
        "background": bg.to_hex(),
        "backgroundVaries": true,
        "backgrounds": distinct,
        "failingShare": round2(share),
        "samples": samples.len(),
        "backgroundLayers": layers.iter().map(|l| l.to_string()).collect::<Vec<_>>(),
        "suggestedColor": suggestion.map(Rgb::to_hex),
        "skillRule": "read-contrast",
    });
    if spans.len() > 1 {
        data["range"] = json!({ "start": span.start, "end": span.end });
    }
    let mut issue = Issue::new(id, message, data).with_fix(fix);
    if !all {
        issue = issue.with_severity(Severity::Info);
    }
    out.push(issue);
    false
}

/// Recolor the failing range: the layer's fill when it uses the layer's fills, else the run's.
fn color_fix(id: NodeId, span: &Span, c: Rgb, label: String, unavailable: Option<String>) -> SuggestedFix {
    let (command, args) = if span.layer_fills {
        ("node.setFill", json!({ "ids": [id], "color": c.to_hex() }))
    } else {
        let fills = [Paint::solid(c.to_color())];
        ("text.setRangeStyle", json!({ "id": id, "start": span.start, "end": span.end, "fills": fills }))
    };
    match unavailable {
        None => SuggestedFix::new(label, command, args),
        Some(reason) => SuggestedFix::unavailable(label, command, args, reason),
    }
}
