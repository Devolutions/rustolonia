//! Skia on the GPU (feature `nskia-gpu`): a window's frames drawn with
//! Ganesh into its OpenGL default framebuffer, through WGL on Windows, CGL
//! on macOS and EGL elsewhere.
//!
//! The platform makes a [`GlSurface`] for each window when the Skia backend
//! is selected; any failure (no GL driver, a lost context) makes it fall back
//! to the CPU path, which still draws with Skia into a pixmap.

use super::{available, ImageCache, Ref, SkiaCanvas};
use crate::canvas::{backend, Backend, Canvas};
use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::{
    ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, PossiblyCurrentGlContext,
};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::surface::{
    GlSurface as _, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface,
};
use rustolonia_nskia_sys as sk;
use rustolonia_nskia_sys::enums;
use std::ffi::{c_char, c_void, CStr};
use std::num::NonZeroU32;
use std::ptr;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

/// `GL_RGBA8`, the format of the default framebuffer.
const GL_RGBA8: u32 = 0x8058;

/// Whether windows should draw with Skia on the GPU: the Skia backend is
/// selected, libnskia loaded, and `RUSTOLONIA_SKIA_GPU` is not `0`.
pub fn enabled() -> bool {
    backend() == Backend::Skia
        && available()
        && std::env::var("RUSTOLONIA_SKIA_GPU").map_or(true, |v| v.trim() != "0")
}

thread_local! {
    static RENDERER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static FRAMES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Images kept, and made, by the window that last showed a frame.
    static IMAGES: std::cell::Cell<(usize, u64)> = const { std::cell::Cell::new((0, 0)) };
    /// `Some(None)` while a frame is to be read back, then that frame.
    static CAPTURE: std::cell::RefCell<Option<Option<tiny_skia::Pixmap>>> =
        const { std::cell::RefCell::new(None) };
}

/// Reads back the next frame a GPU window shows on this thread, for
/// [`take_capture`]: the pixels Skia drew on the GPU, top row first.
pub fn capture_next_frame() {
    CAPTURE.with(|c| *c.borrow_mut() = Some(None));
}

/// The frame [`capture_next_frame`] asked for, once one was shown.
pub fn take_capture() -> Option<tiny_skia::Pixmap> {
    CAPTURE.with(|c| {
        let mut c = c.borrow_mut();
        if matches!(*c, Some(Some(_))) {
            c.take().flatten()
        } else {
            None
        }
    })
}

/// The images the window that last showed a frame on this thread keeps on
/// the GPU, and how many it made (uploaded) so far: images are uploaded once,
/// not every frame.
pub fn images() -> (usize, u64) {
    IMAGES.with(|i| i.get())
}

/// The OpenGL renderer (`GL_RENDERER`) of the last GPU surface made on this
/// thread; `None` before one is made.
pub fn renderer() -> Option<String> {
    RENDERER.with(|r| r.borrow().clone())
}

/// How many frames this thread's windows showed through the GPU.
pub fn frames() -> u64 {
    FRAMES.with(|f| f.get())
}

/// `glGetString(GL_RENDERER)` of the current context.
fn gl_renderer(display: &Display) -> Option<String> {
    const GL_RENDERER: u32 = 0x1F01;
    let f = display.get_proc_address(c"glGetString");
    if f.is_null() {
        return None;
    }
    // SAFETY: glGetString's signature; the context is current, and the
    // string static.
    unsafe {
        let get: extern "system" fn(u32) -> *const c_char = std::mem::transmute(f);
        let s = get(GL_RENDERER);
        (!s.is_null()).then(|| CStr::from_ptr(s).to_string_lossy().into_owned())
    }
}

/// A window's OpenGL context and the Skia context drawing with it.
pub struct GlSurface {
    /// The Skia surface over the default framebuffer, for its size.
    target: Option<((u32, u32), Ref<sk::SkSurface>)>,
    /// The textures of the images drawn, kept between frames.
    images: ImageCache,
    gr: Option<Ref<sk::GrDirectContext>>,
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    samples: i32,
    stencil: i32,
    /// Boxed: Skia's GL interface resolves functions through its address.
    _display: Box<Display>,
}

/// Resolves a GL function for `GrGLAssembleInterface`.
extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *const c_void {
    if ctx.is_null() || name.is_null() {
        return ptr::null();
    }
    // SAFETY: `ctx` is the boxed display of the surface being made, and
    // `name` a NUL-terminated string from Skia.
    unsafe { (*(ctx as *const Display)).get_proc_address(CStr::from_ptr(name)) }
}

impl GlSurface {
    /// Makes a GL context on `window`; `Err` says why none could be made.
    pub fn new(window: &Window) -> Result<GlSurface, String> {
        let raw_display = window.display_handle().map_err(|e| e.to_string())?.as_raw();
        let raw_window = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        #[cfg(windows)]
        let preference = DisplayApiPreference::Wgl(Some(raw_window));
        #[cfg(target_os = "macos")]
        let preference = DisplayApiPreference::Cgl;
        #[cfg(not(any(windows, target_os = "macos")))]
        let preference = DisplayApiPreference::Egl;
        // SAFETY: the handles are the live window's.
        let display =
            Box::new(unsafe { Display::new(raw_display, preference) }.map_err(|e| e.to_string())?);
        let template = ConfigTemplateBuilder::new()
            .with_alpha_size(8)
            .with_stencil_size(8)
            .compatible_with_native_window(raw_window)
            .build();
        // SAFETY: as above.
        let config: Config = unsafe { display.find_configs(template) }
            .map_err(|e| e.to_string())?
            // Skia anti-aliases itself: the fewest samples will do.
            .min_by_key(|c| c.num_samples())
            .ok_or("no OpenGL configuration")?;
        let attributes = ContextAttributesBuilder::new().build(Some(raw_window));
        let size = window.inner_size();
        let (w, h) = (
            NonZeroU32::new(size.width.max(1)).unwrap(),
            NonZeroU32::new(size.height.max(1)).unwrap(),
        );
        let surface_attributes =
            SurfaceAttributesBuilder::<WindowSurface>::new().build(raw_window, w, h);
        // SAFETY: as above; the surface does not outlive the window, whose
        // native window record owns it.
        let (context, surface) = unsafe {
            let context = display
                .create_context(&config, &attributes)
                .map_err(|e| e.to_string())?;
            let surface = display
                .create_window_surface(&config, &surface_attributes)
                .map_err(|e| e.to_string())?;
            let context = context.make_current(&surface).map_err(|e| e.to_string())?;
            (context, surface)
        };
        let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::MIN));
        RENDERER.with(|r| *r.borrow_mut() = gl_renderer(&display));
        let display_ptr = &*display as *const Display as *mut c_void;
        // SAFETY: the context is current; the interface resolves functions
        // while it is made and keeps them; both results are owned.
        let gr = unsafe {
            let interface = Ref::from_raw(sk::nskia_GrGLAssembleInterface(
                display_ptr,
                get_proc as *const c_void,
            ))
            .ok_or("Skia could not load the OpenGL functions")?;
            Ref::from_raw(sk::nskia_GrDirectContexts_MakeGL_11ae0ff4(
                interface.as_ptr(),
            ))
            .ok_or("Skia could not make an OpenGL context")?
        };
        Ok(GlSurface {
            target: None,
            images: ImageCache::default(),
            gr: Some(gr),
            samples: i32::from(config.num_samples()),
            stencil: i32::from(config.stencil_size()),
            context,
            surface,
            _display: display,
        })
    }

    /// Draws a `width` x `height` frame with `f` and shows it. False when
    /// the context failed: the caller then presents another way.
    pub fn draw(&mut self, width: u32, height: u32, f: impl FnOnce(&mut dyn Canvas)) -> bool {
        let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            return false;
        };
        let Some(gr) = self.gr.as_ref().map(|g| g.as_ptr()) else {
            return false;
        };
        if !self.context.is_current() && self.context.make_current(&self.surface).is_err() {
            return false;
        }
        // SAFETY: a live context.
        if unsafe { sk::nskia_GrDirectContext_abandoned(gr) } != 0 {
            return false;
        }
        if self.target.as_ref().map(|t| t.0) != Some((width, height)) {
            self.target = None;
            self.surface.resize(&self.context, w, h);
            let Some(s) = self.wrap(gr, width, height) else {
                return false;
            };
            self.target = Some(((width, height), s));
        }
        let Some(target) = self.target.as_ref().map(|t| t.1.clone()) else {
            return false;
        };
        let surface = target.as_ptr();
        let flushed = std::cell::Cell::new(false);
        self.images.sweep();
        {
            let images = &mut self.images;
            let flush = Box::new(|| {
                let mut result = sk::GrDirectContext_FlushResult::default();
                // SAFETY: a live, current context.
                unsafe {
                    sk::nskia_GrDirectContext_flushAndSubmit_a7ffe620(
                        gr,
                        enums::GrSyncCpu::kNo,
                        &mut result,
                    )
                };
                flushed.set(result.fSuccess);
            });
            // SAFETY: the surface draws into the window's framebuffer,
            // which outlives the canvas.
            let Some(mut canvas) = (unsafe {
                SkiaCanvas::from_surface(target, width, height, Some(flush), Some(images))
            }) else {
                return false;
            };
            f(&mut canvas);
        }
        if flushed.get() && CAPTURE.with(|c| matches!(*c.borrow(), Some(None))) {
            let frame = read_pixels(surface, width, height);
            CAPTURE.with(|c| *c.borrow_mut() = Some(frame));
        }
        let shown = flushed.get() && self.surface.swap_buffers(&self.context).is_ok();
        if shown {
            FRAMES.with(|f| f.set(f.get() + 1));
            IMAGES.with(|i| i.set((self.images.len(), self.images.made())));
        }
        shown
    }

    /// A Skia surface over the default framebuffer.
    fn wrap(
        &self,
        gr: *mut sk::GrDirectContext,
        width: u32,
        height: u32,
    ) -> Option<Ref<sk::SkSurface>> {
        let info = sk::GrGLFramebufferInfo {
            fFBOID: 0,
            fFormat: GL_RGBA8,
            fProtected: 0,
        };
        // SAFETY: the render target description is copied by the surface;
        // the context is live and current.
        unsafe {
            let rt = sk::nskia_GrBackendRenderTargets_MakeGL(
                width as i32,
                height as i32,
                self.samples,
                self.stencil,
                &info,
            );
            if rt.is_null() {
                return None;
            }
            let s = sk::nskia_SkSurfaces_WrapBackendRenderTarget(
                gr.cast(),
                rt,
                enums::GrSurfaceOrigin::kBottomLeft_GrSurfaceOrigin,
                enums::SkColorType::kRGBA_8888_SkColorType,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
            );
            sk::nskia_GrBackendRenderTarget_delete(rt);
            Ref::from_raw(s)
        }
    }
}

/// The pixels of a GPU surface, premultiplied RGBA.
fn read_pixels(surface: *mut sk::SkSurface, width: u32, height: u32) -> Option<tiny_skia::Pixmap> {
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let info = sk::nskia_SkImageInfo {
        colorInfo: sk::nskia_SkColorInfo {
            colorSpace: ptr::null_mut(),
            colorType: enums::SkColorType::kRGBA_8888_SkColorType,
            alphaType: enums::SkAlphaType::kPremul_SkAlphaType,
        },
        width: width as i32,
        height: height as i32,
    };
    // SAFETY: a live surface; the destination holds `height` rows of
    // `width * 4` bytes.
    let ok = unsafe {
        sk::nskia_SkSurface_readPixels_09846128(
            surface,
            &info,
            pixmap.data_mut().as_mut_ptr().cast(),
            width as usize * 4,
            0,
            0,
        )
    };
    (ok != 0).then_some(pixmap)
}

impl Drop for GlSurface {
    fn drop(&mut self) {
        let Some(gr) = self.gr.take() else {
            return;
        };
        let current = self.context.is_current() || self.context.make_current(&self.surface).is_ok();
        // SAFETY: a live Skia context. Without a current GL context its GL
        // objects cannot be freed: it is abandoned first, so that dropping
        // the surface and textures makes no GL calls.
        unsafe {
            if !current {
                sk::nskia_GrDirectContext_abandonContext(gr.as_ptr());
            }
            self.target = None;
            self.images.clear();
            if current {
                sk::nskia_GrDirectContext_releaseResourcesAndAbandonContext(gr.as_ptr());
            }
        }
    }
}
