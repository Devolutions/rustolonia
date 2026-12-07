//! The Rust view-model bridge: an adapter per Rust view model (what the
//! generated C# `*ViewModelAdapter` classes do), exposing its properties,
//! collections and commands to bindings, and the `IAvnRustVmSink` the Rust
//! side publishes changes through.

use crate::com::{new_obj, obj_ref, read_str, Arg, Foreign, Target};
use crate::range::WindowedList;
use rustolonia_core::data::{notify_data_changed, Command, DataObject, ListSource, VecList};
use rustolonia_core::{platform, Value};
use rustolonia_sys::*;
use serde_json::Value as Json;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::rc::{Rc, Weak};
use std::result::Result;

// ----- schema --------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PropDesc {
    pub id: i32,
    pub name: String,
    pub kind: String,
    pub writable: bool,
    pub nullable: bool,
    pub initial: Value,
    pub model: Option<String>,
    /// An `Enum` property's members: (name, value).
    pub members: Rc<Vec<(String, i64)>>,
}

impl PropDesc {
    /// An enum property's stored value as its member name (as .NET shows an
    /// enum); other values as they are.
    fn present(&self, v: Value) -> Value {
        match (&v, self.kind.as_str()) {
            (Value::Int(i), "Enum") => self
                .members
                .iter()
                .find(|(_, value)| value == i)
                .map_or(v.clone(), |(name, _)| Value::from(name.clone())),
            _ => v,
        }
    }

    /// An enum member from its name or value.
    fn enum_value(&self, v: &Value) -> i64 {
        if let Some(name) = v.as_str() {
            if let Some((_, value)) = self
                .members
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                return *value;
            }
        }
        v.as_i64()
            .or_else(|| v.as_f64().map(|f| f as i64))
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct CollDesc {
    pub id: i32,
    pub name: String,
    pub element_kind: String,
    pub element_model: Option<String>,
    /// A table's selection: the index property, and the key property kept
    /// in step with it from the selected row's key path.
    pub selection: Option<Selection>,
    /// A range-backed collection: (page size, max live pages).
    pub window: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub index_property: Option<String>,
    pub key_property: Option<String>,
    pub row_key_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CmdDesc {
    pub id: i32,
    pub name: String,
    pub is_async: bool,
    pub parameter_property: Option<String>,
    /// An async command's structured result model.
    pub result_model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MapDesc {
    pub id: i32,
    pub name: String,
    pub value_model: Option<String>,
}

#[derive(Debug)]
pub struct ModelDesc {
    pub name: String,
    pub props: Vec<PropDesc>,
    pub colls: Vec<CollDesc>,
    pub cmds: Vec<CmdDesc>,
    pub maps: Vec<MapDesc>,
    pub display: Option<String>,
    pub theme_property: Option<String>,
    pub menus: Vec<Json>,
    pub recent: Option<Json>,
}

#[derive(Debug)]
pub struct ViewDesc {
    pub id: i32,
    pub model: String,
    pub managed_type: String,
}

#[derive(Debug, Default)]
pub struct Schema {
    pub models: HashMap<String, Rc<ModelDesc>>,
    pub views: Vec<ViewDesc>,
    /// Converter name -> id (for `IAvnRustValueConverterProvider`).
    pub converters: Vec<(i32, String, String, String)>,
}

fn s(v: &Json, k: &str) -> Option<String> {
    v.get(k).and_then(Json::as_str).map(str::to_string)
}

impl Schema {
    pub fn parse(text: &str) -> Result<Schema, String> {
        let ir: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut schema = Schema::default();
        let enums: HashMap<String, Rc<Vec<(String, i64)>>> = ir["enums"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                let members = e["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|m| {
                        (
                            s(m, "name").unwrap_or_default(),
                            m["value"].as_i64().unwrap_or(0),
                        )
                    })
                    .collect();
                (s(e, "name").unwrap_or_default(), Rc::new(members))
            })
            .collect();
        for m in ir["models"].as_array().into_iter().flatten() {
            let props = m["properties"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    let kind = s(p, "kind").unwrap_or_default();
                    let initial = if let Some(v) = p.get("initialString").and_then(Json::as_str) {
                        Value::from(v)
                    } else if let Some(v) = p.get("initialBoolean").and_then(Json::as_bool) {
                        Value::Bool(v)
                    } else if let Some(v) = p.get("initialInteger").and_then(Json::as_i64) {
                        Value::Int(v)
                    } else if let Some(v) = p.get("initialDouble").and_then(Json::as_f64) {
                        Value::Double(v)
                    } else {
                        match kind.as_str() {
                            "String" if !p["nullable"].as_bool().unwrap_or(false) => {
                                Value::from("")
                            }
                            "Boolean" => Value::Bool(false),
                            "Integer" | "Enum" => Value::Int(0),
                            "Double" => Value::Double(0.0),
                            _ => Value::Null,
                        }
                    };
                    PropDesc {
                        id: p["id"].as_i64().unwrap_or(0) as i32,
                        name: s(p, "name").unwrap_or_default(),
                        kind,
                        writable: p["writable"].as_bool().unwrap_or(false),
                        nullable: p["nullable"].as_bool().unwrap_or(false),
                        initial,
                        model: s(p, "modelName"),
                        members: s(p, "enumName")
                            .and_then(|n| enums.get(&n).cloned())
                            .unwrap_or_default(),
                    }
                })
                .collect();
            let colls = m["collections"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| CollDesc {
                    id: c["id"].as_i64().unwrap_or(0) as i32,
                    name: s(c, "name").unwrap_or_default(),
                    element_kind: s(c, "elementKind").unwrap_or_default(),
                    element_model: s(c, "elementModelName"),
                    selection: c["table"]["selection"].as_object().map(|_| {
                        let sel = &c["table"]["selection"];
                        Selection {
                            index_property: s(sel, "selectedIndexProperty"),
                            key_property: s(sel, "selectedKeyProperty"),
                            row_key_path: s(sel, "rowKeyPath"),
                        }
                    }),
                    window: c["window"].as_object().map(|w| {
                        (
                            w.get("pageSize").and_then(Json::as_u64).unwrap_or(64) as usize,
                            w.get("maxLivePages").and_then(Json::as_u64).unwrap_or(8) as usize,
                        )
                    }),
                })
                .collect();
            let cmds = m["commands"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| CmdDesc {
                    id: c["id"].as_i64().unwrap_or(0) as i32,
                    name: s(c, "name").unwrap_or_default(),
                    is_async: c["isAsync"].as_bool().unwrap_or(false),
                    parameter_property: s(c, "parameterProperty"),
                    result_model: s(c, "resultModelName"),
                })
                .collect();
            let maps = m["maps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| MapDesc {
                    id: c["id"].as_i64().unwrap_or(0) as i32,
                    name: s(c, "name").unwrap_or_default(),
                    value_model: s(c, "valueModelName"),
                })
                .collect();
            let desc = ModelDesc {
                name: s(m, "name").unwrap_or_default(),
                props,
                colls,
                cmds,
                maps,
                display: s(m, "displayPath"),
                theme_property: s(m, "themeVariantProperty"),
                menus: m["menus"].as_array().cloned().unwrap_or_default(),
                recent: m.get("recentFiles").cloned(),
            };
            schema.models.insert(desc.name.clone(), Rc::new(desc));
        }
        for v in ir["views"].as_array().into_iter().flatten() {
            schema.views.push(ViewDesc {
                id: v["id"].as_i64().unwrap_or(0) as i32,
                model: s(v, "model").unwrap_or_default(),
                managed_type: s(v, "managedTypeName").unwrap_or_default(),
            });
        }
        for c in ir["converters"].as_array().into_iter().flatten() {
            schema.converters.push((
                c["id"].as_i64().unwrap_or(0) as i32,
                s(c, "name").unwrap_or_default(),
                s(c, "valueKind").unwrap_or_default(),
                s(c, "resultKind").unwrap_or_default(),
            ));
        }
        Ok(schema)
    }
}

// ----- adapter ----------------------------------------------------------------------------------

pub struct VmCommand {
    adapter: Weak<Adapter>,
    desc: CmdDesc,
    enabled: Cell<bool>,
    running: Cell<bool>,
    /// An async command's in-flight invocation (0 when none).
    operation: Cell<i64>,
    progress: RefCell<Option<f64>>,
    progress_message: RefCell<Option<String>>,
    result: RefCell<Value>,
    cancel: std::cell::OnceCell<Rc<CancelCommand>>,
}

/// `Cancel<Name>Command`: cancels an async command's in-flight invocation;
/// enabled while it runs.
pub struct CancelCommand(Weak<VmCommand>);

impl Command for CancelCommand {
    fn can_execute(&self, _parameter: &Value) -> bool {
        self.0.upgrade().is_some_and(|c| c.running.get())
    }

    fn execute(&self, _parameter: Value) {
        let Some(command) = self.0.upgrade() else {
            return;
        };
        let operation = command.operation.get();
        let Some(adapter) = command.adapter.upgrade() else {
            return;
        };
        if operation == 0 {
            return;
        }
        let id = command.desc.id;
        crate::convert::outside_ui(move || {
            adapter
                .model
                .call("cancel_async", &[Arg::I32(id), Arg::I64(operation)]);
        });
    }
}

impl Command for VmCommand {
    fn can_execute(&self, _parameter: &Value) -> bool {
        self.enabled.get()
    }

    fn execute(&self, parameter: Value) {
        let Some(adapter) = self.adapter.upgrade() else {
            return;
        };
        let argument = match &parameter {
            Value::Str(s) => Some(s.to_string()),
            _ => self
                .desc
                .parameter_property
                .as_ref()
                .and_then(|p| match adapter.get(p) {
                    Some(Value::Null) | None => None,
                    Some(v) => Some(v.display_string()),
                }),
        };
        let (id, is_async, name) = (self.desc.id, self.desc.is_async, self.desc.name.clone());
        // Through the same queue as two-way writes, so a command sees every
        // value written before it (a double-click after a selection change).
        crate::convert::outside_ui(move || {
            let argument = argument.map(|a| crate::com::utf16z(&a));
            let ptr = argument.as_ref().map_or(ptr::null(), |a| a.as_ptr());
            let hr = if is_async {
                // Tracked, so `Cancel<Name>Command` can cancel this invocation.
                let mut operation = 0i64;
                let hr = adapter.model.call(
                    "begin_async_tracked",
                    &[Arg::I32(id), Arg::Str(ptr), Arg::OutI64(&mut operation)],
                );
                if hr == E_NOTIMPL {
                    adapter
                        .model
                        .call("begin_async", &[Arg::I32(id), Arg::Str(ptr)])
                } else {
                    if hr >= 0 {
                        if let Some(c) = adapter.commands.get(&id) {
                            c.operation.set(operation);
                        }
                    }
                    hr
                }
            } else {
                adapter
                    .model
                    .call("execute", &[Arg::I32(id), Arg::Str(ptr)])
            };
            if hr < 0 {
                eprintln!(
                    "rustolonia-host: command {}.{name} failed: 0x{:08X}",
                    adapter.desc.name, hr as u32
                );
            }
        });
    }
}

/// A Rust-published map, bindable by key (`Map[key]`).
pub struct VmMap {
    name: String,
    values: RefCell<HashMap<String, Value>>,
    /// Keys in insertion order, for enumeration.
    order: RefCell<Vec<String>>,
    /// The entries as `KeyValue`s, kept in step with `values`.
    entries: Rc<VecList>,
}

impl VmMap {
    fn new(name: String) -> Self {
        VmMap {
            name,
            values: RefCell::new(HashMap::new()),
            order: RefCell::new(Vec::new()),
            entries: VecList::new(),
        }
    }

    fn insert(&self, key: String, value: Value) {
        if self
            .values
            .borrow_mut()
            .insert(key.clone(), value)
            .is_none()
        {
            self.order.borrow_mut().push(key);
        }
        self.publish();
    }

    fn remove(&self, key: &str) {
        if self.values.borrow_mut().remove(key).is_some() {
            self.order.borrow_mut().retain(|k| k != key);
            self.publish();
        }
    }

    fn clear(&self) {
        self.values.borrow_mut().clear();
        self.order.borrow_mut().clear();
        self.publish();
    }

    fn publish(&self) {
        let values = self.values.borrow();
        let entries = self
            .order
            .borrow()
            .iter()
            .map(|k| {
                Value::Object(Rc::new(rustolonia_core::data::KeyValue {
                    key: Value::from(k.clone()),
                    value: values.get(k).cloned().unwrap_or(Value::Null),
                }))
            })
            .collect();
        self.entries.set_all(entries);
    }
}

impl DataObject for VmMap {
    fn type_name(&self) -> &str {
        &self.name
    }
    fn get(&self, member: &str) -> Option<Value> {
        match self.values.borrow().get(member) {
            Some(v) => Some(v.clone()),
            None if member == "Count" => Some(Value::Int(self.order.borrow().len() as i64)),
            None => None,
        }
    }
    fn items(&self) -> Option<Rc<dyn ListSource>> {
        Some(self.entries.clone())
    }
}

pub struct Adapter {
    pub desc: Rc<ModelDesc>,
    pub schema: Rc<Schema>,
    pub model: Foreign,
    values: RefCell<HashMap<i32, Value>>,
    errors: RefCell<HashMap<i32, String>>,
    collections: HashMap<i32, Rc<VecList>>,
    windows: HashMap<i32, Rc<WindowedList>>,
    commands: HashMap<i32, Rc<VmCommand>>,
    maps: HashMap<i32, Rc<VmMap>>,
    sink: Cell<*mut c_void>,
    id: Cell<u64>,
    observers_pending: Cell<bool>,
    last_generation: Cell<i64>,
    /// Callbacks run after every published change (window-level effects).
    pub observers: RefCell<Vec<Box<dyn Fn(&Adapter)>>>,
}

impl Adapter {
    /// Creates the adapter for `model` and attaches it as the model's sink.
    pub fn new(
        schema: Rc<Schema>,
        desc: Rc<ModelDesc>,
        model: Foreign,
    ) -> Result<Rc<Adapter>, String> {
        let adapter = Rc::new_cyclic(|weak: &Weak<Adapter>| Adapter {
            values: RefCell::new(
                desc.props
                    .iter()
                    .map(|p| (p.id, p.initial.clone()))
                    .collect(),
            ),
            errors: RefCell::new(HashMap::new()),
            collections: desc
                .colls
                .iter()
                .filter(|c| c.window.is_none())
                .map(|c| (c.id, VecList::new()))
                .collect(),
            windows: desc
                .colls
                .iter()
                .filter_map(|c| {
                    let (page, pages) = c.window?;
                    Some((
                        c.id,
                        Rc::new(WindowedList::new(
                            c.id,
                            page,
                            pages,
                            c.element_model.clone(),
                            weak.clone(),
                        )),
                    ))
                })
                .collect(),
            commands: desc
                .cmds
                .iter()
                .map(|c| {
                    (
                        c.id,
                        Rc::new(VmCommand {
                            adapter: weak.clone(),
                            desc: c.clone(),
                            enabled: Cell::new(true),
                            running: Cell::new(false),
                            operation: Cell::new(0),
                            progress: RefCell::new(None),
                            progress_message: RefCell::new(None),
                            result: RefCell::new(Value::Null),
                            cancel: std::cell::OnceCell::new(),
                        }),
                    )
                })
                .collect(),
            maps: desc
                .maps
                .iter()
                .map(|m| (m.id, Rc::new(VmMap::new(m.name.clone()))))
                .collect(),
            sink: Cell::new(ptr::null_mut()),
            id: Cell::new(0),
            observers_pending: Cell::new(false),
            last_generation: Cell::new(i64::MIN),
            observers: RefCell::new(Vec::new()),
            desc,
            schema,
            model,
        });
        let id = crate::app::next_id() as u64;
        ADAPTERS.with(|a| a.borrow_mut().insert(id, Rc::downgrade(&adapter)));
        adapter.id.set(id);
        let sink = new_obj("IAvnRustVmSink", Target::Other(Box::new(SinkData(id))));
        adapter.sink.set(sink);
        let hr = adapter
            .model
            .call("attach", &[Arg::Iface(sink, "IAvnRustVmSink")]);
        if hr < 0 {
            return Err(format!(
                "attaching view model {} failed: 0x{:08X}",
                adapter.desc.name, hr as u32
            ));
        }
        if !adapter.windows.is_empty() {
            let source = crate::range::range_source(&adapter.model);
            for w in adapter.windows.values() {
                w.set_source(source.clone());
                if let Some(s) = &source {
                    crate::range::prime(s, w);
                }
            }
        }
        Ok(adapter)
    }

    /// This adapter's registry id.
    pub(crate) fn id(&self) -> u64 {
        self.id.get()
    }

    /// The range-backed collection `id`.
    pub(crate) fn window(&self, id: i32) -> Option<Rc<WindowedList>> {
        self.windows.get(&id).cloned()
    }

    pub(crate) fn child(&self, model_name: Option<&str>, model: *mut c_void) -> Value {
        let Some(model) = (unsafe { Foreign::add_ref(model, "IAvnRustViewModel") }) else {
            return Value::Null;
        };
        let Some(desc) = model_name.and_then(|n| self.schema.models.get(n)).cloned() else {
            return Value::Null;
        };
        match Adapter::new(self.schema.clone(), desc, model) {
            Ok(a) => Value::Object(a),
            Err(e) => {
                eprintln!("rustolonia-host: {e}");
                Value::Null
            }
        }
    }

    fn prop(&self, id: i32) -> Option<&PropDesc> {
        self.desc.props.iter().find(|p| p.id == id)
    }

    fn coll(&self, id: i32) -> Option<(&CollDesc, &Rc<VecList>)> {
        self.desc
            .colls
            .iter()
            .find(|c| c.id == id)
            .zip(self.collections.get(&id))
    }

    /// The current value of property `name`.
    pub fn property(&self, name: &str) -> Option<Value> {
        let p = self.desc.props.iter().find(|p| p.name == name)?;
        let v = self.values.borrow().get(&p.id).cloned()?;
        Some(p.present(v))
    }

    pub fn collection(&self, name: &str) -> Option<Rc<VecList>> {
        let c = self.desc.colls.iter().find(|c| c.name == name)?;
        self.collections.get(&c.id).cloned()
    }

    /// After the view selects a table row by index, writes the row's key to
    /// the table's selected-key property, as the IR's table selection asks.
    fn sync_selected_key(&self, member: &str, index: &Value) {
        for c in &self.desc.colls {
            let Some(sel) = &c.selection else { continue };
            if sel.index_property.as_deref() != Some(member) {
                continue;
            }
            let (Some(key_property), Some(path)) = (&sel.key_property, &sel.row_key_path) else {
                continue;
            };
            let Some(list) = self.collections.get(&c.id) else {
                continue;
            };
            let row = index
                .as_i64()
                .filter(|i| *i >= 0 && (*i as usize) < list.len())
                .map(|i| list.get(i as usize));
            let key = match row {
                Some(Value::Object(o)) => o.get(path).unwrap_or(Value::Null),
                _ => Value::Null,
            };
            let key = if key.is_null()
                && self
                    .desc
                    .props
                    .iter()
                    .any(|p| &p.name == key_property && p.kind != "String")
            {
                Value::Int(-1)
            } else if key.is_null() {
                Value::from(String::new())
            } else {
                key
            };
            DataObject::set(self, key_property, key);
        }
    }

    pub fn command(&self, name: &str) -> Option<Rc<VmCommand>> {
        let c = self.desc.cmds.iter().find(|c| c.name == name)?;
        self.commands.get(&c.id).cloned()
    }

    fn changed(&self) {
        notify_data_changed();
        // Observers touch the UI, so they run on a later turn, coalesced.
        if !self.observers_pending.replace(true) {
            let id = self.id.get();
            platform::set_timer(
                std::time::Duration::ZERO,
                Box::new(move || {
                    if let Some(a) = adapter_by_id(id) {
                        a.refresh_observers();
                    }
                }),
            );
        }
    }

    /// Runs the window-level observers now.
    pub fn refresh_observers(&self) {
        self.observers_pending.set(false);
        let observers = std::mem::take(&mut *self.observers.borrow_mut());
        for o in &observers {
            o(self);
        }
        let mut slot = self.observers.borrow_mut();
        let added = std::mem::replace(&mut *slot, observers);
        slot.extend(added);
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let id = self.id.get();
        let _ = ADAPTERS.try_with(|a| a.borrow_mut().remove(&id));
        for w in self.windows.values() {
            w.dispose();
        }
        self.model.call("detach", &[]);
        let sink = self.sink.replace(ptr::null_mut());
        if !sink.is_null() {
            unsafe { crate::convert::release_raw(sink) };
        }
    }
}

impl DataObject for Adapter {
    fn type_name(&self) -> &str {
        &self.desc.name
    }

    fn get(&self, member: &str) -> Option<Value> {
        if let Some(v) = self.property(member) {
            return Some(v);
        }
        if let Some(c) = self.collection(member) {
            return Some(Value::List(c));
        }
        if let Some(c) = self
            .desc
            .colls
            .iter()
            .find(|c| c.name == member && c.window.is_some())
        {
            return self.windows.get(&c.id).map(|w| Value::List(w.clone()));
        }
        if let Some(name) = member.strip_suffix("Command") {
            if let Some(c) = self.command(name) {
                return Some(Value::Command(c));
            }
            if let Some(c) = name
                .strip_prefix("Cancel")
                .and_then(|n| self.command(n))
                .filter(|c| c.desc.is_async)
            {
                let cancel = c
                    .cancel
                    .get_or_init(|| Rc::new(CancelCommand(Rc::downgrade(&c))))
                    .clone();
                return Some(Value::Command(cancel));
            }
        }
        // An async command's state: `<Name>IsRunning`, `<Name>Progress`,
        // `<Name>ProgressMessage` and `<Name>Result`.
        for c in self.commands.values().filter(|c| c.desc.is_async) {
            let Some(rest) = member.strip_prefix(c.desc.name.as_str()) else {
                continue;
            };
            match rest {
                "IsRunning" => return Some(Value::Bool(c.running.get())),
                "Progress" => return Some(c.progress.borrow().map_or(Value::Null, Value::Double)),
                "ProgressMessage" => {
                    return Some(
                        c.progress_message
                            .borrow()
                            .clone()
                            .map_or(Value::Null, Value::from),
                    )
                }
                "Result" => return Some(c.result.borrow().clone()),
                _ => {}
            }
        }
        if let Some(m) = self.desc.maps.iter().find(|m| m.name == member) {
            return self.maps.get(&m.id).map(|m| Value::Object(m.clone()));
        }
        match member {
            "HasErrors" => Some(Value::Bool(!self.errors.borrow().is_empty())),
            _ => None,
        }
    }

    fn set(&self, member: &str, value: Value) -> bool {
        let Some(p) = self.desc.props.iter().find(|p| p.name == member) else {
            return false;
        };
        if !p.writable {
            return false;
        }
        let converted = match p.kind.as_str() {
            "String" => match &value {
                Value::Null if p.nullable => Value::Null,
                v => Value::from(if v.is_null() {
                    String::new()
                } else {
                    v.display_string()
                }),
            },
            "Boolean" => Value::Bool(value.is_truthy()),
            "Integer" => Value::Int(
                value
                    .as_i64()
                    .or_else(|| value.as_f64().map(|f| f as i64))
                    .unwrap_or(0),
            ),
            "Enum" => Value::Int(p.enum_value(&value)),
            "Double" => Value::Double(value.as_f64().unwrap_or(0.0)),
            _ => return false,
        };
        if self
            .values
            .borrow()
            .get(&p.id)
            .is_some_and(|v| v.same(&converted))
        {
            return true;
        }
        self.values.borrow_mut().insert(p.id, converted.clone());
        let (model, prop_id, name) = (
            self.model.clone(),
            p.id,
            format!("{}.{member}", self.desc.name),
        );
        let written = converted.clone();
        crate::convert::outside_ui(move || write_model(&model, prop_id, &written, &name));
        self.sync_selected_key(member, &converted);
        self.changed();
        true
    }

    fn display_string(&self) -> String {
        self.desc
            .display
            .as_ref()
            .and_then(|d| self.property(d))
            .map(|v| v.display_string())
            .unwrap_or_else(|| self.desc.name.clone())
    }

    fn error(&self, member: &str) -> Option<String> {
        let p = self.desc.props.iter().find(|p| p.name == member)?;
        self.errors.borrow().get(&p.id).cloned()
    }
}

fn write_model(model: &Foreign, id: i32, value: &Value, name: &str) {
    let id = Arg::I32(id);
    let hr = match value {
        Value::Str(s) => {
            let text = crate::com::utf16z(s);
            model.call("set_string", &[id, Arg::Str(text.as_ptr())])
        }
        Value::Null => model.call("set_string", &[id, Arg::Str(ptr::null())]),
        Value::Bool(b) => model.call("set_boolean", &[id, Arg::I32(*b as i32)]),
        Value::Int(i) => model.call("set_integer", &[id, Arg::I64(*i)]),
        Value::Double(d) => model.call("set_double", &[id, Arg::F64(*d)]),
        _ => S_OK,
    };
    if hr < 0 {
        eprintln!(
            "rustolonia-host: writing {name} failed: 0x{:08X}",
            hr as u32
        );
    }
}

// ----- sink ------------------------------------------------------------------------------------------

/// The sink's state: the id of its adapter in the UI thread's registry (an
/// id rather than a reference, so calls from worker threads can carry it).
pub struct SinkData(pub u64);

thread_local! {
    static ADAPTERS: RefCell<HashMap<u64, Weak<Adapter>>> = RefCell::new(HashMap::new());
}

pub(crate) fn adapter_by_id(id: u64) -> Option<Rc<Adapter>> {
    ADAPTERS.with(|a| a.borrow().get(&id).and_then(Weak::upgrade))
}

/// An argument copied off the caller's stack, so a call can be replayed on the UI thread.
enum Owned {
    I32(i32),
    I64(i64),
    F64(f64),
    Str(Option<Vec<u16>>),
    Iface(Option<Foreign>, &'static str),
}

impl Owned {
    fn arg(&self) -> Arg {
        match self {
            Owned::I32(v) => Arg::I32(*v),
            Owned::I64(v) => Arg::I64(*v),
            Owned::F64(v) => Arg::F64(*v),
            Owned::Str(s) => Arg::Str(s.as_ref().map_or(ptr::null(), |s| s.as_ptr())),
            Owned::Iface(f, name) => {
                Arg::Iface(f.as_ref().map_or(ptr::null_mut(), |f| f.as_ptr()), name)
            }
        }
    }
}

struct SendSink(u64, Vec<Owned>, &'static str);
unsafe impl Send for SendSink {}

pub(crate) fn sink(data: &dyn Any, member: &'static str, args: &mut [Arg]) -> i32 {
    if member == "get_capabilities" {
        unsafe {
            crate::com::out(
                args[0].ptr() as *mut i32,
                RUST_VM_SINK_RICHER_SHAPES | RUST_VM_SINK_NUMBER_COLLECTIONS,
            )
        };
        return S_OK;
    }
    if member == "publish_range" {
        let id = data.downcast_ref::<SinkData>().map_or(0, |d| d.0);
        return crate::range::publish(id, args[0].ptr());
    }
    // Copy the arguments: batches are always applied on a later UI turn, and
    // calls from worker threads are marshalled to the UI thread.
    let owned: Vec<Owned> = args
        .iter()
        .map(|a| match *a {
            Arg::I32(v) => Owned::I32(v),
            Arg::I64(v) => Owned::I64(v),
            Arg::F64(v) => Owned::F64(v),
            Arg::Str(p) => Owned::Str(unsafe { read_str(p) }.map(|s| crate::com::utf16z(&s))),
            Arg::Iface(p, name) => Owned::Iface(unsafe { Foreign::add_ref(p, name) }, name),
            _ => Owned::I32(0),
        })
        .collect();
    let id = data.downcast_ref::<SinkData>().map_or(0, |d| d.0);
    if platform::check_access() && member != "submit_batch" {
        let Some(adapter) = adapter_by_id(id) else {
            return S_OK;
        };
        let args: Vec<Arg> = owned.iter().map(Owned::arg).collect();
        return apply(&adapter, member, &args);
    }
    let call = SendSink(id, owned, member);
    platform::post(Box::new(move || {
        let call = call;
        if let Some(adapter) = adapter_by_id(call.0) {
            let args: Vec<Arg> = call.1.iter().map(Owned::arg).collect();
            apply(&adapter, call.2, &args);
        }
    }));
    S_OK
}

fn text(a: &Arg) -> Option<String> {
    unsafe { read_str(a.str_ptr()) }
}

fn index(list: &VecList, i: i32) -> Option<usize> {
    let i = usize::try_from(i).ok()?;
    (i <= list.len()).then_some(i)
}

/// Applies one sink call on the UI thread.
fn apply(a: &Rc<Adapter>, member: &str, args: &[Arg]) -> i32 {
    let hr = apply_inner(a, member, args);
    if hr >= 0 && member != "submit_batch" {
        a.changed();
    }
    hr
}

fn set_value(a: &Adapter, id: i32, value: Value) -> i32 {
    let Some(p) = a.prop(id) else {
        return E_INVALIDARG;
    };
    let value = match (&value, p.kind.as_str()) {
        (Value::Null, "String") if !p.nullable => Value::from(""),
        _ => value,
    };
    a.values.borrow_mut().insert(id, value);
    S_OK
}

fn element(a: &Adapter, c: &CollDesc, arg: &Arg) -> Value {
    match *arg {
        Arg::Str(_) => text(arg)
            .map(Value::from)
            .unwrap_or_else(|| Value::from("")),
        Arg::Iface(p, _) => a.child(c.element_model.as_deref(), p),
        Arg::I64(v) => Value::Int(v),
        Arg::F64(v) => Value::Double(v),
        _ => Value::Null,
    }
}

fn apply_inner(a: &Rc<Adapter>, member: &str, args: &[Arg]) -> i32 {
    let id = args.first().map_or(0, |x| x.i32());
    match member {
        "set_string" => set_value(
            a,
            id,
            text(&args[1]).map(Value::from).unwrap_or(Value::Null),
        ),
        "set_integer" => set_value(a, id, Value::Int(args[1].i64())),
        "set_boolean" => set_value(a, id, Value::Bool(args[1].i32() != 0)),
        "set_double" => set_value(a, id, Value::Double(args[1].f64())),
        "set_null" => set_value(a, id, Value::Null),
        "set_model" => {
            let Some(p) = a.prop(id) else {
                return E_INVALIDARG;
            };
            let v = a.child(p.model.clone().as_deref(), args[1].ptr());
            set_value(a, id, v)
        }
        "add_string" | "add_model" | "add_integer" | "add_double" => {
            let Some((c, list)) = a.coll(id) else {
                return E_INVALIDARG;
            };
            list.push(element(a, c, &args[1]));
            S_OK
        }
        "insert_string" | "insert_model" | "insert_integer" | "insert_double" => {
            let Some((c, list)) = a.coll(id) else {
                return E_INVALIDARG;
            };
            let Some(i) = index(list, args[1].i32()) else {
                return E_INVALIDARG;
            };
            list.insert(i, element(a, c, &args[2]));
            S_OK
        }
        "replace_string" | "replace_model" | "replace_integer" | "replace_double" => {
            let Some((c, list)) = a.coll(id) else {
                return E_INVALIDARG;
            };
            let i = args[1].i32();
            if i < 0 || i as usize >= list.len() {
                return E_INVALIDARG;
            }
            list.replace(i as usize, element(a, c, &args[2]));
            S_OK
        }
        "remove_at" => {
            let Some((_, list)) = a.coll(id) else {
                return E_INVALIDARG;
            };
            let i = args[1].i32();
            if i < 0 || i as usize >= list.len() {
                return E_INVALIDARG;
            }
            list.remove(i as usize);
            S_OK
        }
        "move_item" => {
            let Some((_, list)) = a.coll(id) else {
                return E_INVALIDARG;
            };
            let (from, to) = (args[1].i32(), args[2].i32());
            if from < 0 || to < 0 || from as usize >= list.len() || to as usize >= list.len() {
                return E_INVALIDARG;
            }
            list.move_item(from as usize, to as usize);
            S_OK
        }
        "clear_collection" => {
            let Some((_, list)) = a.coll(id) else {
                return E_INVALIDARG;
            };
            list.clear();
            S_OK
        }
        "set_command_enabled" => {
            let Some(c) = a.commands.get(&id) else {
                return E_INVALIDARG;
            };
            c.enabled.set(args[1].i32() != 0);
            S_OK
        }
        "set_command_running" => {
            let Some(c) = a.commands.get(&id) else {
                return E_INVALIDARG;
            };
            let running = args[1].i32() != 0;
            c.running.set(running);
            if !running {
                c.operation.set(0);
                c.progress.borrow_mut().take();
                c.progress_message.borrow_mut().take();
            }
            S_OK
        }
        "set_command_progress" => {
            let Some(c) = a.commands.get(&id) else {
                return E_INVALIDARG;
            };
            *c.progress.borrow_mut() = (args[1].i32() != 0).then(|| {
                let v = args[2].f64();
                if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            });
            *c.progress_message.borrow_mut() = text(&args[3]);
            S_OK
        }
        "set_command_result" => {
            let Some(c) = a.commands.get(&id) else {
                return E_INVALIDARG;
            };
            let model = c.desc.result_model.clone();
            let result = a.child(model.as_deref(), args[1].ptr());
            let previous = std::mem::replace(&mut *c.result.borrow_mut(), result);
            drop(previous);
            S_OK
        }
        "set_property_error" => {
            match text(&args[1]) {
                Some(m) => a.errors.borrow_mut().insert(id, m),
                None => a.errors.borrow_mut().remove(&id),
            };
            S_OK
        }
        "map_set_string" | "map_set_integer" | "map_set_boolean" | "map_set_double"
        | "map_set_model" | "map_remove" => {
            let Some(map) = a.maps.get(&id) else {
                return E_INVALIDARG;
            };
            let key = text(&args[1]).unwrap_or_else(|| args[2].i64().to_string());
            let value = match member {
                "map_set_string" => text(&args[3]).map(Value::from).unwrap_or(Value::Null),
                "map_set_integer" => Value::Int(args[3].i64()),
                "map_set_boolean" => Value::Bool(args[3].i32() != 0),
                "map_set_double" => Value::Double(args[3].f64()),
                "map_set_model" => {
                    let model = a
                        .desc
                        .maps
                        .iter()
                        .find(|m| m.id == id)
                        .and_then(|m| m.value_model.clone());
                    a.child(model.as_deref(), args[3].ptr())
                }
                _ => {
                    map.remove(&key);
                    return S_OK;
                }
            };
            map.insert(key, value);
            S_OK
        }
        "map_clear" => {
            let Some(map) = a.maps.get(&id) else {
                return E_INVALIDARG;
            };
            map.clear();
            S_OK
        }
        "submit_batch" => {
            let Some(batch) = (unsafe { Foreign::add_ref(args[0].ptr(), "IAvnRustVmUpdateBatch") })
            else {
                return E_POINTER;
            };
            apply_batch(a, &batch);
            S_OK
        }
        _ => E_NOTIMPL,
    }
}

fn op_text(op: &Foreign) -> Option<String> {
    let mut len = 0i32;
    op.call("get_text_length", &[Arg::OutI32(&mut len)]);
    let mut buf = vec![0u16; len.max(0) as usize + 1];
    if op.call(
        "copy_text",
        &[Arg::OutChar(buf.as_mut_ptr()), Arg::I32(buf.len() as i32)],
    ) < 0
    {
        return None;
    }
    buf.truncate(len.max(0) as usize);
    Some(String::from_utf16_lossy(&buf))
}

/// Applies an update batch on a later UI turn: generation check, then every
/// operation, then ownership commit, change notification and completion.
fn apply_batch(a: &Rc<Adapter>, batch: &Foreign) {
    let mut generation = 0i64;
    batch.call("get_generation", &[Arg::OutI64(&mut generation)]);
    if generation <= a.last_generation.get() {
        batch.call("complete", &[Arg::I32(1), Arg::I32(S_OK)]);
        return;
    }
    let mut count = 0i32;
    batch.call("get_operation_count", &[Arg::OutI32(&mut count)]);
    let mut error = S_OK;
    for i in 0..count {
        let mut op_ptr: *mut c_void = ptr::null_mut();
        if batch.call(
            "get_operation",
            &[
                Arg::I32(i),
                Arg::OutIface(&mut op_ptr, "IAvnRustVmUpdateOperation"),
            ],
        ) < 0
            || op_ptr.is_null()
        {
            error = E_FAIL;
            break;
        }
        let op = unsafe { Foreign::add_ref(op_ptr, "IAvnRustVmUpdateOperation").unwrap() };
        unsafe { crate::convert::release_raw(op_ptr) };
        let get = |member: &str| {
            let mut v = 0i32;
            op.call(member, &[Arg::OutI32(&mut v)]);
            v
        };
        let kind = get("get_kind");
        let target = get("get_target_id");
        let idx = get("get_index");
        let idx2 = get("get_index2");
        let mut integer = 0i64;
        op.call("get_integer", &[Arg::OutI64(&mut integer)]);
        let mut double = 0f64;
        op.call("get_double", &[Arg::OutF64(&mut double)]);
        let boolean = get("get_boolean");
        let model = || {
            let mut m: *mut c_void = ptr::null_mut();
            op.call("get_model", &[Arg::OutIface(&mut m, "IAvnRustViewModel")]);
            m
        };
        let with_model = |member: &str, leading: Vec<Arg>| {
            let m = model();
            let mut args = leading;
            args.push(Arg::Iface(m, "IAvnRustViewModel"));
            let hr = apply_inner(a, member, &args);
            unsafe { crate::convert::release_raw(m) };
            hr
        };
        let text_arg = op_text(&op).map(|t| crate::com::utf16z(&t));
        let text_ptr = Arg::Str(text_arg.as_ref().map_or(ptr::null(), |t| t.as_ptr()));
        let hr = match kind {
            1 => apply_inner(a, "set_string", &[Arg::I32(target), text_ptr]),
            2 => apply_inner(a, "set_integer", &[Arg::I32(target), Arg::I64(integer)]),
            3 => apply_inner(a, "set_boolean", &[Arg::I32(target), Arg::I32(boolean)]),
            4 => apply_inner(a, "set_double", &[Arg::I32(target), Arg::F64(double)]),
            5 => {
                // Null: a property, or a model collection cleared to nothing.
                if a.prop(target).is_some() {
                    apply_inner(a, "set_null", &[Arg::I32(target)])
                } else {
                    S_OK
                }
            }
            6 => with_model("set_model", vec![Arg::I32(target)]),
            7 => apply_inner(a, "add_string", &[Arg::I32(target), text_ptr]),
            8 => with_model("add_model", vec![Arg::I32(target)]),
            9 => apply_inner(
                a,
                "insert_string",
                &[Arg::I32(target), Arg::I32(idx), text_ptr],
            ),
            10 => with_model("insert_model", vec![Arg::I32(target), Arg::I32(idx)]),
            11 => apply_inner(
                a,
                "replace_string",
                &[Arg::I32(target), Arg::I32(idx), text_ptr],
            ),
            12 => with_model("replace_model", vec![Arg::I32(target), Arg::I32(idx)]),
            13 => apply_inner(a, "remove_at", &[Arg::I32(target), Arg::I32(idx)]),
            14 => apply_inner(
                a,
                "move_item",
                &[Arg::I32(target), Arg::I32(idx), Arg::I32(idx2)],
            ),
            15 | 16 => {
                let Some((c, list)) = a.coll(target) else {
                    error = E_INVALIDARG;
                    break;
                };
                let mut n = 0i32;
                batch.call(
                    "get_snapshot_item_count",
                    &[Arg::I32(i), Arg::OutI32(&mut n)],
                );
                let mut items = Vec::with_capacity(n.max(0) as usize);
                for item in 0..n {
                    if kind == 15 {
                        let mut len = 0i32;
                        batch.call(
                            "get_snapshot_string_length",
                            &[Arg::I32(i), Arg::I32(item), Arg::OutI32(&mut len)],
                        );
                        let mut buf = vec![0u16; len.max(0) as usize + 1];
                        batch.call(
                            "copy_snapshot_string",
                            &[
                                Arg::I32(i),
                                Arg::I32(item),
                                Arg::OutChar(buf.as_mut_ptr()),
                                Arg::I32(buf.len() as i32),
                            ],
                        );
                        buf.truncate(len.max(0) as usize);
                        items.push(Value::from(String::from_utf16_lossy(&buf)));
                    } else {
                        let mut m: *mut c_void = ptr::null_mut();
                        batch.call(
                            "get_snapshot_model",
                            &[
                                Arg::I32(i),
                                Arg::I32(item),
                                Arg::OutIface(&mut m, "IAvnRustViewModel"),
                            ],
                        );
                        items.push(a.child(c.element_model.as_deref(), m));
                        unsafe { crate::convert::release_raw(m) };
                    }
                }
                list.set_all(items);
                S_OK
            }
            17 => apply_inner(
                a,
                "set_command_enabled",
                &[Arg::I32(target), Arg::I32(boolean)],
            ),
            18 => {
                if boolean != 0 {
                    apply_inner(
                        a,
                        "set_property_error",
                        &[Arg::I32(target), Arg::Str(ptr::null())],
                    )
                } else {
                    apply_inner(a, "set_property_error", &[Arg::I32(target), text_ptr])
                }
            }
            19 => apply_inner(a, "clear_collection", &[Arg::I32(target)]),
            _ => E_INVALIDARG,
        };
        if hr < 0 {
            error = hr;
            break;
        }
    }
    if error < 0 {
        batch.call("complete", &[Arg::I32(3), Arg::I32(error)]);
        return;
    }
    a.last_generation.set(generation);
    batch.call("commit_ownership", &[]);
    a.changed();
    batch.call("complete", &[Arg::I32(0), Arg::I32(S_OK)]);
}

/// The adapter behind a view-model pointer given to the host, if any.
pub fn adapter_of(sink: *mut c_void) -> Option<Rc<Adapter>> {
    let o = unsafe { obj_ref(sink) }?;
    match &o.target {
        Target::Other(d) => adapter_by_id(d.downcast_ref::<SinkData>()?.0),
        _ => None,
    }
}
