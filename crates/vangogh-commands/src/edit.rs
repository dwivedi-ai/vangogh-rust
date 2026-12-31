use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Size, Vec2};
use vangogh_schema::{
    BlendMode, Effect, FractionalIndex, MAX_EFFECTS, Node, NodeId, Paint, StrokeAlign, StrokeCap, StrokeJoin,
};

mod appearance;
mod clipboard;
mod geometry;

pub(crate) use clipboard::copy_subtree;
#[cfg(test)]
pub(crate) use geometry::rotation_degrees;

pub fn register(r: &mut Registry) {
    r.register("node.rename", "Rename", "Rename a layer.", rename);
    r.register("node.renameMany", "Rename layers", "Rename several layers at once (one undo step).", rename_many);
    r.register(
        "node.setProperties",
        "Set properties",
        "Set raw properties by path on one or more layers, e.g. {\"opacity\": 0.5, \"size.w\": 120}. \
         Prefer the specific commands; this is the escape hatch. Structure (id, kind, parent, index) cannot be set.",
        set_properties,
    );
    r.register(
        "node.setExports",
        "Set export settings",
        "Replace the export settings (Export section rows: scale × format + file-name suffix) saved on layers. \
         An empty list removes them.",
        set_exports,
    );
    r.register("node.setVisible", "Show/hide", "Show or hide layers.", set_visible);
    r.register("node.setLocked", "Lock/unlock", "Lock or unlock layers.", set_locked);
    r.register("node.delete", "Delete", "Delete layers and everything inside them.", delete);
    appearance::register(r);
    clipboard::register(r);
    geometry::register(r);
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rename {
    /// The layer (or page) to rename.
    id: NodeId,
    /// New name.
    name: String,
}

fn rename(ctx: &mut CommandCtx, a: Rename) -> CommandResult {
    node(ctx.doc, a.id)?;
    let name = a.name.trim();
    if name.is_empty() {
        return Err(CommandError::invalid("name cannot be empty"));
    }
    Ok(CommandOutput::ops(vec![Op::set(a.id, "name", name)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenameOne {
    id: NodeId,
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenameMany {
    renames: Vec<RenameOne>,
}

fn rename_many(ctx: &mut CommandCtx, a: RenameMany) -> CommandResult {
    if a.renames.is_empty() {
        return Err(CommandError::invalid("`renames` must not be empty"));
    }
    let mut ops = vec![];
    for r in &a.renames {
        let n = node(ctx.doc, r.id)?;
        let name = r.name.trim();
        if name.is_empty() {
            return Err(CommandError::invalid(format!("{}: name cannot be empty", r.id)));
        }
        if name.chars().count() > 1024 {
            return Err(CommandError::invalid(format!("{}: names are at most 1024 characters", r.id)));
        }
        if name != n.name {
            ops.push(Op::set(r.id, "name", name));
        }
    }
    let n = ops.len();
    Ok(CommandOutput::ops(ops).label(format!("Rename {n} layer{}", if n == 1 { "" } else { "s" })))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetProperties {
    /// Layers to change.
    ids: Vec<NodeId>,
    /// Property path → new value, e.g. {"opacity": 0.5, "size.w": 120, "text.characters": "Hi"}.
    properties: BTreeMap<String, serde_json::Value>,
}

fn set_properties(ctx: &mut CommandCtx, a: SetProperties) -> CommandResult {
    require_ids(&a.ids)?;
    if a.properties.is_empty() {
        return Err(CommandError::invalid("`properties` must not be empty"));
    }
    let mut ops = vec![];
    for id in &a.ids {
        node(ctx.doc, *id)?;
        for (path, value) in &a.properties {
            ops.push(Op::set_json(*id, path.clone(), value.clone()));
        }
    }
    Ok(CommandOutput::ops(ops).label(properties_label(a.properties.keys())))
}

/// A history label for raw property edits: what the panel calls them ("Change stroke weight").
fn properties_label<'a>(paths: impl Iterator<Item = &'a String>) -> String {
    let mut names: Vec<&str> = vec![];
    for p in paths {
        let name = match p.split('.').next().unwrap_or(p) {
            "transform" => "position",
            "size" => "size",
            "opacity" => "opacity",
            "strokeWeight" => "stroke weight",
            "cornerRadius" => "corner radius",
            "fills" => "fill",
            "strokes" => "stroke",
            "text" => "text",
            "page" => "background",
            "name" => "name",
            "visible" => "visibility",
            "locked" => "lock",
            "clipsContent" => "clipping",
            _ => return "Set properties".into(),
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.as_slice() {
        ["position", "size"] | ["size", "position"] => "Resize".into(),
        [one] => format!("Change {one}"),
        [a, b] => format!("Change {a} and {b}"),
        _ => "Set properties".into(),
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetExports {
    ids: Vec<NodeId>,
    /// The rows, in order. At most 16; scale 0.01–8 (SVG uses 1); suffix without slashes.
    exports: Vec<vangogh_schema::ExportSetting>,
}

fn set_exports(ctx: &mut CommandCtx, a: SetExports) -> CommandResult {
    require_ids(&a.ids)?;
    if a.exports.len() > vangogh_schema::MAX_EXPORT_SETTINGS {
        return Err(CommandError::invalid(format!(
            "at most {} export settings per layer",
            vangogh_schema::MAX_EXPORT_SETTINGS
        )));
    }
    for e in &a.exports {
        e.validate().map_err(CommandError::invalid)?;
    }
    let value = if a.exports.is_empty() { None } else { Some(a.exports) };
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if n.exports != value {
            ops.push(Op::set(*id, "exports", &value));
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the layers already have these export settings"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetFlag {
    ids: Vec<NodeId>,
    value: bool,
}

fn set_visible(ctx: &mut CommandCtx, a: SetFlag) -> CommandResult {
    set_flag(ctx, a, "visible")
}

fn set_locked(ctx: &mut CommandCtx, a: SetFlag) -> CommandResult {
    set_flag(ctx, a, "locked")
}

fn set_flag(ctx: &mut CommandCtx, a: SetFlag, path: &'static str) -> CommandResult {
    require_ids(&a.ids)?;
    set_all(ctx, &a.ids, path, a.value)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ids {
    ids: Vec<NodeId>,
}

fn delete(ctx: &mut CommandCtx, a: Ids) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    Ok(CommandOutput::ops(ids.into_iter().map(|id| Op::Delete { id }).collect()))
}

/// Share one serialized property value across the whole selection.
fn set_all(ctx: &CommandCtx, ids: &[NodeId], path: &'static str, value: impl serde::Serialize) -> CommandResult {
    let value = std::sync::Arc::new(serde_json::json!(value));
    let mut ops = Vec::with_capacity(ids.len());
    for &id in ids {
        scene_node(ctx.doc, id)?;
        ops.push(Op::set_shared(id, path, value.clone()));
    }
    Ok(CommandOutput::ops(ops))
}
