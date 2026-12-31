//! Convert box styles and captured pixels to design paints.
use super::*;

fn image(hash: String, width: u32, height: u32, scale_mode: ImageScaleMode, scale: f32) -> Paint {
    Paint::Image {
        hash,
        width,
        height,
        scale_mode,
        scale,
        crop: None,
        rotation: None,
        filters: None,
        opacity: 1.0,
        visible: true,
    }
}

impl Builder<'_> {
    pub(super) fn paint_box(&mut self, li: usize, node: &mut BNode) {
        let b = node.rect;
        if let Some(c) = visible_color(self.st(li, "background-color")) {
            node.fills.push(Paint::solid(c));
        }
        for bg in css::backgrounds(self.st(li, "background-image"), b.w, b.h) {
            match bg {
                css::Background::Gradient(p) => node.fills.push(p),
                css::Background::Url(u) => {
                    let size = self.st(li, "background-size");
                    let repeat = self.st(li, "background-repeat");
                    if let Some(p) = self.url_paint(&u, size, repeat) {
                        node.fills.push(p);
                    }
                }
            }
        }
        // Borders: vanGogh has one stroke paint with per-side weights, inside.
        let sides = ["top", "right", "bottom", "left"];
        let w: Vec<f64> = sides
            .iter()
            .map(|s| {
                let style = self.st(li, &format!("border-{s}-style"));
                if matches!(style, "none" | "hidden" | "") {
                    0.0
                } else {
                    css::px(self.st(li, &format!("border-{s}-width"))).unwrap_or(0.0)
                }
            })
            .collect();
        let color = sides
            .iter()
            .zip(&w)
            .filter(|(_, w)| **w > 0.0)
            .find_map(|(s, _)| visible_color(self.st(li, &format!("border-{s}-color"))));
        if let Some(c) = color {
            node.strokes.push(Paint::solid(c));
            node.stroke_weight = w.iter().copied().fold(0.0, f64::max);
            let dash_style = sides
                .iter()
                .zip(&w)
                .find(|(_, w)| **w > 0.0)
                .map(|(s, _)| self.st(li, &format!("border-{s}-style")))
                .unwrap_or("solid");
            let mut style = StrokeStyle { align: Some(StrokeAlign::Inside), ..Default::default() };
            if !(w[0] == w[1] && w[1] == w[2] && w[2] == w[3]) {
                style.weights = Some(StrokeWeights { top: w[0], right: w[1], bottom: w[2], left: w[3] });
            }
            match dash_style {
                "dashed" => style.dashes = vec![node.stroke_weight * 3.0, node.stroke_weight * 3.0],
                "dotted" => {
                    style.dashes = vec![node.stroke_weight, node.stroke_weight];
                }
                _ => {}
            }
            node.stroke_style = Some(style);
        }
        let radii: Vec<f64> = ["top-left", "top-right", "bottom-right", "bottom-left"]
            .iter()
            .map(|c| css::radius(self.st(li, &format!("border-{c}-radius")), b.w, b.h))
            .collect();
        // One radius per layer in vanGogh: the largest corner (most rounded UI uses one value).
        node.radius = radii.iter().copied().fold(0.0, f64::max).min(b.w.min(b.h) / 2.0);
        node.effects = css::shadows(self.st(li, "box-shadow"));
        // CSS `blur(r)` is a Gaussian with σ = r; vanGogh's blur is Figma's radius ≈ 2σ.
        for (prop, backdrop) in [("filter", false), ("backdrop-filter", true)] {
            let f = self.st(li, prop);
            if let Some(rest) = f.split("blur(").nth(1)
                && let Some(v) = css::px(rest.split(')').next().unwrap_or(""))
            {
                node.effects.push(if backdrop {
                    Effect::BackgroundBlur { blur: v * 2.0, visible: true }
                } else {
                    Effect::LayerBlur { blur: v * 2.0, visible: true }
                });
            }
        }
        node.effects.truncate(vangogh_schema::MAX_EFFECTS);
        node.opacity = css::num(self.st(li, "opacity")).unwrap_or(1.0).clamp(0.0, 1.0) as f32;
        let tag = self.tag(self.page.layouts[li].node);
        node.clips = !matches!(tag, "HTML" | "BODY")
            && (["overflow-x", "overflow-y"]
                .iter()
                .any(|p| matches!(self.st(li, p), "hidden" | "clip" | "auto" | "scroll")));
        node.blend = match self.st(li, "mix-blend-mode") {
            "multiply" => Some(BlendMode::Multiply),
            "screen" => Some(BlendMode::Screen),
            "overlay" => Some(BlendMode::Overlay),
            "darken" => Some(BlendMode::Darken),
            "lighten" => Some(BlendMode::Lighten),
            "difference" => Some(BlendMode::Difference),
            "exclusion" => Some(BlendMode::Exclusion),
            "soft-light" => Some(BlendMode::SoftLight),
            "hard-light" => Some(BlendMode::HardLight),
            "color-dodge" => Some(BlendMode::ColorDodge),
            "color-burn" => Some(BlendMode::ColorBurn),
            "luminosity" => Some(BlendMode::Luminosity),
            "color" => Some(BlendMode::Color),
            "hue" => Some(BlendMode::Hue),
            "saturation" => Some(BlendMode::Saturation),
            _ => None,
        };
        node.fills.truncate(vangogh_schema::MAX_PAINTS);
    }

    fn url_paint(&mut self, url: &str, size: &str, repeat: &str) -> Option<Paint> {
        let img = self.page.file.images.get(url)?;
        let Some(hash) = img.hash.clone() else {
            self.stats.missing_images += 1;
            return None;
        };
        let (w, h) = self.assets.dims(&hash)?;
        let scale = img.scale.unwrap_or(1.0);
        let mode = match size.trim() {
            "cover" => ImageScaleMode::Fill,
            "contain" => ImageScaleMode::Fit,
            _ if repeat.contains("repeat") && !repeat.starts_with("no-repeat") => ImageScaleMode::Tile,
            _ => ImageScaleMode::Fill,
        };
        Some(image(hash, w, h, mode, scale as f32))
    }

    pub(super) fn image_fill(&mut self, i: usize, li: usize, node: &mut BNode) {
        let Some(src) = self.page.nodes[i].src.clone() else { return };
        let fit = self.st(li, "object-fit");
        let Some(mut p) = self.url_paint(&src, "", "no-repeat") else {
            self.stats.missing_images += 1;
            return;
        };
        if let Paint::Image { scale_mode, .. } = &mut p {
            *scale_mode = match fit {
                "cover" => ImageScaleMode::Fill,
                "contain" | "scale-down" | "none" => ImageScaleMode::Fit,
                // `fill` (the default) stretches: a crop of the whole image.
                _ => ImageScaleMode::Crop,
            };
        }
        self.stats.images += 1;
        node.fills.push(p);
    }

    pub(super) fn svg_fill(&mut self, i: usize, node: &mut BNode) {
        let Some(lens) = self.page.nodes[i].lens else { return };
        let r = self.page.file.svgs.get(&lens.to_string()).and_then(|s| s.hash.clone());
        match r.and_then(|h| self.assets.dims(&h).map(|d| (h, d))) {
            Some((hash, (w, h))) => {
                self.stats.svgs += 1;
                node.fills.push(image(hash, w, h, ImageScaleMode::Crop, 1.0));
            }
            None => {
                self.crop_fill(node.rect, node);
            }
        }
    }

    /// Content a layer tree can't hold (canvas, video, iframes): the element's own clipped
    /// screenshot, else a crop of the page's screenshot, else a visible placeholder that says so
    /// (never a silent blank).
    pub(super) fn embed_fill(&mut self, i: usize, tag: &str, node: &mut BNode) {
        let pixels = self.page.nodes[i]
            .lens
            .and_then(|lens| self.page.file.embeds.get(&lens.to_string()))
            .and_then(|e| e.hash.clone())
            .and_then(|h| self.assets.dims(&h).map(|d| (h, d)));
        if let Some((hash, (w, h))) = pixels {
            self.stats.screenshot_crops += 1;
            node.fills.push(image(hash, w, h, ImageScaleMode::Crop, 1.0));
            return;
        }
        if self.crop_fill(node.rect, node) {
            return;
        }
        let what = match tag {
            "CANVAS" => "Canvas",
            "VIDEO" => "Video",
            "IFRAME" => "Embedded page",
            _ => "Embedded content",
        };
        node.name = format!("{what} — pixels not captured");
        node.fills.push(Paint::solid(vangogh_schema::Color::rgba(0.898, 0.906, 0.922, 1.0)));
    }

    /// Pixels from the screenshot (content a layer tree can't hold: canvas, video, iframes);
    /// whether there were any.
    fn crop_fill(&mut self, r: Rect, node: &mut BNode) -> bool {
        let Some(shot) = self.shot.clone() else { return false };
        if let Some((hash, w, h)) = self.assets.crop(&shot, r) {
            self.stats.screenshot_crops += 1;
            node.fills.push(image(hash, w, h, ImageScaleMode::Crop, 1.0));
            return true;
        }
        false
    }
}
