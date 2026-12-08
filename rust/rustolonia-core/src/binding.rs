//! Data binding: `{Binding}` / compiled-binding paths against data contexts,
//! named elements, `$self`, `$parent[T]` and templated parents, with
//! converters, string formats, fallback values and two-way write-back.
//!
//! Re-evaluation is pull-based: whenever data or the tree changes, every live
//! binding is re-read and only changed results are written.

use crate::data::{Converter, DataObject};
use crate::props::{self, p, Prop};
use crate::tree::{Layer, NodeId, Ui};
use crate::value::Value;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Default,
    OneWay,
    TwoWay,
    OneTime,
    OneWayToSource,
}

#[derive(Clone, Debug)]
pub enum Source {
    DataContext,
    Element(Rc<str>),
    SelfNode,
    TemplatedParent,
    Ancestor { type_name: Rc<str>, level: usize },
    Value(Value),
}

#[derive(Clone, Debug)]
pub enum Segment {
    Member(Rc<str>),
    Index(i64),
}

#[derive(Clone, Debug, Default)]
pub struct Path {
    pub negate: u32,
    pub segments: Vec<Segment>,
}

pub trait MultiConverter {
    fn convert(&self, values: &[Value], parameter: &Value) -> Value;
}

/// A multi-value converter stored as a resource (`Value::Any` holding this).
pub struct MultiConverterResource(pub Rc<dyn MultiConverter>);

/// Avalonia's `StringFormatConverter`: formats the values after the first
/// with the first, a .NET format string.
pub struct StringFormatConverter;

impl MultiConverter for StringFormatConverter {
    fn convert(&self, values: &[Value], _: &Value) -> Value {
        match values.split_first() {
            Some((format, args)) => Value::from(format_string(&format.display_string(), args)),
            None => Value::Null,
        }
    }
}

/// The multi-value converter a resource value holds, if any.
pub fn multi_converter_of(value: &Value) -> Option<Rc<dyn MultiConverter>> {
    match value {
        Value::Any(a) => a
            .downcast_ref::<MultiConverterResource>()
            .map(|m| m.0.clone()),
        _ => None,
    }
}

#[derive(Clone)]
pub struct Binding {
    pub source: Source,
    pub path: Path,
    pub mode: Mode,
    pub converter: Option<Rc<dyn Converter>>,
    pub converter_parameter: Value,
    pub fallback: Option<Value>,
    pub target_null: Option<Value>,
    pub string_format: Option<Rc<str>>,
    pub multi: Option<(Vec<Rc<Binding>>, Option<Rc<dyn MultiConverter>>)>,
    pub layer: Layer,
}

impl std::fmt::Debug for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Binding({:?} {:?})", self.source, self.path)
    }
}

impl Default for Binding {
    fn default() -> Self {
        Binding {
            source: Source::DataContext,
            path: Path::default(),
            mode: Mode::Default,
            converter: None,
            converter_parameter: Value::Null,
            fallback: None,
            target_null: None,
            string_format: None,
            multi: None,
            layer: Layer::Local,
        }
    }
}

impl Binding {
    pub fn path(path: &str) -> Binding {
        let (source, path) = parse_path(path);
        Binding {
            source: source.unwrap_or(Source::DataContext),
            path,
            ..Default::default()
        }
    }
}

/// Parses a binding path, including `$self`, `$parent[T;n]`, `#name` and `!`.
pub fn parse_path(text: &str) -> (Option<Source>, Path) {
    let mut text = text.trim();
    let mut negate = 0;
    while let Some(rest) = text.strip_prefix('!') {
        negate += 1;
        text = rest.trim_start();
    }
    let mut source = None;
    if let Some(rest) = text.strip_prefix("$self") {
        source = Some(Source::SelfNode);
        text = rest.trim_start_matches('.');
    } else if let Some(rest) = text.strip_prefix("$parent") {
        let mut type_name: Rc<str> = Rc::from("Control");
        let mut level = 1;
        let mut rest = rest;
        if let Some(inner) = rest.strip_prefix('[') {
            if let Some(end) = inner.find(']') {
                let spec = &inner[..end];
                let (t, l) = spec.split_once(';').unwrap_or((spec, "1"));
                type_name = Rc::from(t.trim().rsplit(':').next().unwrap_or(t).trim());
                level = l.trim().parse().unwrap_or(1);
                rest = &inner[end + 1..];
            }
        }
        source = Some(Source::Ancestor { type_name, level });
        text = rest.trim_start_matches('.');
    } else if let Some(rest) = text.strip_prefix('#') {
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        source = Some(Source::Element(Rc::from(&rest[..end])));
        text = rest[end..].trim_start_matches('.');
    }
    let mut segments = Vec::new();
    let mut buf = String::new();
    let mut chars = text.chars().peekable();
    let mut paren_depth = 0;
    while let Some(c) = chars.next() {
        match c {
            '(' => {
                paren_depth += 1;
                buf.push(c);
            }
            ')' => {
                paren_depth -= 1;
                buf.push(c);
            }
            '.' if paren_depth == 0 => {
                push_member(&mut segments, &buf);
                buf.clear();
            }
            '[' if paren_depth == 0 => {
                push_member(&mut segments, &buf);
                buf.clear();
                let mut idx = String::new();
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    idx.push(c);
                }
                match idx.trim().parse::<i64>() {
                    Ok(i) => segments.push(Segment::Index(i)),
                    Err(_) => segments.push(Segment::Member(Rc::from(idx.trim()))),
                }
            }
            _ => buf.push(c),
        }
    }
    push_member(&mut segments, &buf);
    (source, Path { negate, segments })
}

fn push_member(segments: &mut Vec<Segment>, raw: &str) {
    let mut m = raw.trim();
    // Strip casts: `((vm:Type)DataContext)` -> `DataContext`.
    while m.starts_with('(') {
        if let Some(end) = m.rfind(')') {
            let inner = &m[1..end];
            if let Some(cast_end) = inner.find(')') {
                m = inner[cast_end + 1..].trim();
            } else {
                // Attached property `(Grid.Row)`.
                m = inner;
                break;
            }
        } else {
            break;
        }
    }
    let m = m.trim_end_matches(')').trim();
    if m.is_empty() {
        return;
    }
    segments.push(Segment::Member(Rc::from(m)));
}

/// Properties whose bindings default to two-way.
pub fn default_two_way(prop: Prop) -> bool {
    matches!(
        prop,
        p::TEXT
            | p::IS_CHECKED
            | p::VALUE
            | p::SELECTED_INDEX
            | p::SELECTED_ITEM
            | p::IS_EXPANDED
            | p::IS_SELECTED
            | p::IS_DROP_DOWN_OPEN
            | p::IS_PANE_OPEN
            | p::OFFSET
            | p::IS_OPEN
            | p::CARET_INDEX
    ) || props::name(prop).ends_with("SelectedDate")
}

fn effective_mode(b: &Binding, prop: Prop) -> Mode {
    match b.mode {
        Mode::Default => {
            if default_two_way(prop) {
                Mode::TwoWay
            } else {
                Mode::OneWay
            }
        }
        m => m,
    }
}

/// Resolves the binding's source root.
fn source_root(ui: &Ui, id: NodeId, prop: Prop, b: &Binding) -> Option<Value> {
    match &b.source {
        Source::DataContext => {
            if prop == p::DATA_CONTEXT {
                let parent = ui.inheritance_parent(id)?;
                Some(ui.get(parent, p::DATA_CONTEXT))
            } else {
                Some(ui.get(id, p::DATA_CONTEXT))
            }
        }
        Source::Element(name) => ui.find_name(id, name).map(Value::Node),
        Source::SelfNode => Some(Value::Node(id)),
        Source::TemplatedParent => ui.try_node(id)?.templated_parent.map(Value::Node),
        Source::Ancestor { type_name, level } => {
            ui.find_ancestor(id, type_name, *level).map(Value::Node)
        }
        Source::Value(v) => Some(v.clone()),
    }
}

/// Reads one member of a value.
pub fn member(ui: &Ui, target: &Value, name: &str) -> Option<Value> {
    match target {
        Value::Object(o) => o.get(name),
        Value::Node(n) => {
            if !ui.exists(*n) {
                return None;
            }
            match name {
                "Bounds" => Some(Value::Rect(ui.node(*n).bounds)),
                "DesiredSize" => Some(Value::Size(ui.node(*n).desired)),
                "Classes" => Some(Value::Strings(Rc::new(
                    ui.node(*n).classes.iter().map(|c| c.to_string()).collect(),
                ))),
                "IsPointerOver" => Some(Value::Bool(
                    ui.has_pseudo(*n, crate::tree::pseudo::POINTEROVER),
                )),
                "IsFocused" => Some(Value::Bool(ui.focus == Some(*n))),
                "IsEffectivelyEnabled" => {
                    Some(Value::Bool(crate::controls::is_effectively_enabled(ui, *n)))
                }
                "ActualWidth" => Some(Value::Double(ui.node(*n).bounds.width)),
                "ActualHeight" => Some(Value::Double(ui.node(*n).bounds.height)),
                "ItemCount" => Some(Value::Int(crate::controls::items::item_count(ui, *n) as i64)),
                // `ProgressBar.Percentage`, which Avalonia computes.
                "Percentage" if ui.node(*n).kind == crate::types::Kind::ProgressBar => {
                    let (min, max) = (
                        ui.get_f64(*n, props::p::MINIMUM),
                        ui.get_f64(*n, props::p::MAXIMUM),
                    );
                    let value = ui.get_f64(*n, props::p::VALUE);
                    Some(Value::Double(if max == min {
                        100.0
                    } else {
                        (value - min) / (max - min) * 100.0
                    }))
                }
                // The IME composition, which the core keeps on the text box
                // (null when there is none), as Avalonia's TextPresenter
                // reports it: templates show their placeholder only without
                // one.
                "PreeditText"
                    if matches!(
                        ui.node(*n).kind,
                        crate::types::Kind::TextPresenter | crate::types::Kind::TextBox
                    ) =>
                {
                    let owner = match ui.node(*n).kind {
                        crate::types::Kind::TextPresenter => {
                            crate::layout::text_presenter_owner(ui, *n)
                        }
                        _ => *n,
                    };
                    Some(
                        ui.node(owner)
                            .state
                            .preedit
                            .as_ref()
                            .map_or(Value::Null, |(text, _)| Value::from(text.clone())),
                    )
                }
                _ if ui.node(*n).kind == crate::types::Kind::TextBox => {
                    if let Some(can) = crate::input::text_box_can(ui, *n, name) {
                        return Some(Value::Bool(can));
                    }
                    if let Some(cmd) = crate::input::text_box_method(*n, name) {
                        return Some(cmd);
                    }
                    Some(ui.get(*n, props::find_prop(name)?))
                }
                _ => {
                    let prop = props::find_prop(name)?;
                    Some(ui.get(*n, prop))
                }
            }
        }
        Value::List(l) => match name {
            "Count" | "Length" => Some(Value::Int(l.len() as i64)),
            _ => l.member(name),
        },
        Value::Strings(s) => match name {
            "Count" | "Length" => Some(Value::Int(s.len() as i64)),
            _ => None,
        },
        Value::Str(s) => match name {
            "Length" => Some(Value::Int(s.chars().count() as i64)),
            _ => None,
        },
        Value::Rect(r) => match name {
            "Width" => Some(Value::Double(r.width)),
            "Height" => Some(Value::Double(r.height)),
            "X" => Some(Value::Double(r.x)),
            "Y" => Some(Value::Double(r.y)),
            _ => None,
        },
        Value::Size(s) => match name {
            "Width" => Some(Value::Double(s.width)),
            "Height" => Some(Value::Double(s.height)),
            _ => None,
        },
        _ => None,
    }
}

fn index(target: &Value, i: i64) -> Option<Value> {
    match target {
        Value::List(l) => {
            if i >= 0 && (i as usize) < l.len() {
                Some(l.get(i as usize))
            } else {
                None
            }
        }
        Value::Strings(s) => s.get(i as usize).map(|s| Value::str(s)),
        _ => None,
    }
}

/// Walks the path; returns the final value (None when a link is missing).
fn walk(ui: &Ui, root: Value, path: &Path) -> Option<Value> {
    let mut current = root;
    for seg in &path.segments {
        current = match seg {
            Segment::Member(m) => member(ui, &current, m)?,
            Segment::Index(i) => index(&current, *i)?,
        };
    }
    Some(current)
}

/// Applies a member binding (`DisplayMemberBinding`, `SelectedValueBinding`,
/// `ValueMemberBinding`) to an item: a stored `Binding` or a path string.
/// Without one the item itself is the value.
pub fn member_value(ui: &Ui, member_binding: &Value, item: &Value) -> Value {
    let path = match member_binding {
        Value::Any(a) => match a.downcast_ref::<Binding>() {
            Some(b) => b.path.clone(),
            None => return item.clone(),
        },
        Value::Str(s) if !s.is_empty() => parse_path(s).1,
        _ => return item.clone(),
    };
    let v = walk(ui, item.clone(), &path).unwrap_or(Value::Null);
    match member_binding {
        Value::Any(a) => match a
            .downcast_ref::<Binding>()
            .and_then(|b| b.converter.clone())
        {
            Some(c) => c.convert(&v, &Value::Null),
            None => v,
        },
        _ => v,
    }
}

/// Evaluates `b` for `(id, prop)` without storing it.
pub fn evaluate_detached(ui: &Ui, id: NodeId, prop: Prop, b: &Binding) -> Option<Value> {
    if let Some((parts, conv)) = &b.multi {
        let values: Vec<Value> = parts
            .iter()
            .map(|part| evaluate_detached(ui, id, prop, part).unwrap_or_default())
            .collect();
        let v = match conv {
            Some(c) => c.convert(&values, &b.converter_parameter),
            None => match &b.string_format {
                Some(f) => Value::from(format_string(f, &values)),
                None => values.first().cloned().unwrap_or_default(),
            },
        };
        return Some(props::coerce(prop, v));
    }
    let root = source_root(ui, id, prop, b);
    let raw = root.and_then(|r| walk(ui, r, &b.path));
    let mut value = match raw {
        Some(v) => v,
        None => return b.fallback.clone().map(|f| props::coerce(prop, f)),
    };
    if value.is_null() {
        if let Some(t) = &b.target_null {
            value = t.clone();
        }
    }
    for _ in 0..b.path.negate {
        value = Value::Bool(!value.is_truthy());
    }
    if let Some(c) = &b.converter {
        value = c.convert(&value, &b.converter_parameter);
    }
    if let Some(f) = &b.string_format {
        value = Value::from(format_string(f, std::slice::from_ref(&value)));
    }
    Some(props::coerce(prop, value))
}

/// Re-evaluates the binding on `(id, prop)` and stores a changed result.
pub fn evaluate_one(ui: &mut Ui, id: NodeId, prop: Prop) {
    let Some(b) = ui.binding_of(id, prop) else {
        return;
    };
    let mode = effective_mode(&b, prop);
    if mode == Mode::OneWayToSource {
        return;
    }
    let value = evaluate_detached(ui, id, prop, &b);
    let slot = ui.node(id).slots.get(&prop);
    let previous = slot.and_then(|s| s.binding_value.clone());
    let unchanged = match (&previous, &value) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => slot.is_some_and(|s| s.binding_value.is_some()),
        _ => false,
    };
    if unchanged && previous.is_some() {
        return;
    }
    if mode == Mode::OneTime && previous.is_some() {
        return;
    }
    if let Some(slot) = ui.node_mut(id).slots.get_mut(&prop) {
        slot.binding_value = Some(value.clone().unwrap_or_default());
    }
    ui.in_binding_update = true;
    ui.set_layer(id, prop, b.layer, value);
    ui.in_binding_update = false;
}

/// Whether `id` is in a window: in its visual tree, or a logical child of
/// a node that is (a table's columns, a menu's items), whose bindings read
/// that node's data context.
fn attached(ui: &Ui, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..32 {
        let Some(n) = cur.and_then(|c| ui.try_node(c)) else {
            return false;
        };
        if n.window.is_some() || n.is_root {
            return true;
        }
        cur = ui.inheritance_parent(cur.unwrap());
    }
    false
}

/// Re-evaluates every binding when data or the tree changed.
pub fn update_bindings(ui: &mut Ui) {
    let epoch = crate::data::data_epoch();
    if !ui.bindings_dirty && epoch == ui.last_data_epoch {
        return;
    }
    ui.bindings_dirty = false;
    ui.last_data_epoch = epoch;
    // DataContext bindings first so dependants see fresh contexts.
    for pass in 0..2 {
        for id in ui.all_ids() {
            if !ui.try_node(id).is_some_and(|_| attached(ui, id)) {
                continue;
            }
            let Some(node) = ui.try_node(id) else {
                continue;
            };
            let props: Vec<Prop> = node
                .slots
                .iter()
                .filter(|(p, s)| s.binding.is_some() && ((**p == p::DATA_CONTEXT) == (pass == 0)))
                .map(|(p, _)| *p)
                .collect();
            for prop in props {
                evaluate_one(ui, id, prop);
            }
        }
    }
}

/// Pushes a UI-side change through a two-way binding to its source.
pub fn write_back(ui: &mut Ui, id: NodeId, prop: Prop, value: Value) {
    if ui.in_binding_update {
        return;
    }
    let Some(b) = ui.binding_of(id, prop) else {
        return;
    };
    let mode = effective_mode(&b, prop);
    if mode != Mode::TwoWay && mode != Mode::OneWayToSource {
        return;
    }
    if b.path.segments.is_empty() {
        return;
    }
    let mut value = value;
    if let Some(c) = &b.converter {
        match c.convert_back(&value, &b.converter_parameter) {
            Some(v) => value = v,
            None => return,
        }
    }
    for _ in 0..b.path.negate {
        value = Value::Bool(!value.is_truthy());
    }
    let Some(root) = source_root(ui, id, prop, &b) else {
        return;
    };
    let (last, parents) = b.path.segments.split_last().unwrap();
    let parent_path = Path {
        negate: 0,
        segments: parents.to_vec(),
    };
    let Some(target) = walk(ui, root, &parent_path) else {
        return;
    };
    let Segment::Member(name) = last else {
        return;
    };
    if let Some(slot) = ui.node_mut(id).slots.get_mut(&prop) {
        slot.binding_value = Some(value.clone());
    }
    match target {
        Value::Object(o) => {
            let name = name.clone();
            ui.defer(move || {
                o.set(&name, value);
            });
        }
        Value::Node(n) => {
            if let Some(tp) = props::find_prop(name) {
                if ui.exists(n) && !(n == id && tp == prop) {
                    ui.set_from_ui(n, tp, value);
                }
            }
        }
        _ => {}
    }
}

/// .NET composite formatting: `{0}`, `{0:N2}`, `{0:F1}`, `{0:P0}`, `{0,5}`.
pub fn format_string(format: &str, args: &[Value]) -> String {
    let format = format.strip_prefix("{}").unwrap_or(format);
    if !format.contains('{') {
        // Bare format specifier ("N2"): apply to the first argument.
        return args
            .first()
            .map(|a| format_value(a, format))
            .unwrap_or_default();
    }
    let mut out = String::new();
    let chars: Vec<char> = format.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            if chars.get(i + 1) == Some(&'{') {
                out.push('{');
                i += 2;
                continue;
            }
            let end = chars[i..].iter().position(|c| *c == '}').map(|e| e + i);
            let Some(end) = end else {
                out.push(c);
                i += 1;
                continue;
            };
            let spec: String = chars[i + 1..end].iter().collect();
            let (head, fmt) = spec.split_once(':').unwrap_or((&spec, ""));
            let (index, width) = head.split_once(',').unwrap_or((head, ""));
            let arg = index
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|i| args.get(i))
                .cloned()
                .unwrap_or_default();
            let mut s = format_value(&arg, fmt);
            if let Ok(w) = width.trim().parse::<i64>() {
                let w_abs = w.unsigned_abs() as usize;
                let len = s.chars().count();
                if len < w_abs {
                    let pad = " ".repeat(w_abs - len);
                    s = if w < 0 { s + &pad } else { pad + &s };
                }
            }
            out.push_str(&s);
            i = end + 1;
        } else if c == '}' && chars.get(i + 1) == Some(&'}') {
            out.push('}');
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

pub fn format_value(v: &Value, fmt: &str) -> String {
    let fmt = fmt.trim();
    if fmt.is_empty() {
        return v.display_string();
    }
    let Some(n) = v
        .as_f64()
        .filter(|_| !matches!(v, Value::Str(_)) || v.as_f64().is_some())
    else {
        return v.display_string();
    };
    let (kind, digits) = fmt.split_at(1);
    let digits: Option<usize> = digits.parse().ok();
    match kind {
        "N" | "n" => group_thousands(&format!("{:.*}", digits.unwrap_or(2), n)),
        "F" | "f" => format!("{:.*}", digits.unwrap_or(2), n),
        "P" | "p" => format!("{:.*}%", digits.unwrap_or(2), n * 100.0),
        "D" | "d" => format!("{:0width$}", n as i64, width = digits.unwrap_or(0)),
        "X" | "x" => {
            let s = format!("{:0width$X}", n as i64, width = digits.unwrap_or(0));
            if kind == "x" {
                s.to_lowercase()
            } else {
                s
            }
        }
        "E" | "e" => format!("{:.*e}", digits.unwrap_or(6), n),
        "G" | "g" => crate::value::format_double(n),
        _ => custom_numeric(n, fmt),
    }
}

fn group_thousands(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map(|r| ("-", r)).unwrap_or(("", s));
    let (int, frac) = rest.split_once('.').unwrap_or((rest, ""));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    if frac.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{frac}")
    }
}

/// Minimal custom numeric format: `0`, `0.0`, `#,##0.00`, `0'%'`.
fn custom_numeric(n: f64, fmt: &str) -> String {
    let (core, suffix) = match fmt.find(|c: char| !matches!(c, '0' | '#' | '.' | ',')) {
        Some(i) => (&fmt[..i], fmt[i..].trim_matches('\'').to_string()),
        None => (fmt, String::new()),
    };
    let decimals = core.split_once('.').map(|(_, d)| d.len()).unwrap_or(0);
    let mut s = format!("{:.*}", decimals, n);
    if core.contains(',') {
        s = group_thousands(&s);
    }
    s + &suffix
}

/// A converter that maps a value through a closure (used by built-ins).
pub struct ClosureConverter(pub Box<dyn Fn(&Value, &Value) -> Value>);

impl Converter for ClosureConverter {
    fn convert(&self, value: &Value, parameter: &Value) -> Value {
        (self.0)(value, parameter)
    }
}

/// Built-in converters reachable via `{x:Static}`.
pub fn builtin_converter(name: &str) -> Option<Rc<dyn Converter>> {
    let f: Box<dyn Fn(&Value, &Value) -> Value> = match name {
        "ObjectConverters.IsNull" => Box::new(|v, _| Value::Bool(v.is_null())),
        "ObjectConverters.IsNotNull" => Box::new(|v, _| Value::Bool(!v.is_null())),
        "StringConverters.IsNullOrEmpty" => {
            Box::new(|v, _| Value::Bool(v.is_null() || v.display_string().is_empty()))
        }
        "StringConverters.IsNotNullOrEmpty" => {
            Box::new(|v, _| Value::Bool(!(v.is_null() || v.display_string().is_empty())))
        }
        "BoolConverters.Not" => Box::new(|v, _| Value::Bool(!v.is_truthy())),
        "BoolConverters.And" | "BoolConverters.Or" => Box::new(|v, _| v.clone()),
        _ => return None,
    };
    Some(Rc::new(ClosureConverter(f)))
}

/// `ObjectConverters.Equal`-style multi converters.
pub fn builtin_multi_converter(name: &str) -> Option<Rc<dyn MultiConverter>> {
    struct And;
    impl MultiConverter for And {
        fn convert(&self, values: &[Value], _: &Value) -> Value {
            Value::Bool(values.iter().all(Value::is_truthy))
        }
    }
    struct Or;
    impl MultiConverter for Or {
        fn convert(&self, values: &[Value], _: &Value) -> Value {
            Value::Bool(values.iter().any(Value::is_truthy))
        }
    }
    match name {
        "BoolConverters.And" => Some(Rc::new(And)),
        "BoolConverters.Or" => Some(Rc::new(Or)),
        _ => None,
    }
}

/// Exposes a node's DataContext object, if it is one.
pub fn data_object(ui: &Ui, id: NodeId) -> Option<Rc<dyn DataObject>> {
    ui.get(id, p::DATA_CONTEXT).as_object()
}
