use crate::helpers::*;
use crate::{CommandCtx, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{Device, Node, NodeId, NodeKind, ROOT_ID, ScreenMeta, TextData, TextResize};

pub fn register(r: &mut Registry) {
    r.register("page.create", "New page", "Add a page (an infinite canvas) at the end of the page list.", page_create);
    r.register("page.rename", "Rename page", "Rename a page.", page_rename);
    r.register(
        "page.delete",
        "Delete page",
        "Delete a page and everything on it. The last page cannot be deleted.",
        page_delete,
    );
    r.register("page.duplicate", "Duplicate page", "Copy a page and everything on it, right after it.", page_duplicate);
    r.register("page.reorder", "Move page", "Move a page to a position in the page list (0 = first).", page_reorder);
    r.register(
        "document.setColorProfile",
        "Change colour profile",
        "Set the colour space the file's colours are in: \"srgb\" (the default) or \"displayP3\" (wider gamut). \
         Colour values are kept, so the same numbers look more saturated in Display P3; images are converted.",
        document_set_color_profile,
    );
    r.register(
        "document.setDefaultFont",
        "Set default font",
        "Use this family for new text without an explicit family in this document. Pass family: null to reset. Existing layers and styles keep their fonts.",
        document_set_default_font,
    );
    r.register(
        "frame.create",
        "New frame",
        "Create a frame. Like markup's <Frame>, it is plain and unfilled; screen, a device or a preset makes \
         a white <Screen>, and a device or preset supplies its size. New direct children of phone, tablet or \
         desktop screens without auto layout infer constraints, which the result names. Override with \
         node.setConstraints. `wrap` moves layers of the same parent into the new frame, keeping their places \
         on the canvas.",
        frame_create,
    );
    r.register("shape.createRectangle", "New rectangle", "Create a rectangle.", |ctx, a: ShapeArgs| {
        shape(ctx, a, NodeKind::Rectangle)
    });
    r.register("shape.createEllipse", "New ellipse", "Create an ellipse.", |ctx, a: ShapeArgs| {
        shape(ctx, a, NodeKind::Ellipse)
    });
    r.register("text.create", "New text", "Create a text layer.", text_create);
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageCreate {
    /// Page name. Defaults to "Page N".
    name: Option<String>,
}

fn page_create(ctx: &mut CommandCtx, a: PageCreate) -> CommandResult {
    let id = ctx.ids.next_id();
    let name = a.name.unwrap_or_else(|| unique_name(ctx.doc, ROOT_ID, "Page"));
    let page = Node::new(id, NodeKind::Page, Some(ROOT_ID), ctx.doc.index_for_append(ROOT_ID), name);
    Ok(CommandOutput::ops(vec![Op::create(page)]).select(vec![id]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageRename {
    /// The page to rename.
    id: NodeId,
    /// New name (1–1024 characters).
    name: String,
}

fn page_rename(ctx: &mut CommandCtx, a: PageRename) -> CommandResult {
    let n = node(ctx.doc, a.id)?;
    if n.kind != NodeKind::Page {
        return Err(crate::CommandError::invalid(format!("{} is not a page", a.id)));
    }
    let name = a.name.trim();
    if name.is_empty() {
        return Err(crate::CommandError::invalid("page name cannot be empty"));
    }
    Ok(CommandOutput::ops(vec![Op::set(a.id, "name", name)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetColorProfile {
    profile: vangogh_schema::ColorProfile,
}

fn document_set_color_profile(ctx: &mut CommandCtx, a: SetColorProfile) -> CommandResult {
    let mut settings = node(ctx.doc, ROOT_ID)?.document.clone().unwrap_or_default();
    if settings.color_profile == a.profile {
        return Ok(CommandOutput::ops(vec![]));
    }
    settings.color_profile = a.profile;
    Ok(CommandOutput::ops(vec![Op::set(ROOT_ID, "document", settings)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetDefaultFont {
    /// A family name, or null to clear the document default.
    family: DefaultFont,
}

// An absent argument must not silently clear the document setting.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum DefaultFont {
    Name(String),
    Reset(()),
}

fn document_set_default_font(ctx: &mut CommandCtx, a: SetDefaultFont) -> CommandResult {
    let mut settings = node(ctx.doc, ROOT_ID)?.document.clone().unwrap_or_default();
    let family = match a.family {
        DefaultFont::Name(name) => Some(name),
        DefaultFont::Reset(()) => None,
    };
    if settings.default_font_family == family {
        return Ok(CommandOutput::ops(vec![]));
    }
    settings.default_font_family = family;
    Ok(CommandOutput::ops(vec![Op::set(ROOT_ID, "document", settings)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageDelete {
    /// The page to delete.
    id: NodeId,
}

fn page_delete(ctx: &mut CommandCtx, a: PageDelete) -> CommandResult {
    if node(ctx.doc, a.id)?.kind != NodeKind::Page {
        return Err(crate::CommandError::invalid(format!("{} is not a page", a.id)));
    }
    Ok(CommandOutput::ops(vec![Op::Delete { id: a.id }]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageId {
    /// The page.
    id: NodeId,
}

fn require_page(ctx: &CommandCtx, id: NodeId) -> Result<(), crate::CommandError> {
    if node(ctx.doc, id)?.kind != NodeKind::Page {
        return Err(crate::CommandError::invalid(format!("{id} is not a page")));
    }
    Ok(())
}

fn page_duplicate(ctx: &mut CommandCtx, a: PageId) -> CommandResult {
    require_page(ctx, a.id)?;
    let pages = ctx.doc.pages().to_vec();
    let pos = pages.iter().position(|p| *p == a.id).unwrap();
    let lo = ctx.doc.get(a.id).map(|n| n.index.clone());
    let hi = pages.get(pos + 1).and_then(|p| ctx.doc.get(*p)).map(|n| n.index.clone());
    let index = vangogh_schema::FractionalIndex::between(lo.as_ref(), hi.as_ref());
    let mut ops = vec![];
    let copy = crate::edit::copy_subtree(ctx, a.id, ROOT_ID, index, vangogh_geometry::Vec2::new(0.0, 0.0), &mut ops);
    let name = format!("{} copy", ctx.doc.get(a.id).unwrap().name);
    if let Some(Op::Create { node }) = ops.first_mut() {
        std::sync::Arc::make_mut(node).name = name;
    }
    Ok(CommandOutput::ops(ops).select(vec![copy]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageReorder {
    /// The page to move.
    id: NodeId,
    /// New position among the pages (0 = first).
    position: usize,
}

fn page_reorder(ctx: &mut CommandCtx, a: PageReorder) -> CommandResult {
    require_page(ctx, a.id)?;
    let others: Vec<NodeId> = ctx.doc.pages().iter().copied().filter(|p| *p != a.id).collect();
    let pos = a.position.min(others.len());
    if ctx.doc.pages().iter().position(|p| *p == a.id) == Some(pos) {
        return Err(crate::CommandError::new("no_op", "the page is already there"));
    }
    let lo = pos.checked_sub(1).and_then(|i| ctx.doc.get(others[i])).map(|n| n.index.clone());
    let hi = others.get(pos).and_then(|p| ctx.doc.get(*p)).map(|n| n.index.clone());
    let index = vangogh_schema::FractionalIndex::between(lo.as_ref(), hi.as_ref());
    Ok(CommandOutput::ops(vec![Op::Move { id: a.id, parent: ROOT_ID, index }]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FrameCreate {
    /// Parent page, section or frame. Defaults to the first page, or the source's parent with beside.
    pub parent: Option<NodeId>,
    /// Layer name. Defaults to "<preset> - N" for a frame made from a preset (a device preset, or
    /// `presetName`), otherwise "Frame N".
    pub name: Option<String>,
    /// Left edge in the parent's coordinates. Defaults to 0.
    pub x: Option<f64>,
    /// Top edge in the parent's coordinates. Defaults to 0.
    pub y: Option<f64>,
    /// Find room beside a top-level frame. Use a page ID to follow all its visible layers. Omit x, y and wrap.
    pub beside: Option<NodeId>,
    /// Width. Defaults to the device preset width (or 400).
    pub w: Option<f64>,
    /// Height. Defaults to the device preset height (or 300).
    pub h: Option<f64>,
    /// Device type for a screen on a page or in a section.
    pub device: Option<Device>,
    /// Device preset id, e.g. "iphone-16", "desktop", "ipad-pro-11". Implies the device.
    pub preset_id: Option<String>,
    /// The size preset (not a device) the frame is made from, e.g. "Slide 16:9", "A4": names it
    /// "<presetName> - N" unless `name` is given.
    pub preset_name: Option<String>,
    /// Fill color as hex. A screen defaults to white and a plain frame to none; pass "" for no fill.
    pub fill: Option<String>,
    /// Make a screen (a device or presetId implies one). Defaults to a plain frame, like markup's <Frame>.
    pub screen: Option<bool>,
    /// Layers in `parent` to move into the new frame, keeping their places on the canvas (drawing
    /// a frame around layers nests them).
    #[serde(default)]
    pub wrap: Vec<NodeId>,
    /// Position among the parent's children (0 = bottom; in auto layout, the start of the flow).
    /// Omit to place it on top (the end of the flow).
    pub position: Option<usize>,
}

fn frame_create(ctx: &mut CommandCtx, a: FrameCreate) -> CommandResult {
    let parent = if let Some(source) = a.beside {
        let anchor = node(ctx.doc, source)?;
        let parent = if anchor.kind == NodeKind::Page {
            source
        } else if ctx.doc.is_screen(source) {
            anchor.parent.unwrap()
        } else {
            return Err(crate::CommandError::invalid("beside needs a page or a top-level frame."));
        };
        if a.parent.is_some_and(|p| p != parent) {
            return Err(crate::CommandError::invalid("parent must match the destination implied by beside."));
        }
        if a.x.is_some() || a.y.is_some() || !a.wrap.is_empty() {
            return Err(crate::CommandError::invalid("Use beside without x, y or wrap."));
        }
        parent
    } else {
        parent_for(ctx, a.parent, NodeKind::Frame)?
    };
    let kind = node(ctx.doc, parent)?.kind;
    let has_device = a.device.is_some() || a.preset_id.is_some();
    let screen = a.screen.unwrap_or(has_device);
    if screen && !kind.is_screen_parent() {
        return Err(crate::CommandError::invalid("Place a screen on a page or section."));
    }
    if !screen && has_device {
        return Err(crate::CommandError::invalid("device and presetId require a screen."));
    }
    let preset = crate::screen::resolve_preset(a.device, a.preset_id.as_deref())?;
    let w = a.w.or(preset.map(|p| p.w)).unwrap_or(400.0);
    let h = a.h.or(preset.map(|p| p.h)).unwrap_or(300.0);
    check_size(w, h)?;
    let (x, y) = (a.x.unwrap_or_default(), a.y.unwrap_or_default());
    check_finite("x", x)?;
    check_finite("y", y)?;
    let id = ctx.ids.next_id();
    let preset_name = match a.preset_name.as_deref().map(str::trim) {
        Some("") => return Err(crate::CommandError::invalid("presetName must not be empty")),
        other => other,
    };
    let default_name = match (preset_name, screen, preset) {
        (Some(p), ..) => preset_frame_name(ctx.doc, parent, p),
        (None, true, Some(p)) => preset_frame_name(ctx.doc, parent, p.name),
        _ => unique_name(ctx.doc, parent, "Frame"),
    };
    let mut n = Node::new(
        id,
        NodeKind::Frame,
        Some(parent),
        index_at(ctx.doc, parent, a.position),
        a.name.unwrap_or(default_name),
    );
    n.transform = Affine::translate(x, y);
    n.size = Size::new(w, h);
    n.clips_content = true;
    n.fills = match a.fill.as_deref() {
        Some("") => vec![],
        Some(hex) => vec![solid(hex)?],
        None => default_fills(NodeKind::Frame, screen),
    };
    if screen {
        let device = preset.map(|p| p.device).or(a.device).unwrap_or(Device::Custom);
        n.screen =
            Some(ScreenMeta { device, preset_id: preset.map(|p| p.id.to_string()), variant_of: None, route: None });
    }
    // Wrapped layers keep their page positions: local = inv(frame's world) × their world.
    let world = ctx.doc.world_transform(parent).mul(&n.transform);
    let inv = world.invert().ok_or_else(|| crate::CommandError::invalid("the parent has a degenerate transform"))?;
    let mut wrapped: Vec<&Node> = Vec::with_capacity(a.wrap.len());
    for w in &a.wrap {
        let c = scene_node(ctx.doc, *w)?;
        if c.parent != Some(parent) {
            return Err(crate::CommandError::invalid(format!(
                "{w} isn't in {parent}, so it can't be wrapped by the new frame"
            )));
        }
        if !wrapped.iter().any(|x| x.id == c.id) {
            wrapped.push(c);
        }
    }
    wrapped.sort_by(|x, y| x.index.cmp(&y.index));
    let mut warnings = vec![];
    let mut ops = vec![create_layer(ctx.doc, n, &mut warnings)];
    for (c, index) in wrapped.iter().zip(vangogh_schema::FractionalIndex::n_between(None, None, wrapped.len())) {
        ops.push(Op::Move { id: c.id, parent: id, index });
        ops.push(Op::set(c.id, "transform", inv.mul(&ctx.doc.world_transform(c.id))));
    }
    let out = CommandOutput { warnings, ..CommandOutput::ops(ops).select(vec![id]) };
    if let Some(source) = a.beside {
        return Ok(out.beside(id, source, crate::screen::FRAME_GAP));
    }
    Ok(out)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ShapeArgs {
    /// Parent page, frame or group. Defaults to the first page.
    parent: Option<NodeId>,
    /// Layer name. Defaults to "Rectangle N" / "Ellipse N".
    name: Option<String>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// Width (default 100).
    #[serde(default = "hundred")]
    w: f64,
    /// Height (default 100).
    #[serde(default = "hundred")]
    h: f64,
    /// Fill color as hex. Defaults to #D9D9D9; pass "" for no fill.
    fill: Option<String>,
    /// Corner radius (rectangles only).
    corner_radius: Option<f64>,
    /// Position among the parent's children (0 = bottom; in auto layout, the start of the flow).
    /// Omit to place it on top (the end of the flow).
    position: Option<usize>,
}

fn hundred() -> f64 {
    100.0
}

fn shape(ctx: &mut CommandCtx, a: ShapeArgs, kind: NodeKind) -> CommandResult {
    let parent = parent_for(ctx, a.parent, kind)?;
    check_size(a.w, a.h)?;
    check_finite("x", a.x)?;
    check_finite("y", a.y)?;
    let id = ctx.ids.next_id();
    let base = if kind == NodeKind::Ellipse { "Ellipse" } else { "Rectangle" };
    let mut n = Node::new(
        id,
        kind,
        Some(parent),
        index_at(ctx.doc, parent, a.position),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, base)),
    );
    n.transform = Affine::translate(a.x, a.y);
    n.size = Size::new(a.w, a.h);
    n.fills = match a.fill.as_deref() {
        Some("") => vec![],
        Some(hex) => vec![solid(hex)?],
        None => default_fills(kind, false),
    };
    if let Some(r) = a.corner_radius {
        if kind != NodeKind::Rectangle {
            return Err(crate::CommandError::invalid("cornerRadius applies to rectangles only"));
        }
        n.corner_radius = r;
    }
    Ok(CommandOutput::layer(ctx.doc, n))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TextCreate {
    /// Parent page, frame or group. Defaults to the first page.
    parent: Option<NodeId>,
    /// The text content.
    characters: String,
    /// Layer name. Defaults to the first 40 characters of the text.
    name: Option<String>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// Font size in px (default 16).
    font_size: Option<f64>,
    /// Font weight 1–1000 (default 400).
    font_weight: Option<u16>,
    /// Font family. Omit to use the document default or the bundled family.
    font_family: Option<String>,
    /// Text color as hex (default #000000).
    fill: Option<String>,
    italic: Option<bool>,
    /// left | center | right | justify.
    align: Option<vangogh_schema::TextAlign>,
    /// Rich text: style runs over the characters (UTF-16 offsets).
    #[serde(default)]
    runs: Vec<vangogh_schema::TextRun>,
    /// Rich text: one entry per paragraph (lists).
    #[serde(default)]
    paragraphs: Vec<vangogh_schema::ParagraphStyle>,
    /// How the box sizes: autoWidth (grows with the text, lines break only at line breaks),
    /// autoHeight (fixed width `w`, wraps, grows down) or fixed (`w` × `h`). Defaults to autoHeight
    /// when `w` is given, fixed when `h` is given too, else autoWidth.
    resize: Option<vangogh_schema::TextResize>,
    /// Box width (autoHeight and fixed).
    w: Option<f64>,
    /// Box height (fixed).
    h: Option<f64>,
    /// Position among the parent's children (0 = bottom; in auto layout, the start of the flow).
    /// Omit to place it on top (the end of the flow).
    position: Option<usize>,
}

pub(super) fn new_text(ctx: &CommandCtx) -> TextData {
    let mut text = TextData::default();
    if let Some(family) = ctx.default_font {
        family.clone_into(&mut text.font_family);
    }
    text
}

pub(super) fn initial_text_resize(w: Option<f64>, h: Option<f64>) -> TextResize {
    match (w, h) {
        (Some(_), Some(_)) => TextResize::Fixed,
        (Some(_), None) => TextResize::AutoHeight,
        (None, _) => TextResize::AutoWidth,
    }
}

fn text_create(ctx: &mut CommandCtx, a: TextCreate) -> CommandResult {
    let parent = parent_for(ctx, a.parent, NodeKind::Text)?;
    check_finite("x", a.x)?;
    check_finite("y", a.y)?;
    let id = ctx.ids.next_id();
    let name = a.name.unwrap_or_else(|| text_layer_name(&a.characters));
    let mut n = Node::new(id, NodeKind::Text, Some(parent), index_at(ctx.doc, parent, a.position), name);
    let mut t = new_text(ctx);
    t.characters = a.characters;
    assign(&mut t.font_size, a.font_size);
    assign(&mut t.font_weight, a.font_weight);
    assign(&mut t.font_family, a.font_family);
    assign(&mut t.italic, a.italic);
    assign(&mut t.align, a.align);
    t.runs = a.runs;
    t.paragraphs = a.paragraphs;
    t.resize = a.resize.unwrap_or_else(|| initial_text_resize(a.w, a.h));
    let width = match (t.resize, a.w, a.h) {
        (TextResize::AutoWidth, None, None) => 0.0,
        (TextResize::AutoWidth, ..) => {
            return Err(crate::CommandError::invalid("an autoWidth text box takes no w or h"));
        }
        (TextResize::AutoHeight, Some(w), None) => w,
        (TextResize::AutoHeight, ..) => {
            return Err(crate::CommandError::invalid("an autoHeight text box needs w (and no h)"));
        }
        (TextResize::Fixed, Some(w), Some(h)) => {
            check_size(w, h)?;
            w
        }
        (TextResize::Fixed, ..) => return Err(crate::CommandError::invalid("a fixed text box needs w and h")),
    };
    if t.resize != TextResize::AutoWidth && !(width.is_finite() && width >= 1.0) {
        return Err(crate::CommandError::invalid("a text box's w must be at least 1"));
    }
    t.validate().map_err(crate::CommandError::invalid)?;
    t.normalize();
    n.size = match (t.resize, a.h) {
        (TextResize::Fixed, Some(h)) => Size::new(width, h),
        _ => crate::text::measure_text_size(&t, width),
    };
    n.text = Some(t);
    n.transform = Affine::translate(a.x, a.y);
    n.fills = match a.fill.as_deref() {
        Some(hex) => vec![solid(hex)?],
        None => default_fills(NodeKind::Text, false),
    };
    Ok(CommandOutput::layer(ctx.doc, n))
}

pub(crate) fn text_layer_name(characters: &str) -> String {
    // The first line: up to a paragraph break or a line separator (⇧Enter).
    let first_line = characters.split(['\n', '\u{2028}']).next().unwrap_or("").trim();
    if first_line.is_empty() {
        return "Text".into();
    }
    first_line.chars().take(40).collect()
}
