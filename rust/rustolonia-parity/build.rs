//! Generates, from `rustolonia-sys/include/avalonia-rust-abi.h`:
//!
//! * `#[repr(C)]` mirrors of the ABI value structs, with field descriptors so
//!   the probe can print any of them;
//! * a table of every interface and its vtable slots (flattened, as in the
//!   header), each parameter classified as a value, an input pointer or an
//!   output pointer;
//! * `invoke`, which calls a slot through a function pointer of its exact C
//!   signature, so struct arguments are passed by value as the ABI requires.
//!
//! The probe drives every host through this table alone, so it never depends
//! on the Rust wrappers that one of the hosts is being compared against.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

struct Field {
    ty: String,
    name: String,
    count: Option<usize>,
}

struct Param {
    c_type: String,
    name: String,
}

struct Slot {
    name: String,
    index: usize,
    ret: String,
    params: Vec<Param>,
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let header = manifest.join("../rustolonia-sys/include/avalonia-rust-abi.h");
    println!("cargo:rerun-if-changed={}", header.display());
    let text = std::fs::read_to_string(&header).expect("read the ABI header");
    let structs = parse_structs(&text);
    let ifaces = parse_ifaces(&text);
    let out = generate(&structs, &ifaces);
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("abi_table.rs"), out).expect("write abi_table.rs");
}

fn parse_structs(text: &str) -> Vec<(String, Vec<Field>)> {
    let mut out = Vec::new();
    let mut current: Option<(String, Vec<Field>)> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("typedef struct ") {
            if let Some(name) = rest.strip_suffix(" {") {
                current = Some((name.to_string(), Vec::new()));
            }
            continue;
        }
        let Some((name, fields)) = current.as_mut() else {
            continue;
        };
        if t.starts_with('}') {
            out.push((name.clone(), std::mem::take(fields)));
            current = None;
            continue;
        }
        let Some(decl) = t.strip_suffix(';') else {
            continue;
        };
        let split = decl.rfind([' ', '*']).unwrap();
        let ty = decl[..=split].trim().to_string();
        let mut fname = decl[split + 1..].trim().to_string();
        let mut count = None;
        if let Some(open) = fname.find('[') {
            count = Some(fname[open + 1..fname.len() - 1].parse().unwrap());
            fname.truncate(open);
        }
        fields.push(Field {
            ty,
            name: fname,
            count,
        });
    }
    out
}

fn parse_ifaces(text: &str) -> Vec<(String, Vec<Slot>)> {
    let mut out = Vec::new();
    let mut current: Option<(String, Vec<Slot>)> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("struct ") {
            if let Some(name) = rest.strip_suffix("Vtbl {") {
                current = Some((name.trim().to_string(), Vec::new()));
                continue;
            }
        }
        if t == "};" {
            if let Some(i) = current.take() {
                out.push(i);
            }
            continue;
        }
        let Some((_, slots)) = current.as_mut() else {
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
        let mut params = Vec::new();
        for (i, p) in rest[pstart + 1..pend].split(',').enumerate() {
            if i == 0 {
                continue; // self
            }
            let p = p.trim();
            let split = p.rfind([' ', '*']).unwrap();
            params.push(Param {
                c_type: p[..=split].trim().to_string(),
                name: p[split + 1..].trim().to_string(),
            });
        }
        let index = t
            .rsplit("/* slot ")
            .next()
            .and_then(|s| s.trim_end_matches("*/").trim().parse().ok())
            .unwrap_or(slots.len());
        slots.push(Slot {
            name,
            index,
            ret,
            params,
        });
    }
    out
}

/// The Rust type of a C value type (struct field or by-value parameter).
fn rust_value_type(c: &str) -> String {
    match c {
        "int32_t" | "AvnHResult" => "i32".into(),
        "uint32_t" => "u32".into(),
        "int64_t" => "i64".into(),
        "uint16_t" => "u16".into(),
        "uint8_t" => "u8".into(),
        "double" => "f64".into(),
        c if c.ends_with('*') => "*mut c_void".into(),
        c => c.to_string(),
    }
}

/// `(mode, pointee)`: how the probe passes a parameter.
fn classify(c: &str) -> (&'static str, String) {
    let base = c.trim_start_matches("const ").trim();
    if let Some(pointee) = c.strip_suffix('*') {
        let pointee = pointee.trim();
        if pointee.ends_with('*') {
            return (
                "Out",
                pointee.trim_start_matches("const ").trim().to_string(),
            );
        }
        if c.starts_with("const ") || pointee.starts_with("IAvn") {
            return ("In", base.trim_end_matches('*').trim().to_string());
        }
        return ("Out", pointee.to_string());
    }
    ("Value", c.to_string())
}

fn generate(structs: &[(String, Vec<Field>)], ifaces: &[(String, Vec<Slot>)]) -> String {
    let mut o = String::new();
    o.push_str("// Generated by rustolonia-parity/build.rs from avalonia-rust-abi.h.\n\n");
    for (name, fields) in structs {
        let _ = writeln!(
            o,
            "#[repr(C)]\n#[derive(Clone, Copy)]\npub struct {name} {{"
        );
        for f in fields {
            let ty = rust_value_type(&f.ty);
            match f.count {
                Some(n) => {
                    let _ = writeln!(o, "    pub {}: [{ty}; {n}],", f.name);
                }
                None => {
                    let _ = writeln!(o, "    pub {}: {ty},", f.name);
                }
            }
        }
        o.push_str("}\n");
    }
    o.push_str("\npub static STRUCTS: &[StructDesc] = &[\n");
    for (name, fields) in structs {
        let _ = writeln!(
            o,
            "    StructDesc {{ name: {name:?}, size: std::mem::size_of::<{name}>(), fields: &["
        );
        for f in fields {
            let _ = writeln!(
                o,
                "        FieldDesc {{ name: {:?}, c_type: {:?}, offset: std::mem::offset_of!({name}, {}), count: {} }},",
                f.name,
                f.ty,
                f.name,
                f.count.unwrap_or(1)
            );
        }
        o.push_str("    ] },\n");
    }
    o.push_str("];\n\n");

    // Distinct call signatures, keyed by the Rust types of the arguments.
    let mut sigs: BTreeMap<Vec<String>, usize> = BTreeMap::new();
    let mut slot_sig = Vec::new();
    for (_, slots) in ifaces {
        for s in slots {
            let key: Vec<String> = s
                .params
                .iter()
                .map(|p| rust_value_type(&p.c_type))
                .collect();
            let next = sigs.len();
            let id = *sigs.entry(key).or_insert(next);
            slot_sig.push(id);
        }
    }

    o.push_str("pub static IFACES: &[IfaceDesc] = &[\n");
    let mut k = 0;
    for (name, slots) in ifaces {
        let _ = writeln!(o, "    IfaceDesc {{ name: {name:?}, slots: &[");
        for s in slots {
            let _ = write!(
                o,
                "        SlotDesc {{ name: {:?}, index: {}, ret: {:?}, sig: {}, params: &[",
                s.name, s.index, s.ret, slot_sig[k]
            );
            k += 1;
            for p in &s.params {
                let (mode, pointee) = classify(&p.c_type);
                let _ = write!(
                    o,
                    "ParamDesc {{ name: {:?}, c_type: {:?}, mode: Mode::{mode}, pointee: {:?} }}, ",
                    p.name, p.c_type, pointee
                );
            }
            o.push_str("] },\n");
        }
        o.push_str("    ] },\n");
    }
    o.push_str("];\n\n");

    o.push_str(
        "/// Calls a slot with its exact signature. `args[i]` is the pointer value\n\
         /// itself for a pointer parameter, and a pointer to the value otherwise.\n\
         #[allow(clippy::missing_safety_doc, clippy::too_many_lines)]\n\
         pub unsafe fn invoke(sig: usize, fp: *const c_void, this: *mut c_void, args: &[*mut c_void]) -> i32 {\n\
         \x20   match sig {\n",
    );
    for (key, id) in &sigs {
        let types: Vec<String> = key.clone();
        let fn_params: Vec<String> = std::iter::once("*mut c_void".to_string())
            .chain(types.iter().cloned())
            .collect();
        let call_args: Vec<String> = types
            .iter()
            .enumerate()
            .map(|(i, t)| {
                if t == "*mut c_void" {
                    format!("args[{i}]")
                } else {
                    format!("*(args[{i}] as *const {t})")
                }
            })
            .collect();
        let _ = writeln!(
            o,
            "        {id} => {{ let f: unsafe extern \"system\" fn({}) -> i32 = std::mem::transmute(fp); f(this{}{}) }}",
            fn_params.join(", "),
            if call_args.is_empty() { "" } else { ", " },
            call_args.join(", ")
        );
    }
    o.push_str("        _ => unreachable!(),\n    }\n}\n");
    o
}
