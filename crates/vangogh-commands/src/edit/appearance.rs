use super::*;

pub(super) fn register(r: &mut Registry) {
    r.register(
        "node.setFill",
        "Set fill",
        "Replace the fills of layers with one solid color, or remove fills with null.",
        set_fill,
    );
    r.register(
        "node.setStroke",
        "Set stroke",
        "Replace the strokes of layers with one solid color and weight, or remove strokes with null.",
        set_stroke,
    );
    r.register(
        "node.setPaints",
        "Set paints",
        "Replace all fills or all strokes of layers with a list of paints, bottom to top (each solid: color \
         sRGB 0–1 with alpha, opacity 0–1, visible). Use it for several fills, reordering or hiding one.",
        set_paints,
    );
    r.register("node.setOpacity", "Set opacity", "Set layer opacity (0–1).", set_opacity);
    r.register(
        "node.applyStyle",
        "Paste properties",
        "Apply a style to layers (Figma's Paste properties, or matching one layer to another): fills, strokes, \
         strokeWeight, strokeStyle, effects, opacity, blendMode, cornerRadius and a text style (font, size, weight, \
         line height, letter spacing, align). Each part goes only where it applies (corner radius to rectangles and \
         frames, text style to text layers); omitted parts stay as they are.",
        apply_style,
    );
    r.register(
        "node.replaceColor",
        "Replace color",
        "Replace one color everywhere in layers and everything inside them: solid fills and strokes, gradient \
         stops, shadow colors and the colors of parts of a text (Figma's Selection colors). `from` and `to` are hex (#RRGGBB or #RRGGBBAA); \
         alpha is matched and replaced too.",
        replace_color,
    );
    r.register(
        "node.setStrokeStyle",
        "Stroke style",
        "Change how strokes are drawn: align (inside, center, outside), dashes (dash and gap lengths in px; [] = \
         solid), join (miter, round, bevel) and cap (none, round, square). Unspecified settings stay as they are.",
        set_stroke_style,
    );
    r.register(
        "node.setEffects",
        "Set effects",
        "Replace the effects of layers, bottom to top: dropShadow / innerShadow {color, x, y, blur, spread}, \
         layerBlur / backgroundBlur {blur}; each with `visible`. An empty list removes them. Blur is Figma's \
         radius in px.",
        set_effects,
    );
    r.register(
        "node.setBlendMode",
        "Set blend mode",
        "Set how layers blend with what is under them (normal, multiply, screen, overlay, …).",
        set_blend_mode,
    );
    r.register(
        "node.setCornerRadius",
        "Set corner radius",
        "Set the corner radius of rectangles and frames.",
        set_corner_radius,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetFill {
    ids: Vec<NodeId>,
    /// Hex color (#RGB, #RRGGBB, #RRGGBBAA), or null to remove all fills.
    color: Option<String>,
}

fn set_fill(ctx: &mut CommandCtx, a: SetFill) -> CommandResult {
    require_ids(&a.ids)?;
    let fills: Vec<Paint> = a.color.as_deref().map(solid).transpose()?.into_iter().collect();
    set_all(ctx, &a.ids, "fills", &fills)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetStroke {
    ids: Vec<NodeId>,
    /// Hex color, or null to remove all strokes.
    color: Option<String>,
    /// Stroke weight in px (default 1 when adding a stroke).
    weight: Option<f64>,
}

fn set_stroke(ctx: &mut CommandCtx, a: SetStroke) -> CommandResult {
    require_ids(&a.ids)?;
    let strokes: Vec<Paint> = a.color.as_deref().map(solid).transpose()?.into_iter().collect();
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        ops.push(Op::set(*id, "strokes", &strokes));
        let weight = match (&a.color, a.weight) {
            (_, Some(w)) => w,
            (Some(_), None) if n.stroke_weight == 0.0 => 1.0,
            _ => n.stroke_weight,
        };
        if weight != n.stroke_weight {
            ops.push(Op::set(*id, "strokeWeight", weight));
        }
    }
    Ok(CommandOutput::ops(ops))
}

pub use vangogh_schema::MAX_PAINTS;

#[derive(Deserialize, JsonSchema, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
enum PaintList {
    Fills,
    Strokes,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetPaints {
    ids: Vec<NodeId>,
    /// Which list to replace.
    list: PaintList,
    /// The new paints, bottom to top (empty removes them all).
    paints: Vec<Paint>,
}

fn set_paints(ctx: &mut CommandCtx, a: SetPaints) -> CommandResult {
    require_ids(&a.ids)?;
    if a.paints.len() > MAX_PAINTS {
        return Err(CommandError::invalid(format!("at most {MAX_PAINTS} paints per layer")));
    }
    if let Some(i) = a.paints.iter().position(|p| !p.is_valid()) {
        return Err(CommandError::invalid(format!("paint {i}: color channels and opacity must be between 0 and 1")));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        match a.list {
            PaintList::Fills => ops.push(Op::set(*id, "fills", &a.paints)),
            PaintList::Strokes => {
                ops.push(Op::set(*id, "strokes", &a.paints));
                // A stroke you add should show up.
                if n.strokes.is_empty() && !a.paints.is_empty() && n.stroke_weight == 0.0 {
                    ops.push(Op::set(*id, "strokeWeight", 1.0));
                }
            }
        }
    }
    Ok(CommandOutput::ops(ops).label(if a.list == PaintList::Fills { "Change fill" } else { "Change stroke" }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetOpacity {
    ids: Vec<NodeId>,
    /// Opacity from 0 (transparent) to 1 (opaque).
    opacity: f32,
}

fn set_opacity(ctx: &mut CommandCtx, a: SetOpacity) -> CommandResult {
    require_ids(&a.ids)?;
    if !(0.0..=1.0).contains(&a.opacity) {
        return Err(CommandError::invalid("opacity must be between 0 and 1"));
    }
    set_all(ctx, &a.ids, "opacity", a.opacity)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetEffects {
    ids: Vec<NodeId>,
    /// The new effects, bottom to top (empty removes them all).
    effects: Vec<Effect>,
}

fn set_effects(ctx: &mut CommandCtx, a: SetEffects) -> CommandResult {
    require_ids(&a.ids)?;
    if a.effects.len() > MAX_EFFECTS {
        return Err(CommandError::invalid(format!("at most {MAX_EFFECTS} effects per layer")));
    }
    if let Some((i, p)) = a.effects.iter().enumerate().find_map(|(i, e)| e.problem().map(|p| (i, p))) {
        return Err(CommandError::invalid(format!("effect {i}: {p}")));
    }
    let value = (!a.effects.is_empty()).then_some(&a.effects);
    let out = set_all(ctx, &a.ids, "effects", value)?;
    let label = match a.effects.as_slice() {
        [] => "Remove effects",
        [Effect::DropShadow { .. }] => "Drop shadow",
        [Effect::InnerShadow { .. }] => "Inner shadow",
        [Effect::LayerBlur { .. }] => "Layer blur",
        [Effect::BackgroundBlur { .. }] => "Background blur",
        _ => "Change effects",
    };
    Ok(out.label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetStrokeStyle {
    ids: Vec<NodeId>,
    align: Option<StrokeAlign>,
    /// Dash, gap, dash, gap… in px (up to 8 numbers); [] = solid.
    dashes: Option<Vec<f64>>,
    join: Option<StrokeJoin>,
    cap: Option<StrokeCap>,
    /// Per-side weights [top, right, bottom, left] in px (rectangles and frames); [] = every side
    /// the same again. Equal sides are stored as one stroke weight.
    weights: Option<Vec<f64>>,
}

fn set_stroke_style(ctx: &mut CommandCtx, a: SetStrokeStyle) -> CommandResult {
    require_ids(&a.ids)?;
    if let Some(d) = &a.dashes {
        if d.len() > vangogh_schema::MAX_DASHES || d.iter().any(|v| !(v.is_finite() && (0.0..=1000.0).contains(v))) {
            return Err(CommandError::invalid("dashes: up to 8 lengths between 0 and 1000 px"));
        }
        if !d.is_empty() && d.iter().sum::<f64>() < vangogh_schema::MIN_DASH_PATTERN {
            return Err(CommandError::invalid("dashes: the lengths must add up to at least 0.5 px"));
        }
    }
    if let Some(w) = &a.weights
        && !(w.is_empty() || w.len() == 4 && w.iter().all(|v| v.is_finite() && (0.0..=1000.0).contains(v)))
    {
        return Err(CommandError::invalid(
            "weights: [top, right, bottom, left] between 0 and 1000 px, or [] for one weight",
        ));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if a.weights.as_ref().is_some_and(|w| !w.is_empty()) && !n.kind.is_rect_like() {
            return Err(CommandError::invalid(format!(
                "{id} is a {:?}: only rectangles and frames have per-side strokes",
                n.kind
            )));
        }
        if n.kind == vangogh_schema::NodeKind::Line && a.align.is_some_and(|al| al != StrokeAlign::Center) {
            return Err(CommandError::invalid(format!("{id} is a line: its stroke is always centered")));
        }
        let mut st = n.stroke_style.clone().unwrap_or_default();
        if let Some(al) = a.align {
            st.align = Some(al);
        }
        if let Some(d) = &a.dashes {
            st.dashes = d.clone();
        }
        assign(&mut st.join, a.join);
        assign(&mut st.cap, a.cap);
        let mut weight = n.stroke_weight;
        if let Some(w) = &a.weights {
            stroke_weights(&mut st, &mut weight, w);
        }
        if weight != n.stroke_weight {
            ops.push(Op::set(*id, "strokeWeight", weight));
        }
        let value = compact_stroke(n.kind, st);
        if value != n.stroke_style {
            ops.push(Op::set(*id, "strokeStyle", value));
        }
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReplaceColor {
    ids: Vec<NodeId>,
    from: String,
    to: String,
}

/// Same color as seen in 8-bit hex (what the panel shows and groups by).
fn same_color(a: &vangogh_schema::Color, b: &vangogh_schema::Color) -> bool {
    a.to_hex() == b.to_hex()
}

fn replace_color(ctx: &mut CommandCtx, a: ReplaceColor) -> CommandResult {
    require_ids(&a.ids)?;
    let parse = |s: &str| {
        vangogh_schema::Color::from_hex(s).ok_or_else(|| CommandError::invalid(format!("{s:?} is not a hex color")))
    };
    let (from, to) = (parse(&a.from)?, parse(&a.to)?);
    let swap = |c: &mut vangogh_schema::Color| {
        if same_color(c, &from) {
            *c = to;
            true
        } else {
            false
        }
    };
    let swap_all = |paints: &mut [Paint]| {
        let mut changed = false;
        for p in paints {
            match p {
                Paint::Solid { color, .. } => changed |= swap(color),
                Paint::Gradient { stops, .. } => {
                    for s in stops {
                        changed |= swap(&mut s.color);
                    }
                }
                Paint::Image { .. } => {}
            }
        }
        changed
    };
    let in_scope = |id: NodeId| a.ids.iter().any(|r| *r == id || ctx.doc.is_ancestor(*r, id));
    let mut ops = vec![];
    let mut seen = std::collections::HashSet::new();
    for root in &a.ids {
        scene_node(ctx.doc, *root)?;
        for id in ctx.doc.subtree(*root) {
            if !seen.insert(id) {
                continue;
            }
            let Some(n) = ctx.doc.get(id) else { continue };
            for (path, paints) in [("fills", &n.fills), ("strokes", &n.strokes)] {
                let mut next = paints.clone();
                if swap_all(&mut next) {
                    ops.push(Op::set(id, path, &next));
                }
            }
            // Part of a text can have its own colour. A text property gives an instance's text its main's parts:
            // they change only there.
            let wired = n.instance_source.is_some()
                && n.component_property_references.as_ref().is_some_and(|r| r.characters.is_some());
            if let Some(text) = n.text.as_ref().filter(|_| !wired) {
                let mut next = text.clone();
                let mut changed = false;
                for fills in next.runs.iter_mut().filter_map(|r| r.style.fills.as_mut()) {
                    changed |= swap_all(fills);
                }
                if changed && !follows_main(ctx.doc, id, "text.characters", in_scope) {
                    next.normalize();
                    ops.push(Op::set(id, "text", &next));
                }
            }
            if let Some(fx) = &n.effects {
                let mut next = fx.clone();
                let mut changed = false;
                for e in &mut next {
                    if let Effect::DropShadow { color, .. } | Effect::InnerShadow { color, .. } = e {
                        changed |= swap(color);
                    }
                }
                if changed {
                    ops.push(Op::set(id, "effects", &next));
                }
            }
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_match", format!("{} isn't used in these layers", from.to_hex())));
    }
    Ok(CommandOutput::ops(ops).label(format!("Replace {}", from.to_hex())))
}

/// A text style without the content.
#[derive(Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TextStyle {
    font_family: String,
    font_size: f64,
    font_weight: u16,
    /// Px, or a percentage of the font size; absent = Auto.
    line_height: Option<vangogh_schema::TextLength>,
    #[serde(default)]
    letter_spacing: vangogh_schema::TextLength,
    align: Option<vangogh_schema::TextAlign>,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    decoration: vangogh_schema::TextDecoration,
    #[serde(default)]
    case: vangogh_schema::TextCase,
    #[serde(default)]
    paragraph_spacing: f64,
    features: Option<std::collections::BTreeMap<String, u32>>,
    #[serde(default)]
    decoration_style: vangogh_schema::TextDecorationStyle,
    decoration_offset: Option<vangogh_schema::TextLength>,
    decoration_thickness: Option<vangogh_schema::TextLength>,
    variations: Option<std::collections::BTreeMap<String, f64>>,
    #[serde(default)]
    vertical_trim: vangogh_schema::VerticalTrim,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApplyStyle {
    ids: Vec<NodeId>,
    fills: Option<Vec<Paint>>,
    strokes: Option<Vec<Paint>>,
    stroke_weight: Option<f64>,
    stroke_style: Option<vangogh_schema::StrokeStyle>,
    effects: Option<Vec<Effect>>,
    opacity: Option<f32>,
    blend_mode: Option<BlendMode>,
    corner_radius: Option<f64>,
    text: Option<TextStyle>,
}

fn apply_style(ctx: &mut CommandCtx, a: ApplyStyle) -> CommandResult {
    use vangogh_schema::NodeKind;
    require_ids(&a.ids)?;
    for list in [&a.fills, &a.strokes].into_iter().flatten() {
        if list.len() > MAX_PAINTS || list.iter().any(|p| !p.is_valid()) {
            return Err(CommandError::invalid("paints must be valid (at most 16)"));
        }
    }
    if let Some(fx) = &a.effects
        && (fx.len() > MAX_EFFECTS || fx.iter().any(|e| e.problem().is_some()))
    {
        return Err(CommandError::invalid("effects must be valid (at most 8)"));
    }
    if a.opacity.is_some_and(|o| !(0.0..=1.0).contains(&o)) {
        return Err(CommandError::invalid("opacity is between 0 and 1"));
    }
    for (name, v) in [("strokeWeight", a.stroke_weight), ("cornerRadius", a.corner_radius)] {
        if v.is_some_and(|v| !(v.is_finite() && v >= 0.0)) {
            return Err(CommandError::invalid(format!("{name} must be 0 or more")));
        }
    }
    if let Some(t) = &a.text
        && (t.font_family.trim().is_empty()
            || !(t.font_size > 0.0 && t.font_size.is_finite())
            || t.font_weight == 0
            || t.font_weight > 1000)
    {
        return Err(CommandError::invalid("text style needs a font family, a size above 0 and a weight 1–1000"));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        let line = n.kind == NodeKind::Line;
        let mut changes = Changes { id: *id, ops: &mut ops };
        if let Some(f) = &a.fills
            && !line
        {
            changes.set("fills", &n.fills, f);
        }
        if let Some(s) = &a.strokes {
            changes.set("strokes", &n.strokes, s);
        }
        if let Some(w) = a.stroke_weight {
            changes.set("strokeWeight", &n.stroke_weight, &w);
        }
        if let Some(st) = &a.stroke_style {
            // Lines keep centered strokes.
            let mut st = st.clone();
            if line {
                st.align = None;
            }
            changes.set("strokeStyle", &n.stroke_style, &Some(st));
        }
        if let Some(fx) = &a.effects {
            changes.set("effects", &n.effects.as_ref(), &(!fx.is_empty()).then_some(fx));
        }
        if let Some(o) = a.opacity {
            changes.set("opacity", &n.opacity, &o);
        }
        if let Some(b) = a.blend_mode {
            changes.set("blendMode", &n.blend_mode, &(b != BlendMode::Normal).then_some(b));
        }
        if let Some(r) = a.corner_radius
            && n.kind.is_rect_like()
        {
            changes.set("cornerRadius", &n.corner_radius, &r);
        }
        if let (Some(ts), Some(t)) = (&a.text, &n.text) {
            let mut next = t.clone();
            next.font_family = ts.font_family.clone();
            next.font_size = ts.font_size;
            next.font_weight = ts.font_weight;
            next.line_height = ts.line_height;
            next.letter_spacing = ts.letter_spacing;
            next.italic = ts.italic;
            next.decoration = ts.decoration;
            next.case = ts.case;
            next.paragraph_spacing = ts.paragraph_spacing;
            next.features = ts.features.clone().filter(|f| !f.is_empty());
            next.decoration_style = ts.decoration_style;
            next.decoration_offset = ts.decoration_offset;
            next.decoration_thickness = ts.decoration_thickness;
            next.variations = ts.variations.clone().filter(|v| !v.is_empty());
            next.vertical_trim = ts.vertical_trim;
            assign(&mut next.align, ts.align);
            // The pasted style applies to all the text (character styles of these properties go).
            next.clear_run_fields(&vangogh_schema::TextStyle {
                font_family: Some(String::new()),
                font_weight: Some(0),
                italic: Some(false),
                font_size: Some(0.0),
                letter_spacing: Some(Default::default()),
                decoration: Some(vangogh_schema::TextDecoration::None),
                case: Some(vangogh_schema::TextCase::Original),
                fills: None,
                link: None,
                features: Some(Default::default()),
                decoration_style: Some(Default::default()),
                decoration_offset: Some(Default::default()),
                decoration_thickness: Some(Default::default()),
                variations: Some(Default::default()),
            });
            if let Err(e) = next.validate() {
                return Err(CommandError::invalid(e));
            }
            if &next != t {
                crate::text::write_text(*id, n, next, &mut ops);
            }
        }
    }
    Ok(CommandOutput::ops(ops).label("Paste properties"))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetBlendMode {
    ids: Vec<NodeId>,
    mode: BlendMode,
}

fn set_blend_mode(ctx: &mut CommandCtx, a: SetBlendMode) -> CommandResult {
    require_ids(&a.ids)?;
    let value = (a.mode != BlendMode::Normal).then_some(a.mode);
    set_all(ctx, &a.ids, "blendMode", value)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetCornerRadius {
    ids: Vec<NodeId>,
    /// Corner radius in px (≥ 0).
    radius: f64,
}

fn set_corner_radius(ctx: &mut CommandCtx, a: SetCornerRadius) -> CommandResult {
    require_ids(&a.ids)?;
    if !(a.radius.is_finite() && a.radius >= 0.0) {
        return Err(CommandError::invalid("radius must be a non-negative number"));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if !n.kind.is_rect_like() {
            return Err(CommandError::invalid(format!(
                "{id} is a {:?}; corner radius applies to rectangles and frames",
                n.kind
            )));
        }
        ops.push(Op::set(*id, "cornerRadius", a.radius));
    }
    Ok(CommandOutput::ops(ops))
}
