//! A do-nothing COM object passed as an event handler. It answers
//! `QueryInterface` for `IUnknown` and the handler interface it stands for
//! (answering everything would make a managed host treat it as runtime
//! interfaces it is not), and every other slot returns `S_OK`.
//!
//! Handlers are called with the caller cleaning the stack (the convention on
//! 64-bit targets), so one zero-argument function serves every slot whatever
//! its parameters. The probe never raises events, so it is rarely called.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

const SLOTS: usize = 16;

const IID_IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

#[repr(C)]
struct Handler {
    vtbl: *const [*const c_void; SLOTS],
    iid: [u8; 16],
    refs: AtomicU32,
}

unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const [u8; 16],
    out: *mut *mut c_void,
) -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    if out.is_null() || iid.is_null() {
        return 0x8000_4003_u32 as i32; // E_POINTER
    }
    let h = &*(this as *const Handler);
    let want = std::ptr::read_unaligned(iid);
    if want == IID_IUNKNOWN || want == h.iid {
        h.refs.fetch_add(1, Ordering::Relaxed);
        *out = this;
        0
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    (*(this as *const Handler))
        .refs
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

/// Handlers are leaked: a host may release its reference after the probe has
/// moved on, and they are few.
unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let refs = &(*(this as *const Handler)).refs;
    refs.fetch_sub(1, Ordering::Relaxed)
        .saturating_sub(1)
        .max(1)
}

unsafe extern "system" fn ok() -> i32 {
    0
}

struct Vtbl([*const c_void; SLOTS]);
unsafe impl Sync for Vtbl {}

static VTBL: Vtbl = Vtbl({
    let mut v = [ok as *const c_void; SLOTS];
    v[0] = query_interface as *const c_void;
    v[1] = add_ref as *const c_void;
    v[2] = release as *const c_void;
    v
});

/// A handler object implementing the interface `iid`.
pub fn new(iid: [u8; 16]) -> *mut c_void {
    Box::into_raw(Box::new(Handler {
        vtbl: &VTBL.0,
        iid,
        refs: AtomicU32::new(1),
    }))
    .cast()
}
