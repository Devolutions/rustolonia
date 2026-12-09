//! The Skia renderer (feature `nskia`): a [`Canvas`] that draws with Skia
//! through NSkia's C thunks.
//!
//! libnskia is linked statically on Windows, Linux (glibc) and macOS; on
//! other targets the module is left out and the core renders with tiny-skia.
//! [`available`] checks that the linked library matches the bindings. A
//! [`SkiaCanvas`] draws on any `SkSurface`: [`SkiaCanvas::raster`] wraps a
//! tiny-skia [`Pixmap`], so offscreen rendering and every presentation path
//! keep working unchanged, and windows with an OpenGL context draw on the GPU
//! (`gl`).
//!
//! Skia keeps the clip in device space, so each drawing call re-applies the
//! clip only when it differs from the previous call's: the device rectangle,
//! then each [`ClipShape`] of the chain under its own transform.

use crate::canvas::{
    Canvas, ClipRef, ClipShape, DeviceRect, Fill, GradientStop, LayerDraw, Shade, ShadowDraw,
    StrokeStyle,
};
use crate::text::{self, TextLayout};
use crate::value::{Bitmap, Color};
use rustolonia_nskia_sys as sk;
use rustolonia_nskia_sys::enums;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use tiny_skia::{FillRule, Path, PathSegment, Pixmap, PixmapPaint, Transform};

#[cfg(rustolonia_nskia_gpu)]
pub mod gl;

static LOADED: OnceLock<Result<(), String>> = OnceLock::new();

fn load() -> &'static Result<(), String> {
    LOADED.get_or_init(|| sk::load().map_err(|e| e.to_string()))
}

/// Whether the linked libnskia matches these bindings (checked once).
pub fn available() -> bool {
    load().is_ok()
}

/// Why libnskia cannot be used; `None` when it can.
pub fn load_error() -> Option<String> {
    load().as_ref().err().cloned()
}

// ----- owned Skia objects ---------------------------------------------------

/// A reference to an `SkRefCnt` object, released on drop.
struct Ref<T>(NonNull<T>);

impl<T> Ref<T> {
    /// Takes ownership of a reference a thunk returned; `None` for null.
    fn from_raw(p: *mut T) -> Option<Ref<T>> {
        NonNull::new(p).map(Ref)
    }

    fn as_ptr(&self) -> *mut T {
        self.0.as_ptr()
    }
}

impl<T> Clone for Ref<T> {
    fn clone(&self) -> Ref<T> {
        // SAFETY: the pointer holds a reference to a live SkRefCnt object.
        unsafe { sk::nskia_SkRefCnt_ref(self.0.as_ptr().cast()) };
        Ref(self.0)
    }
}

impl<T> Drop for Ref<T> {
    fn drop(&mut self) {
        // SAFETY: the pointer holds one reference to an SkRefCnt object.
        unsafe { sk::nskia_SkRefCnt_unref(self.0.as_ptr().cast()) }
    }
}

/// An `SkData` (an `SkNVRefCnt`, released with its own unref).
struct Data(NonNull<sk::SkData>);

impl Drop for Data {
    fn drop(&mut self) {
        // SAFETY: the pointer holds one reference.
        unsafe { sk::nskia_SkData_unref(self.0.as_ptr()) }
    }
}

struct Paint(NonNull<sk::SkPaint>);

impl Paint {
    fn new() -> Paint {
        // SAFETY: the constructor thunk takes nothing and returns a new paint.
        let p = unsafe { sk::nskia_SkPaint_new_b6cfe5bc() };
        Paint(NonNull::new(p).expect("SkPaint allocation"))
    }

    fn ptr(&self) -> *mut sk::SkPaint {
        self.0.as_ptr()
    }

    fn color(&self, argb: u32) {
        // SAFETY: a live paint.
        unsafe { sk::nskia_SkPaint_setColor__SkColor(self.ptr(), argb) }
    }

    fn anti_alias(&self, on: bool) {
        // SAFETY: a live paint.
        unsafe { sk::nskia_SkPaint_setAntiAlias(self.ptr(), on as u8) }
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        // SAFETY: the paint was made by nskia_SkPaint_new and is not shared.
        unsafe { sk::nskia_SkPaint_delete(self.0.as_ptr()) }
    }
}

struct SkPath(NonNull<sk::SkPath>);

impl SkPath {
    /// Converts a tiny-skia path.
    fn new(path: &Path, rule: FillRule) -> Option<SkPath> {
        let fill = match rule {
            FillRule::Winding => enums::SkPathFillType::kWinding,
            FillRule::EvenOdd => enums::SkPathFillType::kEvenOdd,
        };
        // SAFETY: the builder is created, filled and deleted here; detach
        // returns a new path the caller owns.
        unsafe {
            let b = sk::nskia_SkPathBuilder_new_8a9ef003(fill);
            if b.is_null() {
                return None;
            }
            append(b, path);
            let p = sk::nskia_SkPathBuilder_detach(b, ptr::null());
            sk::nskia_SkPathBuilder_delete(b);
            NonNull::new(p).map(SkPath)
        }
    }

    fn ptr(&self) -> *const sk::SkPath {
        self.0.as_ptr()
    }
}

impl Drop for SkPath {
    fn drop(&mut self) {
        // SAFETY: an owned path from SkPathBuilder::detach.
        unsafe { sk::nskia_SkPath_delete(self.0.as_ptr()) }
    }
}

/// Appends the segments of `path` to a path builder.
///
/// # Safety
/// `b` must be a live `SkPathBuilder`.
unsafe fn append(b: *mut sk::SkPathBuilder, path: &Path) {
    for seg in path.segments() {
        // SAFETY: the caller's builder.
        unsafe {
            match seg {
                PathSegment::MoveTo(p) => sk::nskia_SkPathBuilder_moveTo_5919e92f(b, p.x, p.y),
                PathSegment::LineTo(p) => sk::nskia_SkPathBuilder_lineTo_6e22c0e6(b, p.x, p.y),
                PathSegment::QuadTo(p1, p2) => {
                    sk::nskia_SkPathBuilder_quadTo_822f86ba(b, p1.x, p1.y, p2.x, p2.y)
                }
                PathSegment::CubicTo(p1, p2, p3) => {
                    sk::nskia_SkPathBuilder_cubicTo_649bc24d(b, p1.x, p1.y, p2.x, p2.y, p3.x, p3.y)
                }
                PathSegment::Close => sk::nskia_SkPathBuilder_close(b),
            }
        }
    }
}

/// An `SkMatrix` for a tiny-skia transform.
fn matrix(t: &Transform) -> sk::SkMatrix {
    sk::SkMatrix {
        fMat: [t.sx, t.kx, t.tx, t.ky, t.sy, t.ty, 0.0, 0.0, 1.0],
        // kUnknown_Mask: Skia computes the type on first use.
        fTypeMask: 0x80,
    }
}

fn argb(c: Color, alpha: f32) -> u32 {
    let a = (f32::from(c.a) * alpha).round().clamp(0.0, 255.0) as u32;
    (a << 24) | (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

fn color4f(c: tiny_skia::Color) -> sk::SkColor4f {
    sk::SkColor4f {
        fR: c.red(),
        fG: c.green(),
        fB: c.blue(),
        fA: c.alpha(),
    }
}

fn sampling(quality: tiny_skia::FilterQuality) -> sk::SkSamplingOptions {
    let mut s = sk::SkSamplingOptions {
        maxAniso: 0,
        useCubic: false,
        cubic: sk::SkCubicResampler { B: 0.0, C: 0.0 },
        filter: enums::SkFilterMode::kNearest,
        mipmap: enums::SkMipmapMode::kNone,
    };
    match quality {
        tiny_skia::FilterQuality::Nearest => {}
        tiny_skia::FilterQuality::Bilinear => s.filter = enums::SkFilterMode::kLinear,
        tiny_skia::FilterQuality::Bicubic => {
            // Mitchell, as SkCubicResampler::Mitchell().
            s.useCubic = true;
            s.cubic = sk::SkCubicResampler {
                B: 1.0 / 3.0,
                C: 1.0 / 3.0,
            };
        }
    }
    s
}

/// The paint of a fill; `None` when it draws nothing.
fn fill_paint(fill: &Fill) -> Option<Paint> {
    let paint = Paint::new();
    paint.anti_alias(fill.anti_alias);
    match &fill.shade {
        Shade::Solid(c) => {
            let c = color4f(*c);
            // SAFETY: a live paint; a null color space is sRGB.
            unsafe { sk::nskia_SkPaint_setColor4f(paint.ptr(), &c, ptr::null_mut()) }
        }
        shade => {
            // Gradients tiny-skia rejects (degenerate geometry) draw nothing
            // on either backend.
            fill.to_paint()?;
            let shader = gradient(shade)?;
            // SAFETY: setShader takes its own reference.
            unsafe { sk::nskia_SkPaint_setShader(paint.ptr(), shader.as_ptr()) }
        }
    }
    Some(paint)
}

fn gradient(shade: &Shade) -> Option<Ref<sk::SkShader>> {
    let stops = match shade {
        Shade::Solid(_) => return None,
        Shade::Linear { stops, .. } | Shade::Radial { stops, .. } => stops,
    };
    if stops.is_empty() {
        return None;
    }
    // A single stop is a solid color, as in tiny-skia.
    let one;
    let stops: &[GradientStop] = if stops.len() == 1 {
        one = [stops[0], stops[0]];
        &one
    } else {
        stops
    };
    let colors: Vec<sk::SkColor4f> = stops.iter().map(|s| color4f(s.color)).collect();
    let pos: Vec<f32> = stops.iter().map(|s| s.offset.clamp(0.0, 1.0)).collect();
    let mut interp = sk::SkGradient_Interpolation::default();
    let clamp = enums::SkTileMode::kClamp;
    // SAFETY: the arrays outlive the calls, which copy them; the shader
    // returned is owned.
    unsafe {
        sk::nskia_SkGradient_Interpolation_new(&mut interp);
        let s = match shade {
            Shade::Linear { start, end, .. } => {
                let pts = [
                    sk::SkPoint {
                        fX: start.0,
                        fY: start.1,
                    },
                    sk::SkPoint {
                        fX: end.0,
                        fY: end.1,
                    },
                ];
                sk::nskia_SkShaders_LinearGradient_t1_0(
                    pts.as_ptr(),
                    colors.as_ptr(),
                    colors.len(),
                    pos.as_ptr(),
                    pos.len(),
                    clamp,
                    ptr::null_mut(),
                    &interp,
                    ptr::null(),
                )
            }
            Shade::Radial { center, radius, .. } => {
                let c = sk::SkPoint {
                    fX: center.0,
                    fY: center.1,
                };
                sk::nskia_SkShaders_RadialGradient_t2_0(
                    &c,
                    *radius,
                    colors.as_ptr(),
                    colors.len(),
                    pos.as_ptr(),
                    pos.len(),
                    clamp,
                    ptr::null_mut(),
                    &interp,
                    ptr::null(),
                )
            }
            Shade::Solid(_) => ptr::null_mut(),
        };
        Ref::from_raw(s)
    }
}

/// An `SkImage` over the pixels of a pixmap, without a copy: it must not
/// outlive `pixmap`, and a GPU canvas must flush before the pixels change.
fn image(pixmap: &Pixmap) -> Option<Ref<sk::SkImage>> {
    let pm = sk::nskia_SkPixmap {
        info: sk::nskia_SkImageInfo {
            colorInfo: sk::nskia_SkColorInfo {
                colorSpace: ptr::null_mut(),
                colorType: enums::SkColorType::kRGBA_8888_SkColorType,
                alphaType: enums::SkAlphaType::kPremul_SkAlphaType,
            },
            width: pixmap.width() as i32,
            height: pixmap.height() as i32,
        },
        addr: pixmap.data().as_ptr().cast_mut().cast(),
        rowBytes: pixmap.width() as usize * 4,
    };
    // SAFETY: the pixmap describes live memory; no release proc is needed
    // as the caller keeps the pixels alive.
    Ref::from_raw(unsafe { sk::nskia_SkImages_RasterFromPixmap(&pm, ptr::null(), ptr::null_mut()) })
}

/// Images of decoded bitmaps a GPU canvas keeps between frames, so that
/// Skia uploads each texture once. An entry holds a [`Weak`] to its bitmap:
/// the allocation cannot be reused for another bitmap while it lives, and a
/// bitmap no longer in use is dropped by [`ImageCache::sweep`].
#[derive(Default)]
pub struct ImageCache {
    images: HashMap<*const Bitmap, (Weak<Bitmap>, Ref<sk::SkImage>)>,
    made: u64,
}

impl ImageCache {
    /// The image of `bitmap`, made on first use.
    fn get(&mut self, bitmap: &Rc<Bitmap>) -> Option<*mut sk::SkImage> {
        let key = Rc::as_ptr(bitmap);
        if let Some((weak, img)) = self.images.get(&key) {
            if weak.strong_count() > 0 {
                return Some(img.as_ptr());
            }
        }
        let img = image(&bitmap.pixmap)?;
        let ptr = img.as_ptr();
        self.images.insert(key, (Rc::downgrade(bitmap), img));
        self.made += 1;
        Some(ptr)
    }

    /// Drops the images of bitmaps no longer in use (their pixels are gone).
    pub fn sweep(&mut self) {
        self.images.retain(|_, (weak, _)| weak.strong_count() > 0);
    }

    /// Drops every image.
    pub fn clear(&mut self) {
        self.images.clear();
    }

    /// How many images were made, over the cache's life.
    pub fn made(&self) -> u64 {
        self.made
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
}

// ----- fonts -----------------------------------------------------------------

/// A typeface, by font and weight.
type TypefaceKey = (cosmic_text::fontdb::ID, u16);

thread_local! {
    /// Typefaces made from cosmic-text's font data: weight 0 is the font as
    /// stored, others its instance at that weight (variable fonts).
    static TYPEFACES: RefCell<HashMap<TypefaceKey, Option<Rc<Ref<sk::SkTypeface>>>>> =
        RefCell::new(HashMap::new());
    static FONT_MGR: Option<Rc<Ref<sk::SkFontMgr>>> =
        // SAFETY: returns a new reference to the platform font manager.
        Ref::from_raw(unsafe { sk::nskia_SkFontMgr_platform() }).map(Rc::new);
}

/// `SkFontArguments::VariationPosition`: a pointer and a count, as C lays
/// them out on each target (the bindings keep the class opaque).
#[repr(C)]
struct VariationPosition {
    coordinates: *const sk::SkFontArguments_VariationPosition_Coordinate,
    count: i32,
}

/// The Skia typeface of a cosmic-text font at `weight`, made once from the
/// same font data so that glyph ids match. A variable font with a weight
/// axis is set to `weight` (clamped to the axis), as cosmic-text sets it for
/// the software renderer.
fn typeface(
    fs: &mut cosmic_text::FontSystem,
    id: cosmic_text::fontdb::ID,
    weight: cosmic_text::fontdb::Weight,
) -> Option<Rc<Ref<sk::SkTypeface>>> {
    let key = (id, weight.0);
    if let Some(t) = TYPEFACES.with(|c| c.borrow().get(&key).cloned()) {
        return t;
    }
    let base = base_typeface(fs, id, weight)?;
    let axis = fs.get_font(id, weight).and_then(|f| {
        f.as_swash()
            .variations()
            .find_by_tag(u32::from_be_bytes(*b"wght"))
            .map(|v| f32::from(weight.0).clamp(v.min_value(), v.max_value()))
    });
    let made = match axis {
        Some(value) => {
            let coordinate = sk::SkFontArguments_VariationPosition_Coordinate {
                axis: u32::from_be_bytes(*b"wght"),
                value,
            };
            let position = VariationPosition {
                coordinates: &coordinate,
                count: 1,
            };
            // SAFETY: the arguments are made, used and deleted here; the
            // position and its coordinate outlive makeClone, which returns
            // an owned typeface.
            unsafe {
                let args = sk::nskia_SkFontArguments_new();
                if args.is_null() {
                    Some(base)
                } else {
                    sk::nskia_SkFontArguments_setVariationDesignPosition(
                        args,
                        (&position as *const VariationPosition).cast(),
                    );
                    let clone = Ref::from_raw(sk::nskia_SkTypeface_makeClone(base.as_ptr(), args));
                    sk::nskia_SkFontArguments_delete(args);
                    Some(clone.map(Rc::new).unwrap_or(base))
                }
            }
        }
        None => Some(base),
    };
    TYPEFACES.with(|c| c.borrow_mut().insert(key, made.clone()));
    made
}

/// The typeface of a font as stored.
fn base_typeface(
    fs: &mut cosmic_text::FontSystem,
    id: cosmic_text::fontdb::ID,
    weight: cosmic_text::fontdb::Weight,
) -> Option<Rc<Ref<sk::SkTypeface>>> {
    let key = (id, 0);
    if let Some(t) = TYPEFACES.with(|c| c.borrow().get(&key).cloned()) {
        return t;
    }
    let made = (|| {
        let mgr = FONT_MGR.with(|m| m.clone())?;
        let face = fs.db().face(id).cloned();
        let index = face.as_ref().map_or(0, |f| f.index);
        let font = fs.get_font(id, weight)?;
        let bytes = font.data();
        let from_data = |bytes: &[u8], index: u32| {
            // SAFETY: MakeWithCopy copies the bytes; makeFromData refs the
            // data and returns an owned typeface.
            unsafe {
                let data = Data(NonNull::new(sk::nskia_SkData_MakeWithCopy(
                    bytes.as_ptr().cast(),
                    bytes.len(),
                ))?);
                Ref::from_raw(sk::nskia_SkFontMgr_makeFromData(
                    mgr.as_ptr(),
                    data.0.as_ptr(),
                    index as i32,
                ))
            }
        };
        // CoreText makes no typeface from a face of a collection (.ttc)
        // other than the first, as many macOS system fonts are: give it the
        // face alone, else ask the platform for it by family and style.
        from_data(bytes, index)
            .or_else(|| {
                (index > 0)
                    .then(|| collection_face(bytes, index))
                    .flatten()
                    .and_then(|f| from_data(&f, 0))
            })
            .or_else(|| face.as_ref().and_then(|f| system_typeface(&mgr, f)))
    })()
    .map(Rc::new);
    TYPEFACES.with(|c| c.borrow_mut().insert(key, made.clone()));
    made
}

/// Face `index` of a font collection (`ttcf`) as a font of its own: its table
/// directory, with the offsets of the tables copied after it.
fn collection_face(bytes: &[u8], index: u32) -> Option<Vec<u8>> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(..4)? != b"ttcf" || index >= u32_at(8)? {
        return None;
    }
    let dir = u32_at(12 + 4 * index as usize)? as usize;
    let tables = u16_at(dir + 4)? as usize;
    let header = 12 + 16 * tables;
    let mut out = bytes.get(dir..dir + header)?.to_vec();
    for i in 0..tables {
        let record = 12 + 16 * i;
        let offset = u32_at(dir + record + 8)? as usize;
        let length = u32_at(dir + record + 12)? as usize;
        let table = bytes.get(offset..offset.checked_add(length)?)?;
        let at = u32::try_from(out.len()).ok()?;
        out[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
        out.extend_from_slice(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

/// The platform's typeface of an installed face, matched by its family and
/// style.
fn system_typeface(
    mgr: &Ref<sk::SkFontMgr>,
    face: &cosmic_text::fontdb::FaceInfo,
) -> Option<Ref<sk::SkTypeface>> {
    use cosmic_text::fontdb::Style;
    let (family, _) = face.families.first()?;
    let family = std::ffi::CString::new(family.as_str()).ok()?;
    let slant = match face.style {
        Style::Normal => 0,
        Style::Italic => 1,
        Style::Oblique => 2,
    };
    let mut style = sk::SkFontStyle { fValue: 0 };
    // SAFETY: the constructor writes the style to a live value; the match
    // reads the family and the style and returns an owned typeface.
    unsafe {
        sk::nskia_SkFontStyle_new_c45c926b(
            i32::from(face.weight.0),
            i32::from(face.stretch.to_number()),
            slant,
            &mut style,
        );
        Ref::from_raw(sk::nskia_SkFontMgr_matchFamilyStyle(
            mgr.as_ptr(),
            family.as_ptr(),
            &style,
        ))
    }
}

struct Font(NonNull<sk::SkFont>);

impl Font {
    fn new(
        typeface: &Ref<sk::SkTypeface>,
        size: f32,
        flags: cosmic_text::CacheKeyFlags,
    ) -> Option<Font> {
        // SAFETY: the constructor refs the typeface; the setters take a live
        // font.
        unsafe {
            let f = NonNull::new(sk::nskia_SkFont_new_2c362e2d(typeface.as_ptr(), size))?;
            let p = f.as_ptr();
            sk::nskia_SkFont_setEdging(p, enums::SkFont_Edging::kAntiAlias);
            sk::nskia_SkFont_setSubpixel(p, 1);
            let hinting = if flags.contains(cosmic_text::CacheKeyFlags::DISABLE_HINTING) {
                enums::SkFontHinting::kNone
            } else {
                enums::SkFontHinting::kSlight
            };
            sk::nskia_SkFont_setHinting(p, hinting);
            sk::nskia_SkFont_setBaselineSnap(p, 1);
            if flags.contains(cosmic_text::CacheKeyFlags::FAKE_ITALIC) {
                sk::nskia_SkFont_setSkewX(p, -0.25);
            }
            Some(Font(f))
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: an owned font.
        unsafe { sk::nskia_SkFont_delete(self.0.as_ptr()) }
    }
}

// ----- the canvas ---------------------------------------------------------------

/// A [`Canvas`] drawing with Skia on an `SkSurface`.
pub struct SkiaCanvas<'a> {
    surface: Ref<sk::SkSurface>,
    canvas: *mut sk::SkCanvas,
    width: u32,
    height: u32,
    /// The save count with no clip applied.
    base: i32,
    /// The clip applied now, `None` for no clip. The shape is held so its
    /// address cannot be reused by another shape while it is compared.
    applied: Option<(DeviceRect, Option<Rc<ClipShape>>)>,
    /// Flushes GPU work when the canvas is dropped.
    flush: Option<Box<dyn FnMut() + 'a>>,
    /// Images kept between frames (GPU canvases).
    images: Option<&'a mut ImageCache>,
    _pixels: PhantomData<&'a mut [u8]>,
}

/// The Skia canvas of [`with_pixmap_canvas`](crate::canvas::with_pixmap_canvas).
pub type RasterCanvas<'a> = SkiaCanvas<'a>;

impl<'a> SkiaCanvas<'a> {
    /// A canvas drawing into `pixmap` on the CPU. Gives the pixmap back
    /// when libnskia is not available or the surface cannot be made.
    pub fn raster(pixmap: &'a mut Pixmap) -> Result<SkiaCanvas<'a>, &'a mut Pixmap> {
        if !available() {
            return Err(pixmap);
        }
        let (w, h) = (pixmap.width(), pixmap.height());
        let info = sk::nskia_SkImageInfo {
            colorInfo: sk::nskia_SkColorInfo {
                colorSpace: ptr::null_mut(),
                colorType: enums::SkColorType::kRGBA_8888_SkColorType,
                alphaType: enums::SkAlphaType::kPremul_SkAlphaType,
            },
            width: w as i32,
            height: h as i32,
        };
        // SAFETY: the surface draws into the pixmap's memory, which the
        // returned canvas borrows for 'a; the surface is owned.
        let surface = match Ref::from_raw(unsafe {
            sk::nskia_SkSurfaces_WrapPixels__SkImageInfo_void_ptr_size_t_SkSurfaceProps_ptr(
                &info,
                pixmap.data_mut().as_mut_ptr().cast(),
                w as usize * 4,
                ptr::null(),
            )
        }) {
            Some(s) => s,
            None => return Err(pixmap),
        };
        // SAFETY: the canvas is owned by the surface, which draws into
        // memory borrowed for 'a.
        match unsafe { SkiaCanvas::from_surface(surface, w, h, None, None) } {
            Some(c) => Ok(c),
            None => Err(pixmap),
        }
    }

    /// A canvas over `surface`, of `width` x `height` pixels; `flush` runs
    /// when it is dropped, and `images` keeps images between frames.
    ///
    /// # Safety
    /// The surface's pixels must stay valid for `'a`.
    unsafe fn from_surface(
        surface: Ref<sk::SkSurface>,
        width: u32,
        height: u32,
        flush: Option<Box<dyn FnMut() + 'a>>,
        images: Option<&'a mut ImageCache>,
    ) -> Option<SkiaCanvas<'a>> {
        // SAFETY: a live surface owns its canvas.
        let canvas = unsafe { sk::nskia_SkSurface_getCanvas(surface.as_ptr()) };
        if canvas.is_null() {
            return None;
        }
        // SAFETY: a live canvas.
        let base = unsafe { sk::nskia_SkCanvas_getSaveCount(canvas) };
        Some(SkiaCanvas {
            surface,
            canvas,
            width,
            height,
            base,
            applied: None,
            flush,
            images,
            _pixels: PhantomData,
        })
    }

    /// Makes `clip` the canvas's clip, and `t` its matrix. `false` when
    /// nothing under the clip can show.
    fn prepare(&mut self, clip: ClipRef, t: &Transform) -> bool {
        let r = clip.rect;
        if r.2 <= r.0 || r.3 <= r.1 || r.2 <= 0 || r.3 <= 0 {
            return false;
        }
        let same = match &self.applied {
            Some((rect, shape)) => {
                *rect == r
                    && match (shape, clip.shape) {
                        (None, None) => true,
                        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                        _ => false,
                    }
            }
            None => false,
        };
        let c = self.canvas;
        if !same {
            // SAFETY: a live canvas; the paths and rectangles outlive the
            // calls.
            unsafe {
                sk::nskia_SkCanvas_restoreToCount(c, self.base);
                sk::nskia_SkCanvas_save(c);
                sk::nskia_SkCanvas_resetMatrix(c);
                let full =
                    r.0 <= 0 && r.1 <= 0 && r.2 >= self.width as i32 && r.3 >= self.height as i32;
                if !full {
                    let ir = sk::SkIRect {
                        fLeft: r.0,
                        fTop: r.1,
                        fRight: r.2,
                        fBottom: r.3,
                    };
                    sk::nskia_SkCanvas_clipIRect(c, &ir, enums::SkClipOp::kIntersect);
                }
                if let Some(shape) = clip.shape {
                    for s in shape.chain() {
                        let Some(p) = SkPath::new(&s.path, FillRule::Winding) else {
                            continue;
                        };
                        sk::nskia_SkCanvas_setMatrix__SkMatrix(c, &matrix(&s.transform));
                        sk::nskia_SkCanvas_clipPath__SkPath_SkClipOp_bool(
                            c,
                            p.ptr(),
                            enums::SkClipOp::kIntersect,
                            1,
                        );
                    }
                }
            }
            self.applied = Some((r, clip.shape.cloned()));
        }
        // SAFETY: a live canvas.
        unsafe { sk::nskia_SkCanvas_setMatrix__SkMatrix(c, &matrix(t)) };
        true
    }

    fn draw_image(
        &mut self,
        pixmap: &Pixmap,
        src: tiny_skia::Rect,
        quality: tiny_skia::FilterQuality,
        opacity: f32,
        blend: tiny_skia::BlendMode,
    ) {
        if let Some(img) = image(pixmap) {
            self.draw_sk_image(img.as_ptr(), src, quality, opacity, blend);
        }
    }

    /// Draws the `src` part of an image at the same place in local
    /// coordinates.
    fn draw_sk_image(
        &mut self,
        img: *mut sk::SkImage,
        src: tiny_skia::Rect,
        quality: tiny_skia::FilterQuality,
        opacity: f32,
        blend: tiny_skia::BlendMode,
    ) {
        let paint = Paint::new();
        let r = sk::SkRect {
            fLeft: src.left(),
            fTop: src.top(),
            fRight: src.right(),
            fBottom: src.bottom(),
        };
        // SAFETY: live canvas, image and paint.
        unsafe {
            sk::nskia_SkPaint_setAlphaf(paint.ptr(), opacity.clamp(0.0, 1.0));
            sk::nskia_SkPaint_setBlendMode(paint.ptr(), blend as i32);
            sk::nskia_SkCanvas_drawImageRect_107afc26(
                self.canvas,
                img,
                &r,
                &r,
                &sampling(quality),
                paint.ptr(),
                enums::SkCanvas_SrcRectConstraint::kFast_SrcRectConstraint,
            );
        }
    }
}

impl Drop for SkiaCanvas<'_> {
    fn drop(&mut self) {
        // SAFETY: a live canvas.
        unsafe { sk::nskia_SkCanvas_restoreToCount(self.canvas, self.base) };
        if let Some(f) = self.flush.as_mut() {
            f();
        }
        let _ = &self.surface;
    }
}

impl Canvas for SkiaCanvas<'_> {
    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn clear(&mut self, color: tiny_skia::Color) {
        self.applied = None;
        let c = color4f(color);
        // SAFETY: a live canvas, without clip once restored.
        unsafe {
            sk::nskia_SkCanvas_restoreToCount(self.canvas, self.base);
            sk::nskia_SkCanvas_clear__SkColor4f(self.canvas, &c);
        }
    }

    fn fill_path(&mut self, path: &Path, fill: &Fill, rule: FillRule, t: Transform, clip: ClipRef) {
        let Some(paint) = fill_paint(fill) else {
            return;
        };
        let Some(p) = SkPath::new(path, rule) else {
            return;
        };
        if self.prepare(clip, &t) {
            // SAFETY: live canvas, path and paint.
            unsafe { sk::nskia_SkCanvas_drawPath(self.canvas, p.ptr(), paint.ptr()) }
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
        let Some(paint) = fill_paint(fill) else {
            return;
        };
        let Some(p) = SkPath::new(path, FillRule::Winding) else {
            return;
        };
        let cap = match stroke.line_cap {
            tiny_skia::LineCap::Butt => enums::SkPaint_Cap::kButt_Cap,
            tiny_skia::LineCap::Round => enums::SkPaint_Cap::kRound_Cap,
            tiny_skia::LineCap::Square => enums::SkPaint_Cap::kSquare_Cap,
        };
        let join = match stroke.line_join {
            tiny_skia::LineJoin::Miter | tiny_skia::LineJoin::MiterClip => {
                enums::SkPaint_Join::kMiter_Join
            }
            tiny_skia::LineJoin::Round => enums::SkPaint_Join::kRound_Join,
            tiny_skia::LineJoin::Bevel => enums::SkPaint_Join::kBevel_Join,
        };
        // SAFETY: a live paint; setPathEffect takes its own reference.
        unsafe {
            let q = paint.ptr();
            sk::nskia_SkPaint_setStroke(q, 1);
            sk::nskia_SkPaint_setStrokeWidth(q, stroke.width.max(0.0));
            sk::nskia_SkPaint_setStrokeMiter(q, stroke.miter_limit.max(0.0));
            sk::nskia_SkPaint_setStrokeCap(q, cap);
            sk::nskia_SkPaint_setStrokeJoin(q, join);
            if let Some((intervals, phase)) = stroke.valid_dash() {
                if let Some(e) = Ref::from_raw(sk::nskia_SkDashPathEffect_Make(
                    intervals.as_ptr(),
                    intervals.len(),
                    phase,
                )) {
                    sk::nskia_SkPaint_setPathEffect(q, e.as_ptr());
                }
            }
        }
        if self.prepare(clip, &t) {
            // SAFETY: live canvas, path and paint.
            unsafe { sk::nskia_SkCanvas_drawPath(self.canvas, p.ptr(), paint.ptr()) }
        }
    }

    fn draw_pixmap(
        &mut self,
        pixmap: &Pixmap,
        paint: &PixmapPaint,
        t: Transform,
        clip: ClipRef,
        _device_bounds: DeviceRect,
    ) {
        let Some(src) =
            tiny_skia::Rect::from_xywh(0.0, 0.0, pixmap.width() as f32, pixmap.height() as f32)
        else {
            return;
        };
        if self.prepare(clip, &t) {
            self.draw_image(pixmap, src, paint.quality, paint.opacity, paint.blend_mode);
        }
    }

    fn draw_bitmap(
        &mut self,
        bitmap: &Rc<Bitmap>,
        paint: &PixmapPaint,
        t: Transform,
        clip: ClipRef,
        device_bounds: DeviceRect,
    ) {
        let Some(img) = self.images.as_mut().and_then(|c| c.get(bitmap)) else {
            return self.draw_pixmap(&bitmap.pixmap, paint, t, clip, device_bounds);
        };
        let (w, h) = (bitmap.pixmap.width() as f32, bitmap.pixmap.height() as f32);
        let Some(src) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) else {
            return;
        };
        if self.prepare(clip, &t) {
            self.draw_sk_image(img, src, paint.quality, paint.opacity, paint.blend_mode);
        }
    }

    fn draw_layer(&mut self, layer: &LayerDraw, clip: ClipRef) {
        let (w, h) = (layer.pixmap.width() as i32, layer.pixmap.height() as i32);
        let c = layer.content;
        let Some(src) = tiny_skia::Rect::from_ltrb(
            c.0.max(0) as f32,
            c.1.max(0) as f32,
            c.2.min(w) as f32,
            c.3.min(h) as f32,
        ) else {
            return;
        };
        if self.prepare(clip, &layer.transform) {
            self.draw_image(
                layer.pixmap,
                src,
                layer.quality,
                layer.opacity,
                tiny_skia::BlendMode::SourceOver,
            );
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
        if color.a == 0 || alpha <= 0.0 {
            return;
        }
        // Scaled and moved text is drawn in device pixels on whole-pixel
        // baselines, as the software renderer and Avalonia's Skia renderer
        // place it; rotated or skewed text is drawn under the transform.
        let upright = t.kx == 0.0 && t.ky == 0.0 && t.sx > 0.0 && (t.sx - t.sy).abs() < 1e-4;
        let (origin, scale, matrix) = if upright {
            let origin = (t.tx + at.0 * t.sx, t.ty + at.1 * t.sy);
            (origin, t.sx, Transform::identity())
        } else {
            (at, 1.0, t)
        };
        if !self.prepare(clip, &matrix) {
            return;
        }
        let canvas = self.canvas;
        text::with_fonts(|fs| {
            let paint = Paint::new();
            paint.anti_alias(true);
            // One drawGlyphs call per run of glyphs sharing a font and color.
            let mut glyphs: Vec<u16> = Vec::new();
            let mut points: Vec<sk::SkPoint> = Vec::new();
            let mut current: Option<(Font, u32)> = None;
            let mut key = None;
            let flush = |glyphs: &mut Vec<u16>,
                         points: &mut Vec<sk::SkPoint>,
                         cur: &Option<(Font, u32)>| {
                if let Some((font, argb)) = cur {
                    if !glyphs.is_empty() {
                        paint.color(*argb);
                        let origin = sk::SkPoint { fX: 0.0, fY: 0.0 };
                        // SAFETY: live canvas, font and paint; the arrays
                        // have the lengths passed.
                        unsafe {
                            sk::nskia_SkCanvas_drawGlyphs_b224d5ea(
                                canvas,
                                glyphs.as_ptr(),
                                glyphs.len(),
                                points.as_ptr(),
                                points.len(),
                                &origin,
                                font.0.as_ptr(),
                                paint.ptr(),
                            )
                        }
                    }
                }
                glyphs.clear();
                points.clear();
            };
            for line in &layout.lines {
                let mut line_y = origin.1 + line.baseline as f32 * scale;
                if upright {
                    line_y = (line_y + 0.5).floor();
                }
                for g in &line.glyphs {
                    let run = layout.run_of(g);
                    if run.is_some_and(|r| r.object.is_some()) {
                        continue;
                    }
                    let c = run.and_then(|r| r.foreground).unwrap_or(color);
                    if c.a == 0 {
                        continue;
                    }
                    let argb = argb(c, alpha);
                    let size = g.font_size * scale;
                    let k = (g.font_id, size.to_bits(), g.cache_key_flags, argb);
                    if key != Some(k) {
                        flush(&mut glyphs, &mut points, &current);
                        key = Some(k);
                        current = typeface(fs, g.font_id, g.font_weight)
                            .and_then(|t| Font::new(&t, size, g.cache_key_flags))
                            .map(|f| (f, argb));
                    }
                    if current.is_none() {
                        continue;
                    }
                    glyphs.push(g.glyph_id);
                    points.push(sk::SkPoint {
                        fX: origin.0 + (g.x + g.font_size * g.x_offset) * scale,
                        fY: line_y + (g.y - g.font_size * g.y_offset) * scale,
                    });
                }
            }
            flush(&mut glyphs, &mut points, &current);
        });
    }

    fn draw_shadow(&mut self, s: &ShadowDraw, clip: ClipRef) {
        let alpha = f32::from(s.color.a) / 255.0 * s.alpha;
        if alpha <= 0.0 {
            return;
        }
        let Some(shape) = SkPath::new(s.shape, FillRule::Winding) else {
            return;
        };
        let t = s.transform;
        let scale = (t.sx * t.sx + t.ky * t.ky).sqrt().max(0.01);
        let sigma = crate::shadow::blur_sigma(s.blur) as f32;
        // What is blurred: the shadow outline, or for an inset shadow
        // everything around it within the reach of the blur.
        let source = if s.inset {
            let margin = (3.0 * sigma + 1.0) / scale;
            let b = s.shape.bounds();
            let Some(around) = tiny_skia::Rect::from_ltrb(
                b.left() - margin,
                b.top() - margin,
                b.right() + margin,
                b.bottom() + margin,
            ) else {
                return;
            };
            let mut pb = tiny_skia::PathBuilder::new();
            pb.push_rect(around);
            let mut path = pb.finish();
            if let (Some(p), Some(hole)) = (path.take(), s.shadow) {
                let mut pb = tiny_skia::PathBuilder::new();
                for seg in p.segments().chain(hole.segments()) {
                    match seg {
                        PathSegment::MoveTo(p) => pb.move_to(p.x, p.y),
                        PathSegment::LineTo(p) => pb.line_to(p.x, p.y),
                        PathSegment::QuadTo(a, b) => pb.quad_to(a.x, a.y, b.x, b.y),
                        PathSegment::CubicTo(a, b, c) => pb.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y),
                        PathSegment::Close => pb.close(),
                    }
                }
                path = pb.finish();
            } else if path.is_none() {
                return;
            }
            match path.and_then(|p| SkPath::new(&p, FillRule::EvenOdd)) {
                Some(p) => p,
                None => return,
            }
        } else {
            match s.shadow.and_then(|p| SkPath::new(p, FillRule::Winding)) {
                Some(p) => p,
                None => return,
            }
        };
        if !self.prepare(clip, &t) {
            return;
        }
        let paint = Paint::new();
        paint.anti_alias(true);
        paint.color(argb(s.color, s.alpha));
        let c = self.canvas;
        // SAFETY: live canvas, paths and paint; the mask filter is owned and
        // the paint takes its own reference.
        unsafe {
            if sigma > 0.0 {
                if let Some(m) = Ref::from_raw(sk::nskia_SkMaskFilter_MakeBlur(
                    enums::SkBlurStyle::kNormal_SkBlurStyle,
                    sigma,
                    0,
                )) {
                    sk::nskia_SkPaint_setMaskFilter(paint.ptr(), m.as_ptr());
                }
            }
            // Outer shadows show outside the box, inset ones inside it.
            let op = if s.inset {
                enums::SkClipOp::kIntersect
            } else {
                enums::SkClipOp::kDifference
            };
            sk::nskia_SkCanvas_save(c);
            sk::nskia_SkCanvas_clipPath__SkPath_SkClipOp_bool(c, shape.ptr(), op, 1);
            sk::nskia_SkCanvas_drawPath(c, source.ptr(), paint.ptr());
            sk::nskia_SkCanvas_restore(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::fontdb::{Family, Query, Weight};

    /// The default sans-serif face at each weight, as text layout picks it,
    /// becomes a Skia typeface, from its data or (a later face of a
    /// collection on macOS) by family and style.
    #[test]
    fn the_faces_text_layout_picks_become_typefaces() {
        if !available() {
            return;
        }
        crate::text::with_fonts(|fs| {
            for weight in [Weight::LIGHT, Weight::NORMAL, Weight::BOLD] {
                let query = Query {
                    families: &[Family::SansSerif],
                    weight,
                    ..Query::default()
                };
                let Some(id) = fs.db().query(&query) else {
                    continue;
                };
                let face = fs.db().face(id).cloned().unwrap();
                let name = (&face.families[0].0, face.index, face.weight.0);
                let base = base_typeface(fs, id, weight);
                let base = base.unwrap_or_else(|| panic!("{name:?}"));
                let mut style = sk::SkFontStyle { fValue: 0 };
                // SAFETY: writes the style of a live typeface to a live value.
                unsafe { sk::nskia_SkTypeface_fontStyle(base.as_ptr(), &mut style) };
                // SAFETY: reads a live style.
                let made = unsafe { sk::nskia_SkFontStyle_weight(&style) };
                // CoreText reports weights it maps from its own scale, up to
                // a step away (Helvetica Neue Light, 300, reads as 200).
                let expected = i32::from(face.weight.0);
                assert!((made - expected).abs() <= 100, "{name:?}: weight {made}");
                let mgr = FONT_MGR.with(|m| m.clone()).unwrap();
                assert!(system_typeface(&mgr, &face).is_some(), "{name:?} by family");
            }
        });
    }
}

#[cfg(test)]
mod collection_tests {
    use super::collection_face;

    /// A collection of two one-table faces: the second, alone, is a font
    /// whose table follows its directory.
    #[test]
    fn a_face_of_a_collection_stands_alone() {
        let face = |tag: &[u8; 4], data_at: u32| {
            let mut d = 0x0001_0000u32.to_be_bytes().to_vec();
            d.extend_from_slice(&[0, 1, 0, 16, 0, 0, 0, 0]);
            d.extend_from_slice(tag);
            d.extend_from_slice(&[0; 4]);
            d.extend_from_slice(&data_at.to_be_bytes());
            d.extend_from_slice(&3u32.to_be_bytes());
            d
        };
        let mut ttc = b"ttcf".to_vec();
        ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        ttc.extend_from_slice(&2u32.to_be_bytes());
        ttc.extend_from_slice(&20u32.to_be_bytes());
        ttc.extend_from_slice(&48u32.to_be_bytes());
        ttc.extend(face(b"aaaa", 76));
        ttc.extend(face(b"bbbb", 80));
        ttc.extend_from_slice(b"AAA BBB ");
        let one = collection_face(&ttc, 1).unwrap();
        assert_eq!(&one[12..16], b"bbbb");
        assert_eq!(u32::from_be_bytes(one[20..24].try_into().unwrap()), 28);
        assert_eq!(&one[28..], b"BBB ");
        assert_eq!(collection_face(&ttc, 2), None);
        assert_eq!(collection_face(&one, 0), None);
    }
}
