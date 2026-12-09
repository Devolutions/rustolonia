//! What the renderer draws on: a [`Canvas`], with one implementation per
//! backend.
//!
//! [`render`](crate::render) walks the visual tree and describes each shape
//! with backend-neutral values ([`Fill`], [`StrokeStyle`], [`ClipRef`]); a
//! canvas turns them into pixels. [`PixmapCanvas`] draws with tiny-skia on
//! the CPU. With the `nskia` feature, `crate::skia` draws the same calls
//! with Skia, on the CPU into the same pixmaps or on the GPU into a window.
//! [`backend`] says which one [`render_window`](crate::render::render_window)
//! uses for pixmaps.

use crate::geom::Rect;
use crate::shadow::{blur_alpha, blur_sigma};
use crate::text::{self, TextLayout};
use crate::value::{Bitmap, Color};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

/// A device rectangle, (left, top, right, bottom) in pixels.
pub type DeviceRect = (i32, i32, i32, i32);

/// One stop of a gradient [`Shade`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: tiny_skia::Color,
}

/// What a [`Fill`] paints with, in the shape's local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Shade {
    Solid(tiny_skia::Color),
    Linear {
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<GradientStop>,
    },
    Radial {
        center: (f32, f32),
        radius: f32,
        stops: Vec<GradientStop>,
    },
}

/// How a path is painted: a shade (with any opacity already applied to its
/// colors) and whether edges are anti-aliased.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub shade: Shade,
    pub anti_alias: bool,
}

impl Fill {
    /// An anti-aliased solid color.
    pub fn solid(color: tiny_skia::Color) -> Fill {
        Fill {
            shade: Shade::Solid(color),
            anti_alias: true,
        }
    }

    /// The tiny-skia paint; `None` when tiny-skia cannot make the shader (a
    /// degenerate gradient), which then draws nothing on any backend.
    pub fn to_paint(&self) -> Option<Paint<'static>> {
        let mut paint = Paint {
            anti_alias: self.anti_alias,
            ..Paint::default()
        };
        let stops = |s: &[GradientStop]| -> Vec<tiny_skia::GradientStop> {
            s.iter()
                .map(|s| tiny_skia::GradientStop::new(s.offset, s.color))
                .collect()
        };
        match &self.shade {
            Shade::Solid(c) => paint.set_color(*c),
            Shade::Linear {
                start,
                end,
                stops: s,
            } => {
                paint.shader = tiny_skia::LinearGradient::new(
                    tiny_skia::Point::from_xy(start.0, start.1),
                    tiny_skia::Point::from_xy(end.0, end.1),
                    stops(s),
                    tiny_skia::SpreadMode::Pad,
                    Transform::identity(),
                )?
            }
            Shade::Radial {
                center,
                radius,
                stops: s,
            } => {
                let c = tiny_skia::Point::from_xy(center.0, center.1);
                paint.shader = tiny_skia::RadialGradient::new(
                    c,
                    c,
                    *radius,
                    stops(s),
                    tiny_skia::SpreadMode::Pad,
                    Transform::identity(),
                )?
            }
        }
        Some(paint)
    }
}

/// How a path is stroked.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStyle {
    pub width: f32,
    pub miter_limit: f32,
    pub line_cap: tiny_skia::LineCap,
    pub line_join: tiny_skia::LineJoin,
    /// Dash lengths (an even number of them) and the offset into them.
    pub dash: Option<(Vec<f32>, f32)>,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        StrokeStyle {
            width: 1.0,
            miter_limit: 4.0,
            line_cap: tiny_skia::LineCap::Butt,
            line_join: tiny_skia::LineJoin::Miter,
            dash: None,
        }
    }
}

impl StrokeStyle {
    /// A solid stroke of `width`.
    pub fn width(width: f32) -> StrokeStyle {
        StrokeStyle {
            width,
            ..StrokeStyle::default()
        }
    }

    /// The tiny-skia stroke. A dash pattern tiny-skia rejects (all zeros,
    /// negative lengths) strokes solid, on every backend.
    pub fn to_stroke(&self) -> Stroke {
        Stroke {
            width: self.width,
            miter_limit: self.miter_limit,
            line_cap: self.line_cap,
            line_join: self.line_join,
            dash: self
                .valid_dash()
                .and_then(|(d, o)| tiny_skia::StrokeDash::new(d.to_vec(), o)),
        }
    }

    /// The dash pattern when it is usable.
    pub fn valid_dash(&self) -> Option<(&[f32], f32)> {
        let (d, o) = self.dash.as_ref()?;
        let ok = d.len() >= 2
            && d.len() % 2 == 0
            && d.iter().all(|v| v.is_finite() && *v >= 0.0)
            && d.iter().sum::<f32>() > 0.0
            && o.is_finite();
        ok.then_some((d.as_slice(), *o))
    }
}

/// A clip that is not a device rectangle: `path` through `transform`, inside
/// `parent`'s clip.
pub struct ClipShape {
    pub parent: Option<Rc<ClipShape>>,
    pub path: Path,
    pub transform: Transform,
    /// The coverage mask of [`PixmapCanvas`], made on first use.
    mask: OnceCell<Option<Rc<Mask>>>,
}

impl ClipShape {
    pub fn new(parent: Option<Rc<ClipShape>>, path: Path, transform: Transform) -> ClipShape {
        ClipShape {
            parent,
            path,
            transform,
            mask: OnceCell::new(),
        }
    }

    /// The shapes from the outermost to this one.
    pub fn chain(&self) -> Vec<&ClipShape> {
        let mut out = vec![self];
        let mut p = self.parent.as_deref();
        while let Some(s) = p {
            out.push(s);
            p = s.parent.as_deref();
        }
        out.reverse();
        out
    }

    /// The coverage of this clip in a `width` x `height` device: every
    /// shape of the chain intersected, anti-aliased.
    fn cpu_mask(&self, width: u32, height: u32) -> Option<Rc<Mask>> {
        self.mask
            .get_or_init(|| {
                let mut mask = match &self.parent {
                    Some(p) => (*p.cpu_mask(width, height)?).clone(),
                    None => {
                        let mut m = Mask::new(width, height)?;
                        let full = PathBuilder::from_rect(tiny_skia::Rect::from_xywh(
                            0.0,
                            0.0,
                            width as f32,
                            height as f32,
                        )?);
                        m.fill_path(&full, FillRule::Winding, false, Transform::identity());
                        m
                    }
                };
                mask.intersect_path(&self.path, FillRule::Winding, true, self.transform);
                Some(Rc::new(mask))
            })
            .clone()
    }
}

/// The clip a drawing call is under: a device rectangle and, inside it, any
/// clip shape.
#[derive(Clone, Copy)]
pub struct ClipRef<'a> {
    pub rect: DeviceRect,
    pub shape: Option<&'a Rc<ClipShape>>,
}

/// A `BoxShadow` to draw, as [`render`](crate::render) computes it.
pub struct ShadowDraw<'a> {
    /// The box's own outline (local coordinates).
    pub shape: &'a Path,
    /// The shadow's outline: the box grown (or shrunk) by the spread and
    /// moved by the offset; `None` when it is empty.
    pub shadow: Option<&'a Path>,
    pub inset: bool,
    pub color: Color,
    /// Blur radius in device pixels.
    pub blur: f64,
    pub alpha: f32,
    pub transform: Transform,
}

/// A pixel-surface layer to draw (`WriteableBitmap`-style content).
pub struct LayerDraw<'a> {
    pub pixmap: &'a Pixmap,
    /// A resampled copy [`PixmapCanvas`] keeps between frames.
    pub scaled: &'a RefCell<Option<crate::pixel::Scaled>>,
    /// The part of the layer with content, (left, top, right, bottom).
    pub content: DeviceRect,
    pub quality: tiny_skia::FilterQuality,
    pub opacity: f32,
    pub transform: Transform,
    /// The device area the layer may cover, for culling.
    pub device_bounds: DeviceRect,
}

/// A surface the renderer draws on.
pub trait Canvas {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    /// Replaces every pixel with `color`.
    fn clear(&mut self, color: tiny_skia::Color);
    fn fill_path(&mut self, path: &Path, fill: &Fill, rule: FillRule, t: Transform, clip: ClipRef);
    fn stroke_path(
        &mut self,
        path: &Path,
        fill: &Fill,
        stroke: &StrokeStyle,
        t: Transform,
        clip: ClipRef,
    );
    /// Draws an image with its top-left corner at the origin of `t`.
    /// `device_bounds` is the device area it may cover, for culling.
    fn draw_pixmap(
        &mut self,
        pixmap: &Pixmap,
        paint: &PixmapPaint,
        t: Transform,
        clip: ClipRef,
        device_bounds: DeviceRect,
    );
    /// Draws a decoded image, which later frames may draw again: canvases
    /// that keep images between frames (GPU textures) override it.
    fn draw_bitmap(
        &mut self,
        bitmap: &Rc<Bitmap>,
        paint: &PixmapPaint,
        t: Transform,
        clip: ClipRef,
        device_bounds: DeviceRect,
    ) {
        self.draw_pixmap(&bitmap.pixmap, paint, t, clip, device_bounds);
    }
    fn draw_layer(&mut self, layer: &LayerDraw, clip: ClipRef);
    /// Draws text with its origin at local position `at` through `t`.
    /// Canvases that cannot transform glyphs draw it unrotated at the
    /// device position of `at`, scaled by `t.sx`.
    fn draw_text(
        &mut self,
        layout: &TextLayout,
        at: (f32, f32),
        t: Transform,
        color: Color,
        alpha: f32,
        clip: ClipRef,
    );
    fn draw_shadow(&mut self, shadow: &ShadowDraw, clip: ClipRef);
}

// ----- backend selection ----------------------------------------------------

/// A renderer implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backend {
    /// tiny-skia on the CPU.
    Software,
    /// Skia through NSkia (feature `nskia`): on the GPU in windows where a
    /// GPU context is available, on the CPU otherwise.
    Skia,
}

impl Backend {
    /// Parses `RUSTOLONIA_RENDERER` spellings: `software`, `cpu`,
    /// `tiny-skia`; `skia`, `nskia`, `gpu`.
    pub fn parse(s: &str) -> Option<Backend> {
        match s.trim().to_ascii_lowercase().as_str() {
            "software" | "cpu" | "tiny-skia" | "tinyskia" => Some(Backend::Software),
            "skia" | "nskia" | "gpu" => Some(Backend::Skia),
            _ => None,
        }
    }
}

thread_local! {
    static BACKEND: std::cell::Cell<Option<Backend>> = const { std::cell::Cell::new(None) };
}

/// Whether the Skia backend can be used: built with the `nskia` feature for
/// a target with a static libnskia, which matches these bindings.
pub fn skia_available() -> bool {
    #[cfg(rustolonia_nskia)]
    {
        crate::skia::available()
    }
    #[cfg(not(rustolonia_nskia))]
    {
        false
    }
}

/// The backend this thread renders with. The first call reads
/// `RUSTOLONIA_RENDERER`; without it, Skia is used whenever
/// [`skia_available`]. A request for Skia where it is not available falls
/// back to software rendering.
pub fn backend() -> Backend {
    BACKEND.with(|b| {
        if let Some(v) = b.get() {
            return v;
        }
        let requested = std::env::var("RUSTOLONIA_RENDERER")
            .ok()
            .and_then(|v| Backend::parse(&v));
        let v = match requested {
            Some(Backend::Software) => Backend::Software,
            _ if skia_available() => Backend::Skia,
            _ => Backend::Software,
        };
        b.set(Some(v));
        v
    })
}

/// Selects the backend of this thread. Fails, keeping the current one, when
/// Skia is asked for but not available.
pub fn set_backend(backend: Backend) -> Result<(), String> {
    if backend == Backend::Skia && !skia_available() {
        return Err(skia_unavailable_reason());
    }
    BACKEND.with(|b| b.set(Some(backend)));
    Ok(())
}

/// Why [`skia_available`] is false.
pub fn skia_unavailable_reason() -> String {
    #[cfg(rustolonia_nskia)]
    {
        crate::skia::load_error().unwrap_or_default()
    }
    #[cfg(not(rustolonia_nskia))]
    {
        if cfg!(feature = "nskia") {
            "this target has no static libnskia".into()
        } else {
            "built without the nskia feature".into()
        }
    }
}

/// Runs `f` with a canvas of the current [`backend`] that draws into
/// `pixmap`.
pub fn with_pixmap_canvas<R>(pixmap: &mut Pixmap, f: impl FnOnce(&mut dyn Canvas) -> R) -> R {
    #[cfg(rustolonia_nskia)]
    let pixmap = if backend() == Backend::Skia {
        match crate::skia::SkiaCanvas::raster(pixmap) {
            Ok(mut c) => return f(&mut c),
            Err(pixmap) => pixmap,
        }
    } else {
        pixmap
    };
    f(&mut PixmapCanvas::new(pixmap))
}

// ----- tiny-skia -------------------------------------------------------------

/// How a shape relates to the current clip.
enum Clip {
    /// Entirely outside: skip it.
    Hidden,
    /// Draw with this mask (or none).
    Draw(Option<Rc<Mask>>),
}

/// The tiny-skia canvas: draws into a premultiplied RGBA [`Pixmap`].
pub struct PixmapCanvas<'a> {
    pixmap: &'a mut Pixmap,
    /// Masks for rectangular clips, made on first use by a shape that
    /// crosses the clip (axis-aligned clips are otherwise only culled).
    rect_masks: HashMap<DeviceRect, Rc<Mask>>,
}

impl<'a> PixmapCanvas<'a> {
    pub fn new(pixmap: &'a mut Pixmap) -> PixmapCanvas<'a> {
        PixmapCanvas {
            pixmap,
            rect_masks: HashMap::new(),
        }
    }

    /// The mask a shape covering device area `d` needs under `clip`.
    fn resolve(&mut self, clip: ClipRef, d: DeviceRect) -> Clip {
        if let Some(shape) = clip.shape {
            return match shape.cpu_mask(self.pixmap.width(), self.pixmap.height()) {
                Some(m) => Clip::Draw(Some(m)),
                None => Clip::Hidden,
            };
        }
        let c = clip.rect;
        if d.0 >= c.2 || d.1 >= c.3 || d.2 <= c.0 || d.3 <= c.1 || c.2 <= c.0 || c.3 <= c.1 {
            return Clip::Hidden;
        }
        if d.0 >= c.0 && d.1 >= c.1 && d.2 <= c.2 && d.3 <= c.3 {
            return Clip::Draw(None);
        }
        let (w, h) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        if c.0 <= 0 && c.1 <= 0 && c.2 >= w && c.3 >= h {
            return Clip::Draw(None);
        }
        if let Some(m) = self.rect_masks.get(&c) {
            return Clip::Draw(Some(m.clone()));
        }
        let mask = Mask::new(w as u32, h as u32).and_then(|mut m| {
            let r = tiny_skia::Rect::from_ltrb(
                c.0.max(0) as f32,
                c.1.max(0) as f32,
                c.2.min(w) as f32,
                c.3.min(h) as f32,
            )?;
            m.fill_path(
                &PathBuilder::from_rect(r),
                FillRule::Winding,
                false,
                Transform::identity(),
            );
            Some(Rc::new(m))
        });
        match mask {
            Some(m) => {
                self.rect_masks.insert(c, m.clone());
                Clip::Draw(Some(m))
            }
            None => Clip::Hidden,
        }
    }
}

impl Canvas for PixmapCanvas<'_> {
    fn width(&self) -> u32 {
        self.pixmap.width()
    }

    fn height(&self) -> u32 {
        self.pixmap.height()
    }

    fn clear(&mut self, color: tiny_skia::Color) {
        self.pixmap.fill(color);
    }

    fn fill_path(&mut self, path: &Path, fill: &Fill, rule: FillRule, t: Transform, clip: ClipRef) {
        let Some(paint) = fill.to_paint() else {
            return;
        };
        // A solid rectangle on whole device pixels covers exactly the pixels
        // inside it: fill those, cut to a rectangular clip, without computing
        // coverage or a clip mask. (Other shaders map through the transform.)
        if clip.shape.is_none() && matches!(paint.shader, tiny_skia::Shader::SolidColor(_)) {
            if let Some(r) = pixel_aligned_rect(path, &t) {
                let c = clip.rect;
                let clipped = tiny_skia::Rect::from_ltrb(
                    r.left().max(c.0 as f32),
                    r.top().max(c.1 as f32),
                    r.right().min(c.2 as f32),
                    r.bottom().min(c.3 as f32),
                );
                if let Some(r) = clipped {
                    let paint = Paint {
                        anti_alias: false,
                        ..paint
                    };
                    self.pixmap
                        .fill_rect(r, &paint, Transform::identity(), None);
                }
                return;
            }
        }
        let d = device_rect(&t, path_bounds(path, 1.0));
        if let Clip::Draw(mask) = self.resolve(clip, d) {
            self.pixmap
                .fill_path(path, &paint, rule, t, mask.as_deref());
        }
    }

    fn stroke_path(
        &mut self,
        path: &Path,
        fill: &Fill,
        stroke: &StrokeStyle,
        t: Transform,
        clip: ClipRef,
    ) {
        let Some(paint) = fill.to_paint() else {
            return;
        };
        let outset = stroke.width as f64 / 2.0 + stroke.miter_limit as f64;
        let d = device_rect(&t, path_bounds(path, outset));
        if let Clip::Draw(mask) = self.resolve(clip, d) {
            self.pixmap
                .stroke_path(path, &paint, &stroke.to_stroke(), t, mask.as_deref());
        }
    }

    fn draw_pixmap(
        &mut self,
        pixmap: &Pixmap,
        paint: &PixmapPaint,
        t: Transform,
        clip: ClipRef,
        device_bounds: DeviceRect,
    ) {
        if let Clip::Draw(mask) = self.resolve(clip, device_bounds) {
            self.pixmap
                .draw_pixmap(0, 0, pixmap.as_ref(), paint, t, mask.as_deref());
        }
    }

    fn draw_layer(&mut self, layer: &LayerDraw, clip: ClipRef) {
        let Clip::Draw(mask) = self.resolve(clip, layer.device_bounds) else {
            return;
        };
        let (pixmap, t, quality, opacity) =
            (layer.pixmap, layer.transform, layer.quality, layer.opacity);
        let (content, clip_rect) = (layer.content, clip.rect);
        // Drawn 1:1 at whole device pixels, unmasked and opaque, the layer is
        // blended directly: every filter reads the pixel itself there.
        let extent = pixmap.width().max(pixmap.height()) as f32;
        let unit = |s: f32| (s - 1.0).abs() * extent < 0.01;
        let whole = |v: f32| (v - v.round()).abs() < 0.001;
        if mask.is_none()
            && opacity >= 1.0
            && t.kx == 0.0
            && t.ky == 0.0
            && unit(t.sx)
            && unit(t.sy)
            && whole(t.tx)
            && whole(t.ty)
        {
            let offset = (t.tx.round() as i32, t.ty.round() as i32);
            blend_over(self.pixmap, pixmap, content, offset, clip_rect);
            return;
        }
        // Filters read one pixel (bicubic two) beyond the content.
        let pad = match quality {
            tiny_skia::FilterQuality::Nearest => 0,
            tiny_skia::FilterQuality::Bilinear => 1,
            tiny_skia::FilterQuality::Bicubic => 2,
        };
        let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
        let Some(rect) = tiny_skia::Rect::from_ltrb(
            (content.0 - pad).max(0) as f32,
            (content.1 - pad).max(0) as f32,
            (content.2 + pad).min(w) as f32,
            (content.3 + pad).min(h) as f32,
        ) else {
            return;
        };
        let paint = Paint {
            shader: tiny_skia::Pattern::new(
                pixmap.as_ref(),
                tiny_skia::SpreadMode::Pad,
                quality,
                opacity,
                Transform::identity(),
            ),
            anti_alias: false,
            ..Paint::default()
        };
        // Unmasked, unrotated and inside the clip, the layer is resampled once
        // into a device-pixel bitmap, reused while the layer, its scale and
        // its sub-pixel position stay the same.
        let (dx0, dx1) = (rect.left() * t.sx + t.tx, rect.right() * t.sx + t.tx);
        let (dy0, dy1) = (rect.top() * t.sy + t.ty, rect.bottom() * t.sy + t.ty);
        let (x0, y0) = (dx0.min(dx1).floor() as i32, dy0.min(dy1).floor() as i32);
        let (x1, y1) = (dx0.max(dx1).ceil() as i32, dy0.max(dy1).ceil() as i32);
        let c = clip_rect;
        let inside = x0 >= c.0 && y0 >= c.1 && x1 <= c.2 && y1 <= c.3;
        if mask.is_some() || t.kx != 0.0 || t.ky != 0.0 || !inside || x1 <= x0 || y1 <= y0 {
            self.pixmap.fill_rect(rect, &paint, t, mask.as_deref());
            return;
        }
        let local = t.post_translate(-x0 as f32, -y0 as f32);
        let key = [
            local.sx.to_bits(),
            local.sy.to_bits(),
            local.tx.to_bits(),
            local.ty.to_bits(),
            quality as u32,
            opacity.to_bits(),
        ];
        let mut cache = layer.scaled.borrow_mut();
        if cache.as_ref().is_none_or(|c| c.key != key) {
            let Some(mut scaled) = Pixmap::new((x1 - x0) as u32, (y1 - y0) as u32) else {
                return;
            };
            scaled.fill_rect(rect, &paint, local, None);
            *cache = Some(crate::pixel::Scaled {
                key,
                pixmap: scaled,
            });
        }
        if let Some(c) = cache.as_ref() {
            let area = (0, 0, c.pixmap.width() as i32, c.pixmap.height() as i32);
            blend_over(self.pixmap, &c.pixmap, area, (x0, y0), clip_rect);
        }
    }

    fn draw_text(
        &mut self,
        layout: &TextLayout,
        at: (f32, f32),
        t: Transform,
        color: Color,
        alpha: f32,
        clip: ClipRef,
    ) {
        let origin = (t.tx + at.0 * t.sx, t.ty + at.1 * t.sy);
        let scale = t.sx;
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let mut target = text::Target {
            data: self.pixmap.data_mut(),
            width: w,
            height: h,
            clip: clip.rect,
        };
        text::draw(&mut target, layout, origin, scale, color, alpha);
    }

    fn draw_shadow(&mut self, s: &ShadowDraw, clip: ClipRef) {
        let t = s.transform;
        let scale = f64::from((t.sx * t.sx + t.ky * t.ky).sqrt());
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let sigma = blur_sigma(s.blur);
        let margin = (3.0 * sigma).ceil() as i32 + 1;
        // The device area the shadow can reach.
        let reach = if s.inset { Some(s.shape) } else { s.shadow };
        let Some(b) = reach
            .and_then(|p| p.clone().transform(t))
            .map(|p| p.bounds())
        else {
            return;
        };
        let c = clip.rect;
        let x0 = (b.left().floor() as i32 - margin).max(c.0).max(0);
        let y0 = (b.top().floor() as i32 - margin).max(c.1).max(0);
        let x1 = (b.right().ceil() as i32 + margin).min(c.2).min(pw);
        let y1 = (b.bottom().ceil() as i32 + margin).min(c.3).min(ph);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (rw, rh) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let Some(mut coverage) = Mask::new(rw, rh) else {
            return;
        };
        let local = t.post_translate(-x0 as f32, -y0 as f32);
        if let Some(p) = s.shadow {
            coverage.fill_path(p, FillRule::Winding, true, local);
        }
        if s.inset {
            // The shadow is everything outside the shrunk shape.
            coverage.invert();
        }
        blur_alpha(coverage.data_mut(), rw as usize, rh as usize, sigma);
        let Some(mut layer) = Pixmap::new(rw, rh) else {
            return;
        };
        let alpha = f32::from(s.color.a) / 255.0 * s.alpha;
        for (px, &cov) in layer.pixels_mut().iter_mut().zip(coverage.data()) {
            let a = (f32::from(cov) * alpha).round().clamp(0.0, 255.0);
            let channel = |v: u8| ((f32::from(v) * a / 255.0).round() as u8).min(a as u8);
            if let Some(c) = tiny_skia::PremultipliedColorU8::from_rgba(
                channel(s.color.r),
                channel(s.color.g),
                channel(s.color.b),
                a as u8,
            ) {
                *px = c;
            }
        }
        // Outer shadows show outside the box, inset ones inside it, within
        // the current clip.
        let Some(mut keep) = Mask::new(pw as u32, ph as u32) else {
            return;
        };
        keep.fill_path(s.shape, FillRule::Winding, true, t);
        if !s.inset {
            keep.invert();
        }
        let local_reach = path_bounds(
            reach.unwrap_or(s.shape),
            f64::from(margin) / scale.max(0.01),
        );
        match self.resolve(clip, device_rect(&t, local_reach)) {
            Clip::Hidden => return,
            Clip::Draw(Some(clip)) => {
                for (k, m) in keep.data_mut().iter_mut().zip(clip.data()) {
                    *k = ((u16::from(*k) * u16::from(*m) + 127) / 255) as u8;
                }
            }
            Clip::Draw(None) => {}
        }
        self.pixmap.draw_pixmap(
            x0,
            y0,
            layer.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            Some(&keep),
        );
    }
}

/// The local bounds of `path`, grown by `outset`.
pub fn path_bounds(path: &Path, outset: f64) -> Rect {
    let b = path.bounds();
    Rect::new(
        b.x() as f64 - outset,
        b.y() as f64 - outset,
        b.width() as f64 + 2.0 * outset,
        b.height() as f64 + 2.0 * outset,
    )
}

/// The device pixels `r` covers through `t`, rounded outwards.
pub fn device_rect(t: &Transform, r: Rect) -> DeviceRect {
    let pts = [
        (r.x, r.y),
        (r.right(), r.y),
        (r.x, r.bottom()),
        (r.right(), r.bottom()),
    ];
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for (x, y) in pts {
        let (x, y) = (x as f32, y as f32);
        let dx = t.sx * x + t.kx * y + t.tx;
        let dy = t.ky * x + t.sy * y + t.ty;
        x0 = x0.min(dx);
        y0 = y0.min(dy);
        x1 = x1.max(dx);
        y1 = y1.max(dy);
    }
    (
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
    )
}

/// The device rectangle `path` fills through `t` when the path is an
/// axis-aligned rectangle whose device edges fall on whole pixels.
fn pixel_aligned_rect(path: &Path, t: &Transform) -> Option<tiny_skia::Rect> {
    use tiny_skia::PathSegment as S;
    if t.kx != 0.0 || t.ky != 0.0 || path.points().len() != 4 {
        return None;
    }
    let mut segments = 0;
    for (i, s) in path.segments().enumerate() {
        if !matches!(
            (i, s),
            (0, S::MoveTo(_)) | (1..=3, S::LineTo(_)) | (4, S::Close)
        ) {
            return None;
        }
        segments = i + 1;
    }
    if segments != 5 {
        return None;
    }
    let b = path.bounds();
    // The four points are the four corners.
    let mut corners = 0u8;
    for p in path.points() {
        let right = p.x == b.right();
        let bottom = p.y == b.bottom();
        if (!right && p.x != b.left()) || (!bottom && p.y != b.top()) {
            return None;
        }
        corners |= 1 << (right as u8 * 2 + bottom as u8);
    }
    if corners != 0b1111 {
        return None;
    }
    let (x0, x1) = (b.left() * t.sx + t.tx, b.right() * t.sx + t.tx);
    let (y0, y1) = (b.top() * t.sy + t.ty, b.bottom() * t.sy + t.ty);
    let whole = |v: f32| (v - v.round()).abs() < 0.001;
    if !(whole(x0) && whole(x1) && whole(y0) && whole(y1)) {
        return None;
    }
    tiny_skia::Rect::from_ltrb(
        x0.min(x1).round(),
        y0.min(y1).round(),
        x0.max(x1).round(),
        y0.max(y1).round(),
    )
}

/// Blends the `area` (left, top, right, bottom) of `src` source-over onto
/// `dst`, moved by `offset` and cut to the device rectangle `clip`, rounding
/// as tiny-skia's pipeline does. Transparent pixels are skipped and opaque
/// ones copied.
fn blend_over(
    dst: &mut Pixmap,
    src: &Pixmap,
    area: DeviceRect,
    offset: (i32, i32),
    clip: DeviceRect,
) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (ox, oy) = offset;
    let x0 = area.0.max(0).max(clip.0.max(0) - ox);
    let y0 = area.1.max(0).max(clip.1.max(0) - oy);
    let x1 = area.2.min(sw).min(clip.2.min(dw) - ox);
    let y1 = area.3.min(sh).min(clip.3.min(dh) - oy);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let bytes = (x1 - x0) as usize * 4;
    let (src_stride, dst_stride) = (sw as usize * 4, dw as usize * 4);
    let source = src.data();
    let target = dst.data_mut();
    for y in y0..y1 {
        let s = y as usize * src_stride + x0 as usize * 4;
        let d = (y + oy) as usize * dst_stride + (x0 + ox) as usize * 4;
        let (s_row, d_row) = (&source[s..s + bytes], &mut target[d..d + bytes]);
        for (d, s) in d_row.chunks_exact_mut(4).zip(s_row.chunks_exact(4)) {
            match s[3] {
                0 => {}
                255 => d.copy_from_slice(s),
                a => {
                    let inv = 255 - a as u32;
                    for i in 0..4 {
                        let over = (2 * d[i] as u32 * inv + 255) / 510;
                        d[i] = s[i].saturating_add(over as u8);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::CornerRadius;
    use crate::render::rounded_rect;
    use tiny_skia::Transform as SkTransform;

    /// A 40x30 layer, transparent but for a half-transparent block.
    fn layer() -> (Pixmap, (i32, i32, i32, i32)) {
        let mut pm = Pixmap::new(40, 30).unwrap();
        let data = pm.data_mut();
        for y in 8..20 {
            for x in 5..25 {
                let i = (y * 40 + x) * 4;
                let a = if x < 15 { 255 } else { 128 };
                data[i..i + 4].copy_from_slice(&[
                    (x * 9 % a) as u8,
                    (y * 7 % a) as u8,
                    60.min(a) as u8,
                    a as u8,
                ]);
            }
        }
        (pm, (5, 8, 25, 20))
    }

    fn background() -> Pixmap {
        let mut pm = Pixmap::new(100, 80).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(30, 90, 160, 255));
        pm
    }

    /// Draws the layer as the renderer does, twice (the second from the
    /// resampled copy when it keeps one).
    fn drawn(t: SkTransform, quality: tiny_skia::FilterQuality, opacity: f32) -> [Pixmap; 2] {
        let (src, content) = layer();
        let scaled = RefCell::new(None);
        [(), ()].map(|_| {
            let mut pm = background();
            let draw = LayerDraw {
                pixmap: &src,
                scaled: &scaled,
                content,
                quality,
                opacity,
                transform: t,
                device_bounds: (0, 0, 100, 80),
            };
            let clip = ClipRef {
                rect: (0, 0, 100, 80),
                shape: None,
            };
            PixmapCanvas::new(&mut pm).draw_layer(&draw, clip);
            pm
        })
    }

    /// tiny-skia drawing the whole layer.
    fn reference(t: SkTransform, quality: tiny_skia::FilterQuality, opacity: f32) -> Pixmap {
        let (src, _) = layer();
        let mut pm = background();
        let paint = PixmapPaint {
            opacity,
            quality,
            ..PixmapPaint::default()
        };
        pm.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
        pm
    }

    fn max_difference(a: &Pixmap, b: &Pixmap) -> u8 {
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn layers_draw_as_tiny_skia_draws_them() {
        use tiny_skia::FilterQuality::{Bicubic, Bilinear, Nearest};
        let cases = [
            // 1:1 at whole pixels: blended directly.
            (SkTransform::from_translate(12.0, 7.0), Nearest, 1.0),
            (SkTransform::from_translate(12.0, 7.0), Bilinear, 1.0),
            // Scaled at a sub-pixel position: resampled once, then reused.
            (
                SkTransform::from_row(1.25, 0.0, 0.0, 1.25, 10.25, 5.75),
                Bilinear,
                1.0,
            ),
            (
                SkTransform::from_row(1.7, 0.0, 0.0, 1.3, 3.5, 2.0),
                Bicubic,
                0.6,
            ),
            (
                SkTransform::from_row(0.8, 0.0, 0.0, 0.8, 4.0, 4.0),
                Nearest,
                1.0,
            ),
        ];
        for (t, quality, opacity) in cases {
            let expected = reference(t, quality, opacity);
            for pm in drawn(t, quality, opacity) {
                let d = max_difference(&pm, &expected);
                assert!(d <= 1, "{t:?} {quality:?}: differs by {d}");
            }
        }
    }

    #[test]
    fn aligned_rectangles_are_recognized() {
        let path =
            rounded_rect(Rect::new(0.0, 0.0, 885.6, 360.0), CornerRadius::default()).unwrap();
        let t = SkTransform::from_row(1.25, 0.0, 0.0, 1.25, 0.0, 116.0);
        let r = pixel_aligned_rect(&path, &t).unwrap();
        assert_eq!(
            (r.left(), r.top(), r.right(), r.bottom()),
            (0.0, 116.0, 1107.0, 566.0)
        );
        // Off the pixel grid, or not a rectangle: drawn as a path.
        assert!(pixel_aligned_rect(&path, &SkTransform::from_translate(0.5, 0.0)).is_none());
        let round =
            rounded_rect(Rect::new(0.0, 0.0, 10.0, 10.0), CornerRadius::uniform(2.0)).unwrap();
        assert!(pixel_aligned_rect(&round, &SkTransform::identity()).is_none());
    }
}
