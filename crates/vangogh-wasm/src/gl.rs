//! Where the engine draws. In the browser: Skia on the canvas's WebGL2 context (Emscripten).
//! Natively: a CPU raster surface, so the engine's drawing logic (previews, snapshots, outline
//! mode, pixel reads) is testable with `cargo test`.

use skia_safe::{AlphaType, ColorType, ImageInfo, Surface};

/// The pixels of `surface` in `(x, y, w, h)` (device pixels, clamped to the surface), as RGBA
/// with straight alpha (like `ImageData`); `None` when the area is empty.
pub fn read_rgba(surface: &mut Surface, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    let (sw, sh) = (surface.width(), surface.height());
    let (x0, y0) = (x.clamp(0, sw), y.clamp(0, sh));
    let (x1, y1) = (x.saturating_add(w).clamp(0, sw), y.saturating_add(h).clamp(0, sh));
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0 || h <= 0 {
        return None;
    }
    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut out = vec![0u8; (w * h * 4) as usize];
    surface.read_pixels(&info, &mut out, (w * 4) as usize, (x0, y0)).then_some(out)
}

#[cfg(target_os = "emscripten")]
mod imp {
    use skia_safe::gpu::ganesh::gl::make_web_gl_interface::interfaces;
    use skia_safe::gpu::{self, DirectContext, SurfaceOrigin, backend_render_targets, direct_contexts, surfaces};
    use skia_safe::{ColorType, ImageInfo, Surface};

    pub struct Gpu {
        ctx: DirectContext,
        surface: Surface,
    }

    fn surface(ctx: &mut DirectContext, w: i32, h: i32) -> Result<Surface, String> {
        // The default framebuffer of the canvas's WebGL2 context (RGBA8, with a stencil buffer).
        let info = gpu::gl::FramebufferInfo { fboid: 0, format: 0x8058, ..Default::default() };
        let target = backend_render_targets::make_gl((w.max(1), h.max(1)), 0, 8, info);
        surfaces::wrap_backend_render_target(
            ctx,
            &target,
            SurfaceOrigin::BottomLeft,
            ColorType::RGBA8888,
            None,
            Some(&vangogh_render::surface_props()),
        )
        .ok_or_else(|| "could not wrap the WebGL framebuffer".to_string())
    }

    impl Gpu {
        pub fn new(w: i32, h: i32) -> Result<Gpu, String> {
            let iface = interfaces::make_web_gl().ok_or("no WebGL interface (is a context current?)")?;
            let mut ctx = direct_contexts::make_gl(iface, None).ok_or("could not create a Skia GPU context")?;
            let surface = surface(&mut ctx, w, h)?;
            Ok(Gpu { ctx, surface })
        }

        pub fn resize(&mut self, w: i32, h: i32) -> Result<(), String> {
            self.surface = surface(&mut self.ctx, w, h)?;
            Ok(())
        }

        /// The canvas's surface.
        pub fn surface(&mut self) -> &mut Surface {
            &mut self.surface
        }

        /// A GPU surface off screen (snapshots, pixel preview).
        pub fn offscreen(&mut self, w: i32, h: i32) -> Option<Surface> {
            let info = ImageInfo::new_n32_premul((w.max(1), h.max(1)), None);
            gpu::surfaces::render_target(
                &mut self.ctx,
                gpu::Budgeted::Yes,
                &info,
                0,
                SurfaceOrigin::TopLeft,
                Some(&vangogh_render::surface_props()),
                false,
                false,
            )
        }

        /// Send what was drawn to the GPU.
        pub fn submit(&mut self) {
            self.ctx.flush_and_submit();
        }
    }

    unsafe extern "C" {
        fn emscripten_get_now() -> f64;
    }

    pub fn now_ms() -> f64 {
        unsafe { emscripten_get_now() }
    }
}

#[cfg(not(target_os = "emscripten"))]
mod imp {
    use skia_safe::Surface;

    /// Native stand-in for WebGL: the same drawing on a CPU raster surface.
    pub struct Gpu {
        surface: Surface,
    }

    fn raster(w: i32, h: i32) -> Result<Surface, String> {
        vangogh_render::raster_surface((w.max(1), h.max(1))).ok_or_else(|| "could not make a raster surface".into())
    }

    impl Gpu {
        pub fn new(w: i32, h: i32) -> Result<Gpu, String> {
            Ok(Gpu { surface: raster(w, h)? })
        }
        pub fn resize(&mut self, w: i32, h: i32) -> Result<(), String> {
            self.surface = raster(w, h)?;
            Ok(())
        }
        pub fn surface(&mut self) -> &mut Surface {
            &mut self.surface
        }
        pub fn offscreen(&mut self, w: i32, h: i32) -> Option<Surface> {
            raster(w, h).ok()
        }
        pub fn submit(&mut self) {}
    }

    pub fn now_ms() -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    }
}

pub use imp::*;
