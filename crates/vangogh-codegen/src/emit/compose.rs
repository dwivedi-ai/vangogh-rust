//! Jetpack Compose (Compose UI 1.9+, Material-free): `Column`/`Row`/`Box`, `Modifier` chains,
//! `Text`, vectors drawn on a `Canvas` from their SVG path data. Absolute children are `offset`
//! inside a `Box`; grids become rows of cells with track widths / weights; tokens become
//! `VanGoghTheme.colors.name` (the theme object name is configurable).

use std::collections::{BTreeMap, BTreeSet};

mod paint;
use paint::{Helper, Space};

use crate::emit::native::{self, BoxStroke, Outline};
use crate::ir::*;
use crate::names::{kotlin_ident, kotlin_string, line_comment, num, num_prec, type_name};
use crate::{GeneratedFile, Options};

/// A composable call: comments, `Name(args) { children }`.
struct Call {
    comments: Vec<String>,
    name: String,
    /// `(name, value)`; the modifier chain is rendered first when present.
    args: Vec<(String, String)>,
    modifier: Vec<String>,
    /// Statements before the children (e.g. a Canvas draw block's body).
    body_lines: Vec<String>,
    children: Option<Vec<Call>>,
    /// How many of the first modifiers place the call in its parent (scope modifiers, offset).
    placed: usize,
}

impl Call {
    fn new(name: impl Into<String>) -> Call {
        Call {
            comments: Vec::new(),
            name: name.into(),
            args: Vec::new(),
            modifier: Vec::new(),
            body_lines: Vec::new(),
            children: None,
            placed: 0,
        }
    }
    fn arg(&mut self, k: impl Into<String>, v: impl Into<String>) {
        self.args.push((k.into(), v.into()));
    }

    fn render(&self, depth: usize, root_modifier: bool, out: &mut String) {
        let pad = "    ".repeat(depth);
        for c in &self.comments {
            out.push_str(&format!("{pad}// {}\n", line_comment(c)));
        }
        let mut args: Vec<String> = Vec::new();
        let base = if root_modifier { "modifier" } else { "Modifier" };
        // `Text(text = …, modifier = …)`: content first, like hand-written Compose.
        // Values over several lines (a draw block, an annotated string) are indented where they sit.
        let at = |v: &str, depth: usize| v.replace('\n', &format!("\n{}", "    ".repeat(depth)));
        let content_first = matches!(self.name.as_str(), "Text" | "Image") && !self.args.is_empty();
        if content_first {
            let (k, v) = &self.args[0];
            args.push(format!("{k} = {}", at(v, depth + 1)));
        }
        if !self.modifier.is_empty() || root_modifier {
            let chain = if self.modifier.len() <= 1 {
                format!("{base}{}", self.modifier.iter().map(|m| format!(".{}", at(m, depth + 1))).collect::<String>())
            } else {
                let inner = "    ".repeat(depth + 2);
                format!(
                    "{base}\n{}",
                    self.modifier
                        .iter()
                        .map(|m| format!("{inner}.{}", at(m, depth + 2)))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            args.push(format!("modifier = {chain}"));
        }
        for (k, v) in self.args.iter().skip(usize::from(content_first)) {
            let v = at(v, depth + 1);
            args.push(if k.is_empty() { v } else { format!("{k} = {v}") });
        }
        let one_line = args.len() <= 1 && !args.iter().any(|a| a.contains('\n'));
        let head = if args.is_empty() && self.children.is_some() {
            self.name.clone()
        } else if one_line {
            format!("{}({})", self.name, args.join(""))
        } else {
            let inner = "    ".repeat(depth + 1);
            format!(
                "{}(\n{}\n{pad})",
                self.name,
                args.iter().map(|a| format!("{inner}{a},")).collect::<Vec<_>>().join("\n")
            )
        };
        match &self.children {
            None if self.body_lines.is_empty() => out.push_str(&format!("{pad}{head}\n")),
            _ => {
                out.push_str(&format!("{pad}{head} {{\n"));
                for l in &self.body_lines {
                    out.push_str(&format!("{pad}    {l}\n"));
                }
                for c in self.children.iter().flatten() {
                    c.render(depth + 1, false, out);
                }
                out.push_str(&format!("{pad}}}\n"));
            }
        }
    }
}

/// Compose casts a drop shadow from the shape and draws it all, under the layer too.
const NOT_OPAQUE: &str = "This layer isn't opaque: its shadow is cast from its shape and shows under it here; the canvas casts it from what the layer draws, outside it.";

fn dp(v: f64) -> String {
    format!("{}.dp", num(v))
}

fn em(v: f64) -> String {
    format!("{}.em", num(v))
}

fn sp(v: f64) -> String {
    format!("{}.sp", num(v))
}

fn float(v: f64) -> String {
    format!("{}f", num_prec(v, 3))
}

struct Emitter<'a> {
    opts: &'a Options,
    imports: BTreeSet<&'static str>,
    helpers: BTreeSet<Helper>,
    /// Font families the download ships that the code uses, each with the variable axes the text
    /// sets (tag, value) → their `FontFamily` value's name.
    families: BTreeMap<(String, Vec<(String, String)>), String>,
    /// Vector outlines (`pathShape(…)`) for shadows → their `Shape` value's name.
    outlines: BTreeMap<String, String>,
    /// Inner shadows (`InnerShadowPainter(…)`) → their value's name (written after the outlines
    /// they may use).
    inner_shadows: BTreeMap<String, String>,
    /// The node being written is right to left (its own direction, else its ancestors'): under
    /// `LocalLayoutDirection` Rtl, start / end and `offset` are mirrored, while a design's text
    /// alignment, padding and positions are physical, so those are written absolute.
    rtl: bool,
}

impl Emitter<'_> {
    fn import(&mut self, i: &'static str) {
        self.imports.insert(i);
    }

    /// The name of a vector's outline (a `Shape` value written once for all its shadows).
    fn outline_of(&mut self, n: &IrNode, v: &IrVector) -> String {
        let shape = self.path_shape(v);
        let base = format!("{}Outline", type_name(&n.name, "Vector"));
        self.named(false, shape, &base)
    }

    /// A file-level value's name: one per distinct value, unique among the file's names.
    fn named(&mut self, inner_shadow: bool, value: String, base: &str) -> String {
        let taken: BTreeSet<String> =
            self.outlines.values().chain(self.inner_shadows.values()).chain(self.families.values()).cloned().collect();
        let map = if inner_shadow { &mut self.inner_shadows } else { &mut self.outlines };
        map.entry(value)
            .or_insert_with(|| {
                (1..)
                    .map(|i| if i == 1 { base.to_string() } else { format!("{base}{i}") })
                    .find(|n| !taken.contains(n))
                    .unwrap()
            })
            .clone()
    }

    /// A text's `fontFamily`: the family made of the download's font resources set to `axes`,
    /// else the platform's default with the family's name.
    fn font_family(&mut self, family: &str, axes: &BTreeMap<String, f64>, notes: &mut Vec<String>) -> String {
        self.import("androidx.compose.ui.text.font.FontFamily");
        if !self.opts.fonts.iter().any(|f| f.family == family) {
            if !axes.is_empty() {
                notes.push(format!("Variable font axes need the font's file: \"{family}\" is not in the download."));
            }
            return format!("FontFamily.Default /* {} */", crate::names::block_comment(family));
        }
        let taken: BTreeSet<String> = self.families.values().cloned().collect();
        let key = (family.to_string(), axes.iter().map(|(t, v)| (t.clone(), float(*v))).collect());
        let name = self.families.entry(key).or_insert_with(|| {
            let base = format!("{}Font", type_name(family, "Brand"));
            (1..)
                .map(|i| if i == 1 { base.clone() } else { format!("{base}{i}") })
                .find(|n| !taken.contains(n))
                .unwrap()
        });
        name.clone()
    }

    /// The `FontFamily` values [`Self::font_family`] named: each face the text uses, from the
    /// font resource that has it, set to its axes: a variable font's weight, the design's axes,
    /// and the optical size at the font's default, where the canvas keeps it.
    fn render_fonts(&mut self, uses: &[crate::assets::FontUse]) -> String {
        let mut out = String::new();
        for ((family, axes), name) in self.families.clone() {
            let mut entries = BTreeSet::new();
            for u in uses.iter().filter(|u| u.family == family) {
                let files = self.opts.fonts.iter().filter(|f| f.family == family);
                let Some(f) = files.min_by_key(|f| {
                    let off = if u.weight < f.weight[0] {
                        f.weight[0] - u.weight
                    } else {
                        u.weight.saturating_sub(f.weight[1])
                    };
                    (f.italic != u.italic, off)
                }) else {
                    continue;
                };
                let variable = f.weight[0] != f.weight[1];
                let weight = if variable { u.weight.clamp(f.weight[0], f.weight[1]) } else { f.weight[0] };
                let style = if f.italic { "FontStyle.Italic" } else { "FontStyle.Normal" };
                let res = crate::assets::font_resource(f);
                let mut settings: Vec<String> = Vec::new();
                if variable && !axes.iter().any(|(t, _)| t == "wght") {
                    settings.push(format!("FontVariation.weight({weight})"));
                }
                if let Some(o) = f.optical_size.filter(|_| !axes.iter().any(|(t, _)| t == "opsz")) {
                    settings.push(format!("FontVariation.Setting(\"opsz\", {})", float(o)));
                }
                settings.extend(axes.iter().map(|(t, v)| format!("FontVariation.Setting({}, {v})", kotlin_string(t))));
                entries.insert(if settings.is_empty() {
                    format!("Font(R.font.{res}, FontWeight({weight}), {style})")
                } else {
                    self.import("androidx.compose.ui.text.font.FontVariation");
                    format!(
                        "Font(R.font.{res}, FontWeight({weight}), {style}, variationSettings = FontVariation.Settings({}))",
                        settings.join(", ")
                    )
                });
            }
            self.import("androidx.compose.ui.text.font.Font");
            self.import("androidx.compose.ui.text.font.FontStyle");
            self.import("androidx.compose.ui.text.font.FontWeight");
            let entries: String = entries.iter().map(|e| format!("    {e},\n")).collect();
            out.push_str(&format!("private val {name} = FontFamily(\n{entries})\n\n"));
        }
        out
    }

    /// A number in a unit, with its token name as a comment.
    fn unit(&self, v: &StyleValue<f64>, f: fn(f64) -> String) -> String {
        match v {
            StyleValue::Raw { value } => f(*value),
            StyleValue::Token { name, fallback, .. } => {
                format!("{} /* {} */", f(*fallback), crate::names::block_comment(name))
            }
        }
    }

    fn shape(&mut self, n: &IrNode) -> Option<String> {
        match (n.shape, &n.style.corner_radius) {
            (IrShape::Ellipse, _) => {
                let b = n.layout.bounds;
                if (b.width - b.height).abs() < 1e-9 {
                    self.import("androidx.compose.foundation.shape.CircleShape");
                    Some("CircleShape".into())
                } else {
                    self.helpers.insert(Helper::Ellipse);
                    Some("EllipseShape".into())
                }
            }
            (_, Some(r)) => {
                self.import("androidx.compose.foundation.shape.RoundedCornerShape");
                Some(format!("RoundedCornerShape({})", self.unit(r, dp)))
            }
            _ => None,
        }
    }

    fn call(&mut self, n: &IrNode, parent: Option<&IrNode>) -> Call {
        let outer_rtl = self.rtl;
        if let Some(d) = n.layout.direction {
            self.rtl = d == IrDirection::Rtl;
        }
        let c = self.call_in_direction(n, parent, outer_rtl);
        self.rtl = outer_rtl;
        // In an auto layout each layer above a mask is masked on its own (a Box's are grouped:
        // `box_children`).
        let Some(p) = parent.filter(|p| p.layout.auto_layout.is_some()) else { return c };
        match p.mask_for(n) {
            Some(m) => {
                let mut c = self.masked(c, n, m);
                c.comments.extend(super::masked_apart(p, m, n));
                c
            }
            None => c,
        }
    }

    /// `n` in its direction (`self.rtl`); `parent_rtl`: the Box placing it is right to left.
    fn call_in_direction(&mut self, n: &IrNode, parent: Option<&IrNode>, parent_rtl: bool) -> Call {
        if n.mask.is_some() {
            // In an auto layout, a mask keeps its place and draws nothing (see `masked`).
            self.import("androidx.compose.foundation.layout.Spacer");
            self.import("androidx.compose.foundation.layout.size");
            self.import("androidx.compose.ui.unit.dp");
            let mut c = Call::new("Spacer");
            c.modifier.push(format!("size({}, {})", dp(n.layout.bounds.width), dp(n.layout.bounds.height)));
            c.comments.push("A mask: the layers above it show through it.".into());
            return c;
        }
        let linked = n.component.as_ref().filter(|c| c.import.is_some());
        let mut notes = super::native_notes(n, linked.is_some());
        let size = (n.layout.bounds.width, n.layout.bounds.height);
        let mut wrapped = false;
        let mut c = if let Some(comp) = linked {
            let mut c = Call::new(type_name(&comp.name, "Component"));
            for (k, v) in &comp.props {
                let val = match v {
                    IrPropValue::Text { value } | IrPropValue::Variant { value } => kotlin_string(value),
                    IrPropValue::Number { value } if value.fract() == 0.0 && value.abs() < 1e15 => {
                        format!("{}", *value as i64)
                    }
                    IrPropValue::Number { value } => float(*value),
                    IrPropValue::Boolean { value } => value.to_string(),
                };
                c.arg(kotlin_ident(k), val);
            }
            c
        } else {
            match n.kind {
                IrKind::Text => self.text(n, &mut notes),
                IrKind::Image => {
                    self.import("androidx.compose.foundation.Image");
                    self.import("androidx.compose.ui.res.painterResource");
                    self.import("androidx.compose.ui.layout.ContentScale");
                    let hash = n.image.as_ref().map(|i| i.hash.as_str()).unwrap_or("");
                    let res = crate::assets::drawable(hash);
                    let file = crate::assets::image_path(crate::Target::Compose, hash, self.opts);
                    notes.push(format!("Image asset: the download's {file} goes in your app's res/drawable."));
                    let mut c = Call::new("Image");
                    c.arg("painter", format!("painterResource(R.drawable.{res})"));
                    let label = n.semantics.as_ref().and_then(|s| s.label.clone());
                    c.arg("contentDescription", label.map(|l| kotlin_string(&l)).unwrap_or_else(|| "null".into()));
                    let fit = n.image.as_ref().is_some_and(|i| i.scale_mode == IrImageScale::Fit);
                    c.arg("contentScale", if fit { "ContentScale.Fit" } else { "ContentScale.Crop" });
                    c
                }
                IrKind::Vector => self.vector(n, &mut notes),
                IrKind::Stack | IrKind::Grid if n.layout.auto_layout.is_some() => {
                    let (c, w) = self.container(n, &mut notes);
                    wrapped = w;
                    c
                }
                _ => {
                    self.import("androidx.compose.foundation.layout.Box");
                    let mut c = Call::new("Box");
                    if !n.children.is_empty() {
                        c.children = Some(self.box_children(n));
                    }
                    c
                }
            }
        };

        // Placement in the parent.
        let mut m: Vec<String> = Vec::new();
        if let Some(d) = n.layout.direction {
            let dir = if d == IrDirection::Rtl { "Rtl" } else { "Ltr" };
            notes.push(format!(
                "Layout direction {dir}: wrap this in CompositionLocalProvider(LocalLayoutDirection provides \
                 LayoutDirection.{dir})."
            ));
        }
        if n.layout.position == IrPosition::Absolute && parent.is_some() {
            let b = n.layout.bounds;
            // From the top-left, as designed: a right-to-left Box's `TopStart` and `offset` mirror.
            if parent_rtl {
                self.import("androidx.compose.ui.AbsoluteAlignment");
                m.push("align(AbsoluteAlignment.TopLeft)".into());
            }
            if b.x != 0.0 || b.y != 0.0 {
                let offset = if self.rtl {
                    self.import("androidx.compose.foundation.layout.absoluteOffset");
                    "absoluteOffset"
                } else {
                    self.import("androidx.compose.foundation.layout.offset");
                    "offset"
                };
                self.import("androidx.compose.ui.unit.dp");
                m.push(format!("{offset}(x = {}, y = {})", dp(b.x), dp(b.y)));
            }
            if n.layout.constraints != IrAxes::splat(IrConstraint::Min) {
                notes.push("Constraints are not exported to Compose; positioned from the top-left.".into());
            }
        }
        let flex_parent = parent
            .and_then(|p| p.layout.auto_layout.as_ref())
            .filter(|al| al.mode != IrLayoutMode::Grid && n.layout.position == IrPosition::Flow);
        if let Some(al) = flex_parent {
            let row = al.mode == IrLayoutMode::Horizontal;
            if (if row { n.layout.sizing.x } else { n.layout.sizing.y }) == IrSizing::Fill {
                m.push("weight(1f)".into());
            }
            if let Some(a) = n.layout.align_self.filter(|a| *a != al.cross_align) {
                self.import("androidx.compose.ui.Alignment");
                m.push(match (row, a) {
                    (true, IrAlign::Baseline) => "alignByBaseline()".into(),
                    (true, a) => format!("align(Alignment.{})", ["Top", "CenterVertically", "Bottom"][align_index(a)]),
                    (false, a) => {
                        format!("align(Alignment.{})", ["Start", "CenterHorizontally", "End"][align_index(a)])
                    }
                });
            } else if row && al.cross_align == IrAlign::Baseline && n.layout.sizing.y != IrSizing::Fill {
                m.push("alignByBaseline()".into());
            }
        }
        // A child's stroke outside its box pushes its neighbours in a strokes-in-layout parent.
        if n.layout.position == IrPosition::Flow
            && parent.and_then(|p| p.layout.auto_layout.as_ref()).is_some_and(|al| al.strokes_in_layout)
        {
            let [t, r, b, l] = native::stroke_room(n, false);
            if [t, r, b, l].iter().any(|v| *v > 0.0) {
                self.import("androidx.compose.foundation.layout.absolutePadding");
                self.import("androidx.compose.ui.unit.dp");
                m.push(format!(
                    "absolutePadding(left = {}, top = {}, right = {}, bottom = {})",
                    dp(l),
                    dp(t),
                    dp(r),
                    dp(b)
                ));
            }
        }
        // A rotated, skewed or mirrored layer takes the room of its bounding box (outside its turn).
        let [t, r, b, l] = n.layout.turned_room();
        if [t, r, b, l] != [0.0; 4] {
            self.helpers.insert(Helper::Room);
            self.import("androidx.compose.ui.unit.dp");
            m.push(format!("room(left = {}, top = {}, right = {}, bottom = {})", dp(l), dp(t), dp(r), dp(b)));
        }
        let placed = m.len();
        // Layer transforms.
        let mut layer: Vec<String> = Vec::new();
        if n.layout.rotation != 0.0 {
            layer.push(format!("rotationZ = {}", float(n.layout.rotation)));
        }
        if n.layout.flip_x {
            layer.push("scaleX = -1f".into());
        }
        if !layer.is_empty() {
            self.import("androidx.compose.ui.graphics.graphicsLayer");
            self.import("androidx.compose.ui.graphics.TransformOrigin");
            layer.push("transformOrigin = TransformOrigin(0f, 0f)".into());
        }
        // A layer has no skew; its drawing does (inside the mirroring: S(−1, 1)·K(t) = K(−t)·S).
        let skew = if n.layout.skew == 0.0 {
            None
        } else {
            let t = n.layout.skew.to_radians().tan() * if n.layout.flip_x { -1.0 } else { 1.0 };
            self.import("androidx.compose.ui.draw.drawWithContent");
            self.import("androidx.compose.ui.graphics.Matrix");
            self.import("androidx.compose.ui.graphics.drawscope.withTransform");
            Some(format!(
                "drawWithContent {{\n    withTransform({{ transform(Matrix().apply {{ values[Matrix.SkewX] = {}f }}) }}) {{\n        this@drawWithContent.drawContent()\n    }}\n}}",
                num_prec(t, 4)
            ))
        };
        // Opacity and blending apply to the layer as a whole, in a picture of its own. One the
        // size of the box (`alpha`, an offscreen `graphicsLayer`) would cut off what reaches past it.
        let reach = native::reach(n);
        let blend = n.style.blend_mode.map(|b| {
            self.import("androidx.compose.ui.graphics.BlendMode");
            let name =
                serde_json::to_value(b).ok().and_then(|v| v.as_str().map(crate::names::pascal)).unwrap_or_default();
            format!("BlendMode.{name}")
        });
        if !layer.is_empty() {
            m.push(format!("graphicsLayer {{ {} }}", std::mem::take(&mut layer).join("; ")));
        }
        m.extend(skew);
        if (blend.is_some() || n.style.opacity.is_some()) && reach > 0.0 {
            self.helpers.insert(Helper::Layer);
            self.import("androidx.compose.ui.unit.dp");
            let mut args: Vec<String> = Vec::new();
            if let Some(o) = &n.style.opacity {
                args.push(format!("alpha = {}", self.unit(o, float)));
            }
            if let Some(b) = blend {
                args.push(format!("blendMode = {b}"));
            }
            args.push(format!("reach = {}", dp(reach)));
            m.push(format!("layer({})", args.join(", ")));
        } else {
            if let Some(b) = blend {
                self.import("androidx.compose.ui.graphics.CompositingStrategy");
                layer.push(format!("blendMode = {b}"));
                layer.push("compositingStrategy = CompositingStrategy.Offscreen".into());
            }
            if !layer.is_empty() {
                self.import("androidx.compose.ui.graphics.graphicsLayer");
                m.push(format!("graphicsLayer {{ {} }}", layer.join("; ")));
            }
            if let Some(o) = &n.style.opacity {
                self.import("androidx.compose.ui.draw.alpha");
                m.push(format!("alpha({})", self.unit(o, float)));
            }
        }
        // Semantics.
        let sem = n.semantics.clone().unwrap_or_default();
        if matches!(sem.role, Some(IrRole::Button) | Some(IrRole::Link)) {
            self.import("androidx.compose.foundation.clickable");
            self.import("androidx.compose.ui.semantics.Role");
            m.push("clickable(role = Role.Button) {}".into());
        }
        let mut sem_items: Vec<String> = Vec::new();
        if sem.role == Some(IrRole::Heading) {
            self.import("androidx.compose.ui.semantics.heading");
            sem_items.push("heading()".into());
        }
        let role = match sem.role {
            Some(IrRole::Checkbox) => Some("Checkbox"),
            Some(IrRole::Radio) => Some("RadioButton"),
            Some(IrRole::Switch) => Some("Switch"),
            Some(IrRole::Tab) => Some("Tab"),
            Some(IrRole::MenuItem) => Some("Button"),
            _ => None,
        };
        if let Some(r) = role {
            self.import("androidx.compose.ui.semantics.Role");
            self.import("androidx.compose.ui.semantics.role");
            sem_items.push(format!("role = Role.{r}"));
        }
        if sem.role == Some(IrRole::Slider) {
            self.import("androidx.compose.ui.semantics.ProgressBarRangeInfo");
            self.import("androidx.compose.ui.semantics.progressBarRangeInfo");
            sem_items.push("progressBarRangeInfo = ProgressBarRangeInfo(0f, 0f..1f)".into());
        }
        if sem.role == Some(IrRole::Dialog) {
            self.import("androidx.compose.ui.semantics.dialog");
            sem_items.push("dialog()".into());
        }
        let hidden = sem.role == Some(IrRole::Presentation);
        if let Some(l) = sem.label.as_ref().filter(|_| n.kind != IrKind::Image && !hidden) {
            self.import("androidx.compose.ui.semantics.contentDescription");
            sem_items.push(format!("contentDescription = {}", kotlin_string(l)));
        }
        if hidden {
            // Decorative: hidden, with everything inside it.
            self.import("androidx.compose.ui.semantics.clearAndSetSemantics");
            m.push("clearAndSetSemantics {}".into());
        } else if !sem_items.is_empty() {
            self.import("androidx.compose.ui.semantics.semantics");
            // A widget drawn from layers is one node: its parts merged.
            let merge = if sem.role.is_some_and(IrRole::is_widget) { "(mergeDescendants = true)" } else { "" };
            m.push(format!("semantics{merge} {{ {} }}", sem_items.join("; ")));
        }
        // Size.
        self.size(&mut m, n, parent);
        if let Some(t) = n.style.text.as_ref().filter(|t| t.resize == IrTextResize::Fixed && n.kind == IrKind::Text) {
            let v = match t.align_v {
                IrTextAlignV::Top => None,
                IrTextAlignV::Middle => Some("CenterVertically"),
                IrTextAlignV::Bottom => Some("Bottom"),
            };
            if let Some(v) = v {
                self.import("androidx.compose.foundation.layout.wrapContentHeight");
                self.import("androidx.compose.ui.Alignment");
                m.push(format!("wrapContentHeight(Alignment.{v})"));
            }
        }
        // Cross-axis Fill children of a hugging stack stretch to the tallest / widest sibling.
        if let Some(al) = n.layout.auto_layout.as_ref().filter(|al| al.mode != IrLayoutMode::Grid && !al.wrap) {
            let row = al.mode == IrLayoutMode::Horizontal;
            let hugs = if row { n.layout.sizing.y } else { n.layout.sizing.x } == IrSizing::Hug;
            let stretch = n.children.iter().any(|c| {
                c.layout.position == IrPosition::Flow
                    && (if row { c.layout.sizing.y } else { c.layout.sizing.x }) == IrSizing::Fill
            });
            if hugs && stretch && linked.is_none() {
                self.import("androidx.compose.foundation.layout.IntrinsicSize");
                self.import(if row {
                    "androidx.compose.foundation.layout.height"
                } else {
                    "androidx.compose.foundation.layout.width"
                });
                m.push(format!("{}(IntrinsicSize.Max)", if row { "height" } else { "width" }));
            }
        }
        // Look (drawn behind the content, inside the size).
        let shape = self.shape(n);
        let boxy = !matches!(n.kind, IrKind::Text | IrKind::Vector | IrKind::Image) && linked.is_none();
        let mut inner_shadows: Vec<String> = Vec::new();
        for e in &n.style.effects {
            match e {
                IrEffect::DropShadow { color, x, y, blur, spread, .. }
                | IrEffect::InnerShadow { color, x, y, blur, spread }
                    if n.kind != IrKind::Text && (n.kind != IrKind::Vector || filled_area(n)) =>
                {
                    let inner = matches!(e, IrEffect::InnerShadow { .. });
                    let f = "dropShadow";
                    if !inner {
                        self.import("androidx.compose.ui.draw.dropShadow");
                    }
                    self.import("androidx.compose.ui.graphics.shadow.Shadow");
                    self.import("androidx.compose.ui.unit.DpOffset");
                    self.import("androidx.compose.ui.unit.dp");
                    // A vector's shadows follow its outline.
                    let sh = match n.vector.as_ref().filter(|_| n.kind == IrKind::Vector) {
                        Some(v) => self.outline_of(n, v),
                        None => shape.clone().unwrap_or_else(|| {
                            self.import("androidx.compose.ui.graphics.RectangleShape");
                            "RectangleShape".into()
                        }),
                    };
                    let col = self.color_value(color);
                    let shadow = format!(
                        "Shadow(radius = {}, spread = {}, color = {col}, offset = DpOffset({}, {}))",
                        dp(*blur),
                        dp(*spread),
                        dp(*x),
                        dp(*y)
                    );
                    if inner {
                        // Over everything the layer draws, its stroke too, as the canvas draws it:
                        // after the content (`Modifier.innerShadow` draws under what follows it).
                        self.import("androidx.compose.ui.graphics.shadow.InnerShadowPainter");
                        let base = format!("{}InnerShadow", type_name(&n.name, "Layer"));
                        inner_shadows.push(self.named(true, format!("InnerShadowPainter({sh}, {shadow})"), &base));
                    } else {
                        if !n.opaque() && n.image.is_none() {
                            notes.push(NOT_OPAQUE.into());
                        }
                        m.push(format!("{f}({sh}, {shadow})"));
                    }
                }
                // A text's drop shadow is its style's (`text_look`).
                IrEffect::DropShadow { .. } if n.kind == IrKind::Text => {}
                IrEffect::InnerShadow { .. } if n.kind == IrKind::Text => {
                    notes.push("Inner shadows on text are not exported to Compose.".into())
                }
                IrEffect::DropShadow { .. } | IrEffect::InnerShadow { .. } => {
                    notes.push("Shadows on unfilled vectors are not exported to Compose.".into())
                }
                IrEffect::LayerBlur { blur } => {
                    self.import("androidx.compose.ui.draw.blur");
                    self.import("androidx.compose.ui.unit.dp");
                    m.push(format!("blur({})", dp(blur / 2.0)));
                }
                IrEffect::BackgroundBlur { .. } => notes.push("Background blur is not exported to Compose.".into()),
            }
        }
        // A stroke `border` can't draw is drawn over the content here, before the clip: a frame's
        // clip doesn't cut its own stroke.
        let drawn = (boxy || n.kind == IrKind::Image)
            .then(|| native::box_stroke(n, true))
            .flatten()
            .and_then(|b| self.stroke_drawing(n, &b, &mut notes));
        if !inner_shadows.is_empty() {
            self.import("androidx.compose.ui.draw.drawWithContent");
            let draws: String = inner_shadows.iter().map(|p| format!("\n    with({p}) {{ draw(size) }}")).collect();
            m.push(format!("drawWithContent {{\n    drawContent(){draws}\n}}"));
        }
        if let Some(d) = &drawn {
            m.push(d.clone());
        }
        // A picture fill is cropped to the box, as the canvas crops it.
        let pictures = (boxy || n.kind == IrKind::Image)
            && n.style
                .fills
                .iter()
                .any(|p| matches!(p, IrPaint::Image { scale_mode, .. } if *scale_mode != IrImageScale::Tile));
        if n.style.clips_content || n.kind == IrKind::Image || pictures {
            match &shape {
                Some(s) => {
                    self.import("androidx.compose.ui.draw.clip");
                    m.push(format!("clip({s})"))
                }
                None => {
                    self.import("androidx.compose.ui.draw.clipToBounds");
                    m.push("clipToBounds()".into());
                }
            }
        }
        if boxy || n.kind == IrKind::Image {
            for p in &n.style.fills {
                if let IrPaint::Image { hash, scale_mode, opacity, .. } = p
                    && *scale_mode != IrImageScale::Tile
                {
                    m.push(self.picture(hash, *scale_mode, *opacity, &mut notes));
                    continue;
                }
                let (e, _) = self.paint(p, Space::Layer(size), &mut notes);
                self.import("androidx.compose.foundation.background");
                m.push(match &shape {
                    Some(s) => format!("background({e}, {s})"),
                    None => format!("background({e})"),
                });
            }
            if let Some(s) = n.style.stroke.as_ref().filter(|_| drawn.is_none())
                && let Some(p) = s.paints.last()
            {
                let (e, _) = self.paint(p, Space::Layer(size), &mut notes);
                self.import("androidx.compose.foundation.border");
                self.import("androidx.compose.ui.unit.dp");
                let w = self.unit(&s.weight, dp);
                m.push(match &shape {
                    Some(sh) => format!("border({w}, {e}, {sh})"),
                    None => format!("border({w}, {e})"),
                });
            }
        }
        if let Some(al) = n.layout.auto_layout.as_ref().filter(|_| linked.is_none()) {
            if wrapped {
                // The flow inside the wrapper Box takes the padding and fills the fixed axes.
                let mut inner: Vec<String> = Vec::new();
                if n.layout.sizing.x != IrSizing::Hug {
                    self.import("androidx.compose.foundation.layout.fillMaxWidth");
                    inner.push("fillMaxWidth()".into());
                }
                if n.layout.sizing.y != IrSizing::Hug {
                    self.import("androidx.compose.foundation.layout.fillMaxHeight");
                    inner.push("fillMaxHeight()".into());
                }
                self.padding(&mut inner, n, al);
                if let Some(first) = c.children.as_mut().and_then(|k| k.first_mut()) {
                    first.modifier = inner;
                }
            } else {
                self.padding(&mut m, n, al);
            }
        }
        c.modifier = m;
        c.placed = placed;
        c.comments.extend(notes);
        c
    }

    /// A Box's children, each mask grouping the layers above it (up to the next mask) with
    /// itself drawn over them `DstIn`: they show where it is opaque (vangogh-render `draw_mask`).
    fn box_children(&mut self, n: &IrNode) -> Vec<Call> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < n.children.len() {
            let c = &n.children[i];
            if c.mask.is_none() {
                out.push(self.call(c, Some(n)));
                i += 1;
                continue;
            }
            let end = (i + 1..n.children.len()).find(|&k| n.children[k].mask.is_some()).unwrap_or(n.children.len());
            let mut kids: Vec<Call> = n.children[i + 1..end].iter().map(|k| self.call(k, Some(n))).collect();
            i = end;
            if kids.is_empty() {
                continue;
            }
            let drawing = self.call(&native::mask_drawing(c), Some(n));
            kids.push(self.mask_layer(c, drawing));
            let mut group = Call::new("Box");
            group.comments.push("Masked: these layers show through the mask, the last child.".into());
            group.modifier = vec![
                "matchParentSize()".into(),
                "graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }".into(),
            ];
            group.children = Some(kids);
            out.push(group);
        }
        out
    }

    /// The mask `m` drawn over what is before it in an offscreen parent, `DstIn`: that shows where
    /// the mask is opaque, or (luminance) bright.
    fn mask_layer(&mut self, m: &IrNode, drawing: Call) -> Call {
        self.import("androidx.compose.foundation.layout.Box");
        self.import("androidx.compose.ui.graphics.graphicsLayer");
        self.import("androidx.compose.ui.graphics.CompositingStrategy");
        self.import("androidx.compose.ui.graphics.BlendMode");
        let mut layer = vec![
            "compositingStrategy = CompositingStrategy.Offscreen".to_string(),
            "blendMode = BlendMode.DstIn".to_string(),
        ];
        let luminance = m.mask == Some(IrMaskKind::Luminance);
        if luminance {
            // Brightness as opacity (Skia's luma, as the canvas).
            self.import("androidx.compose.ui.graphics.ColorFilter");
            self.import("androidx.compose.ui.graphics.ColorMatrix");
            layer.push(
                "colorFilter = ColorFilter.colorMatrix(ColorMatrix(floatArrayOf(\n    0f, 0f, 0f, 0f, 0f,\n    0f, 0f, 0f, 0f, 0f,\n    0f, 0f, 0f, 0f, 0f,\n    0.2126f, 0.7152f, 0.0722f, 0f, 0f,\n)))"
                    .into(),
            );
        }
        let mut mask = Call::new("Box");
        mask.modifier = vec!["matchParentSize()".into(), format!("graphicsLayer {{\n    {}\n}}", layer.join("\n    "))];
        if luminance {
            // A color matrix sees colors without their opacity: over opaque black, a soft or
            // see-through part of the mask is as dark as it is faint (opacity × brightness).
            self.import("androidx.compose.foundation.background");
            self.import("androidx.compose.ui.graphics.Color");
            mask.modifier.push("background(Color.Black)".into());
        }
        mask.children = Some(vec![drawing]);
        mask
    }

    /// `c`, the call of `n`, seen through the mask `m` below it in an auto layout: a Box in its
    /// place (taking its placing modifiers, its size passed through) holds it and the mask.
    fn masked(&mut self, mut c: Call, n: &IrNode, m: &IrNode) -> Call {
        self.import("androidx.compose.foundation.layout.Box");
        let mut drawing = self.call(&native::mask_drawing(m), None);
        // Its own size, though larger than the layer it masks.
        self.import("androidx.compose.foundation.layout.wrapContentSize");
        self.import("androidx.compose.ui.Alignment");
        drawing.modifier.insert(0, "wrapContentSize(Alignment.TopStart, unbounded = true)".into());
        let (dx, dy) = (m.layout.bounds.x - n.layout.bounds.x, m.layout.bounds.y - n.layout.bounds.y);
        if dx != 0.0 || dy != 0.0 {
            self.import("androidx.compose.foundation.layout.offset");
            self.import("androidx.compose.ui.unit.dp");
            drawing.modifier.insert(0, format!("offset(x = {}, y = {})", dp(dx), dp(dy)));
        }
        let mut w = Call::new("Box");
        w.comments.push("Masked: seen through the mask, the last child.".into());
        if n.layout.transformed() {
            w.comments.push("The mask is placed as if this layer were upright.".into());
        }
        w.modifier = c.modifier.drain(..c.placed).collect();
        w.placed = w.modifier.len();
        c.placed = 0;
        self.import("androidx.compose.ui.graphics.graphicsLayer");
        self.import("androidx.compose.ui.graphics.CompositingStrategy");
        w.modifier.push("graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }".into());
        w.arg("propagateMinConstraints", "true");
        let mask = self.mask_layer(m, drawing);
        w.children = Some(vec![c, mask]);
        w
    }

    /// A picture fill (not tiled): the download's drawable, scaled as designed.
    fn picture(&mut self, hash: &str, mode: IrImageScale, opacity: f64, notes: &mut Vec<String>) -> String {
        self.import("androidx.compose.ui.draw.paint");
        self.import("androidx.compose.ui.res.painterResource");
        self.import("androidx.compose.ui.layout.ContentScale");
        let file = crate::assets::image_path(crate::Target::Compose, hash, self.opts);
        notes.push(format!("Image asset: the download's {file} goes in your app's res/drawable."));
        let scale = if mode == IrImageScale::Fit { "ContentScale.Fit" } else { "ContentScale.Crop" };
        let alpha = if opacity < 1.0 { format!(", alpha = {}", float(opacity)) } else { String::new() };
        format!(
            "paint(painterResource(R.drawable.{}), sizeToIntrinsics = false, contentScale = {scale}{alpha})",
            crate::assets::drawable(hash)
        )
    }

    /// A box's stroke `border` can't draw (per-side weights, dashes, centred and outside
    /// strokes): drawn over the content from the canvas's outlines ([`native::box_stroke`]).
    fn stroke_drawing(&mut self, n: &IrNode, b: &BoxStroke, notes: &mut Vec<String>) -> Option<String> {
        let s = n.style.stroke.as_ref()?;
        let (e, _) = self.paint(s.paints.last()?, Space::Layer((n.layout.bounds.width, n.layout.bounds.height)), notes);
        self.import("androidx.compose.ui.draw.drawWithContent");
        self.import("androidx.compose.ui.unit.dp");
        let dashes = |this: &mut Self| -> Option<String> {
            if s.dashes.is_empty() {
                return None;
            }
            this.import("androidx.compose.ui.graphics.PathEffect");
            let d = s.dashes.iter().map(|d| format!("{}.dp.toPx()", float(*d))).collect::<Vec<_>>().join(", ");
            Some(format!("pathEffect = PathEffect.dashPathEffect(floatArrayOf({d}))"))
        };
        let mut lines = vec!["drawContent()".to_string()];
        match b {
            BoxStroke::Ring { outer, inner } => {
                let o = self.outline(outer);
                match inner {
                    Some(i) => {
                        self.import("androidx.compose.ui.graphics.Path");
                        self.import("androidx.compose.ui.graphics.PathFillType");
                        let i = self.outline(i);
                        lines.push("drawPath(".into());
                        lines.push("    Path().apply {".into());
                        lines.push("        fillType = PathFillType.EvenOdd".into());
                        lines.push(format!("        addPath({o})"));
                        lines.push(format!("        addPath({i})"));
                        lines.push("    },".into());
                        lines.push(format!("    {e},"));
                        lines.push(")".into());
                    }
                    None => lines.push(format!("drawPath({o}, {e})")),
                }
            }
            BoxStroke::Sides { outer, lines: sides } => {
                self.import("androidx.compose.ui.graphics.drawscope.clipPath");
                self.import("androidx.compose.ui.geometry.Offset");
                let o = self.outline(outer);
                let effect = dashes(self);
                lines.push(format!("clipPath({o}) {{"));
                for l in sides {
                    let at = |a: native::Anchor| {
                        let (x, y) =
                            (px_at(a.unit[0], a.offset[0], "size.width"), px_at(a.unit[1], a.offset[1], "size.height"));
                        format!("Offset({x}, {y})")
                    };
                    let mut args = vec![
                        e.clone(),
                        format!("start = {}", at(l.from)),
                        format!("end = {}", at(l.to)),
                        format!("strokeWidth = {}.dp.toPx()", float(l.weight)),
                    ];
                    args.extend(effect.clone());
                    lines.extend(wrapped("drawLine", &args).iter().map(|l| format!("    {l}")));
                }
                lines.push("}".into());
            }
            BoxStroke::Traced { path, width, align } => {
                self.import("androidx.compose.ui.graphics.drawscope.Stroke");
                let outline = match path {
                    native::Path::Oval => {
                        self.helpers.insert(Helper::OvalOutline);
                        "ovalOutline()".to_string()
                    }
                    native::Path::Rounded(o) => self.outline(o),
                };
                let mut st = vec![format!("width = {}.dp.toPx()", float(*width))];
                match s.cap {
                    IrStrokeCap::None => {}
                    cap => {
                        self.import("androidx.compose.ui.graphics.StrokeCap");
                        st.push(format!(
                            "cap = StrokeCap.{}",
                            if cap == IrStrokeCap::Round { "Round" } else { "Square" }
                        ));
                    }
                }
                match s.join {
                    IrStrokeJoin::Miter => {}
                    j => {
                        self.import("androidx.compose.ui.graphics.StrokeJoin");
                        st.push(format!(
                            "join = StrokeJoin.{}",
                            if j == IrStrokeJoin::Round { "Round" } else { "Bevel" }
                        ));
                    }
                }
                st.extend(dashes(self));
                let draw =
                    wrapped("drawPath", &["outline".into(), e.clone(), format!("style = Stroke({})", st.join(", "))]);
                lines.push(format!("val outline = {outline}"));
                match align {
                    IrStrokeAlign::Center => lines.extend(draw),
                    IrStrokeAlign::Inside | IrStrokeAlign::Outside => {
                        self.import("androidx.compose.ui.graphics.drawscope.clipPath");
                        let op = if *align == IrStrokeAlign::Outside {
                            self.import("androidx.compose.ui.graphics.ClipOp");
                            ", clipOp = ClipOp.Difference"
                        } else {
                            ""
                        };
                        lines.push(format!("clipPath(outline{op}) {{"));
                        lines.extend(draw.iter().map(|l| format!("    {l}")));
                        lines.push("}".into());
                    }
                }
            }
        }
        // A line holding an outline over several lines: those follow its indentation.
        let body: Vec<String> = lines
            .iter()
            .map(|l| {
                let pad = " ".repeat(4 + l.len() - l.trim_start().len());
                format!("    {}", l.replace('\n', &format!("\n{pad}")))
            })
            .collect();
        Some(format!("drawWithContent {{\n{}\n}}", body.join("\n")))
    }

    /// The draw scope's path of an outline (dp).
    fn outline(&mut self, o: &Outline) -> String {
        self.helpers.insert(Helper::RoundedOutline);
        let list = |v: &[f64]| format!("floatArrayOf({})", v.iter().map(|x| float(*x)).collect::<Vec<_>>().join(", "));
        let [r, _] = o.radii[0];
        let mut args = vec![if o.radii.iter().all(|c| *c == [r, r]) {
            format!("radius = {}", float(r))
        } else {
            format!("radii = {}", list(&o.radii.concat()))
        }];
        if o.insets != [0.0; 4] {
            args.push(format!("insets = {}", list(&o.insets)));
        }
        let one = format!("roundedOutline({})", args.join(", "));
        if one.len() <= 72 {
            one
        } else {
            format!("roundedOutline(\n{}\n)", args.iter().map(|a| format!("    {a},")).collect::<Vec<_>>().join("\n"))
        }
    }

    fn size(&mut self, m: &mut Vec<String>, n: &IrNode, parent: Option<&IrNode>) {
        let l = &n.layout;
        let b = l.bounds;
        let pin = |s: IrSizing| {
            if s == IrSizing::Hug && n.kind == IrKind::Text && self.opts.pin_text_size { IrSizing::Fixed } else { s }
        };
        let (sx, sy) = (pin(l.sizing.x), pin(l.sizing.y));
        let parent_mode = parent.and_then(|p| p.layout.auto_layout.as_ref()).map(|al| al.mode);
        // Main-axis Fill is `weight`; cross-axis / grid Fill fills the parent.
        let main_fill_x = parent_mode == Some(IrLayoutMode::Horizontal) && sx == IrSizing::Fill;
        let main_fill_y = parent_mode == Some(IrLayoutMode::Vertical) && sy == IrSizing::Fill;
        self.import("androidx.compose.ui.unit.dp");
        let width = l
            .width
            .as_ref()
            .filter(|_| l.sizing.x == IrSizing::Fixed)
            .map_or_else(|| dp(b.width), |v| self.unit(v, dp));
        let height = l
            .height
            .as_ref()
            .filter(|_| l.sizing.y == IrSizing::Fixed)
            .map_or_else(|| dp(b.height), |v| self.unit(v, dp));
        match (sx, sy) {
            (IrSizing::Fixed, IrSizing::Fixed) => {
                self.import("androidx.compose.foundation.layout.size");
                m.push(format!("size({width}, {height})"));
            }
            _ => {
                match sx {
                    IrSizing::Fixed => {
                        self.import("androidx.compose.foundation.layout.width");
                        m.push(format!("width({width})"));
                    }
                    IrSizing::Fill if !main_fill_x => {
                        self.import("androidx.compose.foundation.layout.fillMaxWidth");
                        m.push("fillMaxWidth()".into());
                    }
                    _ => {}
                }
                match sy {
                    IrSizing::Fixed => {
                        self.import("androidx.compose.foundation.layout.height");
                        m.push(format!("height({height})"));
                    }
                    IrSizing::Fill if !main_fill_y => {
                        self.import("androidx.compose.foundation.layout.fillMaxHeight");
                        m.push("fillMaxHeight()".into());
                    }
                    _ => {}
                }
            }
        }
        let bounds = |min: Option<f64>, max: Option<f64>| {
            let mut a = Vec::new();
            if let Some(v) = min {
                a.push(format!("min = {}", dp(v)));
            }
            if let Some(v) = max {
                a.push(format!("max = {}", dp(v)));
            }
            a.join(", ")
        };
        if l.min.x.is_some() || l.max.x.is_some() {
            self.import("androidx.compose.foundation.layout.widthIn");
            m.push(format!("widthIn({})", bounds(l.min.x, l.max.x)));
        }
        if l.min.y.is_some() || l.max.y.is_some() {
            self.import("androidx.compose.foundation.layout.heightIn");
            m.push(format!("heightIn({})", bounds(l.min.y, l.max.y)));
        }
    }

    fn padding(&mut self, m: &mut Vec<String>, n: &IrNode, al: &IrAutoLayout) {
        // A strokes-in-layout stroke insets the content too.
        let room = if al.strokes_in_layout { native::stroke_room(n, true) } else { [0.0; 4] };
        let p = &al.padding;
        let side = |v: &StyleValue<f64>, extra: f64| -> String {
            if extra == 0.0 { self.unit(v, dp) } else { dp(v.value() + extra) }
        };
        let [t, r, b, l] =
            [side(&p.top, room[0]), side(&p.right, room[1]), side(&p.bottom, room[2]), side(&p.left, room[3])];
        if [&t, &r, &b, &l].iter().all(|x| x.as_str() == "0.dp") {
            return;
        }
        if t == r && r == b && b == l {
            self.import("androidx.compose.foundation.layout.padding");
            m.push(format!("padding({t})"));
        } else if t == b && l == r {
            self.import("androidx.compose.foundation.layout.padding");
            m.push(format!("padding(horizontal = {l}, vertical = {t})"));
        } else if self.rtl {
            self.import("androidx.compose.foundation.layout.absolutePadding");
            m.push(format!("absolutePadding(left = {l}, top = {t}, right = {r}, bottom = {b})"));
        } else {
            self.import("androidx.compose.foundation.layout.padding");
            m.push(format!("padding(start = {l}, top = {t}, end = {r}, bottom = {b})"));
        }
    }

    fn text(&mut self, n: &IrNode, notes: &mut Vec<String>) -> Call {
        self.import("androidx.compose.material3.Text");
        let empty = IrText { content: String::new(), runs: Vec::new(), paragraphs: Vec::new() };
        let text = n.text.as_ref().unwrap_or(&empty);
        let mut c = Call::new("Text");
        let Some(t) = &n.style.text else {
            c.arg("text", kotlin_string(&text.content));
            return c;
        };
        let blocks = !text.paragraphs.is_empty() || (t.paragraph_spacing > 0.0 && text.content.contains('\n'));
        let (common, style_only) = self.text_look(n, t, text, blocks, notes);
        if blocks {
            return self.paragraph_column(n, t, text, common, style_only, notes);
        }
        c.arg("text", self.content(n, t, &text.pieces(), notes));
        for (k, v) in common {
            c.arg(k, v);
        }
        if t.resize == IrTextResize::AutoWidth {
            c.arg("softWrap", "false");
        }
        if let Some(lines) = t.max_lines {
            self.import("androidx.compose.ui.text.style.TextOverflow");
            c.arg("maxLines", lines.to_string());
            c.arg("overflow", "TextOverflow.Ellipsis");
            notes.push("Truncated: Compose may end the last line inside a word, the canvas after a whole word.".into());
        }
        if !style_only.is_empty() {
            self.import("androidx.compose.ui.text.TextStyle");
            c.arg("style", text_style(&style_only));
        }
        c
    }

    /// The layer's look: `Text`'s own arguments, and those only a `TextStyle` takes.
    #[allow(clippy::type_complexity)]
    fn text_look(
        &mut self,
        n: &IrNode,
        t: &IrTextStyle,
        text: &IrText,
        blocks: bool,
        notes: &mut Vec<String>,
    ) -> (Vec<(String, String)>, Vec<(String, String)>) {
        let size = (n.layout.bounds.width, n.layout.bounds.height);
        let (mut common, mut only): (Vec<(String, String)>, Vec<(String, String)>) = (Vec::new(), Vec::new());
        let arg = |list: &mut Vec<(String, String)>, k: &str, v: String| list.push((k.to_string(), v));
        match n.style.fills.last() {
            Some(p) => {
                let (e, brush) = self.paint(p, Space::Layer(size), notes);
                if brush {
                    arg(&mut only, "brush", e);
                } else {
                    arg(&mut common, "color", e);
                }
            }
            None => {
                self.import("androidx.compose.ui.graphics.Color");
                arg(&mut common, "color", "Color.Transparent".into());
            }
        }
        self.import("androidx.compose.ui.unit.sp");
        arg(&mut common, "fontSize", self.unit(&t.font_size, sp));
        if t.font_weight != 400 {
            arg(&mut common, "fontWeight", self.weight(t.font_weight));
        }
        if t.italic {
            self.import("androidx.compose.ui.text.font.FontStyle");
            arg(&mut common, "fontStyle", "FontStyle.Italic".into());
        }
        let family = self.font_family(&t.font_family, &t.variations, notes);
        arg(&mut common, "fontFamily", family);
        // Percentages of the font size are `em` in Compose (1% = 0.01 em).
        match (t.letter_spacing_percent, &t.letter_spacing) {
            (Some(p), Some(StyleValue::Raw { .. })) => {
                self.import("androidx.compose.ui.unit.em");
                arg(&mut common, "letterSpacing", em(p / 100.0));
            }
            (_, Some(ls)) => arg(&mut common, "letterSpacing", self.unit(ls, sp)),
            _ => {}
        }
        // Always set: Compose's own line height is the font's, not vanGogh's line box, which
        // spreads its leading evenly above and below (CSS half-leading).
        match (t.line_height_percent, &t.line_height) {
            (Some(p), Some(StyleValue::Raw { .. })) => {
                self.import("androidx.compose.ui.unit.em");
                arg(&mut common, "lineHeight", em(p / 100.0));
            }
            _ => arg(&mut common, "lineHeight", self.unit(&t.line_box(), sp)),
        }
        self.helpers.insert(Helper::HalfLeading);
        arg(&mut only, "lineHeightStyle", "HalfLeading".into());
        // Start is the default; right to left, the physical sides are said outright.
        let align = match (t.align, self.rtl) {
            (IrTextAlign::Left, false) => None,
            (IrTextAlign::Left, true) => Some("TextAlign.Left"),
            (IrTextAlign::Center, _) => Some("TextAlign.Center"),
            (IrTextAlign::Right, false) => Some("TextAlign.End"),
            (IrTextAlign::Right, true) => Some("TextAlign.Right"),
            (IrTextAlign::Justify, _) => Some("TextAlign.Justify"),
        };
        if let Some(a) = align {
            self.import("androidx.compose.ui.text.style.TextAlign");
            arg(&mut common, "textAlign", a.into());
        }
        if !text.runs.iter().any(|r| r.style.decoration.is_some())
            && let Some(d) = t.decoration.filter(|d| d.line != IrDecorationLine::None)
        {
            let d = self.decoration(&d, notes);
            arg(&mut common, "textDecoration", d);
        }
        if let Some(f) = feature_settings(&t.features, t.case) {
            arg(&mut only, "fontFeatureSettings", f);
        }
        // The glyphs' shadow: one per text in Compose.
        let shadows: Vec<&IrEffect> =
            n.style.effects.iter().filter(|e| matches!(e, IrEffect::DropShadow { .. })).collect();
        if let Some(IrEffect::DropShadow { color, x, y, blur, spread, .. }) = shadows.first() {
            self.import("androidx.compose.ui.graphics.Shadow as TextShadow");
            self.import("androidx.compose.ui.platform.LocalDensity");
            self.import("androidx.compose.ui.geometry.Offset");
            self.import("androidx.compose.ui.unit.dp");
            let col = self.color_value(color);
            let px = |v: f64| format!("{}.dp.toPx()", float(v));
            let shadow = format!("TextShadow({col}, Offset({}, {}), {})", px(*x), px(*y), px(*blur));
            arg(&mut only, "shadow", format!("with(LocalDensity.current) {{ {shadow} }}"));
            if *spread != 0.0 {
                notes.push("Shadow spread on text is not exported to Compose.".into());
            }
        }
        if shadows.len() > 1 {
            notes.push("Compose draws one shadow per text: the others are not exported.".into());
        }
        if t.paragraph_indent != 0.0 && !text.paragraphs.iter().any(|p| p.marker.is_some()) {
            self.import("androidx.compose.ui.text.style.TextIndent");
            arg(&mut only, "textIndent", format!("TextIndent(firstLine = {})", sp(t.paragraph_indent)));
        }
        if blocks && t.max_lines.is_some() {
            notes.push("Truncation across paragraphs is not exported to Compose.".into());
        }
        (common, only)
    }

    /// The content as one `Text` per paragraph, `paragraphSpacing` apart, list items as rows:
    /// the marker right-aligned `0.5` em before content indented `(indent + 1) × 1.5` em.
    fn paragraph_column(
        &mut self,
        n: &IrNode,
        t: &IrTextStyle,
        text: &IrText,
        common: Vec<(String, String)>,
        only: Vec<(String, String)>,
        notes: &mut Vec<String>,
    ) -> Call {
        self.import("androidx.compose.foundation.layout.Column");
        self.import("androidx.compose.ui.text.TextStyle");
        let mut col = Call::new("Column");
        if t.paragraph_spacing > 0.0 {
            self.import("androidx.compose.foundation.layout.Arrangement");
            self.import("androidx.compose.ui.unit.dp");
            col.arg("verticalArrangement", format!("Arrangement.spacedBy({})", dp(t.paragraph_spacing)));
        }
        let all: Vec<(String, String)> = common.into_iter().chain(only).collect();
        col.body_lines = format!("val style = {}", text_style(&all)).lines().map(String::from).collect();
        let size = t.font_size.value();
        let gap = size * LIST_GAP_EM;
        let mut kids = Vec::new();
        for (i, pieces) in text.paragraph_pieces().iter().enumerate() {
            let mut p = Call::new("Text");
            p.arg("text", if pieces.is_empty() { "\" \"".into() } else { self.content(n, t, pieces, notes) });
            p.arg("style", "style");
            let para = text.paragraphs.get(i);
            let Some(marker) = para.and_then(|q| q.marker.as_deref()) else {
                kids.push(p);
                continue;
            };
            self.import("androidx.compose.foundation.layout.Row");
            self.import("androidx.compose.foundation.layout.width");
            self.import("androidx.compose.foundation.layout.padding");
            self.import("androidx.compose.ui.text.style.TextAlign");
            self.import("androidx.compose.ui.unit.dp");
            let left = (f64::from(para.map_or(0, |q| q.indent)) + 1.0) * size * LIST_INDENT_EM;
            // The marker takes the style of the paragraph's first character, in its own case.
            let mut m = Call::new("Text");
            m.arg("text", kotlin_string(marker));
            m.modifier = vec![format!("width({})", dp((left - gap).max(1.0))), "alignByBaseline()".into()];
            let span = text.marker_style(i).map(|r| self.span(t, r, false, size2(n), notes)).filter(|s| !s.is_empty());
            m.arg(
                "style",
                match span {
                    Some(s) => {
                        self.import("androidx.compose.ui.text.SpanStyle");
                        format!("style.merge(SpanStyle({}))", s.join(", "))
                    }
                    None => "style".into(),
                },
            );
            m.arg("textAlign", "TextAlign.End");
            p.modifier = vec![format!("padding(start = {})", dp(gap)), "alignByBaseline()".into()];
            let mut row = Call::new("Row");
            row.children = Some(vec![m, p]);
            kids.push(row);
        }
        let h = match (t.align, self.rtl) {
            (IrTextAlign::Center, _) => Some("Alignment.CenterHorizontally"),
            (IrTextAlign::Right, false) | (IrTextAlign::Left, true) => Some("Alignment.End"),
            _ => None,
        };
        if let Some(h) = h {
            self.import("androidx.compose.ui.Alignment");
            col.arg("horizontalAlignment", h);
        }
        col.children = Some(kids);
        col
    }

    /// Text of one style as a string, else an annotated string of its ranges.
    fn content(
        &mut self,
        n: &IrNode,
        t: &IrTextStyle,
        pieces: &[(&str, Option<&IrRunStyle>)],
        notes: &mut Vec<String>,
    ) -> String {
        let text = n.text.as_ref();
        let own = text.is_some_and(|x| x.runs.iter().any(|r| r.style.decoration.is_some()));
        let mut prev: Option<char> = None;
        let mut parts = Vec::new();
        for (chars, style) in pieces {
            let case = style.and_then(|r| r.case).unwrap_or(t.case);
            parts.push((case.apply(chars, prev), *style));
            prev = chars.chars().last().or(prev);
        }
        if text.is_none_or(|x| x.runs.is_empty()) {
            return kotlin_string(&parts.iter().map(|(s, _)| s.as_str()).collect::<String>());
        }
        self.import("androidx.compose.ui.text.buildAnnotatedString");
        let mut lines = vec!["buildAnnotatedString {".to_string()];
        for (chars, style) in &parts {
            let none = IrRunStyle::default();
            let span = self.span(t, style.unwrap_or(&none), own, size2(n), notes);
            let link = style.and_then(|r| r.link.as_deref());
            let mut pad = "    ".to_string();
            match link {
                Some(l) if l.starts_with('#') => notes.push("Links to layers are not exported to Compose.".into()),
                Some(l) => {
                    self.import("androidx.compose.ui.text.LinkAnnotation");
                    self.import("androidx.compose.ui.text.withLink");
                    lines.push(format!("    withLink(LinkAnnotation.Url({})) {{", kotlin_string(l)));
                    pad.push_str("    ");
                }
                None => {}
            }
            if span.is_empty() {
                lines.push(format!("{pad}append({})", kotlin_string(chars)));
            } else {
                self.import("androidx.compose.ui.text.SpanStyle");
                self.import("androidx.compose.ui.text.withStyle");
                lines.push(format!("{pad}withStyle(SpanStyle({})) {{", span.join(", ")));
                lines.push(format!("{pad}    append({})", kotlin_string(chars)));
                lines.push(format!("{pad}}}"));
            }
            if link.is_some_and(|l| !l.starts_with('#')) {
                lines.push("    }".into());
            }
        }
        lines.push("}".into());
        lines.join("\n")
    }

    /// What a range changes, as `SpanStyle` arguments; `own`: ranges carry their decoration (the
    /// layer's unless theirs). `size`: the layer's, for gradients.
    fn span(
        &mut self,
        t: &IrTextStyle,
        r: &IrRunStyle,
        own: bool,
        size: (f64, f64),
        notes: &mut Vec<String>,
    ) -> Vec<String> {
        let mut a = Vec::new();
        // A range with its own axes is its own family.
        if r.font_family.is_some() || r.variations.is_some() {
            let f = r.font_family.as_deref().unwrap_or(&t.font_family);
            let family = self.font_family(f, r.variations.as_ref().unwrap_or(&t.variations), notes);
            a.push(format!("fontFamily = {family}"));
        }
        if let Some(size) = r.font_size {
            self.import("androidx.compose.ui.unit.sp");
            a.push(format!("fontSize = {}", sp(size)));
        }
        if let Some(w) = r.font_weight {
            let w = self.weight(w);
            a.push(format!("fontWeight = {w}"));
        }
        if let Some(i) = r.italic {
            self.import("androidx.compose.ui.text.font.FontStyle");
            a.push(format!("fontStyle = FontStyle.{}", if i { "Italic" } else { "Normal" }));
        }
        if let Some(ls) = r.letter_spacing {
            self.import("androidx.compose.ui.unit.sp");
            a.push(format!("letterSpacing = {}", sp(ls)));
        }
        if own && let Some(d) = r.decoration.or(t.decoration).filter(|d| d.line != IrDecorationLine::None) {
            let d = self.decoration(&d, notes);
            a.push(format!("textDecoration = {d}"));
        }
        match r.fills.as_deref() {
            // No visible paint: it isn't seen, as on the canvas.
            Some([]) => {
                self.import("androidx.compose.ui.graphics.Color");
                a.push("color = Color.Transparent".into());
            }
            Some([.., p]) => {
                let (e, brush) = self.paint(p, Space::Layer(size), notes);
                a.push(format!("{} = {e}", if brush { "brush" } else { "color" }));
            }
            None => {}
        }
        if r.features.is_some() || r.case.is_some() {
            let features = r.features.as_ref().unwrap_or(&t.features);
            let case = r.case.unwrap_or(t.case);
            if let Some(f) = feature_settings(features, case) {
                a.push(format!("fontFeatureSettings = {f}"));
            }
        }
        a
    }

    fn weight(&mut self, w: u16) -> String {
        self.import("androidx.compose.ui.text.font.FontWeight");
        let named = match w {
            100 => Some("Thin"),
            200 => Some("ExtraLight"),
            300 => Some("Light"),
            400 => Some("Normal"),
            500 => Some("Medium"),
            600 => Some("SemiBold"),
            700 => Some("Bold"),
            800 => Some("ExtraBold"),
            900 => Some("Black"),
            _ => None,
        };
        named.map(|n| format!("FontWeight.{n}")).unwrap_or_else(|| format!("FontWeight({w})"))
    }

    fn decoration(&mut self, d: &IrDecoration, notes: &mut Vec<String>) -> String {
        self.import("androidx.compose.ui.text.style.TextDecoration");
        if d.style != IrDecorationStyle::Solid {
            notes.push("Dotted and wavy lines are drawn solid in Compose.".into());
        }
        if d.offset.is_some() || d.thickness.is_some() {
            notes.push("Underline offset and thickness are not exported to Compose.".into());
        }
        match d.line {
            IrDecorationLine::Strikethrough => "TextDecoration.LineThrough".into(),
            _ => "TextDecoration.Underline".into(),
        }
    }

    /// The container call, and whether it is wrapped in a Box for absolute children.
    fn container(&mut self, n: &IrNode, notes: &mut Vec<String>) -> (Call, bool) {
        let al = n.layout.auto_layout.as_ref().expect("container");
        if al.reverse_z && (al.mode == IrLayoutMode::Grid || n.has_absolute_children()) {
            notes.push("Canvas stacking is reversed (first item on top); use zIndex if items overlap.".into());
        }
        let flow: Vec<&IrNode> = n.children.iter().filter(|c| c.layout.position == IrPosition::Flow).collect();
        // A mask out of the flow draws nothing and takes no place.
        let absolute: Vec<&IrNode> =
            n.children.iter().filter(|c| c.layout.position == IrPosition::Absolute && c.mask.is_none()).collect();
        self.import("androidx.compose.foundation.layout.Arrangement");
        self.import("androidx.compose.ui.Alignment");
        let mut c = match al.mode {
            IrLayoutMode::Horizontal | IrLayoutMode::Vertical => {
                let row = al.mode == IrLayoutMode::Horizontal;
                let name = match (row, al.wrap) {
                    (true, false) => "Row",
                    (false, false) => "Column",
                    (true, true) => "FlowRow",
                    (false, true) => "FlowColumn",
                };
                self.import(match name {
                    "Row" => "androidx.compose.foundation.layout.Row",
                    "Column" => "androidx.compose.foundation.layout.Column",
                    "FlowRow" => "androidx.compose.foundation.layout.FlowRow",
                    _ => "androidx.compose.foundation.layout.FlowColumn",
                });
                if al.wrap {
                    self.import("androidx.compose.foundation.layout.ExperimentalLayoutApi");
                }
                let mut c = Call::new(name);
                let gap = match &al.gap {
                    IrGap::Fixed { value } if value.value() != 0.0 || value.token().is_some() => {
                        Some(self.unit(value, dp))
                    }
                    _ => None,
                };
                let between = matches!(al.gap, IrGap::Auto) || al.main_align == IrMainAlign::SpaceBetween;
                let (center, end) = if row { ("CenterHorizontally", "End") } else { ("CenterVertically", "Bottom") };
                let arrangement = if between {
                    "Arrangement.SpaceBetween".to_string()
                } else {
                    match (gap, al.main_align) {
                        (None, IrMainAlign::Start) => String::new(),
                        (None, IrMainAlign::Center) => "Arrangement.Center".into(),
                        (None, _) => format!("Arrangement.{}", if row { "End" } else { "Bottom" }),
                        (Some(g), IrMainAlign::Start) => format!("Arrangement.spacedBy({g})"),
                        (Some(g), IrMainAlign::Center) => format!("Arrangement.spacedBy({g}, Alignment.{center})"),
                        (Some(g), _) => format!("Arrangement.spacedBy({g}, Alignment.{end})"),
                    }
                };
                if !arrangement.is_empty() {
                    c.arg(if row { "horizontalArrangement" } else { "verticalArrangement" }, arrangement);
                }
                if al.wrap && (al.cross_gap.value() > 0.0 || al.cross_gap.token().is_some()) {
                    c.arg(
                        if row { "verticalArrangement" } else { "horizontalArrangement" },
                        format!("Arrangement.spacedBy({})", self.unit(&al.cross_gap, dp)),
                    );
                }
                let cross = match (row, al.cross_align) {
                    (true, IrAlign::Center) => Some("Alignment.CenterVertically"),
                    (true, IrAlign::End) => Some("Alignment.Bottom"),
                    (true, _) => None,
                    (false, IrAlign::Center) => Some("Alignment.CenterHorizontally"),
                    (false, IrAlign::End) => Some("Alignment.End"),
                    (false, _) => None,
                };
                if let Some(a) = cross.filter(|_| !al.wrap) {
                    c.arg(if row { "verticalAlignment" } else { "horizontalAlignment" }, a);
                }
                let mut children: Vec<_> = flow.iter().map(|k| self.call(k, Some(n))).collect();
                if al.reverse_z && children.len() > 1 {
                    self.import("androidx.compose.ui.zIndex");
                    for (i, child) in children.iter_mut().rev().enumerate() {
                        child.modifier.push(format!("zIndex({}f)", i + 1));
                    }
                }
                c.children = Some(children);
                c
            }
            IrLayoutMode::Grid => self.grid(n, al, &flow, notes),
        };
        if !absolute.is_empty() {
            // Absolute children float above the flow: wrap both in a Box.
            self.import("androidx.compose.foundation.layout.Box");
            let mut wrapper = Call::new("Box");
            let inner_kids = absolute.iter().map(|k| self.call(k, Some(n))).collect::<Vec<_>>();
            c.comments.push("The flow; absolute children follow in the enclosing Box.".into());
            let mut kids = vec![c];
            kids.extend(inner_kids);
            wrapper.children = Some(kids);
            // The wrapper takes the node's modifiers; the flow fills it.
            return (wrapper, true);
        }
        (c, false)
    }

    fn grid(&mut self, n: &IrNode, al: &IrAutoLayout, flow: &[&IrNode], notes: &mut Vec<String>) -> Call {
        self.import("androidx.compose.foundation.layout.Column");
        self.import("androidx.compose.foundation.layout.Row");
        self.import("androidx.compose.foundation.layout.Box");
        self.import("androidx.compose.foundation.layout.Spacer");
        let g = al.grid.as_ref();
        let cols = g.map(|g| g.columns.as_slice()).unwrap_or_default();
        let mut col = Call::new("Column");
        if let Some(g) = g
            && g.row_gap.value() > 0.0
        {
            col.arg("verticalArrangement", format!("Arrangement.spacedBy({})", self.unit(&g.row_gap, dp)));
        }
        let mut rows: std::collections::BTreeMap<u32, Vec<&IrNode>> = Default::default();
        for c in flow {
            rows.entry(c.layout.grid.map(|g| g.resolved_row).unwrap_or(0)).or_default().push(c);
        }
        let track_mod = |t: Option<&IrTrack>| -> Option<String> {
            match t {
                Some(IrTrack::Fixed { value }) => Some(format!("width({})", dp(*value))),
                Some(IrTrack::Fr { value }) => Some(format!("weight({})", float(*value))),
                _ => None,
            }
        };
        let mut row_calls = Vec::new();
        for (_, mut cells) in rows {
            cells.sort_by_key(|c| c.layout.grid.map(|g| g.resolved_column).unwrap_or(0));
            let mut row = Call::new("Row");
            if let Some(g) = g
                && g.column_gap.value() > 0.0
            {
                row.arg("horizontalArrangement", format!("Arrangement.spacedBy({})", self.unit(&g.column_gap, dp)));
            }
            if cells.iter().any(|c| c.layout.sizing.y == IrSizing::Fill) {
                self.import("androidx.compose.foundation.layout.IntrinsicSize");
                self.import("androidx.compose.foundation.layout.height");
                row.modifier.push("height(IntrinsicSize.Max)".into());
            }
            let mut kids = Vec::new();
            let mut next = 0u32;
            for c in cells {
                let gi = c.layout.grid.expect("grid children are placed");
                for hole in next..gi.resolved_column {
                    let mut s = Call::new("Spacer");
                    if let Some(tm) = track_mod(cols.get(hole as usize)) {
                        self.import("androidx.compose.foundation.layout.width");
                        s.modifier.push(tm);
                    }
                    kids.push(s);
                }
                if gi.row.span > 1 {
                    notes.push("Grid row spans are not exported to Compose.".into());
                }
                let spanned: Vec<&IrTrack> = (gi.resolved_column..gi.resolved_column + gi.column.span)
                    .filter_map(|i| cols.get(i as usize))
                    .collect();
                let cell_mod = if spanned.len() == 1 {
                    track_mod(spanned.first().copied())
                } else if !spanned.is_empty() && spanned.iter().all(|t| matches!(t, IrTrack::Fr { .. })) {
                    let w: f64 = spanned.iter().map(|t| if let IrTrack::Fr { value } = t { *value } else { 0.0 }).sum();
                    Some(format!("weight({})", float(w)))
                } else {
                    if !spanned.is_empty() {
                        notes.push("Spans across mixed grid tracks are approximated.".into());
                    }
                    None
                };
                let mut cell = Call::new("Box");
                if let Some(cm) = cell_mod {
                    self.import("androidx.compose.foundation.layout.width");
                    cell.modifier.push(cm);
                }
                if c.layout.justify_self.is_some() || c.layout.align_self.is_some_and(|a| a != al.cross_align) {
                    let v = ["Top", "Center", "Bottom"][align_index(c.layout.align_self.unwrap_or(al.cross_align))];
                    let h = ["Start", "Center", "End"][align_index(c.layout.justify_self.unwrap_or(IrAlign::Start))];
                    let a = if v == h { "Center".to_string() } else { format!("{v}{h}") };
                    cell.arg("contentAlignment", format!("Alignment.{a}"));
                }
                if spanned.len() > 1 && g.is_some_and(|g| g.column_gap.value() > 0.0) {
                    notes.push("Spanning cells ignore the gaps they cross.".into());
                }
                cell.children = Some(vec![self.call(c, Some(n))]);
                next = gi.resolved_column + gi.column.span;
                kids.push(cell);
            }
            row.children = Some(kids);
            row_calls.push(row);
        }
        col.children = Some(row_calls);
        col
    }
}

/// A vector with an area its shadows can follow.
fn filled_area(n: &IrNode) -> bool {
    n.vector.as_ref().is_some_and(|v| v.fill_path.is_some()) && !n.style.fills.is_empty()
}

fn size2(n: &IrNode) -> (f64, f64) {
    (n.layout.bounds.width, n.layout.bounds.height)
}

/// `unit` of the draw scope's `extent` plus `offset` dp, in px.
fn px_at(unit: f64, offset: f64, extent: &str) -> String {
    let off = format!("{}.dp.toPx()", float(offset.abs()));
    match (unit == 0.0, offset == 0.0) {
        (true, true) => "0f".into(),
        (true, false) if offset > 0.0 => off,
        (true, false) => format!("-{off}"),
        (false, true) => extent.into(),
        (false, false) => format!("{extent} {} {off}", if offset > 0.0 { "+" } else { "-" }),
    }
}

/// A call on one line, or one argument per line when that is long.
fn wrapped(name: &str, args: &[String]) -> Vec<String> {
    let one = format!("{name}({})", args.join(", "));
    if one.len() <= 96 {
        return vec![one];
    }
    let mut lines = vec![format!("{name}(")];
    lines.extend(args.iter().map(|a| format!("    {a},")));
    lines.push(")".into());
    lines
}

/// `TextStyle(…)` of arguments, one per line when there are several.
fn text_style(args: &[(String, String)]) -> String {
    if let [(k, v)] = args {
        return format!("TextStyle({k} = {v})");
    }
    format!("TextStyle(\n{}\n)", args.iter().map(|(k, v)| format!("    {k} = {v},")).collect::<Vec<_>>().join("\n"))
}

/// OpenType feature settings in CSS syntax (`"'tnum' 1, 'smcp' 1"`); small caps are `smcp`, as
/// the canvas draws them.
fn feature_settings(features: &BTreeMap<String, u32>, case: IrTextCase) -> Option<String> {
    let mut f: Vec<String> = features.iter().map(|(k, v)| format!("'{k}' {v}")).collect();
    if case == IrTextCase::SmallCaps && !features.contains_key("smcp") {
        f.push("'smcp' 1".into());
    }
    (!f.is_empty()).then(|| kotlin_string(&f.join(", ")))
}

fn align_index(a: IrAlign) -> usize {
    match a {
        IrAlign::Start | IrAlign::Baseline => 0,
        IrAlign::Center => 1,
        IrAlign::End => 2,
    }
}

pub(crate) fn emit(ir: &IrDocument, opts: &Options) -> Vec<GeneratedFile> {
    let name = crate::emit::component_name(ir, opts);
    let mut e = Emitter {
        opts,
        imports: BTreeSet::new(),
        helpers: BTreeSet::new(),
        families: BTreeMap::new(),
        outlines: BTreeMap::new(),
        inner_shadows: BTreeMap::new(),
        rtl: false,
    };
    e.import("androidx.compose.runtime.Composable");
    e.import("androidx.compose.ui.Modifier");
    e.import("androidx.compose.ui.tooling.preview.Preview");
    let root = e.call(&ir.root, None);
    let mut body = String::new();
    root.render(1, true, &mut body);
    let helpers = e.render_helpers();
    let mut fonts = e.render_fonts(&crate::assets::font_uses(ir));
    for (value, name) in e.outlines.iter().chain(&e.inner_shadows) {
        fonts.push_str(&format!("private val {name} = {value}\n\n"));
    }
    let opt_in = if body.contains("FlowRow(") || body.contains("FlowColumn(") {
        "@OptIn(ExperimentalLayoutApi::class)\n"
    } else {
        ""
    };
    let imports: String = e.imports.iter().map(|i| format!("import {i}\n")).collect();
    let notes: String =
        opts.unshared_fonts.iter().map(|n| format!("// {}\n", line_comment(&crate::assets::notice(n)))).collect();
    let contents = format!(
        "{imports}\n{notes}{fonts}{opt_in}@Composable\nfun {name}(modifier: Modifier = Modifier) {{\n{body}}}\n{helpers}\n@Preview\n@Composable\nprivate fun {name}Preview() {{\n    {name}()\n}}\n"
    );
    vec![GeneratedFile { path: format!("{name}.kt"), contents }]
}
