//! Compose paint expressions, Canvas vectors and their generated helpers.

use super::{Call, Emitter, float};
use crate::ir::*;
use crate::names::{kotlin_member, kotlin_string, rgba8};
use vangogh_schema::Color;

/// Ordered by helper name to keep the generated file stable.
#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
pub(super) enum Helper {
    Ellipse,
    HalfLeading,
    Layer,
    Linear,
    OvalOutline,
    PathShape,
    Radial,
    Room,
    RoundedOutline,
    Sweep,
}

#[derive(Clone, Copy)]
pub(super) enum Space {
    /// Coordinates relative to the layer, recomputed at draw time.
    Layer((f64, f64)),
    /// Absolute design units. The canvas itself scales the coordinates.
    Canvas,
}

impl Emitter<'_> {
    fn color(&mut self, c: Color) -> String {
        self.import("androidx.compose.ui.graphics.Color");
        let [r, g, b, a] = rgba8(c);
        match (r, g, b, a) {
            (255, 255, 255, 255) => "Color.White".into(),
            (0, 0, 0, 255) => "Color.Black".into(),
            _ => format!("Color(0x{a:02X}{r:02X}{g:02X}{b:02X})"),
        }
    }

    pub(super) fn color_value(&mut self, v: &StyleValue<Color>) -> String {
        match v {
            StyleValue::Raw { value } => self.color(*value),
            StyleValue::Token { name, code_syntax, .. } => {
                format!("{}.colors.{}", self.opts.compose_theme, kotlin_member(name, code_syntax.as_ref()))
            }
        }
    }

    /// Return the expression and whether the target should take a brush instead of a color.
    pub(super) fn paint(&mut self, paint: &IrPaint, space: Space, notes: &mut Vec<String>) -> (String, bool) {
        let (kind, start, end, width, stops) = match paint {
            IrPaint::Solid { color } => return (self.color_value(color), false),
            IrPaint::Image { hash, .. } => {
                notes.push(format!("Image fill (blob {hash}) is not exported; draw it with an Image."));
                return ("Color.Transparent".into(), false);
            }
            IrPaint::Gradient { kind, start, end, width, stops } => (*kind, *start, *end, *width, stops),
        };
        self.import("androidx.compose.ui.geometry.Offset");
        if matches!(space, Space::Canvas) {
            self.import("androidx.compose.ui.graphics.Brush");
        }
        let stops = stops
            .iter()
            .map(|s| format!("{} to {}", float(s.position), self.color(s.color)))
            .collect::<Vec<_>>()
            .join(", ");
        let ratio = |v: f64, size: f64| if size > 0.0 { v / size } else { 0.0 };
        let point = |p: IrPoint| {
            let (x, y) = match space {
                Space::Layer((w, h)) => (ratio(p.x, w), ratio(p.y, h)),
                Space::Canvas => (p.x, p.y),
            };
            format!("Offset({}, {})", float(x), float(y))
        };
        let (ux, uy) = (end.x - start.x, end.y - start.y);
        let radius = ux.hypot(uy);
        match kind {
            IrGradientKind::Linear => {}
            IrGradientKind::Angular => {
                let rotated = match space {
                    Space::Layer(_) => ux.abs() > 1e-6 * radius && uy.abs() > 1e-9,
                    Space::Canvas => uy.abs() > 1e-6,
                };
                if rotated || ux < 0.0 {
                    notes.push("Angular gradient rotation is not exported.".into());
                }
            }
            IrGradientKind::Radial | IrGradientKind::Diamond => {
                if kind == IrGradientKind::Diamond {
                    notes.push("Diamond gradient approximated by a radial gradient.".into());
                }
                if (radius - (width.x - start.x).hypot(width.y - start.y)).abs() > 1e-6 {
                    notes.push("Elliptical gradient approximated by a circle.".into());
                }
            }
        }
        let origin = point(start);
        let expr = match (space, kind) {
            (Space::Layer(_), IrGradientKind::Linear) => {
                self.helpers.insert(Helper::Linear);
                format!("relativeLinearGradient({origin}, {}, {stops})", point(end))
            }
            (Space::Layer(_), IrGradientKind::Angular) => {
                self.helpers.insert(Helper::Sweep);
                format!("relativeSweepGradient({origin}, {stops})")
            }
            (Space::Layer((w, _)), _) => {
                self.helpers.insert(Helper::Radial);
                format!("relativeRadialGradient({origin}, {}, {stops})", float(ratio(radius, w)))
            }
            (Space::Canvas, IrGradientKind::Linear) => {
                format!("Brush.linearGradient({stops}, start = {origin}, end = {})", point(end))
            }
            (Space::Canvas, IrGradientKind::Angular) => format!("Brush.sweepGradient({stops}, center = {origin})"),
            (Space::Canvas, _) => {
                format!("Brush.radialGradient({stops}, center = {origin}, radius = {})", float(radius.max(0.01)))
            }
        };
        (expr, true)
    }

    /// The vector's filled outline as a `Shape` (for its shadows).
    pub(super) fn path_shape(&mut self, v: &IrVector) -> String {
        self.helpers.insert(Helper::PathShape);
        let d = v.fill_path.as_deref().unwrap_or_default();
        let eo = if v.fill_rule == IrFillRule::Evenodd { ", PathFillType.EvenOdd" } else { "" };
        format!("pathShape({}, {}, {}{eo})", kotlin_string(d), float(v.width.max(1.0)), float(v.height.max(1.0)))
    }

    pub(super) fn vector(&mut self, n: &IrNode, notes: &mut Vec<String>) -> Call {
        self.import("androidx.compose.foundation.Canvas");
        let mut c = Call::new("Canvas");
        let Some(v) = &n.vector else { return c };
        self.import("androidx.compose.ui.graphics.vector.PathParser");
        self.import("androidx.compose.ui.graphics.drawscope.scale");
        self.import("androidx.compose.ui.geometry.Offset");
        let mut lines = Vec::new();
        let sx = if v.width > 0.0 { format!("size.width / {}", float(v.width)) } else { "density".into() };
        let sy = if v.height > 0.0 { format!("size.height / {}", float(v.height)) } else { "density".into() };
        let fill = n.style.fills.last().filter(|_| v.fill_path.is_some()).map(|p| self.paint(p, Space::Canvas, notes));
        let stroke = n.style.stroke.as_ref().filter(|_| v.stroke_path.is_some()).and_then(|s| {
            let p = s.paints.last()?;
            Some((self.paint(p, Space::Canvas, notes), s))
        });
        // Inside / outside strokes (vangogh-render `stroke_shape`): twice the weight, clipped to
        // the fill area or to everything outside it. Without an area they are centred.
        let aligned = n
            .style
            .stroke
            .as_ref()
            .map(|s| s.align)
            .filter(|a| *a != IrStrokeAlign::Center && v.source != IrVectorSource::Line && v.fill_path.is_some());
        if let Some(d) = v.fill_path.as_ref().filter(|_| fill.is_some() || (aligned.is_some() && stroke.is_some())) {
            lines.push(format!("val fillPath = PathParser().parsePathString({}).toPath()", kotlin_string(d)));
            if v.fill_rule == IrFillRule::Evenodd {
                self.import("androidx.compose.ui.graphics.PathFillType");
                lines.push("fillPath.fillType = PathFillType.EvenOdd".into());
            }
        }
        if let (Some(d), Some(_)) = (&v.stroke_path, &stroke)
            && (v.fill_path.as_ref() != Some(d) || (fill.is_none() && aligned.is_none()))
        {
            lines.push(format!("val strokePath = PathParser().parsePathString({}).toPath()", kotlin_string(d)));
        }
        let mut draws = Vec::new();
        if let Some((e, brush)) = &fill {
            draws.push(format!("drawPath(fillPath, {} = {e})", if *brush { "brush" } else { "color" }));
        }
        if let Some(((e, brush), s)) = &stroke {
            self.import("androidx.compose.ui.graphics.drawscope.Stroke");
            let path = if v.fill_path.as_ref() == v.stroke_path.as_ref() && (fill.is_some() || aligned.is_some()) {
                "fillPath"
            } else {
                "strokePath"
            };
            let k = if aligned.is_some() { 2.0 } else { 1.0 };
            let mut st = vec![format!("width = {}", float(s.weight.value() * k))];
            match s.cap {
                IrStrokeCap::None => {}
                cap => {
                    self.import("androidx.compose.ui.graphics.StrokeCap");
                    st.push(format!("cap = StrokeCap.{}", if cap == IrStrokeCap::Round { "Round" } else { "Square" }));
                }
            }
            match s.join {
                IrStrokeJoin::Miter => {}
                j => {
                    self.import("androidx.compose.ui.graphics.StrokeJoin");
                    st.push(format!("join = StrokeJoin.{}", if j == IrStrokeJoin::Round { "Round" } else { "Bevel" }));
                }
            }
            if !s.dashes.is_empty() {
                self.import("androidx.compose.ui.graphics.PathEffect");
                st.push(format!(
                    "pathEffect = PathEffect.dashPathEffect(floatArrayOf({}))",
                    s.dashes.iter().map(|d| float(*d)).collect::<Vec<_>>().join(", ")
                ));
            }
            let draw = format!(
                "drawPath({path}, {} = {e}, style = Stroke({}))",
                if *brush { "brush" } else { "color" },
                st.join(", ")
            );
            match aligned {
                Some(a) => {
                    self.import("androidx.compose.ui.graphics.drawscope.clipPath");
                    let op = if a == IrStrokeAlign::Outside {
                        self.import("androidx.compose.ui.graphics.ClipOp");
                        ", clipOp = ClipOp.Difference"
                    } else {
                        ""
                    };
                    draws.push(format!("clipPath(fillPath{op}) {{"));
                    draws.push(format!("    {draw}"));
                    draws.push("}".into());
                }
                None => draws.push(draw),
            }
            // End caps: filled with the stroke's paint, or (line arrows) stroked round.
            for cap in &v.caps {
                let target = if *brush { "brush" } else { "color" };
                let cp = format!("PathParser().parsePathString({}).toPath()", kotlin_string(&cap.path));
                if cap.filled {
                    draws.push(format!("drawPath({cp}, {target} = {e})"));
                } else {
                    self.import("androidx.compose.ui.graphics.StrokeCap");
                    self.import("androidx.compose.ui.graphics.StrokeJoin");
                    draws.push(format!(
                        "drawPath({cp}, {target} = {e}, style = Stroke(width = {}, cap = StrokeCap.Round, join = StrokeJoin.Round))",
                        float(s.weight.value())
                    ));
                }
            }
        }
        if draws.is_empty() {
            notes.push("TODO: vector placeholder (no drawable geometry).".into());
            return c;
        }
        lines.push(format!("scale({sx}, {sy}, pivot = Offset.Zero) {{"));
        for d in draws {
            lines.push(format!("    {d}"));
        }
        lines.push("}".into());
        c.body_lines = lines;
        c
    }

    pub(super) fn render_helpers(&mut self) -> String {
        let mut helpers = String::new();
        for helper in std::mem::take(&mut self.helpers) {
            helpers.push('\n');
            let (shader, body) = match helper {
                Helper::Ellipse => {
                    self.import("androidx.compose.foundation.shape.GenericShape");
                    self.import("androidx.compose.ui.geometry.Rect");
                    self.import("androidx.compose.ui.geometry.Offset");
                    helpers.push_str(HELPER_ELLIPSE);
                    continue;
                }
                Helper::HalfLeading => {
                    self.import("androidx.compose.ui.text.style.LineHeightStyle");
                    helpers.push_str(HELPER_HALF_LEADING);
                    continue;
                }
                Helper::Layer => {
                    self.imports.extend([
                        "androidx.compose.ui.Modifier",
                        "androidx.compose.ui.draw.drawWithContent",
                        "androidx.compose.ui.geometry.Rect",
                        "androidx.compose.ui.graphics.BlendMode",
                        "androidx.compose.ui.graphics.Paint",
                        "androidx.compose.ui.unit.Dp",
                    ]);
                    helpers.push_str(HELPER_LAYER);
                    continue;
                }
                Helper::Room => {
                    self.imports.extend([
                        "androidx.compose.ui.Modifier",
                        "androidx.compose.ui.layout.layout",
                        "androidx.compose.ui.unit.Dp",
                        "androidx.compose.ui.unit.offset",
                    ]);
                    helpers.push_str(HELPER_ROOM);
                    continue;
                }
                Helper::PathShape => {
                    self.imports.extend([
                        "androidx.compose.foundation.shape.GenericShape",
                        "androidx.compose.ui.graphics.Shape",
                        "androidx.compose.ui.graphics.Matrix",
                        "androidx.compose.ui.graphics.PathFillType",
                        "androidx.compose.ui.graphics.vector.PathParser",
                    ]);
                    helpers.push_str(HELPER_PATH_SHAPE);
                    continue;
                }
                Helper::OvalOutline | Helper::RoundedOutline => {
                    self.imports.extend([
                        "androidx.compose.ui.graphics.drawscope.DrawScope",
                        "androidx.compose.ui.graphics.Path",
                        "androidx.compose.ui.geometry.Rect",
                        "androidx.compose.ui.geometry.Offset",
                        "androidx.compose.ui.unit.dp",
                    ]);
                    helpers.push_str(if helper == Helper::OvalOutline { HELPER_OVAL } else { HELPER_ROUNDED });
                    continue;
                }
                Helper::Linear => ("androidx.compose.ui.graphics.LinearGradientShader", HELPER_LINEAR),
                Helper::Radial => ("androidx.compose.ui.graphics.RadialGradientShader", HELPER_RADIAL),
                Helper::Sweep => ("androidx.compose.ui.graphics.SweepGradientShader", HELPER_SWEEP),
            };
            self.imports.extend([
                shader,
                "androidx.compose.ui.graphics.Brush",
                "androidx.compose.ui.graphics.ShaderBrush",
                "androidx.compose.ui.graphics.Shader",
                "androidx.compose.ui.geometry.Size",
                "androidx.compose.ui.geometry.Offset",
                "androidx.compose.ui.graphics.Color",
            ]);
            helpers.push_str(body);
        }
        helpers
    }
}

const HELPER_LINEAR: &str =
    "private fun relativeLinearGradient(start: Offset, end: Offset, vararg stops: Pair<Float, Color>): Brush =
    object : ShaderBrush() {
        override fun createShader(size: Size): Shader = LinearGradientShader(
            from = Offset(start.x * size.width, start.y * size.height),
            to = Offset(end.x * size.width, end.y * size.height),
            colors = stops.map { it.second },
            colorStops = stops.map { it.first },
        )
    }
";

const HELPER_RADIAL: &str =
    "private fun relativeRadialGradient(center: Offset, radius: Float, vararg stops: Pair<Float, Color>): Brush =
    object : ShaderBrush() {
        override fun createShader(size: Size): Shader = RadialGradientShader(
            center = Offset(center.x * size.width, center.y * size.height),
            radius = (radius * size.width).coerceAtLeast(0.01f),
            colors = stops.map { it.second },
            colorStops = stops.map { it.first },
        )
    }
";

const HELPER_SWEEP: &str =
    "private fun relativeSweepGradient(center: Offset, vararg stops: Pair<Float, Color>): Brush =
    object : ShaderBrush() {
        override fun createShader(size: Size): Shader = SweepGradientShader(
            center = Offset(center.x * size.width, center.y * size.height),
            colors = stops.map { it.second },
            colorStops = stops.map { it.first },
        )
    }
";

const HELPER_ELLIPSE: &str = "private val EllipseShape = GenericShape { size, _ -> addOval(Rect(Offset.Zero, size)) }
";

const HELPER_ROUNDED: &str = "/**
 * A rounded rectangle [insets] (top, right, bottom, left; dp) in from the bounds, each corner with
 * its own horizontal and vertical radius ([radii]: top-left, top-right, bottom-right, bottom-left,
 * x then y; dp), drawn clockwise from the end of the top-left corner, where vanGogh starts dashes.
 */
private fun DrawScope.roundedOutline(radii: FloatArray, insets: FloatArray = FloatArray(4)): Path {
    val (t, r, b, l) = insets.map { it.dp.toPx() }
    val k = radii.map { it.dp.toPx() }
    val (x0, y0, x1, y1) = listOf(l, t, size.width - r, size.height - b)
    return Path().apply {
        moveTo(x0 + k[0], y0)
        lineTo(x1 - k[2], y0)
        if (k[2] > 0f) arcTo(Rect(x1 - 2 * k[2], y0, x1, y0 + 2 * k[3]), -90f, 90f, false)
        lineTo(x1, y1 - k[5])
        if (k[4] > 0f) arcTo(Rect(x1 - 2 * k[4], y1 - 2 * k[5], x1, y1), 0f, 90f, false)
        lineTo(x0 + k[6], y1)
        if (k[6] > 0f) arcTo(Rect(x0, y1 - 2 * k[7], x0 + 2 * k[6], y1), 90f, 90f, false)
        lineTo(x0, y0 + k[1])
        if (k[0] > 0f) arcTo(Rect(x0, y0, x0 + 2 * k[0], y0 + 2 * k[1]), 180f, 90f, false)
        close()
    }
}

/** [roundedOutline] with one circular [radius] (dp) at every corner. */
private fun DrawScope.roundedOutline(radius: Float, insets: FloatArray = FloatArray(4)): Path =
    roundedOutline(FloatArray(8) { radius }, insets)
";

const HELPER_PATH_SHAPE: &str =
    "/** Path data [d] designed at [width] × [height] (dp), stretched to the layer: a vector's outline. */
private fun pathShape(d: String, width: Float, height: Float, fillType: PathFillType = PathFillType.NonZero): Shape =
    GenericShape { size, _ ->
        addPath(PathParser().parsePathString(d).toPath())
        transform(Matrix().apply { scale(size.width / width, size.height / height) })
        this.fillType = fillType
    }
";

const HELPER_ROOM: &str = "/**
 * Takes [left], [top], [right] and [bottom] more room around the layer, less where negative: a
 * rotated, skewed or mirrored layer takes its bounding box in a row or column, as in vanGogh.
 * (`padding` takes no negative sides.)
 */
private fun Modifier.room(left: Dp, top: Dp, right: Dp, bottom: Dp) = layout { measurable, constraints ->
    val l = left.roundToPx()
    val t = top.roundToPx()
    val w = l + right.roundToPx()
    val h = t + bottom.roundToPx()
    val placeable = measurable.measure(constraints.offset(-w, -h))
    layout(constraints.constrainWidth(placeable.width + w), constraints.constrainHeight(placeable.height + h)) {
        placeable.place(l, t)
    }
}
";

const HELPER_LAYER: &str = "/**
 * Draws the layer as one picture, faded by [alpha] and blended by [blendMode], as vanGogh does.
 * Unlike `Modifier.alpha`, whose picture is the box, it holds what the layer draws [reach] past it:
 * shadows and the outside of strokes.
 */
private fun Modifier.layer(alpha: Float = 1f, blendMode: BlendMode = BlendMode.SrcOver, reach: Dp) = drawWithContent {
    val r = reach.toPx()
    val paint = Paint().also {
        it.alpha = alpha
        it.blendMode = blendMode
    }
    drawContext.canvas.saveLayer(Rect(-r, -r, size.width + r, size.height + r), paint)
    drawContent()
    drawContext.canvas.restore()
}
";

const HELPER_HALF_LEADING: &str =
    "/** vanGogh's line box: each line's leading split evenly above and below it (CSS half-leading). */
private val HalfLeading = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)
";

const HELPER_OVAL: &str =
    "/** An ellipse filling the bounds, drawn clockwise from its right end, where vanGogh starts dashes. */
private fun DrawScope.ovalOutline(): Path = Path().apply {
    val oval = Rect(Offset.Zero, size)
    arcTo(oval, 0f, 180f, true)
    arcTo(oval, 180f, 180f, false)
    close()
}
";
