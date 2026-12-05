//! The ABI as declared by `avalonia-rust-abi.h`: value structs, interfaces and
//! their slots, plus calls through a slot of a live object.

#![allow(non_camel_case_types, dead_code)]

use std::ffi::c_void;

/// How a parameter is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// By value (an integer, a double or a struct).
    Value,
    /// A pointer the callee reads (a string, an interface, a GUID).
    In,
    /// A pointer the callee writes through.
    Out,
}

pub struct ParamDesc {
    pub name: &'static str,
    pub c_type: &'static str,
    pub mode: Mode,
    /// For `In`/`Out` pointers, the type pointed to (`IAvnControl*` for an
    /// out interface, `uint16_t*` for an out string, `int32_t`, ...); for
    /// values, the value type.
    pub pointee: &'static str,
}

pub struct SlotDesc {
    pub name: &'static str,
    pub index: usize,
    pub ret: &'static str,
    pub sig: usize,
    pub params: &'static [ParamDesc],
}

pub struct IfaceDesc {
    pub name: &'static str,
    pub slots: &'static [SlotDesc],
}

pub struct FieldDesc {
    pub name: &'static str,
    pub c_type: &'static str,
    pub offset: usize,
    pub count: usize,
}

pub struct StructDesc {
    pub name: &'static str,
    pub size: usize,
    pub fields: &'static [FieldDesc],
}

include!(concat!(env!("OUT_DIR"), "/abi_table.rs"));

pub fn iface(name: &str) -> Option<&'static IfaceDesc> {
    IFACES.iter().find(|i| i.name == name)
}

pub fn struct_desc(name: &str) -> Option<&'static StructDesc> {
    STRUCTS.iter().find(|s| s.name == name)
}

impl IfaceDesc {
    pub fn slot(&self, name: &str) -> Option<&'static SlotDesc> {
        self.slots.iter().find(|s| s.name == name)
    }
}

/// The size of a C value type, when the probe can hold one.
pub fn value_size(c_type: &str) -> Option<usize> {
    Some(match c_type {
        "int32_t" | "uint32_t" => 4,
        "int64_t" | "double" => 8,
        "uint16_t" => 2,
        "uint8_t" => 1,
        t if t.ends_with('*') => std::mem::size_of::<*mut c_void>(),
        t => struct_desc(t)?.size,
    })
}

/// A COM object pointer with the interface its vtable follows.
#[derive(Clone, Copy)]
pub struct Obj {
    pub ptr: *mut c_void,
    pub iface: &'static IfaceDesc,
}

impl Obj {
    unsafe fn fp(&self, index: usize) -> *const c_void {
        let vtbl = *(self.ptr as *const *const *const c_void);
        *vtbl.add(index)
    }

    /// Calls `slot` with prepared arguments (see [`invoke`]).
    pub unsafe fn call(&self, slot: &SlotDesc, args: &[*mut c_void]) -> i32 {
        invoke(slot.sig, self.fp(slot.index), self.ptr, args)
    }

    pub unsafe fn query(&self, iid: &[u8; 16]) -> *mut c_void {
        let qi: unsafe extern "system" fn(*mut c_void, *const u8, *mut *mut c_void) -> i32 =
            std::mem::transmute(self.fp(0));
        // `AvnGuid` starts with a `uint32_t`: pass it 4-byte aligned.
        #[repr(C, align(8))]
        struct Aligned([u8; 16]);
        let iid = Aligned(*iid);
        let mut out = std::ptr::null_mut();
        if qi(self.ptr, iid.0.as_ptr(), &mut out) < 0 {
            return std::ptr::null_mut();
        }
        out
    }

    pub unsafe fn release(&self) {
        release_raw(self.ptr);
    }
}

pub unsafe fn release_raw(ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    let vtbl = *(ptr as *const *const *const c_void);
    let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
    release(ptr);
}

/// Parses `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX` into the `AvnGuid` byte layout.
pub fn parse_iid(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok();
    let mut out = [0u8; 16];
    let d1 = u32::from_str_radix(&hex[0..8], 16).ok()?;
    let d2 = u16::from_str_radix(&hex[8..12], 16).ok()?;
    let d3 = u16::from_str_radix(&hex[12..16], 16).ok()?;
    out[0..4].copy_from_slice(&d1.to_ne_bytes());
    out[4..6].copy_from_slice(&d2.to_ne_bytes());
    out[6..8].copy_from_slice(&d3.to_ne_bytes());
    for i in 0..8 {
        out[8 + i] = byte(8 + i)?;
    }
    Some(out)
}
