//! Layer effects as Skia image filters, in Figma's order (web `doc/effects.ts`): drop shadows
//! under the layer, inner shadows over it, then a layer blur over the result. Blur is Figma's
//! radius (≈ 2σ). Background blur blurs what is behind the layer, inside its shape.

use crate::paint::color4f;
use skia_safe::{
    BlendMode, Canvas, ClipOp, Color4f, ImageFilter, Paint, Path, PictureRecorder, TileMode, canvas::SaveLayerRec,
    color_filters, image_filters, shaders,
};
use vangogh_schema::{Effect, Node};

fn morph(spread: f64, input: Option<ImageFilter>) -> Option<ImageFilter> {
    let r = spread.abs() as f32;
    if r == 0.0 {
        return input;
    }
    if spread > 0.0 { image_filters::dilate((r, r), input, None) } else { image_filters::erode((r, r), input, None) }
}

/// What cuts a drop shadow out under its layer (Figma's default, CAT.2): the layer's filled
/// outline drawn anti-aliased, so the mask is the shape's coverage whatever its paints' opacity
/// (soft edges cut the shadow as much as they cover). Layers without a filled outline (text,
/// groups, strokes only) cut by what they draw (`None`: the layer's own pixels).
fn shape_mask(outline: Option<Path>) -> Option<ImageFilter> {
    let outline = outline?;
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(outline.bounds().with_outset((1.0, 1.0)), false);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    canvas.draw_path(&outline, &paint);
    image_filters::picture(recorder.finish_recording_as_picture(None)?, None)
}

fn sigma(blur: f64) -> f32 {
    (blur / 2.0) as f32
}

/// The image filter for a layer's visible effects (background blur excluded), or `None`.
/// `outline`: the layer's filled outline, which cuts its drop shadows out (asked for only then).
pub fn image_filter(n: &Node, outline: impl Fn() -> Option<Path>) -> Option<ImageFilter> {
    let fx: Vec<&Effect> = n
        .effects
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|e| e.visible() && !matches!(e, Effect::BackgroundBlur { .. }))
        .collect();
    if fx.is_empty() {
        return None;
    }
    let mut under: Vec<Option<ImageFilter>> = vec![];
    let mut over: Vec<Option<ImageFilter>> = vec![];
    for e in &fx {
        match e {
            Effect::DropShadow { color, x, y, blur, spread, show_shadow_behind_node, .. } => {
                let src = morph(*spread, None);
                let blurred = image_filters::blur((sigma(*blur), sigma(*blur)), TileMode::Decal, src, None);
                let moved = image_filters::offset((*x as f32, *y as f32), blurred, None);
                let shadow = image_filters::color_filter(
                    color_filters::blend(color4f(*color, 1.0).to_color(), BlendMode::SrcIn)?,
                    moved,
                    None,
                );
                // Figma's default: the layer's shape cuts the shadow out, so it doesn't show
                // through translucent fills (CAT.2).
                under.push(if show_shadow_behind_node.unwrap_or(false) {
                    shadow
                } else {
                    image_filters::blend(BlendMode::DstOut, shadow, shape_mask(outline()), None)
                });
            }
            Effect::InnerShadow { color, x, y, blur, spread, .. } => {
                // Everything outside the shape, blurred and offset, kept inside the shape.
                let flood = image_filters::shader(shaders::color(Color4f::new(0.0, 0.0, 0.0, 1.0).to_color()), None);
                let outside = image_filters::blend(BlendMode::SrcOut, None, flood, None);
                let src = morph(*spread, outside);
                let blurred = image_filters::blur((sigma(*blur), sigma(*blur)), TileMode::Decal, src, None);
                let moved = image_filters::offset((*x as f32, *y as f32), blurred, None);
                let colored = image_filters::color_filter(
                    color_filters::blend(color4f(*color, 1.0).to_color(), BlendMode::SrcIn)?,
                    moved,
                    None,
                );
                over.push(image_filters::blend(BlendMode::SrcIn, None, colored, None));
            }
            _ => {}
        }
    }
    let merged = if under.is_empty() && over.is_empty() {
        None
    } else {
        let mut all = under;
        all.push(None); // the layer itself
        all.extend(over);
        image_filters::merge(all, None)
    };
    match fx.iter().find_map(|e| if let Effect::LayerBlur { blur, .. } = e { Some(*blur) } else { None }) {
        Some(b) => image_filters::blur((sigma(b), sigma(b)), TileMode::Decal, merged, None),
        None => merged,
    }
}

/// Blur what's already drawn behind the layer, inside its shape (Figma's background blur).
pub fn background_blur(canvas: &Canvas, n: &Node) {
    let Some(blur) = n.effects.as_deref().unwrap_or(&[]).iter().find_map(|e| match e {
        Effect::BackgroundBlur { blur, visible: true } => Some(*blur),
        _ => None,
    }) else {
        return;
    };
    let Some(shape) = crate::shape_path(n) else { return };
    let Some(filter) = image_filters::blur((sigma(blur), sigma(blur)), TileMode::Clamp, None, None) else { return };
    canvas.save();
    canvas.clip_path(&shape, ClipOp::Intersect, true);
    canvas.save_layer(&SaveLayerRec::default().backdrop(&filter));
    canvas.restore();
    canvas.restore();
}

/// The filter receives the entire painted layer, including strokes and
/// children. These filters have translation-invariant outsets. Ask Skia
/// for their footprint on one sample so fractional layer edges stay exact.
pub fn paint_bounds(
    n: &Node,
    transform: &vangogh_schema::Affine,
    source: vangogh_schema::Rect,
) -> vangogh_schema::Rect {
    use skia_safe::{IRect, image_filter::MapDirection};
    if !n.effects.as_ref().is_some_and(|effects| {
        effects.iter().any(|e| e.visible() && matches!(e, Effect::DropShadow { .. } | Effect::LayerBlur { .. }))
    }) {
        return source;
    }
    // Cutting out the filled outline never enlarges a shadow.
    let Some(filter) = image_filter(n, || None) else { return source };
    let area = filter.filter_bounds(IRect::from_wh(1, 1), &crate::matrix(transform), MapDirection::Forward, None);
    vangogh_schema::Rect::new(
        source.x + f64::from(area.left),
        source.y + f64::from(area.top),
        source.w + f64::from(area.width()) - 1.,
        source.h + f64::from(area.height()) - 1.,
    )
}

/// How far effects reach past the layer's box (web `effectFilter` padding).
pub fn padding(n: &Node) -> f64 {
    let mut pad: f64 = 0.0;
    for e in n.effects.as_deref().unwrap_or(&[]).iter().filter(|e| e.visible()) {
        pad = pad.max(match e {
            Effect::DropShadow { x, y, blur, spread, .. } => x.abs().max(y.abs()) + blur * 1.5 + spread.max(0.0) + 2.0,
            Effect::LayerBlur { blur, .. } => blur * 1.5 + 2.0,
            _ => 0.0,
        });
    }
    pad
}
