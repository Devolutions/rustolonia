//! Drives every projected interface of one host through the ABI and records
//! what it observes: defaults, set-then-read results, side effects on other
//! properties, method and event results, and (for the Rust host) how each
//! call was routed.

use crate::abi::{self, IfaceDesc, Mode, Obj, SlotDesc};
use crate::ir::Ir;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::ptr;

/// What the probe needs from the loaded host.
pub struct Env<'a> {
    pub ir: &'a Ir,
    pub factory: Obj,
    /// The host's message for the last failure.
    pub last_error: &'a dyn Fn() -> Option<String>,
    /// How the last call was routed (Rust host only).
    pub route: &'a dyn Fn() -> Option<&'static str>,
    pub filter: &'a [String],
    pub effects: bool,
    /// A reference run whose sent values are replayed, so both hosts get
    /// exactly the same input.
    pub like: Option<&'a Value>,
}

/// Slots on a projected object that are about its identity, not its state.
const IDENTITY: &[&str] = &["get_object_id", "get_lifetime_token"];

/// Methods the probe does not call: they open windows or popups,
/// block, or end the process.
const UNSAFE_METHODS: &[&str] = &[
    "show",
    "show_dialog",
    "close",
    "hide",
    "activate",
    "begin_move_drag",
    "begin_resize_drag",
    "open",
    "start",
    "run",
    "shutdown",
    "print",
    "capture",
];

/// An argument buffer kept alive for the duration of a call.
enum Held {
    Bytes(Vec<u64>),
    Utf16(Vec<u16>),
    Object(*mut c_void),
    Null,
}

impl Held {
    /// The value passed for a parameter of `mode`.
    fn arg(&mut self, mode: Mode) -> *mut c_void {
        match (self, mode) {
            (Held::Bytes(b), _) => b.as_mut_ptr().cast(),
            (Held::Utf16(s), _) => s.as_mut_ptr().cast(),
            (Held::Object(p), _) => *p,
            (Held::Null, _) => ptr::null_mut(),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Held::Object(p) = self {
            unsafe { abi::release_raw(*p) };
        }
    }
}

fn buffer(c_type: &str) -> Vec<u64> {
    let size = abi::value_size(c_type).unwrap_or(64);
    vec![0u64; size.div_ceil(8).max(1)]
}

fn hex(hr: i32) -> String {
    format!("0x{:08X}", hr as u32)
}

pub fn hr_json(hr: i32) -> Value {
    json!(hex(hr))
}

impl Env<'_> {
    fn note(&self, entry: &mut Map<String, Value>, hr: i32) {
        entry.insert("hr".into(), hr_json(hr));
        if let Some(route) = (self.route)() {
            entry.insert("route".into(), json!(route));
        }
        if hr < 0 {
            if let Some(e) = (self.last_error)() {
                entry.insert("error".into(), json!(e));
            }
        }
    }

    fn wanted(&self, name: &str) -> bool {
        self.filter.is_empty() || self.filter.iter().any(|f| name.eq_ignore_ascii_case(f))
    }

    // ----- reading values ---------------------------------------------------------------

    /// Decodes an out value of C type `ty` from `buf`, taking ownership of
    /// strings and interfaces the host returned. `deep` names the runtime
    /// class of returned objects (costly).
    unsafe fn decode(&self, ty: &str, buf: *const u8, deep: bool) -> Value {
        match ty {
            "int32_t" => json!(*(buf as *const i32)),
            "uint32_t" => json!(*(buf as *const u32)),
            "int64_t" => json!(*(buf as *const i64)),
            "uint8_t" => json!(*buf),
            "uint16_t" => json!(char::from_u32(*(buf as *const u16) as u32)
                .map(String::from)
                .unwrap_or_default()),
            "double" => number(*(buf as *const f64)),
            "uint16_t*" | "const uint16_t*" => {
                let p = *(buf as *const *mut u16);
                let v = read_utf16(p);
                if ty == "uint16_t*" {
                    rustolonia_sys::free_utf16(p);
                }
                v
            }
            "void*" => json!(!(*(buf as *const *mut c_void)).is_null()),
            "AvnVariant" => self.decode_variant(buf),
            t if t.starts_with("IAvn") && t.ends_with('*') => {
                let p = *(buf as *const *mut c_void);
                self.describe_object(p, t.trim_end_matches('*'), deep)
            }
            t => match abi::struct_desc(t) {
                Some(desc) => {
                    let mut m = Map::new();
                    for f in desc.fields {
                        let step = abi::value_size(f.c_type).unwrap_or(0);
                        let field = buf.add(f.offset);
                        let v = if f.count == 1 {
                            self.decode(f.c_type, field, deep)
                        } else {
                            Value::Array(
                                (0..f.count)
                                    .map(|i| self.decode(f.c_type, field.add(i * step), deep))
                                    .collect(),
                            )
                        };
                        m.insert(f.name.into(), v);
                    }
                    Value::Object(m)
                }
                None => json!(format!("<{t}>")),
            },
        }
    }

    unsafe fn decode_variant(&self, buf: *const u8) -> Value {
        let v = &*(buf as *const abi::AvnVariant);
        match v.tag {
            0 => Value::Null,
            1 => {
                let p = v.utf16 as *mut u16;
                let s = read_utf16(p);
                rustolonia_sys::free_utf16(p);
                json!({ "string": s })
            }
            2 => json!({ "i32": v.i32 }),
            3 => json!({ "f64": number(v.f64) }),
            4 => json!({ "bool": v.i32 != 0 }),
            t => json!({ "tag": t }),
        }
    }

    /// `null`, or what a returned object is; releases it.
    unsafe fn describe_object(&self, p: *mut c_void, declared: &str, deep: bool) -> Value {
        if p.is_null() {
            return Value::Null;
        }
        let mut m = Map::new();
        let declared_desc = abi::iface(declared);
        if let Some(desc) = declared_desc {
            let obj = Obj {
                ptr: p,
                iface: desc,
            };
            if let Some(slot) = desc.slot("get_count").filter(|s| s.params.len() == 1) {
                let mut n = 0i32;
                if obj.call(slot, &[(&mut n as *mut i32).cast()]) >= 0 {
                    m.insert("count".into(), json!(n));
                    // A string list (`Classes`): its strings, sorted, so
                    // two lists with the same count still differ by name.
                    if declared == "IAvnStringList" && n > 0 {
                        if let Some(at) = desc.slot("get_at").filter(|s| s.params.len() == 2) {
                            let mut items = Vec::new();
                            for i in 0..n.min(32) {
                                let mut i = i;
                                let mut text: *mut u16 = std::ptr::null_mut();
                                if obj.call(
                                    at,
                                    &[
                                        (&mut i as *mut i32).cast(),
                                        (&mut text as *mut *mut u16).cast(),
                                    ],
                                ) >= 0
                                {
                                    if let Some(s) = read_utf16(text).as_str() {
                                        items.push(s.to_string());
                                    }
                                    rustolonia_sys::free_utf16(text);
                                }
                            }
                            items.sort();
                            m.insert("items".into(), json!(items));
                        }
                    }
                }
            }
            // A value object (a brush, a geometry) rather than a control:
            // its scalar state is what tells two of them apart.
            if self.ir.iid(declared).is_none() {
                for s in desc.slots.iter().filter(|s| {
                    s.name.starts_with("get_")
                        && s.name != "get_count"
                        && s.params.len() == 1
                        && s.params[0].mode == Mode::Out
                        && !s.params[0].pointee.starts_with("IAvn")
                }) {
                    let v = self.read(&obj, s, None, false);
                    if let Some(value) = v.get("value") {
                        m.insert(s.name[4..].to_string(), value.clone());
                    }
                }
            }
        }
        if deep {
            m.insert("class".into(), json!(self.runtime_class(p, declared)));
        } else {
            m.insert("object".into(), json!(declared));
        }
        abi::release_raw(p);
        Value::Object(m)
    }

    /// The most derived projected class `p` implements.
    unsafe fn runtime_class(&self, p: *mut c_void, declared: &str) -> String {
        let probe = Obj {
            ptr: p,
            iface: abi::iface(declared).unwrap_or(&abi::IFACES[0]),
        };
        let mut best: Option<(usize, &str)> = None;
        for name in self.ir.class_names() {
            let Some(desc) = abi::iface(name) else {
                continue;
            };
            let Some(iid) = self.ir.iid(name).and_then(abi::parse_iid) else {
                continue;
            };
            let q = probe.query(&iid);
            if q.is_null() {
                continue;
            }
            abi::release_raw(q);
            if best.is_none_or(|(n, _)| desc.slots.len() > n) {
                best = Some((desc.slots.len(), desc.name));
            }
        }
        best.map_or_else(|| declared.to_string(), |(_, n)| n.to_string())
    }

    // ----- calls --------------------------------------------------------------------------

    /// Calls a getter-shaped slot (`get_x(out)` or a statics `get_x(target, out)`).
    unsafe fn read(
        &self,
        obj: &Obj,
        slot: &SlotDesc,
        target: Option<*mut c_void>,
        deep: bool,
    ) -> Value {
        let out = slot.params.last().unwrap();
        let mut buf = buffer(out.pointee);
        let mut args: Vec<*mut c_void> = Vec::new();
        if let Some(t) = target {
            args.push(t);
        }
        args.push(buf.as_mut_ptr().cast());
        let hr = obj.call(slot, &args);
        let mut entry = Map::new();
        self.note(&mut entry, hr);
        if hr >= 0 {
            entry.insert(
                "value".into(),
                self.decode(out.pointee, buf.as_ptr().cast(), deep),
            );
        }
        Value::Object(entry)
    }

    /// Creates an object through a factory slot (`create_x(out)`).
    unsafe fn create(&self, slot: &SlotDesc) -> (i32, *mut c_void) {
        let mut p: *mut c_void = ptr::null_mut();
        let hr = self
            .factory
            .call(slot, &[(&mut p as *mut *mut c_void).cast()]);
        (hr, p)
    }

    fn factory_slot_for(&self, iface: &str) -> Option<&'static SlotDesc> {
        let stem = crate::ir::snake(iface.strip_prefix("IAvn").unwrap_or(iface));
        self.factory
            .iface
            .slot(&format!("create_{stem}"))
            .filter(|s| s.params.len() == 1 && s.params[0].mode == Mode::Out)
    }

    /// A fresh object of `iface`, if the factory makes them.
    unsafe fn fresh(&self, iface: &str) -> Option<Obj> {
        let slot = self.factory_slot_for(iface)?;
        let (hr, p) = self.create(slot);
        let desc = abi::iface(iface);
        match desc {
            Some(desc) if hr >= 0 && !p.is_null() => Some(Obj {
                ptr: p,
                iface: desc,
            }),
            _ => {
                abi::release_raw(p);
                None
            }
        }
    }

    /// A solid colour brush from the factory.
    unsafe fn brush(&self) -> *mut c_void {
        let Some(slot) = self.factory.iface.slot("create_solid_color_brush") else {
            return ptr::null_mut();
        };
        let mut color = abi::AvnColor { argb: 0xFF33_6699 };
        let mut opacity = 1.0f64;
        let mut out: *mut c_void = ptr::null_mut();
        let args = [
            (&mut color as *mut abi::AvnColor).cast(),
            (&mut opacity as *mut f64).cast(),
            (&mut out as *mut *mut c_void).cast(),
        ];
        if self.factory.call(slot, &args) < 0 {
            return ptr::null_mut();
        }
        out
    }

    // ----- sample values ------------------------------------------------------------------

    /// A value for a setter parameter: the one the reference run sent when
    /// replaying (`like`), otherwise one that differs from `current` (the
    /// getter's reading). Returns the argument and the value as reported.
    unsafe fn sample(
        &self,
        section: &str,
        iface: &str,
        slot: &str,
        p: &abi::ParamDesc,
        current: &Value,
        hint: Option<&Value>,
    ) -> Option<(Held, Value)> {
        let replay = self
            .like
            .and_then(|l| l[section][iface]["members"][slot].get("sent"))
            .cloned();
        let sent = match replay {
            Some(v) => v,
            None => self.choose(p, current, hint)?,
        };
        let held = self.encode(p, &sent)?;
        Some((held, sent))
    }

    /// A value different from `current`, guided by the IR type.
    unsafe fn choose(
        &self,
        p: &abi::ParamDesc,
        current: &Value,
        hint: Option<&Value>,
    ) -> Option<Value> {
        let managed = hint
            .and_then(|h| h["managedTypeName"].as_str())
            .unwrap_or("");
        let kind = hint.and_then(|h| h["kind"].as_str()).unwrap_or("");
        let name = hint.and_then(|h| h["name"].as_str()).unwrap_or("");
        if p.mode == Mode::In {
            return Some(if p.pointee == "uint16_t" {
                json!(sample_text(managed, name, current.as_str()))
            } else if p.pointee == "IAvnBrush" || kind == "Brush" {
                json!({ "brush": "#FF336699" })
            } else if self.factory_slot_for(p.pointee).is_some() {
                json!({ "class": p.pointee })
            } else {
                // Callback interfaces the application implements: clear them.
                Value::Null
            });
        }
        Some(match p.c_type {
            "int32_t" => {
                let cur = current.as_i64().unwrap_or(0) as i32;
                json!(if kind == "Bool" || kind == "NullableBool" {
                    i32::from(cur == 0)
                } else if let Some(e) = self.ir.enum_of(managed) {
                    next_enum(e, cur)
                } else if cur <= 0 {
                    2
                } else {
                    cur + 1
                })
            }
            "int64_t" => json!(current.as_i64().unwrap_or(0) + 10_000_000),
            "uint16_t" => json!(if current.as_str() == Some("x") {
                "*"
            } else {
                "x"
            }),
            "double" => json!(match current.as_f64() {
                None => 40.0,
                Some(c) if c > 0.0 && c <= 1.0 => c / 2.0,
                Some(c) => c + 7.0,
            }),
            "AvnVariant" => json!({ "string": "probe" }),
            t => {
                let desc = abi::struct_desc(t)?;
                let mut b = buffer(t);
                let mut counter = 0.0;
                fill_struct(desc, b.as_mut_ptr().cast(), &mut counter)?;
                self.decode(t, b.as_ptr().cast(), false)
            }
        })
    }

    /// The argument for `p` carrying `v` (as `choose` or a reference run
    /// reported it).
    unsafe fn encode(&self, p: &abi::ParamDesc, v: &Value) -> Option<Held> {
        if p.mode == Mode::In {
            if v.is_null() {
                return Some(Held::Null);
            }
            if p.pointee == "uint16_t" {
                let mut s: Vec<u16> = v.as_str()?.encode_utf16().collect();
                s.push(0);
                return Some(Held::Utf16(s));
            }
            if v.get("brush").is_some() {
                return Some(Held::Object(self.brush()));
            }
            let class = v.get("class")?.as_str()?;
            return self.fresh(class).map(|o| Held::Object(o.ptr));
        }
        let mut b = buffer(p.c_type);
        encode_into(p.c_type, v, b.as_mut_ptr().cast())?;
        Some(Held::Bytes(b))
    }

    // ----- probing ------------------------------------------------------------------------

    /// Probes every class the control factory creates, then every statics
    /// interface it exposes.
    pub unsafe fn run(&self) -> Value {
        let mut types = BTreeMap::new();
        let mut statics = BTreeMap::new();
        for slot in self.factory.iface.slots {
            let [p] = slot.params else { continue };
            if p.mode != Mode::Out {
                continue;
            }
            let iface = p.pointee.trim_end_matches('*');
            let Some(desc) = abi::iface(iface) else {
                continue;
            };
            if !self.wanted(iface) {
                continue;
            }
            if slot.name.starts_with("create_") {
                eprintln!("probing {iface}");
                types.insert(iface.to_string(), self.probe_class(slot, desc));
            } else if slot.name.ends_with("_statics") {
                eprintln!("probing {iface}");
                statics.insert(iface.to_string(), self.probe_statics(slot, desc));
            }
        }
        json!({ "types": types, "statics": statics })
    }

    unsafe fn probe_class(&self, create: &SlotDesc, desc: &'static IfaceDesc) -> Value {
        let mut result = Map::new();
        let (hr, p) = self.create(create);
        let mut c = Map::new();
        self.note(&mut c, hr);
        result.insert("create".into(), Value::Object(c));
        if hr < 0 || p.is_null() {
            return Value::Object(result);
        }
        let obj = Obj {
            ptr: p,
            iface: desc,
        };

        let getters: Vec<&SlotDesc> = desc
            .slots
            .iter()
            .filter(|s| {
                s.name.starts_with("get_")
                    && !IDENTITY.contains(&s.name)
                    && s.params.len() == 1
                    && s.params[0].mode == Mode::Out
            })
            .collect();
        let mut members = BTreeMap::new();

        // Defaults, read twice on two objects to find values that vary.
        let baseline: HashMap<&str, Value> = getters
            .iter()
            .map(|g| (g.name, self.read(&obj, g, None, true)))
            .collect();
        let mut volatile = HashSet::new();
        if let Some(second) = self.fresh(desc.name) {
            for g in &getters {
                let again = self.read(&second, g, None, true);
                if again.get("value") != baseline[g.name].get("value") {
                    volatile.insert(g.name);
                }
            }
            second.release();
        }
        for g in &getters {
            let mut v = baseline[g.name].clone();
            if volatile.contains(g.name) {
                v["volatile"] = json!(true);
            }
            v["kind"] = json!("get");
            members.insert(g.name.to_string(), v);
        }
        // Cheap snapshot (no runtime class lookups) for side effects.
        let snapshot = |o: &Obj| -> HashMap<&'static str, Value> {
            getters
                .iter()
                .filter(|g| !volatile.contains(g.name))
                .map(|g| {
                    (
                        g.name,
                        self.read(o, g, None, false)
                            .get("value")
                            .cloned()
                            .unwrap_or(Value::Null),
                    )
                })
                .collect()
        };
        let reference = if self.effects {
            snapshot(&obj)
        } else {
            HashMap::new()
        };

        for slot in desc.slots {
            let entry = if slot.name.starts_with("set_") && slot.params.len() == 1 {
                self.probe_setter(desc, slot, &baseline, &reference, &snapshot)
            } else if slot.name.starts_with("advise_") && slot.params.len() == 2 {
                self.probe_event(&obj, desc, slot)
            } else if slot.index < 3
                || slot.name.starts_with("get_")
                || slot.name.starts_with("unadvise_")
                || slot.name.starts_with("set_")
            {
                continue;
            } else {
                self.probe_method(desc, slot)
            };
            members.insert(slot.name.to_string(), entry);
        }
        obj.release();
        result.insert("members".into(), json!(members));
        Value::Object(result)
    }

    #[allow(clippy::type_complexity)]
    unsafe fn probe_setter(
        &self,
        desc: &'static IfaceDesc,
        slot: &SlotDesc,
        baseline: &HashMap<&str, Value>,
        reference: &HashMap<&'static str, Value>,
        snapshot: &dyn Fn(&Obj) -> HashMap<&'static str, Value>,
    ) -> Value {
        let stem = &slot.name[4..];
        let getter_name = format!("get_{stem}");
        let getter = desc.slot(&getter_name).filter(|g| g.params.len() == 1);
        let current = baseline
            .get(getter_name.as_str())
            .and_then(|v| v.get("value"))
            .cloned()
            .unwrap_or(Value::Null);
        let member = crate::ir::Ir::member(self.ir, desc.name, slot.name);
        let hint = member.as_ref().map(|m| m.json);
        let p = &slot.params[0];
        let mut entry = Map::new();
        entry.insert("kind".into(), json!("set"));
        let Some(obj) = self.fresh(desc.name) else {
            entry.insert("skipped".into(), json!("no fresh object"));
            return Value::Object(entry);
        };
        let Some((mut held, sent)) = self.sample("types", desc.name, slot.name, p, &current, hint)
        else {
            entry.insert(
                "skipped".into(),
                json!(format!("no sample value for {}", p.c_type)),
            );
            obj.release();
            return Value::Object(entry);
        };
        let hr = obj.call(slot, &[held.arg(p.mode)]);
        self.note(&mut entry, hr);
        entry.insert("sent".into(), sent);
        if let Some(g) = getter {
            entry.insert("readback".into(), self.read(&obj, g, None, true));
        }
        if self.effects && hr >= 0 {
            let after = snapshot(&obj);
            let mut effects = BTreeMap::new();
            for (name, before) in reference {
                if *name == getter_name.as_str() {
                    continue;
                }
                let now = after.get(name).cloned().unwrap_or(Value::Null);
                if &now != before {
                    effects.insert(name.to_string(), json!({ "from": before, "to": now }));
                }
            }
            if !effects.is_empty() {
                entry.insert("effects".into(), json!(effects));
            }
        }
        drop(held);
        obj.release();
        Value::Object(entry)
    }

    unsafe fn probe_event(&self, obj: &Obj, desc: &IfaceDesc, slot: &SlotDesc) -> Value {
        let mut entry = Map::new();
        entry.insert("kind".into(), json!("event"));
        if cfg!(target_arch = "x86") {
            entry.insert("skipped".into(), json!("callee-cleanup calling convention"));
            return Value::Object(entry);
        }
        let iid = self
            .ir
            .member(desc.name, slot.name)
            .and_then(|m| m.json["handlerInterfaceIid"].as_str())
            .and_then(abi::parse_iid);
        let Some(iid) = iid else {
            entry.insert("skipped".into(), json!("handler interface not in the IR"));
            return Value::Object(entry);
        };
        let mut token = 0i64;
        let handler = crate::handler::new(iid);
        let hr = obj.call(slot, &[handler, (&mut token as *mut i64).cast()]);
        self.note(&mut entry, hr);
        if hr >= 0 {
            let unadvise = format!("un{}", slot.name);
            if let Some(u) = obj.iface.slot(&unadvise) {
                let uhr = obj.call(u, &[(&mut token as *mut i64).cast()]);
                entry.insert("unadviseHr".into(), hr_json(uhr));
            }
        }
        Value::Object(entry)
    }

    unsafe fn probe_method(&self, desc: &'static IfaceDesc, slot: &SlotDesc) -> Value {
        let mut entry = Map::new();
        entry.insert("kind".into(), json!("method"));
        if UNSAFE_METHODS.iter().any(|u| slot.name.starts_with(u)) {
            entry.insert("skipped".into(), json!("not called by the probe"));
            return Value::Object(entry);
        }
        let Some(obj) = self.fresh(desc.name) else {
            entry.insert("skipped".into(), json!("no fresh object"));
            return Value::Object(entry);
        };
        let hints: Vec<Value> = self
            .ir
            .member(desc.name, slot.name)
            .and_then(|m| m.json["parameters"].as_array().cloned())
            .unwrap_or_default();
        let replay = self
            .like
            .and_then(|l| l["types"][desc.name]["members"][slot.name].get("sent"))
            .and_then(Value::as_array)
            .cloned();
        // Inputs first: one held argument per input parameter.
        let mut held: Vec<Option<Held>> = Vec::new();
        let mut sent = Vec::new();
        let mut inputs = 0;
        for (i, p) in slot.params.iter().enumerate() {
            if p.mode == Mode::Out {
                held.push(None);
                continue;
            }
            let hint = hints.get(i);
            let v = match replay.as_ref().and_then(|r| r.get(inputs)) {
                Some(v) => v.clone(),
                None => method_arg(self, p, hint),
            };
            inputs += 1;
            let Some(h) = self.encode(p, &v) else {
                entry.insert(
                    "skipped".into(),
                    json!(format!("no sample value for {}", p.c_type)),
                );
                obj.release();
                return Value::Object(entry);
            };
            held.push(Some(h));
            sent.push(v);
        }
        let mut bufs: Vec<Vec<u64>> = slot.params.iter().map(|p| buffer(p.pointee)).collect();
        let args: Vec<*mut c_void> = slot
            .params
            .iter()
            .zip(held.iter_mut())
            .zip(bufs.iter_mut())
            .map(|((p, h), b)| match h {
                Some(h) => h.arg(p.mode),
                None => b.as_mut_ptr().cast(),
            })
            .collect();
        let hr = obj.call(slot, &args);
        self.note(&mut entry, hr);
        if !sent.is_empty() {
            entry.insert("sent".into(), json!(sent));
        }
        if hr >= 0 {
            let outs: Vec<Value> = slot
                .params
                .iter()
                .zip(&bufs)
                .filter(|(p, _)| p.mode == Mode::Out)
                .map(|(p, b)| self.decode(p.pointee, b.as_ptr().cast(), true))
                .collect();
            if !outs.is_empty() {
                entry.insert("outputs".into(), json!(outs));
            }
        }
        drop(held);
        obj.release();
        Value::Object(entry)
    }

    unsafe fn probe_statics(&self, get: &SlotDesc, desc: &'static IfaceDesc) -> Value {
        let mut result = Map::new();
        let (hr, p) = self.create(get);
        let mut c = Map::new();
        self.note(&mut c, hr);
        result.insert("create".into(), Value::Object(c));
        if hr < 0 || p.is_null() {
            return Value::Object(result);
        }
        let statics = Obj {
            ptr: p,
            iface: desc,
        };
        let mut members = BTreeMap::new();
        for slot in desc.slots {
            if slot.index < 3 || slot.params.len() != 2 || slot.params[0].mode != Mode::In {
                continue;
            }
            let target_iface = slot.params[0].pointee;
            let target = self
                .fresh(target_iface)
                .or_else(|| self.fresh("IAvnControl"));
            let Some(target) = target else {
                members.insert(
                    slot.name.to_string(),
                    json!({ "skipped": "no target object" }),
                );
                continue;
            };
            let entry = if slot.name.starts_with("get_") {
                let mut v = self.read(&statics, slot, Some(target.ptr), true);
                v["kind"] = json!("get");
                v
            } else if slot.name.starts_with("set_") {
                let getter = desc.slot(&format!("get_{}", &slot.name[4..]));
                let current = getter
                    .map(|g| self.read(&statics, g, Some(target.ptr), false))
                    .and_then(|v| v.get("value").cloned())
                    .unwrap_or(Value::Null);
                let hint = self.ir.member(desc.name, slot.name).map(|m| m.json);
                let p = &slot.params[1];
                let mut entry = Map::new();
                entry.insert("kind".into(), json!("set"));
                match self.sample("statics", desc.name, slot.name, p, &current, hint) {
                    Some((mut held, sent)) => {
                        let hr = statics.call(slot, &[target.ptr, held.arg(p.mode)]);
                        self.note(&mut entry, hr);
                        entry.insert("sent".into(), sent);
                        if let Some(g) = getter {
                            entry.insert(
                                "readback".into(),
                                self.read(&statics, g, Some(target.ptr), true),
                            );
                        }
                    }
                    None => {
                        entry.insert(
                            "skipped".into(),
                            json!(format!("no sample value for {}", p.c_type)),
                        );
                    }
                }
                Value::Object(entry)
            } else {
                json!({ "kind": "method", "skipped": "takes arguments" })
            };
            target.release();
            members.insert(slot.name.to_string(), entry);
        }
        statics.release();
        result.insert("members".into(), json!(members));
        Value::Object(result)
    }
}

/// A sensible argument for a method parameter: index 0, an object of the
/// declared class, the second enum value, `true`.
unsafe fn method_arg(env: &Env<'_>, p: &abi::ParamDesc, hint: Option<&Value>) -> Value {
    let kind = hint.and_then(|h| h["kind"].as_str()).unwrap_or("");
    let managed = hint
        .and_then(|h| h["managedTypeName"].as_str())
        .unwrap_or("");
    if p.mode == Mode::In {
        if p.pointee == "uint16_t" {
            return json!("probe");
        }
        if env.factory_slot_for(p.pointee).is_some() {
            return json!({ "class": p.pointee });
        }
        // An interface the factory does not make (a notification, a
        // callback): pass a control when a control will do, else null.
        return if p.pointee == "IAvnControl" {
            json!({ "class": "IAvnButton" })
        } else {
            Value::Null
        };
    }
    match p.c_type {
        "int32_t" if kind == "Bool" => json!(1),
        "int32_t" => match env.ir.enum_of(managed) {
            Some(e) => json!(next_enum(e, 0)),
            None => json!(0),
        },
        "int64_t" => json!(0),
        "double" => json!(1.0),
        _ => env.choose(p, &Value::Null, hint).unwrap_or(Value::Null),
    }
}

fn number(v: f64) -> Value {
    if v.is_nan() {
        json!("NaN")
    } else if v.is_infinite() {
        json!(if v > 0.0 { "+Inf" } else { "-Inf" })
    } else {
        json!(v)
    }
}

unsafe fn read_utf16(p: *const u16) -> Value {
    if p.is_null() {
        return Value::Null;
    }
    let mut len = 0;
    while *p.add(len) != 0 {
        len += 1;
    }
    json!(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
}

/// A different valid value of an enum (a single other flag for flags).
pub(crate) fn next_enum(e: &Value, current: i32) -> i32 {
    let values: Vec<i64> = e["values"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["value"].as_i64())
        .collect();
    let flags = e["isFlags"].as_bool().unwrap_or(false);
    let mut candidates: Vec<i64> = values
        .iter()
        .copied()
        .filter(|v| *v != current as i64 && (!flags || (*v != 0 && v & (v - 1) == 0)))
        .collect();
    candidates.sort();
    candidates
        .iter()
        .find(|v| **v > current as i64)
        .or(candidates.first())
        .map_or(current + 1, |v| *v as i32)
}

fn sample_text(managed: &str, name: &str, current: Option<&str>) -> String {
    let text = if managed.contains("KeyGesture") {
        "Ctrl+K"
    } else if managed.contains("FontFamily") {
        "Courier New"
    } else if managed.contains("Uri") {
        "https://example.com/"
    } else if managed.contains("Geometry") {
        "M0,0 L10,10 L0,10 Z"
    } else if managed.contains("Cursor") {
        "Hand"
    } else if managed.contains("Color") {
        "#FF336699"
    } else if name.ends_with("Definitions") {
        "Auto,*,40"
    } else {
        "Probe text"
    };
    if current == Some(text) {
        format!("{text} 2")
    } else {
        text.to_string()
    }
}

/// Fills a value struct with distinct, valid-looking values.
unsafe fn fill_struct(desc: &abi::StructDesc, at: *mut u8, counter: &mut f64) -> Option<()> {
    for f in desc.fields {
        if f.count != 1 {
            return None;
        }
        let p = at.add(f.offset);
        match f.c_type {
            "double" => {
                *counter += 1.0;
                *(p as *mut f64) = *counter;
            }
            "int32_t" => {
                *(p as *mut i32) = match f.name {
                    "has_value" => 1,
                    "unit" => 0,
                    _ => 5,
                };
            }
            "uint32_t" => *(p as *mut u32) = 0xFF33_6699,
            "int64_t" => {
                *(p as *mut i64) = if desc.name.contains("DateTime") {
                    638_400_000_000_000_000 // 2024-01-01
                } else {
                    10_000_000 // one second
                };
            }
            t => fill_struct(abi::struct_desc(t)?, p, counter)?,
        }
    }
    Some(())
}

/// Writes JSON `v` as C type `ty` at `at` (the inverse of `Env::decode` for
/// values the probe sends).
pub(crate) unsafe fn encode_into(ty: &str, v: &Value, at: *mut u8) -> Option<()> {
    match ty {
        "int32_t" => *(at as *mut i32) = v.as_i64().or_else(|| v.as_bool().map(i64::from))? as i32,
        "uint32_t" => *(at as *mut u32) = v.as_u64()? as u32,
        "int64_t" => *(at as *mut i64) = v.as_i64()?,
        "uint8_t" => *at = v.as_u64()? as u8,
        "uint16_t" => *(at as *mut u16) = v.as_str()?.encode_utf16().next()?,
        "double" => {
            *(at as *mut f64) = match v {
                Value::String(s) if s == "NaN" => f64::NAN,
                Value::String(s) if s == "+Inf" => f64::INFINITY,
                Value::String(s) if s == "-Inf" => f64::NEG_INFINITY,
                other => other.as_f64()?,
            }
        }
        "AvnVariant" => {
            let mut variant = abi::AvnVariant {
                tag: 0,
                utf16: ptr::null_mut(),
                i32: 0,
                f64: 0.0,
            };
            if let Some(s) = v.get("string").and_then(Value::as_str) {
                // Leaked: the host may read the string after the call.
                let text: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
                variant.tag = 1;
                variant.utf16 = Box::leak(text.into_boxed_slice()).as_mut_ptr().cast();
            } else if let Some(i) = v.get("i32").and_then(Value::as_i64) {
                variant.tag = 2;
                variant.i32 = i as i32;
            } else if let Some(f) = v.get("f64").and_then(Value::as_f64) {
                variant.tag = 3;
                variant.f64 = f;
            } else if let Some(b) = v.get("bool").and_then(Value::as_bool) {
                variant.tag = 4;
                variant.i32 = i32::from(b);
            }
            *(at as *mut abi::AvnVariant) = variant;
        }
        t => {
            let desc = abi::struct_desc(t)?;
            for f in desc.fields {
                if f.count != 1 {
                    return None;
                }
                encode_into(f.c_type, v.get(f.name)?, at.add(f.offset))?;
            }
        }
    }
    Some(())
}
