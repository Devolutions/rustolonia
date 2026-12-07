//! Software rendering of a window's visual tree with tiny-skia.

use crate::controls::{items, menu, table};
use crate::geom::*;
use crate::layout::{self, display_text, text_layout, text_style};
use crate::props::{p, Prop};
use crate::text::{self, Target};
use crate::tree::{pseudo, NodeId, Ui};
use crate::types::Kind;
use crate::value::*;
use tiny_skia::{
    FillRule, GradientStop as SkStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap,
    PixmapPaint, RadialGradient, SpreadMode, Stroke, Transform as SkTransform,
};

#[derive(Clone)]
struct State {
    transform: SkTransform,
    alpha: f32,
    /// Device clip rectangle (x0, y0, x1, y1).
    clip_rect: (i32, i32, i32, i32),
    mask: Option<std::rc::Rc<Mask>>,
}

pub struct Renderer<'a> {
    ui: &'a Ui,
    pixmap: &'a mut Pixmap,
    caret_visible: bool,
    /// Masks for rectangular clips, made on first use by a shape that
    /// crosses the clip (axis-aligned clips are otherwise only culled).
    rect_masks: std::collections::HashMap<(i32, i32, i32, i32), std::rc::Rc<Mask>>,
    /// The popup root drawn by [`render_popup`]; other OS-hosted popup
    /// roots are skipped.
    popup: Option<NodeId>,
}

/// How a shape relates to the current clip.
enum Clip {
    /// Entirely outside: skip it.
    Hidden,
    /// Draw with this mask (or none).
    Draw(Option<std::rc::Rc<Mask>>),
}

/// Renders `window` into `pixmap` (physical pixels) at `scale`.
pub fn render_window(
    ui: &Ui,
    window: NodeId,
    pixmap: &mut Pixmap,
    scale: f32,
    caret_visible: bool,
) {
    let bg = ui
        .get(window, p::BACKGROUND)
        .as_brush()
        .and_then(|b| b.solid_color())
        .or_else(|| {
            crate::resources::find_resource(ui, window, "SystemControlBackgroundAltHighBrush")
                .and_then(|v| v.as_brush())
                .and_then(|b| b.solid_color())
        })
        .unwrap_or(Color::WHITE);
    // A transparent window lets its background's alpha through; any other
    // draws it over its `TransparencyBackgroundFallback`, as Avalonia does.
    if crate::window_style::is_transparent(window) {
        pixmap.fill(tiny_skia::Color::from_rgba8(bg.r, bg.g, bg.b, bg.a));
    } else {
        let fallback = ui
            .get(window, p::TRANSPARENCY_BACKGROUND_FALLBACK)
            .as_brush()
            .and_then(|b| b.solid_color())
            .unwrap_or(Color::TRANSPARENT);
        // The window surface is opaque: the background over the fallback
        // over black.
        let over = |b: u8, f: u8| {
            let f = f as u32 * fallback.a as u32 / 255;
            let a = bg.a as u32;
            ((b as u32 * a + f * (255 - a) + 127) / 255) as u8
        };
        pixmap.fill(tiny_skia::Color::from_rgba8(
            over(bg.r, fallback.r),
            over(bg.g, fallback.g),
            over(bg.b, fallback.b),
            255,
        ));
    }
    let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
    let mut r = Renderer {
        ui,
        pixmap,
        caret_visible,
        rect_masks: std::collections::HashMap::new(),
        popup: None,
    };
    let state = State {
        transform: SkTransform::from_scale(scale, scale),
        alpha: 1.0,
        clip_rect: (0, 0, w, h),
        mask: None,
    };
    let children = ui.children(window).to_vec();
    for c in children {
        r.draw_node(c, &state);
    }
}

/// Draws popup root `root` (shown in an OS window of its own) with its
/// top-left corner at the pixmap origin.
pub fn render_popup(ui: &Ui, root: NodeId, pixmap: &mut Pixmap, scale: f32, caret_visible: bool) {
    pixmap.fill(tiny_skia::Color::WHITE);
    let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
    let b = ui.node(root).bounds;
    let mut r = Renderer {
        ui,
        pixmap,
        caret_visible,
        rect_masks: std::collections::HashMap::new(),
        popup: Some(root),
    };
    let state = State {
        transform: SkTransform::from_scale(scale, scale).pre_translate(-b.x as f32, -b.y as f32),
        alpha: 1.0,
        clip_rect: (0, 0, w, h),
        mask: None,
    };
    r.draw_node(root, &state);
}

fn sk_color(c: Color, alpha: f32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(
        c.r,
        c.g,
        c.b,
        ((c.a as f32) * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

fn paint_for(brush: &Brush, bounds: Rect, alpha: f32) -> Option<Paint<'static>> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    match brush {
        Brush::Solid { color, opacity } => {
            if color.a == 0 || *opacity <= 0.0 {
                return None;
            }
            paint.set_color(sk_color(*color, alpha * *opacity as f32));
        }
        Brush::Linear {
            start,
            end,
            stops,
            opacity,
        } => {
            let a = alpha * *opacity as f32;
            let map = |pt: &Point| {
                let rel = pt.x.abs() <= 1.0 && pt.y.abs() <= 1.0;
                if rel {
                    tiny_skia::Point::from_xy(
                        (bounds.x + pt.x * bounds.width) as f32,
                        (bounds.y + pt.y * bounds.height) as f32,
                    )
                } else {
                    tiny_skia::Point::from_xy((bounds.x + pt.x) as f32, (bounds.y + pt.y) as f32)
                }
            };
            let sk_stops: Vec<SkStop> = stops
                .iter()
                .map(|s| SkStop::new(s.offset as f32, sk_color(s.color, a)))
                .collect();
            if sk_stops.len() < 2 {
                let c = stops.first().map(|s| s.color).unwrap_or(Color::TRANSPARENT);
                paint.set_color(sk_color(c, a));
            } else {
                paint.shader = LinearGradient::new(
                    map(start),
                    map(end),
                    sk_stops,
                    SpreadMode::Pad,
                    SkTransform::identity(),
                )?;
            }
        }
        Brush::Radial {
            center,
            radius_x,
            radius_y,
            stops,
            opacity,
        } => {
            let a = alpha * *opacity as f32;
            let c = tiny_skia::Point::from_xy(
                (bounds.x + center.x * bounds.width) as f32,
                (bounds.y + center.y * bounds.height) as f32,
            );
            let r = (radius_x * bounds.width).max(radius_y * bounds.height) as f32;
            let sk_stops: Vec<SkStop> = stops
                .iter()
                .map(|s| SkStop::new(s.offset as f32, sk_color(s.color, a)))
                .collect();
            if sk_stops.len() < 2 || r <= 0.0 {
                let c = stops.first().map(|s| s.color).unwrap_or(Color::TRANSPARENT);
                paint.set_color(sk_color(c, a));
            } else {
                paint.shader = RadialGradient::new(
                    c,
                    c,
                    r,
                    sk_stops,
                    SpreadMode::Pad,
                    SkTransform::identity(),
                )?;
            }
        }
    }
    Some(paint)
}

fn solid_paint(c: Color, alpha: f32) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(sk_color(c, alpha));
    paint
}

/// A rectangle with elliptical corners of radii `rx` by `ry`, as Avalonia's
/// `Rectangle.RadiusX` / `RadiusY` (square corners when either is zero).
pub fn elliptic_rounded_rect(r: Rect, rx: f64, ry: f64) -> Option<tiny_skia::Path> {
    if r.width <= 0.0 || r.height <= 0.0 {
        return None;
    }
    let rx = rx.min(r.width / 2.0) as f32;
    let ry = ry.min(r.height / 2.0) as f32;
    let (x0, y0, x1, y1) = (r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32);
    let mut pb = tiny_skia::PathBuilder::new();
    if rx <= 0.0 || ry <= 0.0 {
        pb.push_rect(tiny_skia::Rect::from_ltrb(x0, y0, x1, y1)?);
        return pb.finish();
    }
    // Cubic approximation of a quarter ellipse.
    const K: f32 = 0.552_284_8;
    let (kx, ky) = (rx * K, ry * K);
    pb.move_to(x0 + rx, y0);
    pb.line_to(x1 - rx, y0);
    pb.cubic_to(x1 - rx + kx, y0, x1, y0 + ry - ky, x1, y0 + ry);
    pb.line_to(x1, y1 - ry);
    pb.cubic_to(x1, y1 - ry + ky, x1 - rx + kx, y1, x1 - rx, y1);
    pb.line_to(x0 + rx, y1);
    pb.cubic_to(x0 + rx - kx, y1, x0, y1 - ry + ky, x0, y1 - ry);
    pb.line_to(x0, y0 + ry);
    pb.cubic_to(x0, y0 + ry - ky, x0 + rx - kx, y0, x0 + rx, y0);
    pb.close();
    pb.finish()
}

pub fn rounded_rect(r: Rect, cr: CornerRadius) -> Option<tiny_skia::Path> {
    if r.width <= 0.0 || r.height <= 0.0 {
        return None;
    }
    let max = (r.width.min(r.height) / 2.0).max(0.0);
    let tl = cr.top_left.min(max) as f32;
    let tr = cr.top_right.min(max) as f32;
    let br = cr.bottom_right.min(max) as f32;
    let bl = cr.bottom_left.min(max) as f32;
    let (x, y, w, h) = (r.x as f32, r.y as f32, r.width as f32, r.height as f32);
    if tl <= 0.0 && tr <= 0.0 && br <= 0.0 && bl <= 0.0 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(
            x, y, w, h,
        )?));
    }
    const K: f32 = 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + tl, y);
    pb.line_to(x + w - tr, y);
    if tr > 0.0 {
        pb.cubic_to(
            x + w - tr + tr * K,
            y,
            x + w,
            y + tr - tr * K,
            x + w,
            y + tr,
        );
    }
    pb.line_to(x + w, y + h - br);
    if br > 0.0 {
        pb.cubic_to(
            x + w,
            y + h - br + br * K,
            x + w - br + br * K,
            y + h,
            x + w - br,
            y + h,
        );
    }
    pb.line_to(x + bl, y + h);
    if bl > 0.0 {
        pb.cubic_to(
            x + bl - bl * K,
            y + h,
            x,
            y + h - bl + bl * K,
            x,
            y + h - bl,
        );
    }
    pb.line_to(x, y + tl);
    if tl > 0.0 {
        pb.cubic_to(x, y + tl - tl * K, x + tl - tl * K, y, x + tl, y);
    }
    pb.close();
    pb.finish()
}

/// Avalonia's `BitmapBlendingMode` as a tiny-skia blend mode.
fn blend_mode(mode: i64) -> tiny_skia::BlendMode {
    use tiny_skia::BlendMode as B;
    match mode {
        2 => B::Source,
        3 => B::Destination,
        4 => B::DestinationOver,
        5 => B::SourceIn,
        6 => B::DestinationIn,
        7 => B::SourceOut,
        8 => B::DestinationOut,
        9 => B::SourceAtop,
        10 => B::DestinationAtop,
        11 => B::Xor,
        12 => B::Plus,
        13 => B::Screen,
        14 => B::Overlay,
        15 => B::Darken,
        16 => B::Lighten,
        17 => B::ColorDodge,
        18 => B::ColorBurn,
        19 => B::HardLight,
        20 => B::SoftLight,
        21 => B::Difference,
        22 => B::Exclusion,
        23 => B::Multiply,
        24 => B::Hue,
        25 => B::Saturation,
        26 => B::Color,
        27 => B::Luminosity,
        // Unspecified and SourceOver.
        _ => B::SourceOver,
    }
}

/// Fluent's ComboBox `DropDownGlyph` data.
const COMBO_BOX_GLYPH: &str = "M1939 486L2029 576L1024 1581L19 576L109 486L1024 1401L1939 486Z";

/// A tick bar's `ReservedSpace` when its binding gives none: the bounds of
/// its slider's thumb.
fn tick_bar_reserved_space(ui: &Ui, id: NodeId) -> Rect {
    ui.node(id)
        .templated_parent
        .and_then(|s| ui.node(s).state.parts.get("PART_Track").copied())
        .and_then(|t| ui.get(t, p::THUMB).as_node())
        .filter(|t| ui.exists(*t))
        .map(|t| ui.node(t).bounds)
        .unwrap_or_default()
}

/// `BackgroundSizing` values.
const BACKGROUND_INNER: i64 = 0;
const BACKGROUND_OUTER: i64 = 1;
const BACKGROUND_CENTER: i64 = 2;

/// Corner radii of a rectangle inset by `factor` of the border thickness.
fn inset_radius(cr: CornerRadius, t: Thickness, factor: f64) -> CornerRadius {
    CornerRadius {
        top_left: (cr.top_left - t.left.max(t.top) * factor).max(0.0),
        top_right: (cr.top_right - t.right.max(t.top) * factor).max(0.0),
        bottom_right: (cr.bottom_right - t.right.max(t.bottom) * factor).max(0.0),
        bottom_left: (cr.bottom_left - t.left.max(t.bottom) * factor).max(0.0),
    }
}

/// The `BackgroundSizing` a box uses: its own, or (for the root of a
/// control template) the templated control's, as the Fluent templates bind it.
fn background_sizing(ui: &Ui, id: NodeId) -> i64 {
    if !ui.has_local(id, p::BACKGROUND_SIZING)
        && ui.get_set_value(id, p::BACKGROUND_SIZING).is_none()
    {
        if let Some(tp) = ui.node(id).templated_parent {
            if ui.node(tp).state.template_root == Some(id) {
                return ui.get_i64(tp, p::BACKGROUND_SIZING);
            }
        }
    }
    ui.get_i64(id, p::BACKGROUND_SIZING)
}

fn deflate_radius(cr: CornerRadius, t: Thickness) -> CornerRadius {
    CornerRadius {
        top_left: (cr.top_left - t.left.max(t.top) / 2.0).max(0.0),
        top_right: (cr.top_right - t.right.max(t.top) / 2.0).max(0.0),
        bottom_right: (cr.bottom_right - t.right.max(t.bottom) / 2.0).max(0.0),
        bottom_left: (cr.bottom_left - t.left.max(t.bottom) / 2.0).max(0.0),
    }
}

impl Renderer<'_> {
    /// The mask a shape covering local `bounds` needs under `state`'s clip.
    fn clip_for(&mut self, state: &State, bounds: Rect) -> Clip {
        if state.mask.is_some() {
            return Clip::Draw(state.mask.clone());
        }
        let c = state.clip_rect;
        let d = device_rect(&state.transform, bounds);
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
                SkTransform::identity(),
            );
            Some(std::rc::Rc::new(m))
        });
        match mask {
            Some(m) => {
                self.rect_masks.insert(c, m.clone());
                Clip::Draw(Some(m))
            }
            None => Clip::Hidden,
        }
    }

    fn path_bounds(path: &tiny_skia::Path, outset: f64) -> Rect {
        let b = path.bounds();
        Rect::new(
            b.x() as f64 - outset,
            b.y() as f64 - outset,
            b.width() as f64 + 2.0 * outset,
            b.height() as f64 + 2.0 * outset,
        )
    }

    fn fill_path(&mut self, path: &tiny_skia::Path, paint: &Paint, state: &State, rule: FillRule) {
        // A solid rectangle on whole device pixels covers exactly the pixels
        // inside it: fill those, cut to a rectangular clip, without computing
        // coverage or a clip mask. (Other shaders map through the transform.)
        if state.mask.is_none() && matches!(paint.shader, tiny_skia::Shader::SolidColor(_)) {
            if let Some(r) = pixel_aligned_rect(path, &state.transform) {
                let c = state.clip_rect;
                let clipped = tiny_skia::Rect::from_ltrb(
                    r.left().max(c.0 as f32),
                    r.top().max(c.1 as f32),
                    r.right().min(c.2 as f32),
                    r.bottom().min(c.3 as f32),
                );
                if let Some(r) = clipped {
                    let paint = Paint {
                        anti_alias: false,
                        ..paint.clone()
                    };
                    self.pixmap
                        .fill_rect(r, &paint, SkTransform::identity(), None);
                }
                return;
            }
        }
        if let Clip::Draw(mask) = self.clip_for(state, Self::path_bounds(path, 1.0)) {
            self.pixmap
                .fill_path(path, paint, rule, state.transform, mask.as_deref());
        }
    }

    fn stroke_path(
        &mut self,
        path: &tiny_skia::Path,
        paint: &Paint,
        stroke: &Stroke,
        state: &State,
    ) {
        let outset = stroke.width as f64 / 2.0 + stroke.miter_limit as f64;
        if let Clip::Draw(mask) = self.clip_for(state, Self::path_bounds(path, outset)) {
            self.pixmap
                .stroke_path(path, paint, stroke, state.transform, mask.as_deref());
        }
    }

    /// Background + border box in local coordinates.
    fn draw_box(
        &mut self,
        size: Size,
        bg: Option<Brush>,
        border_brush: Option<Brush>,
        bt: Thickness,
        cr: CornerRadius,
        state: &State,
    ) {
        self.draw_box_sized(size, bg, border_brush, bt, cr, BACKGROUND_OUTER, state);
    }

    /// A background and border; `sizing` is Avalonia's `BackgroundSizing`:
    /// how far under the border the background reaches.
    #[allow(clippy::too_many_arguments)]
    fn draw_box_sized(
        &mut self,
        size: Size,
        bg: Option<Brush>,
        border_brush: Option<Brush>,
        bt: Thickness,
        cr: CornerRadius,
        sizing: i64,
        state: &State,
    ) {
        self.draw_box_sized_with_shadows(size, bg, border_brush, bt, cr, sizing, &[], state);
    }

    /// [`Self::draw_box_sized`] with a `Border`'s `BoxShadow`s, drawn as
    /// Avalonia does: outer shadows, the background, inset shadows, then
    /// the border.
    #[allow(clippy::too_many_arguments)]
    fn draw_box_sized_with_shadows(
        &mut self,
        size: Size,
        bg: Option<Brush>,
        border_brush: Option<Brush>,
        bt: Thickness,
        cr: CornerRadius,
        sizing: i64,
        shadows: &[crate::shadow::BoxShadow],
        state: &State,
    ) {
        let outer = Rect::from_size(size);
        self.draw_box_shadows(size, cr, shadows, false, state);
        if let Some(bg) = bg {
            let has_border = border_brush.is_some() && !bt.is_zero();
            let (area, radius) = match sizing {
                BACKGROUND_INNER if has_border => (outer.deflate(bt), inset_radius(cr, bt, 1.0)),
                BACKGROUND_CENTER if has_border => (
                    outer.deflate(Thickness::new(
                        bt.left / 2.0,
                        bt.top / 2.0,
                        bt.right / 2.0,
                        bt.bottom / 2.0,
                    )),
                    inset_radius(cr, bt, 0.5),
                ),
                _ => (outer, cr),
            };
            if let (Some(path), Some(paint)) = (
                rounded_rect(area, radius),
                paint_for(&bg, outer, state.alpha),
            ) {
                self.fill_path(&path, &paint, state, FillRule::Winding);
            }
        }
        self.draw_box_shadows(size, cr, shadows, true, state);
        if bt.is_zero() {
            return;
        }
        let Some(bb) = border_brush else {
            return;
        };
        let Some(paint) = paint_for(&bb, outer, state.alpha) else {
            return;
        };
        if bt.is_uniform() {
            let t = bt.left;
            let inner = Rect::new(t / 2.0, t / 2.0, size.width - t, size.height - t);
            if let Some(path) = rounded_rect(inner, deflate_radius(cr, bt)) {
                let stroke = Stroke {
                    width: t as f32,
                    ..Stroke::default()
                };
                self.stroke_path(&path, &paint, &stroke, state);
            }
        } else {
            let inner = outer.deflate(bt);
            let mut pb = PathBuilder::new();
            if let Some(o) = rounded_rect(outer, cr) {
                pb.push_path(&o);
            }
            if let Some(i) = rounded_rect(inner, deflate_radius(cr, bt)) {
                pb.push_path(&i);
            }
            if let Some(path) = pb.finish() {
                self.fill_path(&path, &paint, state, FillRule::EvenOdd);
            }
        }
    }

    /// Draws the outer (or inset) `BoxShadow`s of a box: each its shape
    /// grown (or shrunk) by the spread and moved by the offset, blurred, in
    /// its color, and kept outside (or inside) the box.
    fn draw_box_shadows(
        &mut self,
        size: Size,
        cr: CornerRadius,
        shadows: &[crate::shadow::BoxShadow],
        inset: bool,
        state: &State,
    ) {
        use crate::shadow::{blur_alpha, blur_sigma};
        let Some(shape) = rounded_rect(Rect::from_size(size), cr) else {
            return;
        };
        let t = state.transform;
        let scale = f64::from((t.sx * t.sx + t.ky * t.ky).sqrt());
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        for s in shadows.iter().filter(|s| s.inset == inset) {
            if s.color.a == 0 {
                continue;
            }
            let grow = if inset { -s.spread } else { s.spread };
            let rect = Rect::new(
                s.offset_x - grow,
                s.offset_y - grow,
                (size.width + 2.0 * grow).max(0.0),
                (size.height + 2.0 * grow).max(0.0),
            );
            let corner = |r: f64| (r + grow).max(0.0);
            let radius = CornerRadius {
                top_left: corner(cr.top_left),
                top_right: corner(cr.top_right),
                bottom_right: corner(cr.bottom_right),
                bottom_left: corner(cr.bottom_left),
            };
            let path = rounded_rect(rect, radius);
            let sigma = blur_sigma(s.blur * scale);
            let margin = (3.0 * sigma).ceil() as i32 + 1;
            // The device area the shadow can reach.
            let reach = if inset { Some(&shape) } else { path.as_ref() };
            let Some(b) = reach
                .and_then(|p| p.clone().transform(t))
                .map(|p| p.bounds())
            else {
                continue;
            };
            let c = state.clip_rect;
            let x0 = (b.left().floor() as i32 - margin).max(c.0).max(0);
            let y0 = (b.top().floor() as i32 - margin).max(c.1).max(0);
            let x1 = (b.right().ceil() as i32 + margin).min(c.2).min(pw);
            let y1 = (b.bottom().ceil() as i32 + margin).min(c.3).min(ph);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let (rw, rh) = ((x1 - x0) as u32, (y1 - y0) as u32);
            let Some(mut coverage) = Mask::new(rw, rh) else {
                continue;
            };
            let local = t.post_translate(-x0 as f32, -y0 as f32);
            if let Some(p) = &path {
                coverage.fill_path(p, FillRule::Winding, true, local);
            }
            if inset {
                // The shadow is everything outside the shrunk shape.
                coverage.invert();
            }
            blur_alpha(coverage.data_mut(), rw as usize, rh as usize, sigma);
            let Some(mut layer) = Pixmap::new(rw, rh) else {
                continue;
            };
            let alpha = f32::from(s.color.a) / 255.0 * state.alpha;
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
            // Outer shadows show outside the box, inset ones inside it,
            // within the current clip.
            let Some(mut keep) = Mask::new(pw as u32, ph as u32) else {
                continue;
            };
            keep.fill_path(&shape, FillRule::Winding, true, t);
            if !inset {
                keep.invert();
            }
            let local_reach =
                Self::path_bounds(reach.unwrap_or(&shape), f64::from(margin) / scale.max(0.01));
            match self.clip_for(state, local_reach) {
                Clip::Hidden => continue,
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
                SkTransform::identity(),
                Some(&keep),
            );
        }
    }

    fn fill_rect(&mut self, r: Rect, color: Color, state: &State) {
        if let Some(path) = rounded_rect(r, CornerRadius::default()) {
            self.fill_path(
                &path,
                &solid_paint(color, state.alpha),
                state,
                FillRule::Winding,
            );
        }
    }

    fn fill_round(&mut self, r: Rect, radius: f64, color: Color, state: &State) {
        if let Some(path) = rounded_rect(r, CornerRadius::uniform(radius)) {
            self.fill_path(
                &path,
                &solid_paint(color, state.alpha),
                state,
                FillRule::Winding,
            );
        }
    }

    fn stroke_polyline(&mut self, pts: &[(f64, f64)], width: f64, color: Color, state: &State) {
        let mut pb = PathBuilder::new();
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x as f32, *y as f32);
            } else {
                pb.line_to(*x as f32, *y as f32);
            }
        }
        if let Some(path) = pb.finish() {
            let stroke = Stroke {
                width: width as f32,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            self.stroke_path(&path, &solid_paint(color, state.alpha), &stroke, state);
        }
    }

    /// Draws a text layout at local position `at`.
    fn draw_text(&mut self, layout: &text::TextLayout, at: Point, color: Color, state: &State) {
        let t = state.transform;
        let origin = (t.tx + at.x as f32 * t.sx, t.ty + at.y as f32 * t.sy);
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let mut target = Target {
            data: self.pixmap.data_mut(),
            width: w,
            height: h,
            clip: state.clip_rect,
        };
        text::draw(&mut target, layout, origin, t.sx, color, state.alpha);
    }

    /// The colour of a brush property, else of the theme resource `key`.
    fn brush_color(&self, id: NodeId, prop: Prop, key: &str) -> Color {
        self.ui
            .get_brush(id, prop)
            .map(|b| b.approx_color())
            .unwrap_or_else(|| theme_color(self.ui, id, key, Color::BLACK))
    }

    fn foreground(&self, id: NodeId) -> Color {
        self.ui
            .get(id, p::FOREGROUND)
            .as_brush()
            .map(|b| b.approx_color())
            .unwrap_or_else(|| {
                theme_color(
                    self.ui,
                    id,
                    "SystemControlForegroundBaseHighBrush",
                    Color::BLACK,
                )
            })
    }

    fn draw_node(&mut self, id: NodeId, parent: &State) {
        let ui = self.ui;
        let Some(node) = ui.try_node(id) else {
            return;
        };
        if node.state.os_popup && self.popup != Some(id) {
            return;
        }
        if !ui.get_bool(id, p::IS_VISIBLE) {
            return;
        }
        let bounds = node.bounds;
        if bounds.width <= 0.0 && bounds.height <= 0.0 && node.children.is_empty() {
            return;
        }
        let opacity = ui.get_f64(id, p::OPACITY);
        let opacity = if opacity.is_finite() {
            opacity as f32
        } else {
            1.0
        };
        if opacity <= 0.0 {
            return;
        }
        let mut state = parent.clone();
        state.alpha *= opacity;
        state.transform = state
            .transform
            .pre_translate(bounds.x as f32, bounds.y as f32);
        // `RenderTransform` about its origin, after any `FlowDirection`
        // mirror.
        if let Some(m) = layout::render_transform(ui, id) {
            let skm = SkTransform::from_row(
                m.m11 as f32,
                m.m12 as f32,
                m.m21 as f32,
                m.m22 as f32,
                m.dx as f32,
                m.dy as f32,
            );
            state.transform = state.transform.pre_concat(skm);
        }
        // Cull subtrees entirely outside the clip.
        let dev = device_rect(&state.transform, Rect::from_size(bounds.size()));
        let culled = dev.0 >= state.clip_rect.2
            || dev.1 >= state.clip_rect.3
            || dev.2 <= state.clip_rect.0
            || dev.3 <= state.clip_rect.1;
        let kind = node.kind;
        if culled && kind != Kind::OverlayLayer && !matches!(kind, Kind::Canvas) {
            return;
        }
        // The focus visual is an adorner: the control's own clip does not
        // cut it.
        let unclipped = state.clone();
        let clip =
            ui.get_bool(id, p::CLIP_TO_BOUNDS) || matches!(kind, Kind::ScrollContentPresenter);
        if clip {
            let cr = if kind == Kind::Border
                || kind == Kind::ContentPresenter
                || kind == Kind::TableView
            {
                ui.get_corner_radius(id, p::CORNER_RADIUS)
            } else {
                CornerRadius::default()
            };
            self.push_clip(&mut state, Rect::from_size(bounds.size()), cr);
        }
        let size = bounds.size();
        self.draw_self(id, kind, size, &state);
        // Children in z-order.
        let mut children: Vec<NodeId> = node.children.clone();
        if children
            .iter()
            .any(|c| ui.get(*c, p::ZINDEX).as_i64().unwrap_or(0) != 0)
        {
            children.sort_by_key(|c| ui.get(*c, p::ZINDEX).as_i64().unwrap_or(0));
        }
        if kind == Kind::LayoutTransform {
            // Children are laid out untransformed; draw them transformed,
            // their transformed bounds at the control's origin.
            let m = layout::layout_transform(ui, id);
            if !m.is_identity() {
                let child = children
                    .first()
                    .map(|c| ui.node(*c).bounds)
                    .unwrap_or_default();
                let bb = m.transform_rect(&Rect::from_size(child.size()));
                let mut st = state.clone();
                st.transform = st
                    .transform
                    .pre_translate(-bb.x as f32, -bb.y as f32)
                    .pre_concat(m.to_skia());
                for c in children {
                    self.draw_node(c, &st);
                }
                self.draw_over(id, kind, size, &state);
                self.draw_focus(id, kind, size, &unclipped);
                return;
            }
        }
        if kind == Kind::Viewbox {
            let s = ui.node(id).state.offset;
            let vp = ui.node(id).state.viewport;
            let mut st = state.clone();
            st.transform = st
                .transform
                .pre_translate(
                    ((size.width - vp.width) / 2.0) as f32,
                    ((size.height - vp.height) / 2.0) as f32,
                )
                .pre_scale(s.x as f32, s.y as f32);
            for c in children {
                self.draw_node(c, &st);
            }
        } else {
            // `UseLightDismissOverlayMode`: an open overlay pane dims the
            // content under it.
            let dim_before = (kind == Kind::SplitView
                && ui.get_bool(id, p::IS_PANE_OPEN)
                && ui.get_bool(id, p::USE_LIGHT_DISMISS_OVERLAY_MODE)
                && crate::controls::split_view_is_overlay(ui, id))
            .then(|| ui.node(id).state.header_child)
            .flatten();
            for c in children {
                if Some(c) == dim_before {
                    let dim = theme_color(
                        ui,
                        id,
                        "SplitViewLightDismissOverlayBackground",
                        Color::argb(0x99, 0xFF, 0xFF, 0xFF),
                    );
                    self.fill_rect(Rect::from_size(size), dim, &state);
                }
                self.draw_node(c, &state);
            }
        }
        self.draw_over(id, kind, size, &state);
        self.draw_focus(id, kind, size, &unclipped);
    }

    fn push_clip(&mut self, state: &mut State, r: Rect, cr: CornerRadius) {
        let dev = device_rect(&state.transform, r);
        let c = state.clip_rect;
        state.clip_rect = (
            dev.0.max(c.0),
            dev.1.max(c.1),
            dev.2.min(c.2),
            dev.3.min(c.3),
        );
        let axis_aligned = state.transform.kx == 0.0 && state.transform.ky == 0.0;
        if !axis_aligned || !cr.is_zero() || state.mask.is_some() {
            let Some(mut mask) = (match &state.mask {
                Some(m) => Some((**m).clone()),
                None => {
                    let mut m = Mask::new(self.pixmap.width(), self.pixmap.height());
                    if let Some(m2) = m.as_mut() {
                        let full = PathBuilder::from_rect(
                            tiny_skia::Rect::from_xywh(
                                0.0,
                                0.0,
                                self.pixmap.width() as f32,
                                self.pixmap.height() as f32,
                            )
                            .unwrap(),
                        );
                        m2.fill_path(&full, FillRule::Winding, false, SkTransform::identity());
                    }
                    m
                }
            }) else {
                return;
            };
            if let Some(path) = rounded_rect(r, cr) {
                mask.intersect_path(&path, FillRule::Winding, true, state.transform);
            }
            state.mask = Some(std::rc::Rc::new(mask));
        }
    }

    fn draw_self(&mut self, id: NodeId, kind: Kind, size: Size, state: &State) {
        let ui = self.ui;
        let has_template = ui.node(id).state.template_root.is_some();
        let box_props = || {
            (
                ui.get_brush(id, p::BACKGROUND),
                ui.get_brush(id, p::BORDER_BRUSH),
                layout::drawn_border(ui, id),
                ui.get_corner_radius(id, p::CORNER_RADIUS),
            )
        };
        if has_template {
            return;
        }
        match kind {
            Kind::Border
            | Kind::ContentPresenter
            | Kind::ContentControl
            | Kind::UserControl
            | Kind::Label
            | Kind::ListBoxItem
            | Kind::ComboBoxItem
            | Kind::TableViewCell
            | Kind::TableViewRow
            | Kind::TableViewHeader
            | Kind::TableView
            | Kind::ListBox
            | Kind::ItemsControl
            | Kind::TreeView
            | Kind::TabItem
            | Kind::TabControl
            | Kind::Expander
            | Kind::HeaderedContentControl
            | Kind::ScrollViewer
            | Kind::Button
            | Kind::ToggleButton
            | Kind::RepeatButton
            | Kind::Thumb
            | Kind::GridSplitter
            | Kind::Menu
            | Kind::NativeMenuBar
            | Kind::ToolTip
            | Kind::Spinner
            | Kind::SplitView => {
                let (bg, bb, bt, cr) = box_props();
                let sizing = background_sizing(ui, id);
                let shadows = if kind == Kind::Border {
                    match ui.get(id, p::BOX_SHADOW) {
                        Value::Str(s) => crate::shadow::parse(&s).unwrap_or_default(),
                        _ => Vec::new(),
                    }
                } else {
                    Vec::new()
                };
                self.draw_box_sized_with_shadows(size, bg, bb, bt, cr, sizing, &shadows, state);
                let preview = ui.node(id).state.offset;
                if kind == Kind::GridSplitter && preview != Point::default() {
                    let r = Rect::new(
                        preview.x,
                        preview.y,
                        size.width.max(4.0),
                        size.height.max(4.0),
                    );
                    self.fill_rect(r, Color::argb(0x60, 0, 0, 0), state);
                }
            }
            Kind::Panel
            | Kind::StackPanel
            | Kind::DockPanel
            | Kind::Grid
            | Kind::WrapPanel
            | Kind::Canvas
            | Kind::UniformGrid
            | Kind::RelativePanel
            | Kind::FlexPanel
            | Kind::TextBlock => {
                if let Some(bg) = ui.get_brush(id, p::BACKGROUND) {
                    self.draw_box(
                        size,
                        Some(bg),
                        None,
                        Thickness::default(),
                        CornerRadius::default(),
                        state,
                    );
                }
            }
            Kind::Window => {}
            _ => {}
        }
        if kind == Kind::Grid && ui.get_bool(id, p::SHOW_GRID_LINES) {
            self.draw_grid_lines(id, size, state);
        }
        match kind {
            Kind::TextBlock => self.draw_text_block(id, size, state),
            Kind::TextBox => self.draw_text_box(id, size, state),
            Kind::Image => self.draw_image(id, size, state),
            Kind::PixelSurface => self.draw_pixel_surface(id, size, state),
            Kind::Rectangle
            | Kind::Ellipse
            | Kind::Path
            | Kind::Line
            | Kind::Polygon
            | Kind::Polyline
            | Kind::Arc
            | Kind::Sector
            | Kind::PathIcon => self.draw_shape(id, kind, size, state),
            Kind::ProgressBar => self.draw_progress(id, size, state),
            Kind::Slider => self.draw_slider(id, size, state),
            Kind::ToggleSwitch => self.draw_toggle_switch(id, size, state),
            Kind::TickBar => self.draw_tick_bar(id, size, state),
            Kind::TextPresenter => {
                // Its text box's text, in its own bounds; it reads left to
                // right in its (mirrored) place.
                let owner = layout::text_presenter_owner(ui, id);
                let inner = Rect::from_size(size);
                let state = &unmirrored(ui, id, state, 0.0, size.width);
                self.draw_text_box_text(owner, inner, false, state);
            }
            Kind::ComboBox => {
                let (bg, bb, bt, cr) = box_props();
                self.draw_box_sized(size, bg, bb, bt, cr, background_sizing(ui, id), state);
                // Fluent's DropDownGlyph: its chevron fitted (Uniform) into a
                // 12 x 12 icon, 10 from the right edge, vertically centred.
                let key = if ui.get_bool(id, p::IS_ENABLED) {
                    "ComboBoxDropDownGlyphForeground"
                } else {
                    "ComboBoxDropDownGlyphForegroundDisabled"
                };
                let fg = theme_color(ui, id, key, self.foreground(id));
                if let Some(g) = crate::geometry::Geometry::parse(COMBO_BOX_GLYPH) {
                    let b = g.bounds();
                    let s = 12.0 / b.width.max(b.height);
                    let (ox, oy) = (
                        size.width - 22.0 + (12.0 - b.width * s) / 2.0,
                        (size.height - b.height * s) / 2.0,
                    );
                    if let Some(path) =
                        g.to_skia(|pt| Point::new(ox + (pt.x - b.x) * s, oy + (pt.y - b.y) * s))
                    {
                        self.fill_path(
                            &path,
                            &solid_paint(fg, state.alpha),
                            state,
                            FillRule::Winding,
                        );
                    }
                }
            }
            Kind::Separator => {
                let c = ui
                    .get_brush(id, p::BACKGROUND)
                    .map(|b| b.approx_color())
                    .unwrap_or_else(|| {
                        theme_color(
                            ui,
                            id,
                            "SystemControlForegroundBaseLowBrush",
                            Color::rgba(0, 0, 0, 0x33),
                        )
                    });
                self.fill_rect(Rect::from_size(size), c, state);
            }
            Kind::Expander => {
                let fg = self.foreground(id);
                let hr = layout::expander_header_rect(ui, id, size);
                let cy = hr.y + 16.0;
                let cx = hr.x + 16.0;
                // The chevron points where the content goes, and back when
                // it is out (Down keeps the core's right/down chevrons).
                let expanded = ui.get_bool(id, p::IS_EXPANDED);
                let down = [(cx - 4.5, cy - 2.0), (cx, cy + 2.5), (cx + 4.5, cy - 2.0)];
                let up = [(cx - 4.5, cy + 2.0), (cx, cy - 2.5), (cx + 4.5, cy + 2.0)];
                let right = [(cx - 2.0, cy - 4.5), (cx + 2.5, cy), (cx - 2.0, cy + 4.5)];
                let left = [(cx + 2.0, cy - 4.5), (cx - 2.5, cy), (cx + 2.0, cy + 4.5)];
                let points = match (ui.get_i64(id, p::EXPAND_DIRECTION), expanded) {
                    (1, false) => up,
                    (1, true) => down,
                    (2, false) => left,
                    (2, true) => right,
                    (3, false) => right,
                    (3, true) => left,
                    (_, true) => down,
                    (_, false) => right,
                };
                self.stroke_polyline(&points, 1.3, fg, state);
            }
            Kind::TreeViewItem => self.draw_tree_item(id, size, state),
            Kind::MenuItem => self.draw_menu_item(id, size, state),
            Kind::NumericUpDown => {
                let (bg, bb, bt, cr) = box_props();
                self.draw_box_sized(size, bg, bb, bt, cr, background_sizing(ui, id), state);
                let style = text_style(ui, id);
                let l = text::layout(
                    &layout::numeric_text(ui, id),
                    &style,
                    f64::INFINITY,
                    false,
                    text::Trimming::None,
                    0,
                );
                let pad = ui.get_thickness(id, p::PADDING).add(bt);
                let fg = self.foreground(id);
                let spinner = ui.get_bool(id, p::SHOW_BUTTON_SPINNER);
                // `ButtonSpinnerLocation`: Left (0) or Right (1).
                let left = spinner && ui.get_i64(id, p::BUTTON_SPINNER_LOCATION) == 0;
                let (inner_left, _) = layout::inner_content_widths(ui, id);
                let tx = pad.left + inner_left + if left { 32.0 } else { 0.0 };
                self.draw_text(
                    &l,
                    Point::new(tx, (size.height - l.size.height) / 2.0),
                    fg,
                    &unmirrored(ui, id, state, tx, l.size.width),
                );
                if !spinner {
                    return;
                }
                let cx = if left { 16.0 } else { size.width - 16.0 };
                self.stroke_polyline(
                    &[
                        (cx - 4.0, size.height / 2.0 - 3.0),
                        (cx, size.height / 2.0 - 7.0),
                        (cx + 4.0, size.height / 2.0 - 3.0),
                    ],
                    1.2,
                    fg,
                    state,
                );
                self.stroke_polyline(
                    &[
                        (cx - 4.0, size.height / 2.0 + 3.0),
                        (cx, size.height / 2.0 + 7.0),
                        (cx + 4.0, size.height / 2.0 + 3.0),
                    ],
                    1.2,
                    fg,
                    state,
                );
            }
            _ => {}
        }
    }

    /// Decorations drawn above children (scroll bars, focus).
    fn draw_over(&mut self, id: NodeId, kind: Kind, size: Size, state: &State) {
        if kind == Kind::ScrollViewer {
            self.draw_scrollbars(id, size, state);
        }
    }

    /// The keyboard focus visual, just outside the control.
    fn draw_focus(&mut self, id: NodeId, kind: Kind, size: Size, state: &State) {
        let ui = self.ui;
        if ui.has_pseudo(id, pseudo::FOCUS_VISIBLE) && kind != Kind::TextBox {
            let c = theme_color(
                ui,
                id,
                "SystemControlFocusVisualPrimaryBrush",
                Color::rgba(0, 0, 0, 0xCC),
            );
            let cr = ui.get_corner_radius(id, p::CORNER_RADIUS);
            if let Some(path) = rounded_rect(
                Rect::new(-1.0, -1.0, size.width + 2.0, size.height + 2.0),
                cr,
            ) {
                let stroke = Stroke {
                    width: 2.0,
                    ..Stroke::default()
                };
                self.stroke_path(&path, &solid_paint(c, state.alpha), &stroke, state);
            }
        }
    }

    fn draw_text_block(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let pad = ui.get_thickness(id, p::PADDING);
        let inner = Rect::from_size(size).deflate(pad);
        let layout = text_layout(ui, id, inner.width);
        let fg = self.foreground(id);
        let align = layout::text_alignment(ui, id, &layout.text);
        // SelectableTextBlock selection.
        let s = &ui.node(id).state;
        let mut selected_rects = Vec::new();
        if let Some(anchor) = s.selection_anchor.filter(|a| *a != s.caret) {
            let (a, b) = (anchor.min(s.caret), anchor.max(s.caret));
            let (ba, bb) = (
                text::byte_of_char(&layout.text, a),
                text::byte_of_char(&layout.text, b),
            );
            let x0 = match align {
                1 if layout.lines.len() <= 1 => inner.x + (inner.width - layout.size.width) / 2.0,
                2 if layout.lines.len() <= 1 => inner.x + inner.width - layout.size.width,
                _ => inner.x,
            };
            let sel = ui
                .get_brush(id, p::SELECTION_BRUSH)
                .map(|b| b.approx_color())
                .unwrap_or_else(|| {
                    theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4))
                        .with_alpha_factor(0.4)
                });
            for r in layout.range_rects(ba, bb) {
                let r = r.translate(x0, inner.y);
                self.fill_rect(r, sel, state);
                selected_rects.push(r);
            }
        }
        // Where line `li` starts, as the text below is drawn.
        let line_x = |li: usize| {
            let w = if layout.lines.len() <= 1 {
                layout.size.width
            } else {
                layout.lines[li].width
            };
            match align {
                1 => inner.x + (inner.width - w) / 2.0,
                2 => inner.x + inner.width - w,
                _ => inner.x,
            }
        };
        let spans = layout.run_spans();
        // Run backgrounds go under the text.
        for &(li, run, x, w) in &spans {
            if let Some(bg) = layout.runs[run].background {
                let line = &layout.lines[li];
                let r = Rect::new(line_x(li) + x, inner.y + line.top, w, line.height);
                self.fill_rect(r, bg, state);
            }
        }
        if layout.lines.len() <= 1 {
            let x = match align {
                1 => inner.x + (inner.width - layout.size.width) / 2.0,
                2 => inner.x + inner.width - layout.size.width,
                _ => inner.x,
            };
            self.draw_text(&layout, Point::new(x, inner.y), fg, state);
            // The access key, underlined while Alt is held.
            let key = (crate::controls::menu::is_access_text(ui, id)
                && ui.get_bool(id, p::SHOW_ACCESS_KEY))
            .then(|| crate::controls::menu::access_key_at(&ui.get_string(id, p::TEXT)))
            .flatten();
            if let Some((i, _)) = key {
                let (a, b) = (
                    text::byte_of_char(&layout.text, i),
                    text::byte_of_char(&layout.text, i + 1),
                );
                for r in layout.range_rects(a, b) {
                    let r = r.translate(x, inner.y);
                    let under = Rect::new(r.x, r.y + r.height - 2.0, r.width, 1.0);
                    self.fill_rect(under, fg, state);
                }
            }
        } else {
            // Per-line alignment.
            for line in &layout.lines {
                let x = match align {
                    1 => inner.x + (inner.width - line.width) / 2.0,
                    2 => inner.x + inner.width - line.width,
                    _ => inner.x,
                };
                let single = text::TextLayout {
                    text: layout.text.clone(),
                    shown: layout.shown.clone(),
                    size: Size::new(line.width, line.height),
                    lines: vec![text::Line {
                        top: line.top,
                        baseline: line.baseline,
                        height: line.height,
                        width: line.width,
                        glyphs: line.glyphs.clone(),
                        start: line.start,
                        end: line.end,
                    }],
                    line_height: layout.line_height,
                    runs: layout.runs.clone(),
                };
                self.draw_text(&single, Point::new(x, inner.y), fg, state);
            }
        }
        // Decorations: a rich text's runs carry their own (inherited from
        // the block), plain text the block's.
        let mut decorated: Vec<(usize, f64, f64, u8, f64, Color)> = Vec::new();
        if layout.runs.is_empty() {
            let bits = crate::controls::inlines::decoration_bits(&ui.get(id, p::TEXT_DECORATIONS));
            if bits != 0 {
                let size = layout::text_style(ui, id).size;
                for (li, line) in layout.lines.iter().enumerate() {
                    decorated.push((li, 0.0, line.width, bits, size, fg));
                }
            }
        } else {
            for &(li, run, x, w) in &spans {
                let r = &layout.runs[run];
                if r.decorations != 0 && r.object.is_none() {
                    let size = r.style.size;
                    decorated.push((li, x, w, r.decorations, size, r.foreground.unwrap_or(fg)));
                }
            }
        }
        for (li, x, w, bits, size, color) in decorated {
            let line = &layout.lines[li];
            let base = inner.y + line.baseline;
            let thickness = (size / 14.0).max(1.0).round();
            let x = line_x(li) + x;
            for (bit, y) in [
                (text::DECORATION_UNDERLINE, base + (size * 0.12).max(1.0)),
                (text::DECORATION_STRIKETHROUGH, base - size * 0.3),
                (text::DECORATION_OVERLINE, base - size * 0.8),
                (text::DECORATION_BASELINE, base),
            ] {
                if bits & bit != 0 {
                    self.fill_rect(Rect::new(x, y.round(), w, thickness), color, state);
                }
            }
        }
        // Selected text in `SelectionForegroundBrush`, clipped to the selection.
        if let Some(sel_fg) = ui.get_brush(id, p::SELECTION_FOREGROUND_BRUSH) {
            let x = match align {
                1 if layout.lines.len() <= 1 => inner.x + (inner.width - layout.size.width) / 2.0,
                2 if layout.lines.len() <= 1 => inner.x + inner.width - layout.size.width,
                _ => inner.x,
            };
            for r in &selected_rects {
                let mut clipped = state.clone();
                self.push_clip(&mut clipped, *r, CornerRadius::default());
                self.draw_text(
                    &layout,
                    Point::new(x, inner.y),
                    sel_fg.approx_color(),
                    &clipped,
                );
            }
        }
    }

    fn draw_text_box(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let (bg, bb, bt, cr) = (
            ui.get_brush(id, p::BACKGROUND),
            ui.get_brush(id, p::BORDER_BRUSH),
            layout::drawn_border(ui, id),
            ui.get_corner_radius(id, p::CORNER_RADIUS),
        );
        self.draw_box_sized(size, bg, bb, bt, cr, background_sizing(ui, id), state);
        let focused = ui.has_pseudo(id, pseudo::FOCUS);
        if focused && !bt.is_zero() {
            // Fluent focus underline.
            let accent = theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4));
            self.fill_rect(
                Rect::new(
                    cr.bottom_left.min(4.0),
                    size.height - 2.0,
                    size.width - 2.0 * cr.bottom_left.min(4.0),
                    2.0,
                ),
                accent,
                state,
            );
        }
        let inset = layout::padding_of(ui, id).add(bt);
        let inner = layout::text_box_text_area(ui, id, size);
        // The text presenter bypasses the `FlowDirection` mirror: its text
        // reads left to right in its (mirrored) place.
        let state = &unmirrored(ui, id, state, inner.x, inner.width);
        if layout::floating_placeholder_height(ui, id, inner.width) > 0.0 {
            // The floating placeholder, above the text.
            if let Value::Str(w) = ui.get(id, p::WATERMARK) {
                let l = text::layout(
                    &w,
                    &text_style(ui, id),
                    inner.width,
                    false,
                    text::Trimming::Character,
                    0,
                );
                let c = ui
                    .get_brush(id, p::PLACEHOLDER_FOREGROUND)
                    .map(|b| b.approx_color())
                    .unwrap_or_else(|| self.foreground(id));
                self.draw_text(&l, Point::new(inner.x, inset.top), c, state);
            }
        }
        self.draw_text_box_text(id, inner, true, state);
    }

    /// A text box's text in `inner`, with its selection, IME composition
    /// and caret (and its placeholder when `watermark` and it is empty):
    /// drawn by the text box itself, or by its template's `TextPresenter`.
    fn draw_text_box_text(&mut self, id: NodeId, inner: Rect, watermark: bool, state: &State) {
        let ui = self.ui;
        let focused = ui.has_pseudo(id, pseudo::FOCUS);
        let mut st = state.clone();
        self.push_clip(&mut st, inner, CornerRadius::default());
        let text = display_text(ui, id);
        let layout = text_layout(ui, id, inner.width);
        let scroll_x = ui.node(id).state.scroll_x;
        let multiline = layout.lines.len() > 1 || ui.get_bool(id, p::ACCEPTS_RETURN);
        let y0 = if multiline {
            inner.y
        } else {
            layout::text_box_line_top(ui, id, inner, layout.line_height)
        };
        let origin = Point::new(inner.x - scroll_x, y0);
        if watermark && text.is_empty() {
            if let Value::Str(w) = ui.get(id, p::WATERMARK) {
                let l = text::layout(
                    &w,
                    &text_style(ui, id),
                    inner.width,
                    false,
                    text::Trimming::Character,
                    0,
                );
                let c = theme_color(
                    ui,
                    id,
                    "SystemControlPageTextBaseMediumBrush",
                    Color::rgba(0, 0, 0, 0x99),
                );
                let c = match ui.get_brush(id, p::PLACEHOLDER_FOREGROUND) {
                    // Fluent's TextControlPlaceholderOpacity.
                    Some(b) => b.approx_color().with_alpha_factor(0.6),
                    None => {
                        let fg = self.foreground(id);
                        Color::rgba(fg.r, fg.g, fg.b, (c.a as f64 * 0.6).max(90.0) as u8)
                    }
                };
                self.draw_text(&l, origin, c, &st);
            }
        }
        // Selection: while focused, or kept after focus moves on
        // (`IsInactiveSelectionHighlightEnabled`).
        let s = &ui.node(id).state;
        let show_selection = focused || ui.get_bool(id, p::IS_INACTIVE_SELECTION_HIGHLIGHT_ENABLED);
        let mut selected_rects = Vec::new();
        if let Some(anchor) = s.selection_anchor {
            let (a, b) = (anchor.min(s.caret), anchor.max(s.caret));
            if a != b && show_selection {
                let (ba, bb2) = (text::byte_of_char(&text, a), text::byte_of_char(&text, b));
                let sel = ui
                    .get_brush(id, p::SELECTION_BRUSH)
                    .map(|b| b.approx_color())
                    .unwrap_or_else(|| {
                        theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4))
                            .with_alpha_factor(0.4)
                    });
                for r in layout.range_rects(ba, bb2) {
                    let r = r.translate(origin.x, origin.y);
                    self.fill_rect(r, sel, &st);
                    selected_rects.push(r);
                }
            }
        }
        let fg = self.foreground(id);
        self.draw_text(&layout, origin, fg, &st);
        // Selected text in `SelectionForegroundBrush`: drawn again, clipped
        // to the selection.
        if let Some(sel_fg) = ui.get_brush(id, p::SELECTION_FOREGROUND_BRUSH) {
            for r in &selected_rects {
                let mut clipped = st.clone();
                self.push_clip(&mut clipped, *r, CornerRadius::default());
                self.draw_text(&layout, origin, sel_fg.approx_color(), &clipped);
            }
        }
        // IME composition: underlined at the caret.
        let mut caret_extra = 0;
        if let Some((pre, cursor)) = &ui.node(id).state.preedit {
            let start = text::byte_of_char(&text, ui.node(id).state.caret).min(text.len());
            for r in layout.range_rects(start, start + pre.len()) {
                let r = r.translate(origin.x, origin.y);
                self.fill_rect(Rect::new(r.x, r.bottom() - 1.0, r.width, 1.0), fg, &st);
            }
            if let Some((a, b)) = cursor.filter(|(a, b)| a != b) {
                for r in layout.range_rects(start + a, start + b) {
                    let r = r.translate(origin.x, origin.y);
                    self.fill_rect(Rect::new(r.x, r.bottom() - 2.0, r.width, 2.0), fg, &st);
                }
            }
            caret_extra = cursor.map_or(pre.len(), |c| c.1.min(pre.len()));
        }
        if focused && self.caret_visible && !ui.get_bool(id, p::IS_READ_ONLY) {
            let caret = ui.node(id).state.caret;
            let (li, x) = layout.caret_position(text::byte_of_char(&text, caret) + caret_extra);
            let top = layout.lines.get(li).map(|l| l.top).unwrap_or(0.0);
            let c = ui
                .get_brush(id, p::CARET_BRUSH)
                .map(|b| b.approx_color())
                .unwrap_or(fg);
            self.fill_rect(
                Rect::new(
                    origin.x + x,
                    origin.y + top + 1.0,
                    1.0,
                    layout.line_height - 2.0,
                ),
                c,
                &st,
            );
        }
    }

    /// `Grid.ShowGridLines`: Avalonia's alternating yellow and blue dashes
    /// between columns and rows.
    fn draw_grid_lines(&mut self, id: NodeId, size: Size, state: &State) {
        let (cols, rows) = self.ui.node(id).state.grid_offsets.clone();
        let mut pb = PathBuilder::new();
        for x in cols.iter().skip(1) {
            pb.move_to(*x as f32, 0.0);
            pb.line_to(*x as f32, size.height as f32);
        }
        for y in rows.iter().skip(1) {
            pb.move_to(0.0, *y as f32);
            pb.line_to(size.width as f32, *y as f32);
        }
        let Some(path) = pb.finish() else {
            return;
        };
        for (color, offset) in [
            (Color::rgb(0xFF, 0xFF, 0), 0.0),
            (Color::rgb(0, 0, 0xFF), 4.0),
        ] {
            let stroke = Stroke {
                width: 1.0,
                dash: tiny_skia::StrokeDash::new(vec![4.0, 4.0], offset),
                ..Stroke::default()
            };
            self.stroke_path(&path, &solid_paint(color, state.alpha), &stroke, state);
        }
    }

    fn draw_image(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let Value::Image(img) = ui.get(id, p::SOURCE) else {
            return;
        };
        let natural = Size::new(img.width as f64, img.height as f64);
        let (sx, sy) = layout::stretch_scale(ui.get_i64(id, p::STRETCH), natural, size);
        let (sx, sy) = layout::stretch_direction(ui.get_i64(id, p::STRETCH_DIRECTION), sx, sy);
        let w = natural.width * sx;
        let h = natural.height * sy;
        let x = (size.width - w) / 2.0;
        let y = (size.height - h) / 2.0;
        let t = state
            .transform
            .pre_translate(x as f32, y as f32)
            .pre_scale(sx as f32, sy as f32);
        let paint = PixmapPaint {
            opacity: state.alpha,
            quality: tiny_skia::FilterQuality::Bilinear,
            blend_mode: blend_mode(ui.get_i64(id, p::BLEND_MODE)),
        };
        let mut st = state.clone();
        self.push_clip(&mut st, Rect::from_size(size), CornerRadius::default());
        let drawn = Rect::new(x, y, w, h);
        if let Clip::Draw(mask) = self.clip_for(&st, drawn) {
            self.pixmap
                .draw_pixmap(0, 0, img.pixmap.as_ref(), &paint, t, mask.as_deref());
        }
    }

    fn draw_pixel_surface(&mut self, id: NodeId, size: Size, state: &State) {
        let mut st = state.clone();
        let bounds = Rect::from_size(size);
        self.push_clip(&mut st, bounds, CornerRadius::default());
        crate::pixel::read_surface(id, |s| {
            if let Some(c) = s.backdrop {
                self.fill_rect(bounds, c, &st);
            }
            for layer in &s.layers {
                let Some(pixmap) = &layer.pixmap else {
                    continue;
                };
                // An entirely transparent layer draws nothing.
                let Some(content) = layer.content else {
                    continue;
                };
                if layer.opacity <= 0.0 {
                    continue;
                }
                let dest = if layer.fill {
                    bounds
                } else {
                    layer.destination
                };
                if dest.width <= 0.0 || dest.height <= 0.0 {
                    continue;
                }
                let sx = dest.width / pixmap.width() as f64;
                let sy = dest.height / pixmap.height() as f64;
                let t = st
                    .transform
                    .pre_translate(dest.x as f32, dest.y as f32)
                    .pre_scale(sx as f32, sy as f32);
                let quality = match layer.interpolation {
                    1 => tiny_skia::FilterQuality::Nearest,
                    4 => tiny_skia::FilterQuality::Bicubic,
                    _ => tiny_skia::FilterQuality::Bilinear,
                };
                let opacity = st.alpha * layer.opacity as f32;
                if let Clip::Draw(mask) = self.clip_for(&st, dest) {
                    self.draw_layer(
                        pixmap,
                        &layer.scaled,
                        content,
                        quality,
                        opacity,
                        t,
                        mask.as_deref(),
                        st.clip_rect,
                    );
                }
            }
        });
    }

    /// Draws the `content` rectangle (left, top, right, bottom) of a pixel
    /// surface layer through `t`; the rest of the layer is transparent.
    #[allow(clippy::too_many_arguments)]
    fn draw_layer(
        &mut self,
        layer: &Pixmap,
        scaled: &std::cell::RefCell<Option<crate::pixel::Scaled>>,
        content: (i32, i32, i32, i32),
        quality: tiny_skia::FilterQuality,
        opacity: f32,
        t: SkTransform,
        mask: Option<&Mask>,
        clip: (i32, i32, i32, i32),
    ) {
        // Drawn 1:1 at whole device pixels, unmasked and opaque, the layer is
        // blended directly: every filter reads the pixel itself there.
        let extent = layer.width().max(layer.height()) as f32;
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
            blend_over(self.pixmap, layer, content, offset, clip);
            return;
        }
        // Filters read one pixel (bicubic two) beyond the content.
        let pad = match quality {
            tiny_skia::FilterQuality::Nearest => 0,
            tiny_skia::FilterQuality::Bilinear => 1,
            tiny_skia::FilterQuality::Bicubic => 2,
        };
        let (w, h) = (layer.width() as i32, layer.height() as i32);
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
                layer.as_ref(),
                SpreadMode::Pad,
                quality,
                opacity,
                SkTransform::identity(),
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
        let inside = x0 >= clip.0 && y0 >= clip.1 && x1 <= clip.2 && y1 <= clip.3;
        if mask.is_some() || t.kx != 0.0 || t.ky != 0.0 || !inside || x1 <= x0 || y1 <= y0 {
            self.pixmap.fill_rect(rect, &paint, t, mask);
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
        let mut cache = scaled.borrow_mut();
        if cache.as_ref().is_none_or(|c| c.key != key) {
            let Some(mut pixmap) = Pixmap::new((x1 - x0) as u32, (y1 - y0) as u32) else {
                return;
            };
            pixmap.fill_rect(rect, &paint, local, None);
            *cache = Some(crate::pixel::Scaled { key, pixmap });
        }
        if let Some(c) = cache.as_ref() {
            let area = (0, 0, c.pixmap.width() as i32, c.pixmap.height() as i32);
            blend_over(self.pixmap, &c.pixmap, area, (x0, y0), clip);
        }
    }

    fn draw_shape(&mut self, id: NodeId, kind: Kind, size: Size, state: &State) {
        let ui = self.ui;
        let fill = if kind == Kind::PathIcon {
            Some(Brush::solid(self.foreground(id)))
        } else {
            ui.get_brush(id, p::FILL)
        };
        let stroke_brush = ui.get_brush(id, p::STROKE);
        let st = ui.get_f64(id, p::STROKE_THICKNESS);
        let st = if st.is_finite() { st } else { 1.0 };
        let half = st / 2.0;
        let path = match kind {
            Kind::Rectangle => {
                let radius = |prop| {
                    let v = ui.get_f64(id, prop);
                    if v.is_finite() {
                        v.max(0.0)
                    } else {
                        0.0
                    }
                };
                let rect = if stroke_brush.is_some() {
                    Rect::new(half, half, size.width - st, size.height - st)
                } else {
                    Rect::from_size(size)
                };
                elliptic_rounded_rect(rect, radius(p::RADIUS_X), radius(p::RADIUS_Y))
            }
            Kind::Ellipse => {
                let inset = if stroke_brush.is_some() { half } else { 0.0 };
                let g = crate::geometry::Geometry::ellipse(
                    Point::new(size.width / 2.0, size.height / 2.0),
                    (size.width / 2.0 - inset).max(0.0),
                    (size.height / 2.0 - inset).max(0.0),
                );
                g.to_skia(|p| p)
            }
            Kind::Path | Kind::PathIcon => match ui.get(id, p::DATA) {
                Value::Geometry(g) => {
                    let b = g.bounds();
                    let stretch = if kind == Kind::PathIcon {
                        2
                    } else {
                        ui.get_i64(id, p::STRETCH)
                    };
                    let stretch = if kind == Kind::Path
                        && !ui.has_local(id, p::STRETCH)
                        && ui.get_set_value(id, p::STRETCH).is_none()
                    {
                        0
                    } else {
                        stretch
                    };
                    if stretch == 0 || b.width <= 0.0 && b.height <= 0.0 {
                        g.to_skia(|p| p)
                    } else if kind == Kind::Path {
                        // Shape.ArrangeOverride: the geometry stretched into
                        // the arranged size, from its origin.
                        let (_, sx, sy, o) = layout::shape_stretch(b, stretch, size);
                        g.to_skia(|p| Point::new((p.x + o.x) * sx, (p.y + o.y) * sy))
                    } else {
                        let avail =
                            Size::new((size.width - st).max(0.0), (size.height - st).max(0.0));
                        let (sx, sy) = layout::stretch_scale(
                            stretch,
                            Size::new(b.width.max(1e-6), b.height.max(1e-6)),
                            avail,
                        );
                        let ox = (size.width - b.width * sx) / 2.0;
                        let oy = (size.height - b.height * sy) / 2.0;
                        g.to_skia(|p| Point::new((p.x - b.x) * sx + ox, (p.y - b.y) * sy + oy))
                    }
                }
                _ => None,
            },
            Kind::Arc | Kind::Sector => {
                let inset = if stroke_brush.is_some() { half } else { 0.0 };
                let g = crate::geometry::Geometry::arc(
                    Point::new(size.width / 2.0, size.height / 2.0),
                    (size.width / 2.0 - inset).max(0.0),
                    (size.height / 2.0 - inset).max(0.0),
                    ui.get_f64(id, p::START_ANGLE),
                    ui.get_f64(id, p::SWEEP_ANGLE),
                    kind == Kind::Sector,
                );
                g.to_skia(|p| p)
            }
            Kind::Line => {
                let a = match ui.get(id, p::START_POINT) {
                    Value::Point(p) => p,
                    _ => Point::default(),
                };
                let b = match ui.get(id, p::END_POINT) {
                    Value::Point(p) => p,
                    _ => Point::default(),
                };
                let mut pb = PathBuilder::new();
                pb.move_to(a.x as f32, a.y as f32);
                pb.line_to(b.x as f32, b.y as f32);
                pb.finish()
            }
            Kind::Polygon | Kind::Polyline => match ui.get(id, p::POINTS) {
                Value::Any(a) => a.downcast_ref::<Vec<Point>>().and_then(|pts| {
                    let mut pb = PathBuilder::new();
                    for (i, pt) in pts.iter().enumerate() {
                        if i == 0 {
                            pb.move_to(pt.x as f32, pt.y as f32);
                        } else {
                            pb.line_to(pt.x as f32, pt.y as f32);
                        }
                    }
                    if kind == Kind::Polygon {
                        pb.close();
                    }
                    pb.finish()
                }),
                _ => None,
            },
            _ => None,
        };
        let Some(path) = path else {
            return;
        };
        let bounds = Rect::from_size(size);
        if let Some(fill) = fill {
            if let Some(paint) = paint_for(&fill, bounds, state.alpha) {
                let rule = match ui.get(id, p::DATA) {
                    Value::Geometry(g) if g.even_odd => FillRule::EvenOdd,
                    Value::Geometry(_) => FillRule::Winding,
                    // Polygon and Polyline: their FillRule (EvenOdd by default).
                    _ if matches!(kind, Kind::Polygon | Kind::Polyline)
                        && ui.get_i64(id, p::FILL_RULE) == 0 =>
                    {
                        FillRule::EvenOdd
                    }
                    _ => FillRule::Winding,
                };
                self.fill_path(&path, &paint, state, rule);
            }
        }
        if let Some(sb) = stroke_brush {
            if st > 0.0 {
                if let Some(paint) = paint_for(&sb, bounds, state.alpha) {
                    let mut stroke = Stroke {
                        width: st as f32,
                        miter_limit: ui.get_f64(id, p::STROKE_MITER_LIMIT).max(1.0) as f32,
                        ..Stroke::default()
                    };
                    stroke.line_cap = match ui.get_i64(id, p::STROKE_LINE_CAP) {
                        1 => tiny_skia::LineCap::Round,
                        2 => tiny_skia::LineCap::Square,
                        _ => tiny_skia::LineCap::Butt,
                    };
                    stroke.line_join = match ui.get_i64(id, p::STROKE_JOIN) {
                        0 => tiny_skia::LineJoin::Bevel,
                        2 => tiny_skia::LineJoin::Round,
                        _ => tiny_skia::LineJoin::Miter,
                    };
                    if let Value::Any(a) = ui.get(id, p::STROKE_DASH_ARRAY) {
                        if let Some(d) = a.downcast_ref::<Vec<f64>>() {
                            let dashes: Vec<f32> = d.iter().map(|v| (*v * st) as f32).collect();
                            if dashes.len() >= 2 && dashes.len() % 2 == 0 {
                                // Avalonia scales the dash offset by the thickness too.
                                let offset = (ui.get_f64(id, p::STROKE_DASH_OFFSET) * st) as f32;
                                stroke.dash = tiny_skia::StrokeDash::new(dashes, offset);
                            }
                        }
                    }
                    self.stroke_path(&path, &paint, &stroke, state);
                }
            }
        }
    }

    fn range_fraction(&self, id: NodeId) -> f64 {
        let ui = self.ui;
        let min = ui.get_f64(id, p::MINIMUM);
        let max = ui.get_f64(id, p::MAXIMUM);
        let v = ui.get_f64(id, p::VALUE);
        let (min, max, v) = (
            if min.is_finite() { min } else { 0.0 },
            if max.is_finite() { max } else { 100.0 },
            if v.is_finite() { v } else { 0.0 },
        );
        if max <= min {
            0.0
        } else {
            ((v - min) / (max - min)).clamp(0.0, 1.0)
        }
    }

    fn draw_progress(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
        let cr = ui.get_corner_radius(id, p::CORNER_RADIUS);
        let radius = if cr.is_zero() { 2.0 } else { cr.top_left };
        let track = ui
            .get_brush(id, p::BACKGROUND)
            .map(|b| b.approx_color())
            .unwrap_or_else(|| {
                theme_color(
                    ui,
                    id,
                    "SystemControlBackgroundBaseLowBrush",
                    Color::rgba(0, 0, 0, 0x33),
                )
            });
        let fill = ui
            .get_brush(id, p::FOREGROUND)
            .filter(|_| ui.get_set_value(id, p::FOREGROUND).is_some())
            .map(|b| b.approx_color())
            .unwrap_or_else(|| theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4)));
        let text_h = if ui.get_bool(id, p::SHOW_PROGRESS_TEXT) {
            0.0
        } else {
            0.0
        };
        let bar = Rect::new(0.0, 0.0, size.width, size.height - text_h);
        self.fill_round(bar, radius, track, state);
        if ui.get_bool(id, p::IS_INDETERMINATE) {
            let t = crate::platform::animation_time();
            let w = bar.width * 0.3;
            let x = ((t * 0.6).fract() * (bar.width + w)) - w;
            let r = Rect::new(
                x.max(0.0),
                0.0,
                (x + w).min(bar.width) - x.max(0.0),
                bar.height,
            );
            if r.width > 0.0 {
                self.fill_round(r, radius, fill, state);
            }
            crate::platform::request_animation_frame();
            return;
        }
        let frac = self.range_fraction(id);
        let r = if horizontal {
            Rect::new(0.0, 0.0, bar.width * frac, bar.height)
        } else {
            Rect::new(0.0, bar.height * (1.0 - frac), bar.width, bar.height * frac)
        };
        if r.width > 0.0 && r.height > 0.0 {
            self.fill_round(r, radius, fill, state);
        }
        if ui.get_bool(id, p::SHOW_PROGRESS_TEXT) {
            let fmt = ui.get(id, p::PROGRESS_TEXT_FORMAT);
            let pct = format!("{:.0}%", frac * 100.0);
            let s = match fmt.as_str() {
                Some(f) if !f.is_empty() => {
                    crate::binding::format_string(f, &[ui.get(id, p::VALUE), ui.get(id, p::VALUE)])
                }
                _ => pct,
            };
            let l = text::layout(
                &s,
                &text_style(ui, id),
                f64::INFINITY,
                false,
                text::Trimming::None,
                0,
            );
            let fg = self.foreground(id);
            self.draw_text(
                &l,
                Point::new(
                    (size.width - l.size.width) / 2.0,
                    (size.height - l.size.height) / 2.0,
                ),
                fg,
                state,
            );
        }
    }

    fn draw_slider(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
        let frac = self.range_fraction(id);
        let accent = theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4));
        let track = theme_color(
            ui,
            id,
            "SystemControlForegroundBaseMediumLowBrush",
            Color::rgba(0, 0, 0, 0x66),
        );
        let enabled = !ui.has_pseudo(id, pseudo::DISABLED);
        let accent = if enabled { accent } else { track };
        // `IsDirectionReversed`: the value grows from the far end.
        let reversed = ui.get_bool(id, p::IS_DIRECTION_REVERSED);
        // `TickPlacement` (TopLeft 1, BottomRight 2, Outside 3) at the
        // `Ticks` or every `TickFrequency`.
        let placement = ui.get_i64(id, p::TICK_PLACEMENT);
        if placement != 0 {
            let min = ui.get_f64(id, p::MINIMUM);
            let max = ui.get_f64(id, p::MAXIMUM);
            let (min, max) = (
                if min.is_finite() { min } else { 0.0 },
                if max.is_finite() { max } else { 100.0 },
            );
            let mut ticks: Vec<f64> = match ui.get(id, p::TICKS) {
                Value::Any(a) => a.downcast_ref::<Vec<f64>>().cloned().unwrap_or_default(),
                _ => Vec::new(),
            };
            let freq = ui.get_f64(id, p::TICK_FREQUENCY);
            if ticks.is_empty() && freq > 0.0 && max > min && (max - min) / freq <= 1000.0 {
                let mut v = min;
                while v <= max + 1e-9 {
                    ticks.push(v);
                    v += freq;
                }
            }
            let tick_color = theme_color(
                ui,
                id,
                "SystemControlForegroundBaseMediumLowBrush",
                Color::rgba(0, 0, 0, 0x66),
            );
            for t in ticks {
                if max <= min || t < min || t > max {
                    continue;
                }
                let f = (t - min) / (max - min);
                let f = if reversed { 1.0 - f } else { f };
                for side in [1i64, 2] {
                    if placement != side && placement != 3 {
                        continue;
                    }
                    let r = if horizontal {
                        let x = 10.0 + (size.width - 20.0).max(0.0) * f;
                        let y = size.height / 2.0;
                        let y = if side == 1 { y - 14.0 } else { y + 10.0 };
                        Rect::new(x - 0.5, y, 1.0, 4.0)
                    } else {
                        let y = 10.0 + (size.height - 20.0).max(0.0) * (1.0 - f);
                        let x = size.width / 2.0;
                        let x = if side == 1 { x - 14.0 } else { x + 10.0 };
                        Rect::new(x, y - 0.5, 4.0, 1.0)
                    };
                    self.fill_rect(r, tick_color, state);
                }
            }
        }
        // Fluent's Track: the decrease part, the 20 wide thumb, then the
        // increase part, on a 2 high track centred in the thumb's row (15
        // below the top: SliderPreContentMargin).
        let pad = layout::padding_of(ui, id);
        let value_fill = self.brush_color(id, p::FOREGROUND, "SliderTrackValueFill");
        let track_fill = self.brush_color(id, p::BACKGROUND, "SliderTrackFill");
        let key = if enabled {
            "SliderThumbBackground"
        } else {
            "SliderThumbBackgroundDisabled"
        };
        let thumb_fill = theme_color(ui, id, key, accent);
        let track_h = theme_f64(ui, id, "SliderTrackThemeHeight", 2.0);
        let radius = 3.0_f64.min(track_h / 2.0);
        let along = if horizontal {
            size.width - pad.horizontal()
        } else {
            size.height - pad.vertical()
        }
        .max(0.0);
        let thumb = 20.0_f64.min(along);
        let decrease = (along - thumb) * frac;
        let increase = along - thumb - decrease;
        // Where each piece starts along the track: the value grows from the
        // left (or the bottom), or from the far end when reversed.
        let from_start = horizontal != reversed;
        let (dec_at, thumb_at, inc_at) = if from_start {
            (0.0, decrease, decrease + thumb)
        } else {
            (increase + thumb, increase, 0.0)
        };
        // Each part is laid out with rounding: its start to the nearest
        // device pixel, its length (and the track's height) up to the next.
        let snap = layout::snap(ui, id);
        let row = snap.round(15.0);
        let track_h = snap.round_up(track_h);
        let across = row + snap.round((20.0 - track_h) / 2.0);
        let piece = |at: f64, len: f64| {
            let (at, len) = (snap.round(at), snap.round_up(len));
            if horizontal {
                Rect::new(pad.left + at, pad.top + across, len, track_h)
            } else {
                Rect::new(pad.left + across, pad.top + at, track_h, len)
            }
        };
        self.fill_round(piece(dec_at, decrease), radius, value_fill, state);
        self.fill_round(piece(inc_at, increase), radius, track_fill, state);
        let (thumb_at, thumb) = (snap.round(thumb_at), snap.round_up(thumb));
        let t = if horizontal {
            Rect::new(pad.left + thumb_at, pad.top + row, thumb, 20.0)
        } else {
            Rect::new(pad.left + row, pad.top + thumb_at, 20.0, thumb)
        };
        self.fill_round(t, 10.0, thumb_fill, state);
    }

    /// Avalonia's `TickBar.Render`: a full-length tick at each end and
    /// three-quarter ticks at `Ticks` (or every `TickFrequency`), inset by
    /// half the `ReservedSpace` (the thumb) at each end.
    fn draw_tick_bar(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let Some(fill) = ui.get_brush(id, p::FILL) else {
            return;
        };
        let color = fill.approx_color();
        let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
        let reserved = match ui.get(id, p::RESERVED_SPACE) {
            Value::Rect(r) => r,
            _ => tick_bar_reserved_space(ui, id),
        };
        let r_space = if horizontal {
            reserved.width
        } else {
            reserved.height
        };
        let half = r_space * 0.5;
        let (min, max) = (ui.get_f64(id, p::MINIMUM), ui.get_f64(id, p::MAXIMUM));
        let range = max - min;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-10 * a.abs().max(b.abs()).max(1.0);
        // TickBarPlacement from the shared `Placement` values: Left 3,
        // Top 4, Right 2, Bottom 1.
        let placement = ui.get_i64(id, p::PLACEMENT);
        let along_x = matches!(placement, 1 | 4);
        let (w, h) = (size.width, size.height);
        if (along_x && (r_space > w || close(r_space, w)))
            || (!along_x && (r_space > h || close(r_space, h)))
        {
            return;
        }
        let (tick_len, mut start, mut end, mut to_physical, extent) = match placement {
            4 => (
                -h,
                (half, h),
                (half + w - r_space, h),
                (w - r_space) / range,
                w - r_space,
            ),
            1 => (
                h,
                (half, 0.0),
                (half + w - r_space, 0.0),
                (w - r_space) / range,
                w - r_space,
            ),
            3 => (
                -w,
                (w, h - r_space + half),
                (w, half),
                -(h - r_space) / range,
                h - r_space,
            ),
            _ => (
                w,
                (0.0, h - r_space + half),
                (0.0, half),
                -(h - r_space) / range,
                h - r_space,
            ),
        };
        let tick_len2 = tick_len * 0.75;
        if ui.get_bool(id, p::IS_DIRECTION_REVERSED) {
            to_physical = -to_physical;
            std::mem::swap(&mut start, &mut end);
        }
        let mut interval = ui.get_f64(id, p::TICK_FREQUENCY);
        if interval > 0.0 {
            interval = interval.max(range / extent);
        }
        let ticks: Vec<f64> = match ui.get(id, p::TICKS) {
            Value::Any(a) => a.downcast_ref::<Vec<f64>>().cloned().unwrap_or_default(),
            _ => Vec::new(),
        };
        // Pixel-centred one pixel lines, as a 1 wide pen draws them.
        let mut line = |a: (f64, f64), b: (f64, f64)| {
            self.stroke_polyline(&[a, b], 1.0, color, state);
        };
        let mut at = Vec::new();
        if !ticks.is_empty() {
            for t in ticks {
                if t < min || close(t, min) || t > max || close(t, max) {
                    continue;
                }
                at.push(t - min);
            }
        } else if interval > 0.0 {
            let mut i = interval;
            while i < range {
                at.push(i);
                i += interval;
            }
        }
        if along_x {
            line(start, (start.0, start.1 + tick_len));
            line((end.0, start.1), (end.0, start.1 + tick_len));
            for v in at {
                let x = v * to_physical + start.0;
                line((x, start.1), (x, start.1 + tick_len2));
            }
        } else {
            line(start, (start.0 + tick_len, start.1));
            line((start.0, end.1), (start.0 + tick_len, end.1));
            for v in at {
                let y = v * to_physical + start.1;
                line((start.0, y), (start.0 + tick_len2, y));
            }
        }
    }

    fn draw_toggle_switch(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let on = ui.get(id, p::IS_CHECKED).as_bool() == Some(true);
        let accent = theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4));
        let fg = self.foreground(id);
        let top = crate::layout::toggle_switch_row_top(ui, id);
        let y = top + (size.height - top - 20.0) / 2.0;
        let track = Rect::new(0.0, y, 40.0, 20.0);
        if on {
            self.fill_round(track, 10.0, accent, state);
            self.fill_round(
                Rect::new(24.0, y + 4.0, 12.0, 12.0),
                6.0,
                Color::WHITE,
                state,
            );
        } else {
            if let Some(path) = rounded_rect(
                Rect::new(0.5, y + 0.5, 39.0, 19.0),
                CornerRadius::uniform(9.5),
            ) {
                let stroke = Stroke {
                    width: 1.0,
                    ..Stroke::default()
                };
                self.stroke_path(
                    &path,
                    &solid_paint(fg.with_alpha_factor(0.6), state.alpha),
                    &stroke,
                    state,
                );
            }
            self.fill_round(
                Rect::new(5.0, y + 5.0, 10.0, 10.0),
                5.0,
                fg.with_alpha_factor(0.8),
                state,
            );
        }
    }

    fn draw_scrollbars(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let st = &ui.node(id).state;
        let (extent, viewport) = (st.extent, st.viewport);
        let offset = st.deferred_offset.unwrap_or(st.offset);
        let hover = ui.has_pseudo(id, pseudo::POINTEROVER) || ui.captured == Some(id);
        let color = theme_color(
            ui,
            id,
            "SystemControlForegroundBaseMediumBrush",
            Color::rgba(0, 0, 0, 0x99),
        );
        // Without `AllowAutoHide` the bars stay expanded.
        let hover = hover || !ui.get_bool(id, p::ALLOW_AUTO_HIDE);
        let color = color.with_alpha_factor(if hover { 0.8 } else { 0.45 });
        let thickness = if hover { 6.0 } else { 3.0 };
        let v_vis = ui.get_i64(id, p::VERTICAL_SCROLL_BAR_VISIBILITY);
        let h_vis = ui.get_i64(id, p::HORIZONTAL_SCROLL_BAR_VISIBILITY);
        if extent.height > viewport.height + 0.5 && v_vis != 0 && v_vis != 2 {
            let (y, h) =
                thumb_geometry(viewport.height, extent.height, offset.y, size.height - 4.0);
            self.fill_round(
                Rect::new(size.width - thickness - 2.0, y + 2.0, thickness, h),
                thickness / 2.0,
                color,
                state,
            );
        }
        if extent.width > viewport.width + 0.5 && h_vis != 0 && h_vis != 2 {
            let (x, w) = thumb_geometry(viewport.width, extent.width, offset.x, size.width - 4.0);
            self.fill_round(
                Rect::new(x + 2.0, size.height - thickness - 2.0, w, thickness),
                thickness / 2.0,
                color,
                state,
            );
        }
    }

    fn draw_tree_item(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let hh = layout::tree_header_height(ui, id);
        let row = Rect::new(0.0, 0.0, size.width, hh);
        let bg = ui.get_brush(id, p::BACKGROUND);
        let cr = ui.get_corner_radius(id, p::CORNER_RADIUS);
        if let Some(bg) = bg {
            if let (Some(path), Some(paint)) =
                (rounded_rect(row, cr), paint_for(&bg, row, state.alpha))
            {
                self.fill_path(&path, &paint, state, FillRule::Winding);
            }
        } else if ui.has_pseudo(id, pseudo::SELECTED) {
            let c = theme_color(ui, id, "SystemAccentColor", Color::rgb(0, 0x78, 0xD4))
                .with_alpha_factor(0.25);
            self.fill_round(row, 4.0, c, state);
        } else if ui.has_pseudo(id, pseudo::POINTEROVER)
            && ui.hover_path.last().is_some_and(|h| {
                ui.node(id)
                    .state
                    .header_child
                    .is_some_and(|hc| ui.is_ancestor_or_self(hc, *h))
                    || *h == id
            })
        {
            let c = self.foreground(id).with_alpha_factor(0.08);
            self.fill_round(row, 4.0, c, state);
        }
        if items::item_count(ui, id) > 0 {
            let indent = 16.0 * layout::tree_depth(ui, id) as f64;
            let cx = indent + 12.0;
            let cy = hh / 2.0;
            let fg = self.foreground(id);
            if ui.get_bool(id, p::IS_EXPANDED) {
                self.stroke_polyline(
                    &[(cx - 4.0, cy - 2.0), (cx, cy + 2.0), (cx + 4.0, cy - 2.0)],
                    1.3,
                    fg,
                    state,
                );
            } else {
                self.stroke_polyline(
                    &[(cx - 2.0, cy - 4.0), (cx + 2.0, cy), (cx - 2.0, cy + 4.0)],
                    1.3,
                    fg,
                    state,
                );
            }
        }
    }

    fn draw_menu_item(&mut self, id: NodeId, size: Size, state: &State) {
        let ui = self.ui;
        let top = menu::is_top_level(ui, id);
        let highlighted = ui.has_pseudo(id, pseudo::POINTEROVER)
            || ui.get_bool(id, p::IS_SUB_MENU_OPEN)
            || ui.has_pseudo(id, pseudo::SELECTED);
        let fg = self.foreground(id);
        let enabled = !ui.has_pseudo(id, pseudo::DISABLED);
        if let Some(bg) = ui.get_brush(id, p::BACKGROUND) {
            self.draw_box(
                size,
                Some(bg),
                None,
                Thickness::default(),
                CornerRadius::uniform(4.0),
                state,
            );
        }
        if highlighted && enabled {
            let c = fg.with_alpha_factor(0.09);
            let r = if top {
                Rect::from_size(size)
            } else {
                Rect::new(4.0, 1.0, size.width - 8.0, size.height - 2.0)
            };
            self.fill_round(r, 4.0, c, state);
        }
        if top {
            return;
        }
        let fg = if enabled {
            fg
        } else {
            fg.with_alpha_factor(0.45)
        };
        let cy = size.height / 2.0;
        let checked = ui.get(id, p::IS_CHECKED).as_bool() == Some(true);
        let toggle = ui.get_i64(id, p::TOGGLE_TYPE);
        if checked {
            if toggle == 2 {
                self.fill_round(Rect::new(12.0, cy - 3.0, 6.0, 6.0), 3.0, fg, state);
            } else {
                self.stroke_polyline(
                    &[(10.0, cy), (14.0, cy + 4.0), (21.0, cy - 4.0)],
                    1.5,
                    fg,
                    state,
                );
            }
        } else if let Value::Node(icon) = ui.get(id, p::ICON) {
            let _ = icon;
        }
        let gesture = layout::menu_gesture_text(ui, id);
        let has_sub = items::item_count(ui, id) > 0;
        let right = if has_sub { 28.0 } else { 12.0 };
        if !gesture.is_empty() {
            let l = text::layout(
                &gesture,
                &text_style(ui, id),
                f64::INFINITY,
                false,
                text::Trimming::None,
                0,
            );
            self.draw_text(
                &l,
                Point::new(size.width - right - l.size.width, cy - l.size.height / 2.0),
                fg.with_alpha_factor(0.65),
                state,
            );
        }
        if has_sub {
            let cx = size.width - 16.0;
            self.stroke_polyline(
                &[(cx - 2.0, cy - 4.0), (cx + 2.0, cy), (cx - 2.0, cy + 4.0)],
                1.3,
                fg,
                state,
            );
        }
    }
}

/// Position and length of a scroll thumb along a track.
pub fn thumb_geometry(viewport: f64, extent: f64, offset: f64, track: f64) -> (f64, f64) {
    if extent <= 0.0 || track <= 0.0 {
        return (0.0, 0.0);
    }
    let len = (track * viewport / extent).clamp(24.0_f64.min(track), track);
    let max_off = (extent - viewport).max(1e-9);
    let pos = (track - len) * (offset / max_off).clamp(0.0, 1.0);
    (pos, len)
}

/// The device rectangle `path` fills through `t` when the path is an
/// axis-aligned rectangle whose device edges fall on whole pixels.
fn pixel_aligned_rect(path: &tiny_skia::Path, t: &SkTransform) -> Option<tiny_skia::Rect> {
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
    area: (i32, i32, i32, i32),
    offset: (i32, i32),
    clip: (i32, i32, i32, i32),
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

fn device_rect(t: &SkTransform, r: Rect) -> (i32, i32, i32, i32) {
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

/// A theme number (an `x:Double` resource) with a fallback.
fn theme_f64(ui: &Ui, id: NodeId, key: &str, fallback: f64) -> f64 {
    crate::resources::find_resource(ui, id, key)
        .and_then(|v| v.as_f64())
        .unwrap_or(fallback)
}

/// A theme color (resource brush or color) with a fallback.
pub fn theme_color(ui: &Ui, id: NodeId, key: &str, fallback: Color) -> Color {
    match crate::resources::find_resource(ui, id, key) {
        Some(Value::Color(c)) => c,
        Some(v) => v.as_brush().map(|b| b.approx_color()).unwrap_or(fallback),
        None => fallback,
    }
}

/// Table helpers used by input for column resizing.
pub fn table_column_edges(ui: &Ui, table_id: NodeId) -> Vec<f64> {
    let mut x = 0.0;
    table::column_widths(ui, table_id)
        .into_iter()
        .map(|w| {
            x += w;
            x
        })
        .collect()
}

/// `state` mirrored back about the band `x..x + width` when `id` lays out
/// right to left, for text drawn by a mirrored control (Avalonia's text
/// presenters bypass the mirror).
fn unmirrored(ui: &Ui, id: NodeId, state: &State, x: f64, width: f64) -> State {
    let mut st = state.clone();
    if layout::is_right_to_left(ui, id) {
        st.transform = st
            .transform
            .pre_translate((2.0 * x + width) as f32, 0.0)
            .pre_scale(-1.0, 1.0);
    }
    st
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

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
            crate::tree::with_ui(|ui| {
                let mut r = Renderer {
                    ui,
                    pixmap: &mut pm,
                    caret_visible: false,
                    rect_masks: std::collections::HashMap::new(),
                    popup: None,
                };
                r.draw_layer(
                    &src,
                    &scaled,
                    content,
                    quality,
                    opacity,
                    t,
                    None,
                    (0, 0, 100, 80),
                );
            });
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
