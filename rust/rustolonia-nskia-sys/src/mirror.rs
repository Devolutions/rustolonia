//! The C twins of `SkColorInfo`, `SkImageInfo` and `SkPixmap`
//! (native/include/nskia_mirror.h). A thunk that returns one hands over a
//! reference to its color space.

use crate::generated::types::SkColorSpace;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct nskia_SkColorInfo {
    pub colorSpace: *mut SkColorSpace,
    pub colorType: i32,
    pub alphaType: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct nskia_SkImageInfo {
    pub colorInfo: nskia_SkColorInfo,
    pub width: i32,
    pub height: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct nskia_SkPixmap {
    pub info: nskia_SkImageInfo,
    pub addr: *const core::ffi::c_void,
    pub rowBytes: usize,
}

impl Default for nskia_SkColorInfo {
    fn default() -> Self {
        Self {
            colorSpace: core::ptr::null_mut(),
            colorType: 0,
            alphaType: 0,
        }
    }
}
