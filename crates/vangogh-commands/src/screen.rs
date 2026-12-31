use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::HashMap;
use vangogh_doc::Op;
use vangogh_geometry::{Size, Vec2};
use vangogh_schema::{Device, DevicePreset, NodeId, ScreenMeta, default_preset, preset_by_id};

/// Keep the existing isolated-screen spacing when the row gives no better guide.
const VARIANT_GAP: f64 = 100.0;
/// The editor's isolated frame spacing for duplicate and the frame + control.
pub(crate) const FRAME_GAP: f64 = 80.0;

pub fn register(r: &mut Registry) {
    r.register(
        "screen.setDevice",
        "Change device",
        "Switch a screen to a device type (and optional preset). The screen is resized to the preset; \
         `custom` keeps the current size.",
        set_device,
    );
    r.register(
        "screen.duplicateAsDevice",
        "Duplicate as device",
        "Duplicate a screen as a variant for another device, placed to its right and linked to the original.",
        duplicate_as_device,
    );
    r.register_system(
        "screen.addCaptured",
        "Add captured screen",
        "Add a screen captured from a running web page (vanGogh Lens): `nodes` is the screen frame (the one \
         layer whose parent isn't in the list) with every layer inside it, as captured; it is placed on \
         `page` at (x, y), optionally as a device variant of another screen. New ids are assigned.",
        add_captured,
    );
}

/// Layers one captured screen may have (a long page is a few thousand; spikes: up to 12 806).
pub const MAX_CAPTURED_LAYERS: usize = 50_000;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddCaptured {
    page: NodeId,
    /// The screen frame and all its layers (parents before or after children: any order).
    nodes: Vec<vangogh_schema::Node>,
    x: f64,
    y: f64,
    /// The route it was captured from ("/pricing"); names the change ("Lens: /pricing · Phone").
    route: String,
    /// The screen it is a device variant of (another device's capture of the same route).
    variant_of: Option<NodeId>,
}

fn add_captured(ctx: &mut CommandCtx, a: AddCaptured) -> CommandResult {
    check_finite("x", a.x)?;
    check_finite("y", a.y)?;
    if node(ctx.doc, a.page)?.kind != vangogh_schema::NodeKind::Page {
        return Err(CommandError::invalid(format!("{} is not a page", a.page)));
    }
    if a.nodes.len() > MAX_CAPTURED_LAYERS {
        return Err(CommandError::invalid(format!("a captured screen has at most {MAX_CAPTURED_LAYERS} layers")));
    }
    let given: HashMap<NodeId, usize> = a.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    if given.len() != a.nodes.len() {
        return Err(CommandError::invalid("captured layers must have unique ids"));
    }
    let roots: Vec<usize> =
        (0..a.nodes.len()).filter(|i| a.nodes[*i].parent.is_none_or(|p| !given.contains_key(&p))).collect();
    let [root] = roots[..] else {
        return Err(CommandError::invalid(format!("a captured screen has one top layer (got {})", roots.len())));
    };
    if a.nodes[root].kind != vangogh_schema::NodeKind::Frame {
        return Err(CommandError::invalid("a captured screen's top layer is a frame"));
    }
    if let Some(v) = a.variant_of {
        require_screen(ctx, v)?;
        if ctx.doc.get(v).and_then(|n| n.parent) != Some(a.page) {
            return Err(CommandError::invalid(format!("{v} is not on page {}", a.page)));
        }
    }
    // New ids, parents before children, siblings in their order.
    let mut kids: HashMap<NodeId, Vec<usize>> = HashMap::new();
    for (i, n) in a.nodes.iter().enumerate() {
        if i != root {
            kids.entry(n.parent.expect("not the root")).or_default().push(i);
        }
    }
    let mut map: HashMap<NodeId, NodeId> = HashMap::new();
    let mut order = vec![root];
    let mut k = 0;
    while k < order.len() {
        let id = a.nodes[order[k]].id;
        map.insert(id, ctx.ids.next_id());
        let mut c = kids.remove(&id).unwrap_or_default();
        c.sort_by(|x, y| a.nodes[*x].index.cmp(&a.nodes[*y].index));
        order.extend(c);
        k += 1;
    }
    if order.len() != a.nodes.len() {
        return Err(CommandError::invalid("captured layers form a cycle"));
    }
    let index = ctx.doc.index_for_append(a.page);
    let mut ops = Vec::with_capacity(order.len());
    for i in order {
        let mut n = a.nodes[i].clone();
        n.remap_ids(&|id| map.get(&id).copied().unwrap_or(id), &|_| false);
        n.id = map[&a.nodes[i].id];
        if i == root {
            n.parent = Some(a.page);
            n.index = index.clone();
            n.transform = vangogh_geometry::Affine::translate(a.x, a.y);
            let device = n.screen.as_ref().map_or(Device::Desktop, |s| s.device);
            // The preset of exactly this width (Tablet 768, iPhone 14 at 390), so it shows as its device.
            let preset_id = vangogh_schema::preset_for_width(device, n.size.w).map(|p| p.id.to_string());
            n.screen = Some(ScreenMeta { device, preset_id, variant_of: a.variant_of, route: Some(a.route.clone()) });
        } else {
            n.parent = n.parent.map(|p| map[&p]);
            n.screen = None;
        }
        ops.push(Op::create(n));
    }
    let device = a.nodes[root].screen.as_ref().map_or(Device::Desktop, |s| s.device);
    let device = match device {
        Device::Desktop => "Desktop",
        Device::Tablet => "Tablet",
        Device::Phone => "Phone",
        Device::Custom => "Custom",
    };
    let new_root = map[&a.nodes[root].id];
    Ok(CommandOutput::ops(ops).select(vec![new_root]).label(format!("Lens: {} · {device}", a.route)))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetDevice {
    /// The screen (a frame directly on a page or section).
    id: NodeId,
    device: Device,
    /// Preset id (e.g. "iphone-16"). Defaults to the device's default preset.
    preset_id: Option<String>,
}

pub(crate) fn resolve_preset(
    device: Option<Device>,
    preset_id: Option<&str>,
) -> Result<Option<&'static DevicePreset>, CommandError> {
    let Some(pid) = preset_id else { return Ok(device.and_then(default_preset)) };
    if device == Some(Device::Custom) {
        return Err(CommandError::invalid("custom screens have no preset"));
    }
    let p = preset_by_id(pid).ok_or_else(|| CommandError::invalid(format!("unknown device preset {pid:?}")))?;
    if let Some(d) = device
        && p.device != d
    {
        return Err(CommandError::invalid(format!("preset {pid:?} is for {:?}, not {d:?}", p.device)));
    }
    Ok(Some(p))
}

fn require_screen(ctx: &CommandCtx, id: NodeId) -> Result<(), CommandError> {
    node(ctx.doc, id)?;
    if !ctx.doc.is_screen(id) {
        return Err(CommandError::invalid(format!(
            "{id} is not a screen (a frame placed directly on a page or section)"
        )));
    }
    Ok(())
}

fn set_device(ctx: &mut CommandCtx, a: SetDevice) -> CommandResult {
    require_screen(ctx, a.id)?;
    let n = ctx.doc.get(a.id).unwrap();
    let preset = resolve_preset(Some(a.device), a.preset_id.as_deref())?;
    let variant_of = n.screen.as_ref().and_then(|s| s.variant_of);
    let route = n.screen.as_ref().and_then(|s| s.route.clone());
    let meta = ScreenMeta { device: a.device, preset_id: preset.map(|p| p.id.to_string()), variant_of, route };
    let mut ops = vec![Op::set(a.id, "screen", meta)];
    if let Some(p) = preset {
        let size = Size::new(p.w, p.h);
        if size != n.size {
            crate::layout::resize_modes(n, size, &mut ops);
            ops.push(Op::resize(a.id, "size", size));
        }
    }
    let label = format!("Change device to {}", preset.map(|p| p.name).unwrap_or("Custom"));
    Ok(CommandOutput::ops(ops).label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DuplicateAsDevice {
    /// The screen to duplicate.
    id: NodeId,
    device: Device,
    /// Preset id. Defaults to the device's default preset.
    preset_id: Option<String>,
}

fn duplicate_as_device(ctx: &mut CommandCtx, a: DuplicateAsDevice) -> CommandResult {
    require_screen(ctx, a.id)?;
    let preset = resolve_preset(Some(a.device), a.preset_id.as_deref())?;
    let src = ctx.doc.get(a.id).unwrap();
    let parent = src.parent.unwrap();
    let index = ctx.doc.index_for_append(parent);
    let size = preset.map(|p| Size::new(p.w, p.h)).unwrap_or(src.size);
    let mut ops = vec![];
    let new_id = crate::edit::copy_subtree(ctx, a.id, parent, index, Vec2::new(0.0, 0.0), &mut ops);
    let name = format!("{} – {}", src.name, preset.map(|p| p.name).unwrap_or("Custom"));
    // Keep the copy's original box until the resize can place all its children.
    let mut sizing = vec![];
    if let Some(Op::Create { node }) = ops.first_mut() {
        let node = std::sync::Arc::make_mut(node);
        crate::layout::resize_modes(node, size, &mut sizing);
        node.name = name;
        // A device variant of a captured screen shows the same route.
        let route = src.screen.as_ref().and_then(|s| s.route.clone());
        node.screen = Some(ScreenMeta {
            device: a.device,
            preset_id: preset.map(|p| p.id.to_string()),
            variant_of: Some(a.id),
            route,
        });
    }
    ops.extend(sizing);
    if size != src.size {
        ops.push(Op::resize(new_id, "size", size));
    }
    Ok(CommandOutput::ops(ops).select(vec![new_id]).beside(new_id, a.id, VARIANT_GAP))
}
