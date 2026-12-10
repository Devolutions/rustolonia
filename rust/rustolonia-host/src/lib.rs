//! An in-process implementation of the Rustolonia host ABI in Rust.
//!
//! The C# NativeAOT host serves the nano-COM ABI declared in
//! `rustolonia-sys/include/avalonia-rust-abi.h` (plus the hand-written
//! interfaces in `rustolonia-sys/src`). This crate serves the same ABI from
//! [`rustolonia_core`], so an application runs without .NET: pass
//! [`exports`] to `App::from_in_process`.

#![allow(clippy::missing_safety_doc)]

#[allow(dead_code, non_upper_case_globals, clippy::all)]
pub mod abi {
    include!(concat!(env!("OUT_DIR"), "/abi.rs"));
}

pub mod app;
mod automation;
pub mod com;
mod composite;
pub mod convert;
pub mod coverage;
mod diagnostics;
pub mod dispatch;
mod offscreen;
mod pixel;
pub mod presentation;
mod range;
pub mod storage;
mod stylesheet;
pub mod vm;

/// Theming for the Rust core: choose, build or extend the theme applications
/// render with. The host registers the Fluent theme, which is current unless
/// the application chooses another (as the .NET host starts with
/// `FluentTheme`), and the Simple theme.
pub mod theming {
    pub use rustolonia_theme::*;
    pub use rustolonia_theme_fluent as fluent;
    pub use rustolonia_theme_simple as simple;
}

/// The renderers of the Rust core and the list that orders them (see
/// `rustolonia::Renderer`).
pub use rustolonia_core::renderer;

use com::{alloc_str, host_alloc, host_free, new_obj, out, Target};
use std::ffi::c_void;
use std::sync::Mutex;

static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

/// Records the message `avn_get_last_error` reports.
pub fn set_last_error(message: &str) {
    *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = message.to_string();
}

/// The message last recorded by [`set_last_error`].
pub(crate) fn last_error() -> String {
    LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "\0");

fn fingerprint() -> &'static std::ffi::CStr {
    static FP: std::sync::OnceLock<std::ffi::CString> = std::sync::OnceLock::new();
    FP.get_or_init(|| std::ffi::CString::new(rustolonia_sys::ABI_FINGERPRINT).unwrap())
}

unsafe extern "C" fn get_activation_factory(factory: *mut *mut c_void) -> i32 {
    if factory.is_null() {
        return rustolonia_sys::E_POINTER;
    }
    rustolonia_theme_fluent::register();
    rustolonia_theme_simple::register();
    *factory = new_obj(
        "IAvnActivationFactory",
        Target::Other(Box::new(app::ActivationFactory)),
    );
    rustolonia_sys::S_OK
}

unsafe extern "C" fn free(p: *mut c_void) {
    host_free(p);
}

unsafe extern "C" fn alloc_utf16(length: i32) -> *mut u16 {
    host_alloc((length.max(0) as usize + 1) * 2) as *mut u16
}

unsafe extern "C" fn get_last_error(message: *mut *mut u16) -> i32 {
    let text = LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    out(
        message,
        if text.is_empty() {
            std::ptr::null_mut()
        } else {
            alloc_str(&text)
        },
    );
    rustolonia_sys::S_OK
}

unsafe extern "C" fn get_host_info(info: *mut rustolonia_sys::HostInfoNative) -> i32 {
    if info.is_null() {
        return rustolonia_sys::E_POINTER;
    }
    let info = &mut *info;
    info.reserved = rustolonia_sys::HOST_REQUIRED_CAPABILITIES;
    info.version = VERSION.as_ptr() as *const std::ffi::c_char;
    info.abi_fingerprint = fingerprint().as_ptr();
    rustolonia_sys::S_OK
}

/// The host entry points, for `rustolonia::App::from_in_process`.
pub fn exports() -> &'static rustolonia_sys::HostExports {
    static EXPORTS: rustolonia_sys::HostExports = rustolonia_sys::HostExports {
        struct_size: std::mem::size_of::<rustolonia_sys::HostExports>() as u32,
        reserved: 0,
        get_activation_factory: Some(get_activation_factory),
        free: Some(free),
        alloc_utf16: Some(alloc_utf16),
        get_last_error: Some(get_last_error),
        get_host_info: Some(get_host_info),
    };
    &EXPORTS
}
