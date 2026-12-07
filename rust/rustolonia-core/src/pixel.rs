//! Pixel surfaces: controls showing caller-owned bitmap layers, drawn in
//! order over an optional backdrop (Avalonia host's `RustPixelSurface`).

use crate::geom::{Rect, Size};
use crate::tree::NodeId;
use crate::value::Color;
use std::cell::RefCell;
use std::collections::HashMap;

/// Layers a surface can hold.
pub const MAX_LAYERS: usize = 8;

/// Pixel formats of a layer: premultiplied RGBA8 or BGRA8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba8888,
    Bgra8888,
}

pub struct Layer {
    /// Premultiplied RGBA pixels; `None` while the layer is empty.
    pub pixmap: Option<tiny_skia::Pixmap>,
    pub format: PixelFormat,
    pub destination: Rect,
    /// Stretch over the whole surface instead of `destination`.
    pub fill: bool,
    /// Avalonia `BitmapInterpolationMode`: 0 unspecified, 1 none, 2 low,
    /// 3 medium, 4 high.
    pub interpolation: i32,
    pub opacity: f64,
    /// Pixel rectangle (left, top, right, bottom) holding every pixel that
    /// is not fully transparent, so the renderer can skip the rest; `None`
    /// while the layer is entirely transparent.
    pub content: Option<(i32, i32, i32, i32)>,
    /// The layer last resampled to device pixels by the renderer.
    pub scaled: RefCell<Option<Scaled>>,
}

/// A layer resampled to device pixels, drawn again while neither the layer
/// nor its scale and sub-pixel position change.
pub struct Scaled {
    /// What the resampling depends on besides the pixels, as bits.
    pub key: [u32; 6],
    pub pixmap: tiny_skia::Pixmap,
}

impl Default for Layer {
    fn default() -> Self {
        Layer {
            pixmap: None,
            format: PixelFormat::Rgba8888,
            destination: Rect::default(),
            fill: true,
            interpolation: 0,
            opacity: 1.0,
            content: None,
            scaled: RefCell::new(None),
        }
    }
}

#[derive(Default)]
pub struct Surface {
    pub layers: [Layer; MAX_LAYERS],
    pub backdrop: Option<Color>,
    pub desired: Size,
}

thread_local! {
    static SURFACES: RefCell<HashMap<NodeId, Surface>> = RefCell::new(HashMap::new());
}

/// Runs `f` on the surface state of `id`, created on first use.
pub fn with_surface<R>(id: NodeId, f: impl FnOnce(&mut Surface) -> R) -> R {
    SURFACES.with(|s| f(s.borrow_mut().entry(id).or_default()))
}

/// Runs `f` on the surface state of `id` if it has one.
pub fn read_surface<R>(id: NodeId, f: impl FnOnce(&Surface) -> R) -> Option<R> {
    SURFACES.with(|s| s.borrow().get(&id).map(f))
}

/// Drops the state of a destroyed surface.
pub fn forget(id: NodeId) {
    let _ = SURFACES.try_with(|s| s.borrow_mut().remove(&id));
}

/// Sizes layer `index`; existing pixels are kept only when nothing changed.
/// A zero size empties the layer.
pub fn set_layer(id: NodeId, index: usize, width: u32, height: u32, format: PixelFormat) {
    with_surface(id, |s| {
        let layer = &mut s.layers[index];
        *layer.scaled.get_mut() = None;
        if width == 0 || height == 0 {
            layer.pixmap = None;
            layer.content = None;
        } else if layer.format != format
            || layer
                .pixmap
                .as_ref()
                .is_none_or(|p| p.width() != width || p.height() != height)
        {
            layer.pixmap = tiny_skia::Pixmap::new(width, height);
            layer.content = None;
        }
        layer.format = format;
    });
}

/// Copies a `width` x `height` block of `pixels` (rows `stride` bytes apart)
/// into layer `index` at (`x`, `y`), clipped to the layer.
pub fn write_layer(
    id: NodeId,
    index: usize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    pixels: &[u8],
    stride: usize,
) -> Result<(), String> {
    with_surface(id, |s| {
        let layer = &mut s.layers[index];
        *layer.scaled.get_mut() = None;
        let format = layer.format;
        let Some(pixmap) = layer.pixmap.as_mut() else {
            return Err(format!("Layer {index} has no bitmap; call SetLayer first."));
        };
        let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + width).min(pw);
        let bottom = (y + height).min(ph);
        if right <= left || bottom <= top {
            return Ok(());
        }
        let row_bytes = (right - left) as usize * 4;
        let data = pixmap.data_mut();
        // The opaque extent of the written block replaces what the layer held
        // there; content outside the block stays.
        let mut written: Option<(i32, i32, i32, i32)> = None;
        for row in top..bottom {
            let src = (row - y) as usize * stride + (left - x) as usize * 4;
            let dst = (row as usize * pw as usize + left as usize) * 4;
            let Some(source) = pixels.get(src..src + row_bytes) else {
                return Err("pixel buffer is too small".into());
            };
            let target = &mut data[dst..dst + row_bytes];
            match format {
                PixelFormat::Rgba8888 => copy_premultiplied(source, target, false),
                PixelFormat::Bgra8888 => copy_premultiplied(source, target, true),
            }
            let alpha = |p: &[u8]| p[3] != 0;
            if let Some(first) = target.chunks_exact(4).position(alpha) {
                let last = target.chunks_exact(4).rposition(alpha).unwrap_or(first);
                let (x0, x1) = (left + first as i32, left + last as i32 + 1);
                written = Some(match written {
                    Some(w) => (w.0.min(x0), w.1, w.2.max(x1), row + 1),
                    None => (x0, row, x1, row + 1),
                });
            }
        }
        let covers =
            |c: (i32, i32, i32, i32)| c.0 >= left && c.1 >= top && c.2 <= right && c.3 <= bottom;
        layer.content = match (layer.content.filter(|c| !covers(*c)), written) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
            (a, b) => a.or(b),
        };
        Ok(())
    })
}

/// Copies premultiplied pixels, clamping color channels to alpha so the
/// renderer's premultiplied invariant holds.
fn copy_premultiplied(source: &[u8], target: &mut [u8], swap: bool) {
    for (d, s) in target.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
        let a = s[3];
        let (r, b) = if swap { (s[2], s[0]) } else { (s[0], s[2]) };
        d[0] = r.min(a);
        d[1] = s[1].min(a);
        d[2] = b.min(a);
        d[3] = a;
    }
}

pub fn place_layer(
    id: NodeId,
    index: usize,
    destination: Rect,
    fill: bool,
    interpolation: i32,
    opacity: f64,
) {
    with_surface(id, |s| {
        let layer = &mut s.layers[index];
        layer.destination = destination;
        layer.fill = fill;
        layer.interpolation = interpolation;
        layer.opacity = opacity.clamp(0.0, 1.0);
    });
}

/// The size a surface asks for in layout.
pub fn desired(id: NodeId) -> Size {
    read_surface(id, |s| s.desired).unwrap_or_default()
}

/// Avalonia `StandardCursorType` names by value.
pub fn cursor_name(cursor: i32) -> Option<&'static str> {
    const NAMES: [&str; 24] = [
        "Arrow",
        "Ibeam",
        "Wait",
        "Cross",
        "UpArrow",
        "SizeWestEast",
        "SizeNorthSouth",
        "SizeAll",
        "No",
        "Hand",
        "AppStarting",
        "Help",
        "TopSide",
        "BottomSide",
        "LeftSide",
        "RightSide",
        "TopLeftCorner",
        "TopRightCorner",
        "BottomLeftCorner",
        "BottomRightCorner",
        "DragMove",
        "DragCopy",
        "DragLink",
        "None",
    ];
    usize::try_from(cursor)
        .ok()
        .and_then(|i| NAMES.get(i).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_clip_to_the_layer_and_swap_bgra() {
        let id = NodeId {
            index: 9999,
            generation: 1,
        };
        set_layer(id, 0, 2, 2, PixelFormat::Bgra8888);
        // A 3x1 block at (1, 1): only its first pixel lands in the layer.
        let px = [10u8, 20, 30, 255, 1, 1, 1, 255, 2, 2, 2, 255];
        write_layer(id, 0, 1, 1, 3, 1, &px, 12).unwrap();
        read_surface(id, |s| {
            let data = s.layers[0].pixmap.as_ref().unwrap().data();
            assert_eq!(&data[12..16], &[30, 20, 10, 255]);
            assert_eq!(&data[0..4], &[0, 0, 0, 0]);
        });
        assert!(write_layer(id, 1, 0, 0, 1, 1, &px, 4).is_err());
        assert_eq!(
            read_surface(id, |s| s.layers[0].content).flatten(),
            Some((1, 1, 2, 2))
        );
        // Clearing the block that held everything leaves the layer empty.
        write_layer(id, 0, 0, 0, 2, 2, &[0; 16], 8).unwrap();
        assert_eq!(read_surface(id, |s| s.layers[0].content).flatten(), None);
        forget(id);
        assert!(read_surface(id, |_| ()).is_none());
        assert_eq!(cursor_name(9), Some("Hand"));
        assert_eq!(cursor_name(-1), None);
    }
}
