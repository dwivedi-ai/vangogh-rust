//! Schema paints → Skia paints and shaders, in a layer's local pixels (the web renderer's rules,
//! `apps/web/src/editor/canvas/svg/shapes.ts`).

use skia_safe::gradient::{Colors, Gradient, Interpolation, shaders};
use skia_safe::{Color4f, Matrix, Paint, Point, Shader, TileMode};
use vangogh_geometry::{Size, Vec2};
use vangogh_schema::{Color, ColorStop, GradientKind, Paint as SchemaPaint};

pub fn color4f(c: Color, opacity: f32) -> Color4f {
    Color4f::new(c.r, c.g, c.b, (c.a * opacity).clamp(0.0, 1.0))
}

/// Paints drawn bottom to top: visible, with something to show.
pub fn visible(paints: &[SchemaPaint]) -> impl Iterator<Item = &SchemaPaint> {
    paints.iter().filter(|p| p.is_drawn())
}

/// The gradient's handles in local pixels: center/start `c`, end `e`, and the axes u = e − c, v = w − c.
pub struct Axes {
    pub c: Vec2,
    pub e: Vec2,
    pub u: Vec2,
    pub v: Vec2,
}

pub fn axes(handles: &[Vec2], size: Size) -> Axes {
    let at = |i: usize, fx: f64, fy: f64| {
        let h = handles.get(i).copied().unwrap_or(Vec2::new(fx, fy));
        Vec2::new(h.x * size.w, h.y * size.h)
    };
    let c = at(0, 0.5, 0.5);
    let e = at(1, 1.0, 0.5);
    let w = at(2, 0.5, 1.0);
    Axes { c, e, u: e - c, v: w - c }
}

/// Unit space → local pixels: (1, 0) ↦ u, (0, 1) ↦ v, origin ↦ c.
pub fn axes_matrix(a: &Axes) -> Matrix {
    Matrix::new_all(a.u.x as f32, a.v.x as f32, a.c.x as f32, a.u.y as f32, a.v.y as f32, a.c.y as f32, 0.0, 0.0, 1.0)
}

fn stops(stops: &[ColorStop], opacity: f32) -> (Vec<Color4f>, Vec<f32>) {
    let mut sorted: Vec<&ColorStop> = stops.iter().collect();
    sorted.sort_by(|a, b| a.position.total_cmp(&b.position));
    (
        sorted.iter().map(|s| color4f(s.color, opacity)).collect(),
        sorted.iter().map(|s| s.position.clamp(0.0, 1.0)).collect(),
    )
}

fn pt(v: Vec2) -> Point {
    Point::new(v.x as f32, v.y as f32)
}

/// A gradient shader (diamond is drawn separately as four quadrants; here it falls back to linear
/// along its axis, like the web renderer does for strokes).
pub fn gradient_shader(
    kind: GradientKind,
    s: &[ColorStop],
    handles: &[Vec2],
    opacity: f32,
    size: Size,
) -> Option<Shader> {
    let (colors, positions) = stops(s, opacity);
    let g = Gradient::new(Colors::new(&colors, Some(&positions), TileMode::Clamp, None), Interpolation::default());
    let a = axes(handles, size);
    let m = axes_matrix(&a);
    match kind {
        GradientKind::Linear => shaders::linear_gradient((pt(a.c), pt(a.e)), &g, None),
        GradientKind::Radial => shaders::radial_gradient((Point::new(0.0, 0.0), 1.0), &g, Some(&m)),
        GradientKind::Angular => shaders::sweep_gradient(Point::new(0.0, 0.0), (0.0, 360.0), &g, Some(&m)),
        GradientKind::Diamond => shaders::linear_gradient((pt(a.c), pt(a.c + a.u)), &g, None),
    }
}

/// The diamond's quadrant gradient: from the center toward (sx, sy)·½ in unit space.
pub fn diamond_quadrant(
    s: &[ColorStop],
    handles: &[Vec2],
    opacity: f32,
    size: Size,
    sx: f32,
    sy: f32,
) -> Option<Shader> {
    let (colors, positions) = stops(s, opacity);
    let g = Gradient::new(Colors::new(&colors, Some(&positions), TileMode::Clamp, None), Interpolation::default());
    let a = axes(handles, size);
    shaders::linear_gradient((Point::new(0.0, 0.0), Point::new(sx * 0.5, sy * 0.5)), &g, Some(&axes_matrix(&a)))
}

thread_local! {
    /// One opaque white pixel: stretched over a rectangle with nearest sampling, a hard-edged mask.
    static WHITE_PIXEL: skia_safe::Image = {
        let info = skia_safe::ImageInfo::new((1, 1), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None);
        skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&[255; 4]), 4).expect("a 1×1 image")
    };
}

/// A Skia paint for a schema paint (anti-aliased; style set by the caller). Images need their
/// pixels: `image` is the decoded image for an image paint (None draws nothing).
pub fn skia_paint_with(p: &SchemaPaint, size: Size, image: Option<&skia_safe::Image>) -> Paint {
    let SchemaPaint::Image { width, height, scale_mode, scale, crop, rotation, filters, opacity, .. } = p else {
        return skia_paint(p, size);
    };
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    let Some(img) = image else {
        paint.set_alpha(0);
        return paint;
    };
    // The placement is computed for the paint's natural size; the decoded image may differ (e.g. a
    // downscaled preview), so scale to it first.
    let t = vangogh_schema::image_placement(
        *scale_mode,
        (*width as f64, *height as f64),
        (size.w, size.h),
        *scale as f64,
        *crop,
        rotation.unwrap_or(0.0),
    );
    let fit = Matrix::scale((*width as f32 / img.width().max(1) as f32, *height as f32 / img.height().max(1) as f32));
    let m = Matrix::new_all(t.a as f32, t.c as f32, t.e as f32, t.b as f32, t.d as f32, t.f as f32, 0.0, 0.0, 1.0);
    // Clamped at the image's edges, like the browser draws images: decal sampling fades the edge
    // texels into transparency (a hairline at the image's edges), and the CPU and GPU rasterizers
    // blend that fade differently. Fill and crop cover the box; fit leaves the rest of the box
    // empty, so it's cut to the image's rectangle by a hard mask.
    let tiled = *scale_mode == vangogh_schema::ImageScaleMode::Tile;
    let tile = if tiled { TileMode::Repeat } else { TileMode::Clamp };
    let sampling = skia_safe::SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
    let local = Matrix::concat(&m, &fit);
    let mut shader = img.to_shader((tile, tile), sampling, &local);
    if *scale_mode == vangogh_schema::ImageScaleMode::Fit {
        let rect = Matrix::concat(&local, &Matrix::scale((img.width() as f32, img.height() as f32)));
        let mask = WHITE_PIXEL
            .with(|w| w.to_shader((TileMode::Decal, TileMode::Decal), skia_safe::SamplingOptions::default(), &rect));
        shader =
            shader.zip(mask).map(|(image, mask)| skia_safe::shaders::blend(skia_safe::BlendMode::DstIn, image, mask));
    }
    if let Some(sh) = shader {
        paint.set_shader(sh);
    }
    if let Some(cf) = filters.as_ref().and_then(crate::adjust::color_filter) {
        paint.set_color_filter(cf);
    }
    paint.set_alpha_f(opacity.clamp(0.0, 1.0));
    paint
}

/// A Skia paint for a color or gradient paint (anti-aliased; style set by the caller).
pub fn skia_paint(p: &SchemaPaint, size: Size) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    match p {
        SchemaPaint::Solid { color, opacity, .. } => {
            paint.set_color4f(color4f(*color, *opacity), None);
        }
        SchemaPaint::Gradient { kind, stops, handles, opacity, .. } => {
            if let Some(sh) = gradient_shader(*kind, stops, handles, *opacity, size) {
                paint.set_shader(sh);
            }
        }
        SchemaPaint::Image { .. } => {
            paint.set_alpha(0);
        }
    }
    paint
}
