//! Styles (package 5.3; docs/08 § Styles; Figma parity: `docs/research/figma-design-system-parity.md`
//! § 6): named paint, text, effect and layout-grid values that layers link to. A linked layer holds
//! the style's values (the store's derive pass writes them in the same transaction as any edit of
//! the style or of a variable the style uses), so everything that reads layers sees plain values.
//! Editing a linked property directly detaches that link ([`crate::bindings`]); detaching keeps the
//! values, and a style's variables move onto the layer's own properties.

use crate::bindings::{SLOTS, bindings_for_layer, link, refs_value, set_link, slot_info, styled_by};
use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use vangogh_doc::{Doc, Op, Ref};
use vangogh_schema::{
    Effect, FractionalIndex, LayoutGrid, Node, NodeId, NodeKind, Paint, StyleData, StyleType, TypeStyle,
};

pub fn register(r: &mut Registry) {
    r.register(
        "style.create",
        "Create style",
        "Create a style (Figma's + New style): a fill style (paints, also used for strokes), text style (font family, \
         weight, italic, size, line height, letter/paragraph spacing, case, decoration), effect style (shadows, \
         blurs) or grid style (layout grids). With `from`, it takes that layer's values (fills, or strokes with \
         `source: \"strokes\"`; its text; effects; layout grids) and the layer becomes linked to it, variables \
         included; otherwise give the value (`paints`, `text`, `effects` or `layoutGrids`). Names use / for \
         groups (\"Brand/Primary\").",
        create,
    );
    r.register(
        "style.update",
        "Edit style",
        "Change a style's value (`paints`, `text`, `effects` or `layoutGrids`, matching its type) and/or \
         description. Every layer using it follows, in the same undo step.",
        update,
    );
    r.register(
        "style.apply",
        "Apply style",
        "Link layers to a style: a fill style to their fills (or strokes with `slot: \"stroke\"`), a text style to \
         text layers, an effect style to their effects, a grid style to frames' layout grids. They take its values; \
         variables bound to those properties give way to the style.",
        apply,
    );
    r.register(
        "style.detach",
        "Detach style",
        "Unlink layers from their styles (all, or the `slots` fill, stroke, text, effect, grid). They keep the \
         values, and the style's variables stay bound on them.",
        detach,
    );
    r.register("style.rename", "Rename style", "Rename a style (/ makes groups).", rename);
    r.register(
        "style.reorder",
        "Move style",
        "Move a style to `position` among the styles of its type (the order of the Local styles list).",
        reorder,
    );
    r.register(
        "style.delete",
        "Delete styles",
        "Delete styles. Layers using them keep their values, detached (the style's variables stay bound on them).",
        delete,
    );
}

fn style(doc: &Doc, id: NodeId) -> Result<(&Node, &StyleData), CommandError> {
    let n = node(doc, id)?;
    let s = n.style.as_deref().ok_or_else(|| CommandError::invalid(format!("{id} is a {:?}, not a style", n.kind)))?;
    Ok((n, s))
}

// --- Create ------------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum PaintSource {
    Fills,
    Strokes,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    /// fill, text, effect or grid.
    #[serde(rename = "type")]
    style_type: StyleType,
    /// Name with / groups.
    name: String,
    #[serde(default)]
    description: String,
    /// A layer to take the value from (it becomes linked to the style).
    from: Option<NodeId>,
    /// Fill styles from a layer: its fills (default) or its strokes.
    source: Option<PaintSource>,
    paints: Option<Vec<Paint>>,
    text: Option<TypeStyle>,
    effects: Option<Vec<Effect>>,
    layout_grids: Option<Vec<LayoutGrid>>,
}

fn create(ctx: &mut CommandCtx, a: Create) -> CommandResult {
    let name = a.name.trim().to_string();
    vangogh_schema::check_group_name(&name, false).map_err(CommandError::invalid)?;
    let mut data = StyleData {
        hidden_from_publishing: false,
        style_type: a.style_type,
        description: a.description,
        paints: None,
        text: None,
        effects: None,
        layout_grids: None,
    };
    let mut ops = vec![];
    let defs = crate::variables::definitions(ctx, &mut ops);
    let index = match ops.is_empty() {
        true => ctx.doc.index_for_append(defs),
        false => FractionalIndex::first(),
    };
    let id = ctx.ids.next_id();
    let mut style_bindings = BTreeMap::new();
    match a.from {
        Some(from) => {
            if a.paints.is_some() || a.text.is_some() || a.effects.is_some() || a.layout_grids.is_some() {
                return Err(CommandError::invalid("give `from` or a value, not both"));
            }
            let n = scene_node(ctx.doc, from)?;
            let slot = match (a.style_type, &a.source) {
                (StyleType::Fill, Some(PaintSource::Strokes)) => "stroke",
                (StyleType::Fill, _) => "fill",
                (StyleType::Text, _) => "text",
                (StyleType::Effect, _) => "effect",
                (StyleType::Grid, _) => "grid",
            };
            match slot {
                "fill" => data.paints = Some(n.fills.clone()),
                "stroke" => data.paints = Some(n.strokes.clone()),
                "text" => {
                    let t =
                        n.text.as_ref().ok_or_else(|| CommandError::invalid(format!("{from} isn't a text layer")))?;
                    data.text = Some(TypeStyle::of(t));
                }
                "effect" => data.effects = Some(n.effects.clone().unwrap_or_default()),
                _ => {
                    if !n.kind.is_frame_like() {
                        return Err(CommandError::invalid(format!("{from} isn't a frame (grid styles style frames)")));
                    }
                    data.layout_grids = Some(n.layout_grids.clone().unwrap_or_default());
                }
            }
            // The layer's variables in that property go with the value onto the style.
            let (prop, field) = slot_info(slot);
            let own = n.bound_variables.clone().unwrap_or_default();
            let (moved, kept): (BTreeMap<_, _>, BTreeMap<_, _>) =
                own.into_iter().partition(|(p, _)| styled_by(slot, p));
            for (p, v) in moved {
                let rest = p.strip_prefix(prop).expect("styled_by checked the prefix");
                style_bindings.insert(format!("style.{field}{rest}"), v);
            }
            let mut refs = n.styles.as_deref().cloned().unwrap_or_default();
            set_link(&mut refs, slot, Some(id));
            ops.push(Op::create(new_style(id, defs, index, name, data, style_bindings)?));
            if n.bound_variables.as_ref().is_some_and(|b| b.len() != kept.len()) {
                ops.push(Op::set(from, "boundVariables", (!kept.is_empty()).then_some(kept)));
            }
            ops.push(Op::set(from, "styles", refs_value(refs)));
        }
        None => {
            data.paints = a.paints;
            data.text = a.text;
            data.effects = a.effects;
            data.layout_grids = a.layout_grids;
            ops.push(Op::create(new_style(id, defs, index, name, data, style_bindings)?));
        }
    }
    Ok(CommandOutput::ops(ops).select(vec![id]))
}

fn new_style(
    id: NodeId,
    defs: NodeId,
    index: FractionalIndex,
    name: String,
    data: StyleData,
    bindings: BTreeMap<String, NodeId>,
) -> Result<Node, CommandError> {
    data.validate().map_err(CommandError::invalid)?;
    let mut n = Node::new(id, NodeKind::Style, Some(defs), index, name);
    n.style = Some(Box::new(data));
    n.bound_variables = (!bindings.is_empty()).then_some(bindings);
    Ok(n)
}

// --- Edit --------------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Update {
    id: NodeId,
    description: Option<String>,
    paints: Option<Vec<Paint>>,
    text: Option<TypeStyle>,
    effects: Option<Vec<Effect>>,
    layout_grids: Option<Vec<LayoutGrid>>,
}

fn update(ctx: &mut CommandCtx, a: Update) -> CommandResult {
    let (_, s) = style(ctx.doc, a.id)?;
    let mut data = s.clone();
    if let Some(d) = a.description {
        data.description = d;
    }
    let given = [
        (StyleType::Fill, a.paints.is_some()),
        (StyleType::Text, a.text.is_some()),
        (StyleType::Effect, a.effects.is_some()),
        (StyleType::Grid, a.layout_grids.is_some()),
    ];
    if let Some((t, _)) = given.iter().find(|(t, set)| *set && *t != s.style_type) {
        return Err(CommandError::invalid(format!("a {:?} style has no {t:?} value", s.style_type)));
    }
    data.paints = a.paints.or(data.paints);
    data.text = a.text.or(data.text);
    data.effects = a.effects.or(data.effects);
    data.layout_grids = a.layout_grids.or(data.layout_grids);
    data.validate().map_err(CommandError::invalid)?;
    if &data == s {
        return Ok(CommandOutput::default());
    }
    let ops = [
        ("style.description", serde_json::to_value(&data.description), data.description != s.description),
        ("style.paints", serde_json::to_value(&data.paints), data.paints != s.paints),
        ("style.text", serde_json::to_value(&data.text), data.text != s.text),
        ("style.effects", serde_json::to_value(&data.effects), data.effects != s.effects),
        ("style.layoutGrids", serde_json::to_value(&data.layout_grids), data.layout_grids != s.layout_grids),
    ]
    .into_iter()
    .filter(|(.., changed)| *changed)
    .map(|(path, value, _)| Op::set_json(a.id, path, value.expect("styles serialize")))
    .collect();
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum PaintSlot {
    Fill,
    Stroke,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Apply {
    ids: Vec<NodeId>,
    style: NodeId,
    /// Fill styles: link the fills (default) or the strokes.
    slot: Option<PaintSlot>,
}

fn apply(ctx: &mut CommandCtx, a: Apply) -> CommandResult {
    require_ids(&a.ids)?;
    let (_, s) = style(ctx.doc, a.style)?;
    let slot = match (s.style_type, a.slot) {
        (StyleType::Fill, Some(PaintSlot::Stroke)) => "stroke",
        (StyleType::Fill, _) => "fill",
        (_, Some(_)) => return Err(CommandError::invalid("`slot` is for fill styles (fill or stroke)")),
        (StyleType::Text, None) => "text",
        (StyleType::Effect, None) => "effect",
        (StyleType::Grid, None) => "grid",
    };
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        ops.extend(link_ops(n, &[(slot, a.style)])?);
    }
    Ok(CommandOutput::ops(ops))
}

/// The ops that link layer `n` (as it is, or as a command is about to create it) to styles
/// (`slot`: fill, stroke, text, effect, grid → a style of that kind): the style provides those
/// values from now on, so the layer's own variables on them are dropped.
pub(crate) fn link_ops(n: &Node, links: &[(&str, NodeId)]) -> Result<Vec<Op>, CommandError> {
    let id = n.id;
    let mut refs = n.styles.as_deref().cloned().unwrap_or_default();
    let mut b = n.bound_variables.clone().unwrap_or_default();
    for &(slot, style) in links {
        if slot == "text" && n.kind != NodeKind::Text {
            return Err(CommandError::invalid(format!("{id} isn't a text layer (text styles style text)")));
        }
        if slot == "grid" && !n.kind.is_frame_like() {
            return Err(CommandError::invalid(format!("{id} isn't a frame (grid styles style frames)")));
        }
        set_link(&mut refs, slot, Some(style));
        // The style provides these values now (variables included).
        b.retain(|p, _| !styled_by(slot, p));
    }
    let mut ops = vec![];
    let refs = refs_value(refs);
    if refs.as_ref() != n.styles.as_deref() {
        ops.push(Op::set(id, "styles", refs));
    }
    if n.bound_variables.as_ref().is_some_and(|had| had.len() != b.len()) {
        ops.push(Op::set(id, "boundVariables", (!b.is_empty()).then_some(b)));
    }
    Ok(ops)
}

/// Ops that unlink `slots` of layer `n` (values stay; the styles' variables move onto it).
pub(crate) fn unlink(doc: &Doc, n: &Node, slots: &[&str]) -> Vec<Op> {
    let Some(refs) = n.styles.as_deref() else { return vec![] };
    let mut refs = refs.clone();
    let mut bindings = n.bound_variables.clone().unwrap_or_default();
    let mut changed = false;
    for slot in slots {
        let Some(s) = link(&refs, slot) else { continue };
        set_link(&mut refs, slot, None);
        changed = true;
        if let Some(style) = doc.get(s) {
            bindings.extend(bindings_for_layer(style, slot));
        }
    }
    if !changed {
        return vec![];
    }
    let mut ops = vec![Op::set(n.id, "styles", refs_value(refs))];
    if Some(&bindings) != n.bound_variables.as_ref() && !(bindings.is_empty() && n.bound_variables.is_none()) {
        ops.push(Op::set(n.id, "boundVariables", (!bindings.is_empty()).then_some(bindings)));
    }
    ops
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Detach {
    ids: Vec<NodeId>,
    /// fill, stroke, text, effect, grid; omitted = all.
    slots: Option<Vec<String>>,
}

fn detach(ctx: &mut CommandCtx, a: Detach) -> CommandResult {
    require_ids(&a.ids)?;
    let all: Vec<&str> = SLOTS.iter().map(|(s, ..)| *s).collect();
    let slots: Vec<&str> = match &a.slots {
        None => all,
        Some(list) => {
            if let Some(bad) = list.iter().find(|s| !all.contains(&s.as_str())) {
                return Err(CommandError::invalid(format!("unknown slot {bad:?} (fill, stroke, text, effect, grid)")));
            }
            list.iter().map(String::as_str).collect()
        }
    };
    let mut ops = vec![];
    for id in &a.ids {
        ops.extend(unlink(ctx.doc, node(ctx.doc, *id)?, &slots));
    }
    Ok(CommandOutput::ops(ops))
}

// --- Organize ----------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rename {
    id: NodeId,
    name: String,
}

fn rename(ctx: &mut CommandCtx, a: Rename) -> CommandResult {
    style(ctx.doc, a.id)?;
    let name = a.name.trim();
    vangogh_schema::check_group_name(name, false).map_err(CommandError::invalid)?;
    Ok(CommandOutput::ops(vec![Op::set(a.id, "name", name)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reorder {
    id: NodeId,
    /// 0 = first of its type.
    position: usize,
}

fn reorder(ctx: &mut CommandCtx, a: Reorder) -> CommandResult {
    let (n, s) = style(ctx.doc, a.id)?;
    let defs = n.parent.expect("styles live in Definitions");
    let t = s.style_type;
    let same: Vec<NodeId> = ctx
        .doc
        .children(defs)
        .iter()
        .copied()
        .filter(|c| *c != a.id && ctx.doc.get(*c).and_then(|n| n.style.as_ref()).is_some_and(|s| s.style_type == t))
        .collect();
    let pos = a.position.min(same.len());
    let current = ctx
        .doc
        .children(defs)
        .iter()
        .filter(|c| ctx.doc.get(**c).and_then(|n| n.style.as_ref()).is_some_and(|s| s.style_type == t))
        .position(|c| *c == a.id);
    if current == Some(pos) {
        return Ok(CommandOutput::default());
    }
    // Between its new neighbours of the same type (other definitions may sit between them).
    let index_of = |id: NodeId| ctx.doc.get(id).map(|n| &n.index).expect("listed children exist");
    let lo = pos.checked_sub(1).map(|i| index_of(same[i]));
    let hi = same.get(pos).map(|id| index_of(*id));
    let index = FractionalIndex::n_between(lo, hi, 1).remove(0);
    Ok(CommandOutput::ops(vec![Op::Move { id: a.id, parent: defs, index }]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ids {
    ids: Vec<NodeId>,
}

fn delete(ctx: &mut CommandCtx, a: Ids) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ids = a.ids.clone();
    ids.sort_unstable();
    ids.dedup();
    let mut ops = vec![];
    let mut users: Vec<NodeId> = vec![];
    for id in &ids {
        style(ctx.doc, *id)?;
        users.extend(ctx.doc.users_of(&Ref::Style(*id)));
    }
    users.sort_unstable();
    users.dedup();
    for u in users.into_iter().filter(|u| !ctx.doc.inherits(*u, "styles")) {
        let n = node(ctx.doc, u)?;
        let refs = n.styles.as_deref().expect("indexed users link styles");
        let slots: Vec<&str> =
            SLOTS.iter().map(|(s, ..)| *s).filter(|s| link(refs, s).is_some_and(|l| ids.contains(&l))).collect();
        ops.extend(unlink(ctx.doc, n, &slots));
    }
    ops.extend(ids.iter().map(|id| Op::Delete { id: *id }));
    let n = ids.len();
    Ok(CommandOutput::ops(ops).label(if n == 1 { "Delete style".into() } else { format!("Delete {n} styles") }))
}
