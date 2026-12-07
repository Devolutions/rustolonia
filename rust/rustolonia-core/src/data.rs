//! Data sources for bindings: objects with named members, observable lists,
//! commands and value converters. Change notification is coarse: sources bump
//! the global data epoch and the binding engine re-evaluates on the next pass.

use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static DATA_EPOCH: Cell<u64> = const { Cell::new(1) };
}

/// Marks bound data as changed; bindings re-evaluate on the next UI pass.
pub fn notify_data_changed() {
    DATA_EPOCH.with(|e| e.set(e.get() + 1));
    crate::platform::request_update();
}

pub fn data_epoch() -> u64 {
    DATA_EPOCH.with(|e| e.get())
}

/// An object exposing named members to bindings (`INotifyPropertyChanged`).
pub trait DataObject {
    fn type_name(&self) -> &str;
    fn get(&self, member: &str) -> Option<Value>;
    /// Writes a member from a two-way binding. Returns false if not writable.
    fn set(&self, _member: &str, _value: Value) -> bool {
        false
    }
    fn display_string(&self) -> String {
        self.type_name().to_string()
    }
    /// The validation error for a member, if any.
    fn error(&self, _member: &str) -> Option<String> {
        None
    }
    /// The object's entries, when it enumerates (a map as an `ItemsSource`).
    fn items(&self) -> Option<Rc<dyn ListSource>> {
        None
    }
}

/// One entry of an enumerated map: `Key` and `Value`, shown as `[key, value]`
/// like .NET's `KeyValuePair`.
pub struct KeyValue {
    pub key: Value,
    pub value: Value,
}

impl DataObject for KeyValue {
    fn type_name(&self) -> &str {
        "KeyValuePair"
    }
    fn get(&self, member: &str) -> Option<Value> {
        match member {
            "Key" => Some(self.key.clone()),
            "Value" => Some(self.value.clone()),
            _ => None,
        }
    }
    fn display_string(&self) -> String {
        format!(
            "[{}, {}]",
            self.key.display_string(),
            self.value.display_string()
        )
    }
}

/// A read-only indexable collection with a change counter.
pub trait ListSource {
    fn len(&self) -> usize;
    fn get(&self, index: usize) -> Value;
    /// Increments whenever the list changes.
    fn version(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Another bindable member of the list (`Count` is built in).
    fn member(&self, _name: &str) -> Option<Value> {
        None
    }
}

/// A command bound to a button or menu item.
pub trait Command {
    fn can_execute(&self, parameter: &Value) -> bool;
    fn execute(&self, parameter: Value);
    /// The implementation, for a host that hands back the command object it
    /// was given.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// `IValueConverter`.
pub trait Converter {
    fn convert(&self, value: &Value, parameter: &Value) -> Value;
    fn convert_back(&self, _value: &Value, _parameter: &Value) -> Option<Value> {
        None
    }
}

/// A simple mutable list usable as `ItemsSource`.
#[derive(Default)]
pub struct VecList {
    items: RefCell<Vec<Value>>,
    version: Cell<u64>,
}

impl VecList {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn from_vec(items: Vec<Value>) -> Rc<Self> {
        Rc::new(Self {
            items: RefCell::new(items),
            version: Cell::new(1),
        })
    }

    fn bump(&self) {
        self.version.set(self.version.get() + 1);
        notify_data_changed();
    }

    pub fn push(&self, v: Value) {
        self.items.borrow_mut().push(v);
        self.bump();
    }

    pub fn insert(&self, index: usize, v: Value) {
        let mut items = self.items.borrow_mut();
        let index = index.min(items.len());
        items.insert(index, v);
        drop(items);
        self.bump();
    }

    pub fn remove(&self, index: usize) -> Option<Value> {
        let mut items = self.items.borrow_mut();
        if index >= items.len() {
            return None;
        }
        let v = items.remove(index);
        drop(items);
        self.bump();
        Some(v)
    }

    pub fn replace(&self, index: usize, v: Value) {
        if let Some(slot) = self.items.borrow_mut().get_mut(index) {
            *slot = v;
        }
        self.bump();
    }

    pub fn move_item(&self, from: usize, to: usize) {
        let mut items = self.items.borrow_mut();
        if from < items.len() {
            let v = items.remove(from);
            let to = to.min(items.len());
            items.insert(to, v);
        }
        drop(items);
        self.bump();
    }

    pub fn clear(&self) {
        self.items.borrow_mut().clear();
        self.bump();
    }

    pub fn set_all(&self, values: Vec<Value>) {
        *self.items.borrow_mut() = values;
        self.bump();
    }

    pub fn to_vec(&self) -> Vec<Value> {
        self.items.borrow().clone()
    }

    pub fn index_of(&self, v: &Value) -> Option<usize> {
        self.items.borrow().iter().position(|x| x.same(v))
    }
}

impl ListSource for VecList {
    fn len(&self) -> usize {
        self.items.borrow().len()
    }

    fn get(&self, index: usize) -> Value {
        self.items.borrow().get(index).cloned().unwrap_or_default()
    }

    fn version(&self) -> u64 {
        self.version.get()
    }
}

/// A property bag object (used for `x:Static`-like fixtures and tests).
pub struct MapObject {
    pub name: String,
    pub values: RefCell<HashMap<String, Value>>,
}

impl MapObject {
    pub fn new(name: impl Into<String>) -> Rc<Self> {
        Rc::new(Self {
            name: name.into(),
            values: RefCell::new(HashMap::new()),
        })
    }

    pub fn insert(&self, k: impl Into<String>, v: Value) {
        self.values.borrow_mut().insert(k.into(), v);
        notify_data_changed();
    }
}

impl DataObject for MapObject {
    fn type_name(&self) -> &str {
        &self.name
    }

    fn get(&self, member: &str) -> Option<Value> {
        self.values.borrow().get(member).cloned()
    }

    fn set(&self, member: &str, value: Value) -> bool {
        self.values.borrow_mut().insert(member.to_string(), value);
        notify_data_changed();
        true
    }
}

/// A command backed by closures.
pub struct FnCommand {
    pub execute: Box<dyn Fn(Value)>,
    pub can_execute: Box<dyn Fn(&Value) -> bool>,
}

impl Command for FnCommand {
    fn can_execute(&self, parameter: &Value) -> bool {
        (self.can_execute)(parameter)
    }

    fn execute(&self, parameter: Value) {
        (self.execute)(parameter)
    }
}

pub struct FnConverter<F: Fn(&Value, &Value) -> Value>(pub F);

impl<F: Fn(&Value, &Value) -> Value> Converter for FnConverter<F> {
    fn convert(&self, value: &Value, parameter: &Value) -> Value {
        (self.0)(value, parameter)
    }
}
