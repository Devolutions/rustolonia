//! Offscreen views: control trees drawn in memory for an embedder that owns
//! the window and the event loop.
//!
//! `IAvnApplication::StartOffscreen` sets the host up on the calling thread
//! without a window system or a message loop, and `CreateOffscreenView` draws
//! a control into the caller's BGRA buffers (`IAvnOffscreenView`), with the
//! pointer and focus driven by the caller.

use crate::app_handler::IAvnAppHandler;
use crate::application::IAvnApplication;
use crate::com::{ComInterface, ComPtr, IUnknown};
use crate::generated::IAvnControl;
use crate::guid::Guid;
use crate::hresult::{self, Result};
use crate::terminated_utf16;
use std::ffi::c_void;

const IAVN_OFFSCREEN_VIEW_IID: Guid = Guid {
    data1: 0x6B2E8F10,
    data2: 0x4C91,
    data3: 0x4E3A,
    data4: [0x9A, 0x77, 0x1F, 0x0C, 0x2B, 0x3A, 0x4D, 0x95],
};

/// Number of methods `IAvnOffscreenView` publishes after `IUnknown`.
pub const IAVN_OFFSCREEN_VIEW_METHOD_COUNT: usize = 13;

impl ComPtr<IAvnApplication> {
    /// Sets the host up on the calling thread without a window system, a
    /// lifetime or a message loop, calls `handler` and returns. Instead of
    /// `run`, once per process; desktop hosts only.
    pub fn start_offscreen(&self, handler: &ComPtr<IAvnAppHandler>) -> Result<()> {
        unsafe {
            hresult::check((self.vtbl().start_offscreen)(
                self.as_raw(),
                handler.as_raw(),
            ))
        }
    }

    /// Draws `content`, taken from its parent, in memory at `width` by
    /// `height` device pixels and `scale`. Requires `start_offscreen`.
    pub fn create_offscreen_view(
        &self,
        content: &ComPtr<IAvnControl>,
        width: i32,
        height: i32,
        scale: f64,
    ) -> Result<ComPtr<IAvnOffscreenView>> {
        unsafe {
            let mut view = std::ptr::null_mut();
            hresult::check((self.vtbl().create_offscreen_view)(
                self.as_raw(),
                content.as_raw(),
                width,
                height,
                scale,
                &mut view,
            ))?;
            ComPtr::from_raw(view).ok_or(hresult::Error(hresult::E_POINTER))
        }
    }
}

type QueryInterface =
    unsafe extern "system" fn(*mut IUnknown, *const Guid, *mut *mut c_void) -> i32;
type AddRef = unsafe extern "system" fn(*mut IUnknown) -> u32;
type View = IAvnOffscreenView;

#[repr(C)]
struct IAvnOffscreenViewVtbl {
    query_interface: QueryInterface,
    add_ref: AddRef,
    release: AddRef,
    resize: unsafe extern "system" fn(*mut View, i32, i32, f64) -> i32,
    get_pixel_size: unsafe extern "system" fn(*mut View, *mut i32, *mut i32) -> i32,
    render: unsafe extern "system" fn(*mut View, *mut u8, i32, i32, *mut i32, i32, *mut i32) -> i32,
    snapshot: unsafe extern "system" fn(*mut View, *mut u8, i32, i32) -> i32,
    invalidate: unsafe extern "system" fn(*mut View) -> i32,
    pointer_move: unsafe extern "system" fn(*mut View, f64, f64) -> i32,
    pointer_button: unsafe extern "system" fn(*mut View, f64, f64, i32, i32) -> i32,
    pointer_leave: unsafe extern "system" fn(*mut View) -> i32,
    hit_test: unsafe extern "system" fn(*mut View, f64, f64, *mut *mut u16) -> i32,
    find_control: unsafe extern "system" fn(*mut View, *const u16, *mut *mut IAvnControl) -> i32,
    focus: unsafe extern "system" fn(*mut View, *mut IAvnControl) -> i32,
    update: unsafe extern "system" fn(*mut View) -> i32,
    close: unsafe extern "system" fn(*mut View) -> i32,
}

/// A control tree drawn in memory. Every method must be called on the thread
/// that started offscreen rendering; coordinates are device pixels.
#[repr(C)]
pub struct IAvnOffscreenView {
    vtbl: *const IAvnOffscreenViewVtbl,
}

unsafe impl ComInterface for IAvnOffscreenView {
    const IID: Guid = IAVN_OFFSCREEN_VIEW_IID;
}

/// A changed rectangle of an offscreen view, in device pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OffscreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ComPtr<IAvnOffscreenView> {
    fn vtbl(&self) -> &IAvnOffscreenViewVtbl {
        unsafe { (*self.as_raw()).vtbl.as_ref().unwrap() }
    }

    pub fn resize(&self, width: i32, height: i32, scale: f64) -> Result<()> {
        unsafe { hresult::check((self.vtbl().resize)(self.as_raw(), width, height, scale)) }
    }

    pub fn pixel_size(&self) -> Result<(i32, i32)> {
        let (mut width, mut height) = (0, 0);
        unsafe {
            hresult::check((self.vtbl().get_pixel_size)(
                self.as_raw(),
                &mut width,
                &mut height,
            ))?;
        }
        Ok((width, height))
    }

    /// Draws what changed into `target`, BGRA rows of `stride` bytes, and
    /// writes the changed rectangles to `rects`, returning how many there are.
    /// With more changes than `rects` holds, the last one covers the rest.
    pub fn render(
        &self,
        target: &mut [u8],
        stride: usize,
        rects: &mut [OffscreenRect],
    ) -> Result<usize> {
        let length =
            i32::try_from(target.len()).map_err(|_| hresult::Error(hresult::E_INVALIDARG))?;
        let stride = i32::try_from(stride).map_err(|_| hresult::Error(hresult::E_INVALIDARG))?;
        let capacity = i32::try_from(rects.len()).unwrap_or(i32::MAX);
        let mut count = 0;
        unsafe {
            hresult::check((self.vtbl().render)(
                self.as_raw(),
                target.as_mut_ptr(),
                length,
                stride,
                rects.as_mut_ptr().cast(),
                capacity,
                &mut count,
            ))?;
        }
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Draws the whole view into `target` without changing what the next
    /// `render` reports.
    pub fn snapshot(&self, target: &mut [u8], stride: usize) -> Result<()> {
        let length =
            i32::try_from(target.len()).map_err(|_| hresult::Error(hresult::E_INVALIDARG))?;
        let stride = i32::try_from(stride).map_err(|_| hresult::Error(hresult::E_INVALIDARG))?;
        unsafe {
            hresult::check((self.vtbl().snapshot)(
                self.as_raw(),
                target.as_mut_ptr(),
                length,
                stride,
            ))
        }
    }

    pub fn invalidate(&self) -> Result<()> {
        unsafe { hresult::check((self.vtbl().invalidate)(self.as_raw())) }
    }

    pub fn pointer_move(&self, x: f64, y: f64) -> Result<()> {
        unsafe { hresult::check((self.vtbl().pointer_move)(self.as_raw(), x, y)) }
    }

    /// `button` is 0 for the left button, 1 the right and 2 the middle.
    pub fn pointer_button(&self, x: f64, y: f64, button: i32, pressed: bool) -> Result<()> {
        unsafe {
            hresult::check((self.vtbl().pointer_button)(
                self.as_raw(),
                x,
                y,
                button,
                i32::from(pressed),
            ))
        }
    }

    pub fn pointer_leave(&self) -> Result<()> {
        unsafe { hresult::check((self.vtbl().pointer_leave)(self.as_raw())) }
    }

    /// The innermost named element at (`x`, `y`), outside control templates.
    pub fn hit_test(&self, x: f64, y: f64) -> Result<Option<String>> {
        let mut name = std::ptr::null_mut();
        unsafe {
            hresult::check((self.vtbl().hit_test)(self.as_raw(), x, y, &mut name))?;
            Ok(crate::take_utf16(name))
        }
    }

    /// The element named `name`, outside control templates.
    pub fn find_control(&self, name: &[u16]) -> Result<Option<ComPtr<IAvnControl>>> {
        let name = terminated_utf16(name);
        let mut control = std::ptr::null_mut();
        unsafe {
            hresult::check((self.vtbl().find_control)(
                self.as_raw(),
                name.as_ptr(),
                &mut control,
            ))?;
            Ok(ComPtr::from_raw(control))
        }
    }

    /// Focuses `control`, or clears the focus.
    pub fn focus(&self, control: Option<&ComPtr<IAvnControl>>) -> Result<()> {
        unsafe {
            hresult::check((self.vtbl().focus)(
                self.as_raw(),
                control.map_or(std::ptr::null_mut(), |control| control.as_raw()),
            ))
        }
    }

    /// Runs pending UI work and lays the view out, without drawing.
    pub fn update(&self) -> Result<()> {
        unsafe { hresult::check((self.vtbl().update)(self.as_raw())) }
    }

    pub fn close(&self) -> Result<()> {
        unsafe { hresult::check((self.vtbl().close)(self.as_raw())) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn vtable_has_one_slot_per_managed_method() {
        assert_eq!(
            3 + IAVN_OFFSCREEN_VIEW_METHOD_COUNT,
            size_of::<IAvnOffscreenViewVtbl>() / size_of::<usize>()
        );
    }
}
