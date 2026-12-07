//! COM object runtime: generated-interface objects (`ComObj`), hand-written
//! objects (`HandObj`), argument marshalling and the host allocator.

use crate::abi::IFACES;
use rustolonia_core::tree::NodeId;
use rustolonia_sys::*;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

#[repr(transparent)]
pub struct Slot(pub *const ());
unsafe impl Sync for Slot {}

pub struct IfaceDesc {
    pub name: &'static str,
    pub iid: Guid,
    pub vtbl: &'static [Slot],
    pub members: &'static [&'static str],
}

/// One marshalled argument of a generated-interface call.
#[derive(Clone, Copy)]
pub enum Arg {
    I32(i32),
    OutI32(*mut i32),
    I64(i64),
    OutI64(*mut i64),
    F64(f64),
    OutF64(*mut f64),
    Char(u16),
    OutChar(*mut u16),
    Str(*const u16),
    OutStr(*mut *mut u16),
    OutConstStr(*mut *const u16),
    OutPtr(*mut *mut c_void),
    Guid(*const Guid),
    Iface(*mut c_void, &'static str),
    OutIface(*mut *mut c_void, &'static str),
    Variant(AvnVariant),
    OutVariant(*mut AvnVariant),
    Thickness(AvnThickness),
    OutThickness(*mut AvnThickness),
    CornerRadius(AvnCornerRadius),
    OutCornerRadius(*mut AvnCornerRadius),
    Size(AvnSize),
    OutSize(*mut AvnSize),
    Point(AvnPoint),
    OutPoint(*mut AvnPoint),
    Vector(AvnVector),
    OutVector(*mut AvnVector),
    Rect(AvnRect),
    OutRect(*mut AvnRect),
    OptionalRect(AvnOptionalRect),
    OutOptionalRect(*mut AvnOptionalRect),
    OptionalSize(AvnOptionalSize),
    OutOptionalSize(*mut AvnOptionalSize),
    Color(AvnColor),
    OutColor(*mut AvnColor),
    PixelPoint(AvnPixelPoint),
    OutPixelPoint(*mut AvnPixelPoint),
    OptionalDateTime(AvnOptionalDateTime),
    OutOptionalDateTime(*mut AvnOptionalDateTime),
    OptionalTimeSpan(AvnOptionalTimeSpan),
    OutOptionalTimeSpan(*mut AvnOptionalTimeSpan),
    RelativePoint(AvnRelativePoint),
    OutRelativePoint(*mut AvnRelativePoint),
    RelativeScalar(AvnRelativeScalar),
    OutRelativeScalar(*mut AvnRelativeScalar),
    GradientStopBuffer(AvnGradientStopBuffer),
    OutGradientStopBuffer(*mut AvnGradientStopBuffer),
}

impl Arg {
    pub fn i32(&self) -> i32 {
        match *self {
            Arg::I32(v) => v,
            Arg::I64(v) => v as i32,
            Arg::F64(v) => v as i32,
            _ => 0,
        }
    }
    pub fn i64(&self) -> i64 {
        match *self {
            Arg::I64(v) => v,
            Arg::I32(v) => v as i64,
            _ => 0,
        }
    }
    pub fn f64(&self) -> f64 {
        match *self {
            Arg::F64(v) => v,
            Arg::I32(v) => v as f64,
            Arg::I64(v) => v as f64,
            _ => 0.0,
        }
    }
    pub fn char(&self) -> u16 {
        match *self {
            Arg::Char(c) => c,
            _ => 0,
        }
    }
    pub fn str_ptr(&self) -> *const u16 {
        match *self {
            Arg::Str(p) => p,
            _ => ptr::null(),
        }
    }
    /// Any pointer-carrying argument as a raw pointer.
    pub fn ptr(&self) -> *mut c_void {
        match *self {
            Arg::OutI32(p) => p as _,
            Arg::OutI64(p) => p as _,
            Arg::OutF64(p) => p as _,
            Arg::OutChar(p) => p as _,
            Arg::Str(p) => p as _,
            Arg::OutStr(p) => p as _,
            Arg::OutConstStr(p) => p as _,
            Arg::OutPtr(p) => p as _,
            Arg::Guid(p) => p as _,
            Arg::Iface(p, _) => p,
            Arg::OutIface(p, _) => p as _,
            Arg::OutVariant(p) => p as _,
            Arg::OutThickness(p) => p as _,
            Arg::OutCornerRadius(p) => p as _,
            Arg::OutSize(p) => p as _,
            Arg::OutPoint(p) => p as _,
            Arg::OutVector(p) => p as _,
            Arg::OutRect(p) => p as _,
            Arg::OutOptionalRect(p) => p as _,
            Arg::OutOptionalSize(p) => p as _,
            Arg::OutColor(p) => p as _,
            Arg::OutPixelPoint(p) => p as _,
            Arg::OutOptionalDateTime(p) => p as _,
            Arg::OutOptionalTimeSpan(p) => p as _,
            Arg::OutRelativePoint(p) => p as _,
            Arg::OutRelativeScalar(p) => p as _,
            Arg::OutGradientStopBuffer(p) => p as _,
            _ => ptr::null_mut(),
        }
    }
    pub fn variant(&self) -> AvnVariant {
        match *self {
            Arg::Variant(v) => v,
            _ => AvnVariant::default(),
        }
    }
    pub fn thickness(&self) -> AvnThickness {
        match *self {
            Arg::Thickness(v) => v,
            _ => AvnThickness {
                left: 0.0,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            },
        }
    }
    pub fn corner_radius(&self) -> AvnCornerRadius {
        match *self {
            Arg::CornerRadius(v) => v,
            _ => AvnCornerRadius {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: 0.0,
                bottom_left: 0.0,
            },
        }
    }
    pub fn size(&self) -> AvnSize {
        match *self {
            Arg::Size(v) => v,
            _ => AvnSize {
                width: 0.0,
                height: 0.0,
            },
        }
    }
    pub fn point(&self) -> AvnPoint {
        match *self {
            Arg::Point(v) => v,
            _ => AvnPoint { x: 0.0, y: 0.0 },
        }
    }
    pub fn vector(&self) -> AvnVector {
        match *self {
            Arg::Vector(v) => v,
            _ => AvnVector { x: 0.0, y: 0.0 },
        }
    }
    pub fn rect(&self) -> AvnRect {
        match *self {
            Arg::Rect(v) => v,
            _ => AvnRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
        }
    }
    pub fn optional_rect(&self) -> AvnOptionalRect {
        match *self {
            Arg::OptionalRect(v) => v,
            _ => unsafe { std::mem::zeroed() },
        }
    }
    pub fn color(&self) -> AvnColor {
        match *self {
            Arg::Color(v) => v,
            _ => AvnColor { argb: 0 },
        }
    }
    pub fn pixel_point(&self) -> AvnPixelPoint {
        match *self {
            Arg::PixelPoint(v) => v,
            _ => AvnPixelPoint { x: 0, y: 0 },
        }
    }
    pub fn optional_date_time(&self) -> AvnOptionalDateTime {
        match *self {
            Arg::OptionalDateTime(v) => v,
            _ => unsafe { std::mem::zeroed() },
        }
    }
    pub fn optional_time_span(&self) -> AvnOptionalTimeSpan {
        match *self {
            Arg::OptionalTimeSpan(v) => v,
            _ => unsafe { std::mem::zeroed() },
        }
    }
    pub fn relative_point(&self) -> AvnRelativePoint {
        match *self {
            Arg::RelativePoint(v) => v,
            _ => unsafe { std::mem::zeroed() },
        }
    }
    pub fn relative_scalar(&self) -> AvnRelativeScalar {
        match *self {
            Arg::RelativeScalar(v) => v,
            _ => unsafe { std::mem::zeroed() },
        }
    }
    pub fn gradient_stop_buffer(&self) -> AvnGradientStopBuffer {
        match *self {
            Arg::GradientStopBuffer(v) => v,
            _ => unsafe { std::mem::zeroed() },
        }
    }
}

// ----- allocator -------------------------------------------------------------------

const HEADER: usize = 16;

/// Allocates `bytes` with a size header; freed by [`host_free`].
pub fn host_alloc(bytes: usize) -> *mut c_void {
    let layout = std::alloc::Layout::from_size_align(bytes + HEADER, 16).unwrap();
    unsafe {
        let p = std::alloc::alloc_zeroed(layout);
        if p.is_null() {
            return ptr::null_mut();
        }
        *(p as *mut usize) = bytes;
        p.add(HEADER) as *mut c_void
    }
}

/// # Safety
/// `p` must be null or come from [`host_alloc`].
pub unsafe fn host_free(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    let base = (p as *mut u8).sub(HEADER);
    let bytes = *(base as *mut usize);
    let layout = std::alloc::Layout::from_size_align(bytes + HEADER, 16).unwrap();
    std::alloc::dealloc(base, layout);
}

/// A host-allocated, NUL-terminated UTF-16 copy of `s`.
pub fn alloc_str(s: &str) -> *mut u16 {
    let units: Vec<u16> = s.encode_utf16().collect();
    let p = host_alloc((units.len() + 1) * 2) as *mut u16;
    if !p.is_null() {
        unsafe {
            ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
            *p.add(units.len()) = 0;
        }
    }
    p
}

/// Reads a NUL-terminated UTF-16 string.
///
/// # Safety
/// `p` must be null or a valid NUL-terminated UTF-16 string.
pub unsafe fn read_str(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let mut len = 0;
    while *p.add(len) != 0 {
        len += 1;
    }
    Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
}

pub fn utf16z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// ----- generated-interface objects ------------------------------------------------------

/// What a generated-interface object refers to.
pub enum Target {
    Node(NodeId),
    Factory,
    /// Attached-property statics (`Grid`, `Canvas`, ...).
    Statics(String),
    /// A brush created through the factory (mutable through its interface).
    Brush(RefCell<rustolonia_core::value::Brush>),
    /// `Classes` of a node.
    Classes(NodeId),
    /// A control collection: `Children`, `Items`, `Columns`, ...
    ControlList {
        node: NodeId,
        prop: &'static str,
    },
    /// A value list owned by the host (`ItemsSource`, string lists).
    ValueList(std::rc::Rc<rustolonia_core::data::VecList>),
    /// Event arguments object (selection changes).
    Args(Vec<Vec<rustolonia_core::Value>>),
    /// Anything else carried by a host object.
    Other(Box<dyn Any>),
}

#[repr(C)]
pub struct ComObj {
    vtbl: *const Slot,
    refs: AtomicU32,
    pub iface: usize,
    pub target: Target,
}

fn iface_index(name: &str) -> Option<usize> {
    static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            IFACES
                .iter()
                .enumerate()
                .map(|(i, d)| (d.name, i))
                .collect()
        })
        .get(name)
        .copied()
}

pub fn iface_by_name(name: &str) -> Option<&'static IfaceDesc> {
    iface_index(name).map(|i| &IFACES[i])
}

fn iface_by_iid(iid: &Guid) -> Option<usize> {
    IFACES.iter().position(|d| d.iid == *iid)
}

/// True when `base`'s slots are a prefix of `derived`'s (flattened inheritance).
pub fn derives(derived: usize, base: usize) -> bool {
    if derived == base {
        return true;
    }
    let d = IFACES[derived].members;
    let b = IFACES[base].members;
    b.len() <= d.len() && d[..b.len()] == *b && b.len() > 5
}

/// Creates an object exposing `iface` (an interface name).
pub fn new_obj(iface: &str, target: Target) -> *mut c_void {
    let Some(index) = iface_index(iface) else {
        return ptr::null_mut();
    };
    if let Target::Node(n) = &target {
        crate::convert::with_host_ui(|ui| {
            if let Some(node) = ui.try_node_mut(*n) {
                node.external_refs += 1;
            }
        });
    }
    Box::into_raw(Box::new(ComObj {
        vtbl: IFACES[index].vtbl.as_ptr(),
        refs: AtomicU32::new(1),
        iface: index,
        target,
    })) as *mut c_void
}

/// The most derived generated interface for a core type.
///
/// Only control interfaces count: a hand-written interface can share a
/// type's name (`IAvnPixelSurface` is the surface object, not its
/// `PixelSurface` control), and handing it out as a control would send
/// control calls past the end of its vtable.
pub fn iface_for_type(type_name: &str) -> &'static str {
    static CONTROL: OnceLock<Option<usize>> = OnceLock::new();
    let Some(control) = *CONTROL.get_or_init(|| iface_index("IAvnControl")) else {
        return "IAvnControl";
    };
    let mut ty = Some(rustolonia_core::types::get(type_name));
    while let Some(t) = ty {
        let name = format!("IAvn{}", t.name);
        if let Some(index) = iface_index(&name).filter(|&i| derives(i, control)) {
            return IFACES[index].name;
        }
        ty = t.base.map(rustolonia_core::types::get);
    }
    "IAvnControl"
}

/// A new object for `node` exposing its most derived interface.
pub fn node_obj(node: NodeId) -> *mut c_void {
    let ty = crate::convert::with_host_ui(|ui| ui.try_node(node).map(|n| n.ty.name));
    match ty {
        Some(t) => new_obj(iface_for_type(t), Target::Node(node)),
        None => ptr::null_mut(),
    }
}

/// The object behind a generated-interface pointer created by this host.
///
/// # Safety
/// `p` must be null or a pointer this host handed out.
pub unsafe fn obj_ref<'a>(p: *mut c_void) -> Option<&'a ComObj> {
    if p.is_null() {
        return None;
    }
    let o = &*(p as *const ComObj);
    // Only generated-interface objects use generated vtables.
    let vt = o.vtbl;
    if IFACES.iter().any(|d| d.vtbl.as_ptr() == vt) {
        Some(o)
    } else {
        None
    }
}

/// The node behind a control pointer, if it is one of ours.
///
/// # Safety
/// See [`obj_ref`].
pub unsafe fn node_of(p: *mut c_void) -> Option<NodeId> {
    match obj_ref(p).map(|o| &o.target) {
        Some(Target::Node(n)) => Some(*n),
        _ => None,
    }
}

pub(crate) unsafe extern "system" fn query_interface(
    this: *mut ComObj,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    *out = ptr::null_mut();
    let obj = &*this;
    let iid = &*iid;
    if *iid == IUnknown::IID || *iid == IFACES[obj.iface].iid {
        add_ref(this);
        *out = this as *mut c_void;
        return S_OK;
    }
    let Some(want) = iface_by_iid(iid) else {
        return E_NOINTERFACE;
    };
    if derives(obj.iface, want) {
        add_ref(this);
        *out = this as *mut c_void;
        return S_OK;
    }
    // Downcast to the node's own interface family.
    if let Target::Node(n) = obj.target {
        let own = crate::convert::with_host_ui(|ui| ui.try_node(n).map(|x| x.ty.name));
        if let Some(own) = own {
            if let Some(own_index) = iface_index(iface_for_type(own)) {
                if derives(own_index, want) {
                    *out = new_obj(IFACES[want].name, Target::Node(n));
                    return S_OK;
                }
            }
        }
    }
    if let Target::Brush(b) = &obj.target {
        let name = IFACES[want].name;
        if matches!(
            name,
            "IAvnBrush"
                | "IAvnGradientBrush"
                | "IAvnLinearGradientBrush"
                | "IAvnRadialGradientBrush"
        ) {
            *out = new_obj(name, Target::Brush(RefCell::new(b.borrow().clone())));
            return S_OK;
        }
    }
    E_NOINTERFACE
}

pub(crate) unsafe extern "system" fn add_ref(this: *mut ComObj) -> u32 {
    (*this).refs.fetch_add(1, Ordering::Relaxed) + 1
}

struct SendPtr(*mut ComObj);
unsafe impl Send for SendPtr {}

pub(crate) unsafe extern "system" fn release(this: *mut ComObj) -> u32 {
    let n = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if n == 0 {
        if rustolonia_core::platform::check_access() {
            destroy(this);
        } else {
            let p = SendPtr(this);
            rustolonia_core::platform::post(Box::new(move || {
                let p = p;
                unsafe { destroy(p.0) };
            }));
        }
    }
    n
}

unsafe fn destroy(this: *mut ComObj) {
    let obj = Box::from_raw(this);
    if let Target::Node(n) = obj.target {
        let _ = crate::convert::try_with_host_ui(|ui| {
            if let Some(node) = ui.try_node_mut(n) {
                node.external_refs = node.external_refs.saturating_sub(1);
            }
        });
    }
}

/// Whether `RUSTOLONIA_HOST_TRACE` asks for a trace of every host call.
pub fn trace() -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("RUSTOLONIA_HOST_TRACE").is_some())
}

/// Entry point of every generated thunk.
pub(crate) unsafe fn invoke(this: *mut ComObj, member: &'static str, args: &mut [Arg]) -> i32 {
    if trace() {
        eprintln!("[host] {}::{member}", IFACES[(*this).iface].name);
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        crate::dispatch::dispatch(&*this, member, args)
    }));
    let hr = match result {
        Ok(hr) => hr,
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            crate::set_last_error(&format!(
                "{}::{member} panicked: {msg}",
                IFACES[(*this).iface].name
            ));
            E_FAIL
        }
    };
    if hr < 0 && trace() {
        eprintln!(
            "[host] {}::{member} failed: 0x{:08X} {}",
            IFACES[(*this).iface].name,
            hr as u32,
            crate::last_error()
        );
    }
    hr
}

// ----- foreign objects (implemented by the application) ----------------------------

/// A reference-counted pointer to an object the application implements.
pub struct Foreign {
    p: *mut c_void,
    pub iface: &'static str,
}

impl Foreign {
    /// Takes a new reference to `p`.
    ///
    /// # Safety
    /// `p` must be null or a live COM object.
    pub unsafe fn add_ref(p: *mut c_void, iface: &'static str) -> Option<Foreign> {
        if p.is_null() {
            return None;
        }
        let vt = *(p as *const *const usize);
        let add_ref: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vt.add(1));
        add_ref(p);
        Some(Foreign { p, iface })
    }

    pub fn as_ptr(&self) -> *mut c_void {
        self.p
    }

    /// Calls a member of this callback interface.
    pub fn call(&self, member: &str, args: &[Arg]) -> i32 {
        if trace() {
            eprintln!("[host] -> {}::{member}", self.iface);
        }
        unsafe { crate::abi::call(self.iface, member, self.p, args).unwrap_or(E_NOTIMPL) }
    }

    /// Calls raw vtable slot `slot` with the given typed function.
    ///
    /// # Safety
    /// `F` must be the slot's exact function-pointer type.
    pub unsafe fn slot<F: Copy>(&self, slot: usize) -> F {
        let vt = *(self.p as *const *const *const ());
        std::mem::transmute_copy::<*const (), F>(&*vt.add(slot))
    }
}

impl Clone for Foreign {
    fn clone(&self) -> Self {
        unsafe { Foreign::add_ref(self.p, self.iface).unwrap() }
    }
}

impl Drop for Foreign {
    fn drop(&mut self) {
        unsafe {
            let vt = *(self.p as *const *const usize);
            let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*vt.add(2));
            release(self.p);
        }
    }
}

unsafe impl Send for Foreign {}

/// Calls `QueryInterface` on any COM pointer.
///
/// # Safety
/// `p` must be a live COM object.
pub unsafe fn query_raw(p: *mut c_void, iid: &Guid, out: *mut *mut c_void) -> i32 {
    let vt = *(p as *const *const usize);
    let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        std::mem::transmute(*vt);
    qi(p, iid, out)
}

/// Writes `v` through an out pointer if it is not null.
///
/// # Safety
/// `p` must be null or valid for writes.
pub unsafe fn out<T>(p: *mut T, v: T) {
    if !p.is_null() {
        p.write(v);
    }
}
