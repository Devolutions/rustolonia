//! Per-window shell styles the application sets: per-pixel transparency and
//! exclusion from screen captures.
//!
//! The styles are kept by window node, so they can be set before the window
//! has a native window and are applied when it gets one. Both are Windows
//! features: a transparent window is a layered window presented with
//! `UpdateLayeredWindow`, and exclusion uses `SetWindowDisplayAffinity`.
//! Elsewhere they are recorded but have no effect yet.

use crate::tree::NodeId;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
struct Style {
    transparent: bool,
    excluded_from_capture: bool,
}

thread_local! {
    static STYLES: RefCell<HashMap<NodeId, Style>> = RefCell::new(HashMap::new());
}

fn update(window: NodeId, f: impl FnOnce(&mut Style)) {
    STYLES.with(|s| f(s.borrow_mut().entry(window).or_default()));
}

fn style(window: NodeId) -> Style {
    STYLES.with(|s| s.borrow().get(&window).copied().unwrap_or_default())
}

/// Whether the window's background shows what is behind it.
pub fn is_transparent(window: NodeId) -> bool {
    style(window).transparent
}

/// Records the window's transparency; the caller applies it to the native
/// window with [`apply`].
pub fn set_transparent(window: NodeId, transparent: bool) {
    update(window, |s| s.transparent = transparent);
}

/// Records whether screen captures leave the window out.
pub fn set_excluded_from_capture(window: NodeId, excluded: bool) {
    update(window, |s| s.excluded_from_capture = excluded);
}

/// Forgets a destroyed window's styles.
pub fn forget(window: NodeId) {
    STYLES.with(|s| s.borrow_mut().remove(&window));
}

/// Applies the window's styles to its native window `handle` (an HWND on
/// Windows).
#[allow(unused_variables)]
pub fn apply(window: NodeId, handle: i64) {
    #[cfg(windows)]
    win::apply(handle, style(window));
}

/// Presents a transparent window's frame (premultiplied RGBA) as a layered
/// window. False when the window is not transparent or the frame could not
/// be presented this way.
#[allow(unused_variables)]
pub fn present(window: NodeId, handle: i64, pixmap: &tiny_skia::Pixmap) -> bool {
    if !is_transparent(window) {
        return false;
    }
    #[cfg(windows)]
    return win::present_layered(handle, pixmap);
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
mod win {
    use super::Style;
    use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        BLENDFUNCTION, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW, UpdateLayeredWindow,
        GWL_EXSTYLE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_LAYERED,
    };

    pub(super) fn apply(handle: i64, style: Style) {
        let hwnd = handle as HWND;
        if hwnd.is_null() {
            return;
        }
        // SAFETY: plain Win32 calls on a window this process owns.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let layered = WS_EX_LAYERED as isize;
            let want = if style.transparent {
                ex | layered
            } else {
                ex & !layered
            };
            if want != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
            }
            let affinity = if style.excluded_from_capture {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            SetWindowDisplayAffinity(hwnd, affinity);
        }
    }

    pub(super) fn present_layered(handle: i64, pixmap: &tiny_skia::Pixmap) -> bool {
        let hwnd = handle as HWND;
        let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
        if hwnd.is_null() || w <= 0 || h <= 0 {
            return false;
        }
        // SAFETY: a DIB section of exactly w*h 32-bit pixels is created,
        // filled and released here; every GDI object is freed on each path.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if ex & WS_EX_LAYERED as isize == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as isize);
            }
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(
                dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            let mut ok = false;
            if !dib.is_null() && !bits.is_null() {
                let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
                // Premultiplied RGBA to premultiplied BGRA.
                for (d, s) in dst.chunks_exact_mut(4).zip(pixmap.data().chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = s[3];
                }
                let old = SelectObject(dc, dib);
                let size = SIZE { cx: w, cy: h };
                let origin = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                ok = UpdateLayeredWindow(
                    hwnd,
                    screen,
                    std::ptr::null(),
                    &size,
                    dc,
                    &origin,
                    0,
                    &blend,
                    ULW_ALPHA,
                ) != 0;
                SelectObject(dc, old);
                DeleteObject(dib);
            }
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), screen);
            ok
        }
    }
}
