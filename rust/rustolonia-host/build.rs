//! Generates the host side of the generated ABI from
//! `rustolonia-sys/include/avalonia-rust-abi.h`: one vtable per interface whose
//! slots are thunks that marshal their arguments into `Arg` values and call the
//! generic dispatcher, plus typed callers for the small callback interfaces the
//! Rust application implements (event handlers, filters, templates, commands).

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::PathBuf;

struct Slot {
    ret: String,
    name: String,
    params: Vec<(String, String)>,
}

struct Iface {
    name: String,
    slots: Vec<Slot>,
}

fn main() {
    // `desktop`: the targets with native file dialogs (`rfd`).
    println!("cargo::rustc-check-cfg=cfg(desktop)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
    if !matches!(os.as_str(), "android" | "ios") && !family.split(',').any(|f| f == "wasm") {
        println!("cargo:rustc-cfg=desktop");
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    // The header ships in rustolonia-sys, which reports its path; this also
    // works when the crates come from a registry rather than this repository.
    let header = PathBuf::from(
        std::env::var_os("DEP_RUSTOLONIA_HOST_ABI_HEADER")
            .expect("rustolonia-sys reports its ABI header (DEP_RUSTOLONIA_HOST_ABI_HEADER)"),
    );
    println!("cargo:rerun-if-changed={}", header.display());
    let text = std::fs::read_to_string(&header).expect("read ABI header");
    let hand = manifest.join("hand-abi.h");
    println!("cargo:rerun-if-changed={}", hand.display());
    let mut ifaces = parse_ifaces(&text);
    ifaces.extend(parse_ifaces(
        &std::fs::read_to_string(&hand).expect("read hand-abi.h"),
    ));
    let iids = parse_iids(&text);
    let out = generate(&ifaces, &iids);
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("abi.rs"), out).expect("write abi.rs");
}

fn parse_ifaces(text: &str) -> Vec<Iface> {
    let mut out = Vec::new();
    let mut current: Option<Iface> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("struct ") {
            if let Some(name) = rest.strip_suffix("Vtbl {") {
                current = Some(Iface {
                    name: name.trim().to_string(),
                    slots: Vec::new(),
                });
                continue;
            }
        }
        if t == "};" {
            if let Some(i) = current.take() {
                out.push(i);
            }
            continue;
        }
        let Some(iface) = current.as_mut() else {
            continue;
        };
        // RET (AVN_CALL *name)(Self* self, params); /* slot N */
        let Some(open) = t.find("(AVN_CALL *") else {
            continue;
        };
        let ret = t[..open].trim().to_string();
        let rest = &t[open + "(AVN_CALL *".len()..];
        let close = rest.find(')').unwrap();
        let name = rest[..close].to_string();
        let rest = &rest[close + 1..];
        let pstart = rest.find('(').unwrap();
        let pend = rest.rfind(");").unwrap();
        let plist = &rest[pstart + 1..pend];
        let mut params = Vec::new();
        for (i, p) in plist.split(',').enumerate() {
            if i == 0 {
                continue; // self
            }
            let p = p.trim();
            let split = p.rfind(|c: char| c == ' ' || c == '*').unwrap();
            let (ty, pname) = p.split_at(split + 1);
            params.push((ty.trim().to_string(), pname.trim().to_string()));
        }
        iface.slots.push(Slot { ret, name, params });
    }
    out
}

fn parse_iids(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("static const AvnGuid ") else {
            continue;
        };
        let name = rest.split_whitespace().next().unwrap().to_string();
        let mut body = rest.to_string();
        while !body.contains("};") {
            body.push_str(lines.next().unwrap());
        }
        let eq = body.find('=').unwrap();
        let nums: Vec<String> = body[eq + 1..]
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| s.starts_with("0x") || s.starts_with("0X"))
            .map(str::to_string)
            .collect();
        if nums.len() == 11 {
            let lit = format!(
                "Guid {{ data1: {}, data2: {}, data3: {}, data4: [{}] }}",
                nums[0],
                nums[1],
                nums[2],
                nums[3..].join(", ")
            );
            let key = name
                .trim_end_matches("_IID")
                .replace('_', "")
                .to_ascii_uppercase();
            out.insert(key, lit);
        }
    }
    out
}

/// (rust type, Arg constructor) for a C parameter type.
fn map_type(c: &str) -> (String, String) {
    let c = c.trim();
    let simple = |rt: &str, ctor: &str| (rt.to_string(), ctor.to_string());
    match c {
        "int32_t" => simple("i32", "Arg::I32"),
        "int32_t*" => simple("*mut i32", "Arg::OutI32"),
        "int64_t" => simple("i64", "Arg::I64"),
        "uint32_t" => simple("u32", "|v: u32| Arg::I64(v as i64)"),
        "u8*" => simple("*mut u8", "|p: *mut u8| Arg::OutPtr(p as _)"),
        "int64_t*" => simple("*mut i64", "Arg::OutI64"),
        "double" => simple("f64", "Arg::F64"),
        "double*" => simple("*mut f64", "Arg::OutF64"),
        "uint16_t" => simple("u16", "Arg::Char"),
        "uint16_t*" => simple("*mut u16", "Arg::OutChar"),
        "uint16_t**" => simple("*mut *mut u16", "Arg::OutStr"),
        "const uint16_t*" => simple("*const u16", "Arg::Str"),
        "const uint16_t**" => simple("*mut *const u16", "Arg::OutConstStr"),
        "void**" => simple("*mut *mut c_void", "Arg::OutPtr"),
        "const AvnGuid*" => simple("*const Guid", "Arg::Guid"),
        _ => {
            if let Some(i) = c.strip_prefix("IAvn") {
                if let Some(base) = i.strip_suffix("**") {
                    return (
                        "*mut *mut c_void".to_string(),
                        format!("|p| Arg::OutIface(p, \"IAvn{base}\")"),
                    );
                }
                if let Some(base) = i.strip_suffix('*') {
                    return (
                        "*mut c_void".to_string(),
                        format!("|p| Arg::Iface(p, \"IAvn{base}\")"),
                    );
                }
            }
            if let Some(s) = c.strip_prefix("Avn") {
                if let Some(base) = s.strip_suffix('*') {
                    return (format!("*mut Avn{base}"), format!("Arg::Out{base}"));
                }
                return (format!("Avn{s}"), format!("Arg::{s}"));
            }
            panic!("unmapped ABI type {c}");
        }
    }
}

/// Expression extracting a value of C type `c` from `args[i]`.
fn extract(c: &str, i: usize) -> String {
    let c = c.trim();
    match c {
        "int32_t" => format!("args[{i}].i32()"),
        "int64_t" => format!("args[{i}].i64()"),
        "uint32_t" => format!("args[{i}].i64() as u32"),
        "double" => format!("args[{i}].f64()"),
        "uint16_t" => format!("args[{i}].char()"),
        "const uint16_t*" => format!("args[{i}].str_ptr()"),
        _ if c.ends_with('*') => format!("args[{i}].ptr() as _"),
        _ if c.starts_with("Avn") => format!("args[{i}].{}()", snake(&c[3..])),
        _ => panic!("cannot extract {c}"),
    }
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn generate(ifaces: &[Iface], iids: &HashMap<String, String>) -> String {
    let mut out = String::new();
    out.push_str("// Generated by rustolonia-host/build.rs from avalonia-rust-abi.h.\n");
    out.push_str("#[allow(unused_imports)] use std::ffi::c_void;\n");
    out.push_str("#[allow(unused_imports)] use rustolonia_sys::*;\n");
    out.push_str("use crate::com::{Arg, ComObj, Slot, IfaceDesc};\n\n");

    // Thunks deduplicated by (member, signature).
    let mut thunks: BTreeMap<String, usize> = BTreeMap::new();
    let mut thunk_code = String::new();
    let mut vtables = String::new();
    let mut descs = String::new();
    let mut member_lists = String::new();
    for (ii, iface) in ifaces.iter().enumerate() {
        let mut slots = Vec::new();
        for (si, slot) in iface.slots.iter().enumerate() {
            match si {
                0 => {
                    slots.push("crate::com::query_interface as *const ()".to_string());
                    continue;
                }
                1 => {
                    slots.push("crate::com::add_ref as *const ()".to_string());
                    continue;
                }
                2 => {
                    slots.push("crate::com::release as *const ()".to_string());
                    continue;
                }
                _ => {}
            }
            assert_eq!(slot.ret, "AvnHResult", "{}::{}", iface.name, slot.name);
            let sig: Vec<String> = slot.params.iter().map(|(t, _)| t.clone()).collect();
            let key = format!("{}|{}", slot.name, sig.join(","));
            let next = thunks.len();
            let id = *thunks.entry(key).or_insert_with(|| {
                let mut params = String::new();
                let mut args = String::new();
                for (pi, (ty, _)) in slot.params.iter().enumerate() {
                    let (rt, ctor) = map_type(ty);
                    write!(params, ", a{pi}: {rt}").unwrap();
                    if ctor.starts_with('|') {
                        write!(args, "({ctor})(a{pi}), ").unwrap();
                    } else {
                        write!(args, "{ctor}(a{pi}), ").unwrap();
                    }
                }
                writeln!(
                    thunk_code,
                    "unsafe extern \"system\" fn th{next}(this: *mut ComObj{params}) -> i32 {{ crate::com::invoke(this, \"{}\", &mut [{args}]) }}",
                    slot.name
                )
                .unwrap();
                next
            });
            slots.push(format!("th{id} as *const ()"));
        }
        writeln!(
            vtables,
            "static VT{ii}: [Slot; {}] = [{}];",
            slots.len(),
            slots
                .iter()
                .map(|s| format!("Slot({s})"))
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
        writeln!(
            member_lists,
            "static M{ii}: [&str; {}] = [{}];",
            iface.slots.len(),
            iface
                .slots
                .iter()
                .map(|s| format!("\"{}\"", s.name))
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
        let key = iface.name.to_ascii_uppercase();
        let iid = iids.get(&key).cloned().unwrap_or_else(|| {
            format!(
                "<rustolonia_sys::{} as rustolonia_sys::ComInterface>::IID",
                iface.name
            )
        });
        writeln!(
            descs,
            "    IfaceDesc {{ name: \"{}\", iid: {iid}, vtbl: &VT{ii}, members: &M{ii} }},",
            iface.name
        )
        .unwrap();
    }
    out.push_str(&thunk_code);
    out.push_str(&vtables);
    out.push_str(&member_lists);
    writeln!(
        out,
        "pub static IFACES: [IfaceDesc; {}] = [\n{descs}];",
        ifaces.len()
    )
    .unwrap();

    // Callers for the small interfaces the application implements.
    let mut callers = String::new();
    let mut params_table = String::new();
    for iface in ifaces {
        let is_callback = iface.slots.len() <= 16
            && !iface.name.ends_with("Statics")
            && !iface.name.ends_with("List")
            && !iface.name.ends_with("Args");
        if !is_callback {
            continue;
        }
        for (si, slot) in iface.slots.iter().enumerate().skip(3) {
            let mut types = vec!["*mut c_void".to_string()];
            let mut call_args = vec!["p".to_string()];
            for (pi, (ty, _)) in slot.params.iter().enumerate() {
                types.push(map_type(ty).0);
                call_args.push(extract(ty, pi));
            }
            writeln!(
                callers,
                "        (\"{}\", \"{}\") => {{ {}let f: unsafe extern \"system\" fn({}) -> i32 = std::mem::transmute(*(*(p as *const *const *const ())).add({si})); Some(f({})) }}",
                iface.name,
                slot.name,
                if slot.params.is_empty() { String::new() } else { format!("if args.len() < {} {{ return Some(E_INVALIDARG); }} ", slot.params.len()) },
                types.join(", "),
                call_args.join(", ")
            )
            .unwrap();
            writeln!(
                params_table,
                "        (\"{}\", \"{}\") => &[{}],",
                iface.name,
                slot.name,
                slot.params
                    .iter()
                    .map(|(t, n)| format!("(\"{n}\", \"{t}\")"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        "/// Calls `member` of a callback interface implemented by the application.\n\
         /// # Safety\n/// `p` must point to a live `iface` object.\n\
         pub unsafe fn call(iface: &str, member: &str, p: *mut c_void, args: &[Arg]) -> Option<i32> {{\n    match (iface, member) {{\n{callers}        _ => None,\n    }}\n}}\n"
    )
    .unwrap();
    writeln!(
        out,
        "/// Parameter names and C types of a callback member.\npub fn params(iface: &str, member: &str) -> &'static [(&'static str, &'static str)] {{\n    match (iface, member) {{\n{params_table}        _ => &[],\n    }}\n}}"
    )
    .unwrap();
    out
}
