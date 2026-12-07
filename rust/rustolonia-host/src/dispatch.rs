//! Generic dispatch of projected (generated) interface members onto the core:
//! `get_x`/`set_x` map to properties, `advise_x`/`unadvise_x` to events,
//! `create_x` on the control factory to node creation, and statics
//! interfaces to attached properties. Members with behaviour beyond a
//! property are handled explicitly.

use crate::abi::IFACES;
use crate::com::{
    alloc_str, iface_by_name, new_obj, node_obj, node_of, out, read_str, Arg, ComObj, Foreign,
    Target,
};
use crate::convert::{self, arg_value, release_raw, with_host_ui, write_value};
use crate::coverage::{self, Route};
use rustolonia_core::data::{ListSource, VecList};
use rustolonia_core::props::{self, Prop};
use rustolonia_core::tree::{EventArgs, NodeId, RoutedEvent, Ui};
use rustolonia_core::value::Brush;
use rustolonia_core::{platform, Value};
use rustolonia_sys::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;

/// `foo_bar` -> `FooBar`.
pub fn pascal(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    for word in snake.split('_') {
        // The ABI writes an acronym as one word (`inline_ui_container`).
        if word == "ui" {
            out.push_str("UI");
            continue;
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.extend(chars);
        }
    }
    out
}

fn fail(message: impl AsRef<str>) -> i32 {
    crate::set_last_error(message.as_ref());
    E_FAIL
}

fn not_impl(iface: &str, member: &str) -> i32 {
    crate::set_last_error(&format!(
        "{iface}::{member} is not supported by the Rust host"
    ));
    E_NOTIMPL
}

pub(crate) fn dispatch(obj: &ComObj, member: &'static str, args: &mut [Arg]) -> i32 {
    let outer = coverage::begin();
    let hr = dispatch_inner(obj, member, args);
    // Avalonia raises change events (TextChanged, SelectionChanged, ...)
    // before a setter returns, so their handlers, two-way bindings among
    // them, see the change at once; the core queues them.
    if platform::check_access() {
        convert::flush_pending_effects();
    }
    coverage::finish(outer, IFACES[obj.iface].name, member, hr);
    hr
}

fn dispatch_inner(obj: &ComObj, member: &'static str, args: &mut [Arg]) -> i32 {
    let iface = IFACES[obj.iface].name;
    if member == "get_lifetime_token" {
        // The token is an owned COM reference that keeps the projected object
        // alive: the object itself, AddRef'd for the caller.
        let p = obj as *const ComObj as *mut ComObj;
        unsafe {
            crate::com::add_ref(p);
            out(args[0].ptr() as *mut i64, p as i64);
        }
        return S_OK;
    }
    if let Target::Other(data) = &obj.target {
        coverage::mark(Route::Hand);
        return crate::app::dispatch_hand(iface, data.as_ref(), member, args);
    }
    if !platform::check_access() {
        return fail(format!("{iface}::{member} called off the UI thread"));
    }
    let hr = match &obj.target {
        Target::Factory => factory(member, args),
        Target::Node(n) => node(*n, iface, member, args),
        Target::Statics(owner) => statics(owner, member, args),
        Target::Brush(b) => brush(&b.borrow(), member, args),
        Target::Classes(n) => classes(*n, member, args),
        Target::ControlList { node, prop } => control_list(*node, prop, member, args),
        Target::ValueList(list) => value_list(list, member, args),
        Target::Args(lists) => selection_args(lists, member, args),
        Target::Other(_) => unreachable!(),
    };
    if hr == E_NOTIMPL {
        return not_impl(iface, member);
    }
    platform::request_update();
    hr
}

// ----- factory -----------------------------------------------------------------------------

fn factory(member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "create_solid_color_brush" => {
                let brush = Brush::Solid {
                    color: convert::color(args[0].color()),
                    opacity: args[1].f64(),
                };
                out(
                    args[2].ptr() as *mut *mut c_void,
                    new_obj("IAvnBrush", Target::Brush(RefCell::new(brush))),
                );
                S_OK
            }
            "create_linear_gradient_brush" => {
                let brush = convert::linear_brush(
                    args[0].f64(),
                    args[2].i32(),
                    &args[3].gradient_stop_buffer(),
                    args[4].relative_point(),
                    args[5].relative_point(),
                );
                out(
                    args[6].ptr() as *mut *mut c_void,
                    new_obj(
                        "IAvnLinearGradientBrush",
                        Target::Brush(RefCell::new(brush)),
                    ),
                );
                S_OK
            }
            "create_radial_gradient_brush" => {
                let brush = convert::radial_brush(
                    args[0].f64(),
                    args[2].i32(),
                    &args[3].gradient_stop_buffer(),
                    args[4].relative_point(),
                    args[6].relative_scalar(),
                    args[7].relative_scalar(),
                );
                out(
                    args[8].ptr() as *mut *mut c_void,
                    new_obj(
                        "IAvnRadialGradientBrush",
                        Target::Brush(RefCell::new(brush)),
                    ),
                );
                S_OK
            }
            _ => {
                if let Some(rest) = member
                    .strip_prefix("get_")
                    .and_then(|r| r.strip_suffix("_statics"))
                {
                    let Arg::OutIface(p, iface) = args[0] else {
                        return E_INVALIDARG;
                    };
                    out(p, new_obj(iface, Target::Statics(pascal(rest))));
                    return S_OK;
                }
                let Some(rest) = member.strip_prefix("create_") else {
                    return E_NOTIMPL;
                };
                let Arg::OutIface(p, iface) = args[0] else {
                    return E_INVALIDARG;
                };
                let ty = match pascal(rest).as_str() {
                    "AvaloniaObject" | "StyledElement" => "Control".to_string(),
                    other => other.to_string(),
                };
                let node = with_host_ui(|ui| ui.create(&ty));
                out(p, new_obj(iface, Target::Node(node)));
                S_OK
            }
        }
    }
}

// ----- statics (attached properties) ----------------------------------------------------------

fn attached_prop(owner: &str, name: &str) -> Prop {
    let full = format!("{owner}.{name}");
    let found = props::find_prop(&full).or_else(|| match (owner, name) {
        ("ToolTip", "Tip") => props::find_prop("ToolTip.Tip"),
        _ => None,
    });
    coverage::mark(if found.is_some_and(props::is_builtin) {
        Route::PropDeclared
    } else {
        Route::PropDynamic
    });
    found.unwrap_or_else(|| props::prop(&full))
}

fn statics(owner: &str, member: &str, args: &mut [Arg]) -> i32 {
    let Some(target) = (unsafe { node_of(args[0].ptr()) }) else {
        return E_INVALIDARG;
    };
    if let Some(rest) = member.strip_prefix("get_") {
        let name = pascal(rest);
        let prop = attached_prop(owner, &name);
        let value = with_host_ui(|ui| ui.get(target, prop));
        unsafe { write_value(&name, &args[1], &value) };
        S_OK
    } else if let Some(rest) = member.strip_prefix("set_") {
        let name = pascal(rest);
        let prop = attached_prop(owner, &name);
        let value = unsafe { arg_value(&name, &args[1]) };
        with_host_ui(|ui| set_prop(ui, target, prop, value));
        S_OK
    } else {
        E_NOTIMPL
    }
}

// ----- brushes ----------------------------------------------------------------------------------

fn brush(b: &Brush, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match (member, b) {
            ("get_color", _) => {
                out(
                    args[0].ptr() as *mut AvnColor,
                    AvnColor {
                        argb: b.approx_color().to_u32(),
                    },
                );
            }
            (
                "get_opacity",
                Brush::Solid { opacity, .. }
                | Brush::Linear { opacity, .. }
                | Brush::Radial { opacity, .. },
            ) => out(args[0].ptr() as *mut f64, *opacity),
            ("get_spread_method", _) => out(args[0].ptr() as *mut i32, 0),
            ("get_stop_count", Brush::Linear { stops, .. } | Brush::Radial { stops, .. }) => {
                out(args[0].ptr() as *mut i32, stops.len().min(8) as i32)
            }
            ("get_stops", Brush::Linear { stops, .. } | Brush::Radial { stops, .. }) => {
                let mut buffer: AvnGradientStopBuffer = std::mem::zeroed();
                for (i, s) in stops.iter().take(8).enumerate() {
                    buffer.stops[i] = AvnGradientStop {
                        offset: s.offset,
                        color: AvnColor {
                            argb: s.color.to_u32(),
                        },
                    };
                }
                out(args[0].ptr() as *mut AvnGradientStopBuffer, buffer);
            }
            ("get_start_point", Brush::Linear { start, .. }) => out(
                args[0].ptr() as *mut AvnRelativePoint,
                AvnRelativePoint {
                    x: start.x,
                    y: start.y,
                    unit: 0,
                },
            ),
            ("get_end_point", Brush::Linear { end, .. }) => out(
                args[0].ptr() as *mut AvnRelativePoint,
                AvnRelativePoint {
                    x: end.x,
                    y: end.y,
                    unit: 0,
                },
            ),
            ("get_center" | "get_gradient_origin", Brush::Radial { center, .. }) => out(
                args[0].ptr() as *mut AvnRelativePoint,
                AvnRelativePoint {
                    x: center.x,
                    y: center.y,
                    unit: 0,
                },
            ),
            ("get_radius_x", Brush::Radial { radius_x, .. }) => out(
                args[0].ptr() as *mut AvnRelativeScalar,
                AvnRelativeScalar {
                    scalar: *radius_x,
                    unit: 0,
                },
            ),
            ("get_radius_y", Brush::Radial { radius_y, .. }) => out(
                args[0].ptr() as *mut AvnRelativeScalar,
                AvnRelativeScalar {
                    scalar: *radius_y,
                    unit: 0,
                },
            ),
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

// ----- nodes --------------------------------------------------------------------------------------

/// Sets a property from the API (local value), treating NaN sizes as "unset".
pub fn set_prop(ui: &mut Ui, n: NodeId, prop: Prop, value: Value) {
    let value = coerce(ui, n, prop, value);
    if rustolonia_core::types::is_a(ui.node(n).ty, "AutoCompleteBox") {
        // A null `TextFilter` is kept: it turns string filtering off.
        if prop == props::p::TEXT_FILTER && value.is_null() {
            ui.set(n, prop, Value::Null);
            return;
        }
        // A new `FilterMode` brings its own filter.
        if prop == props::p::FILTER_MODE {
            ui.clear(n, props::p::TEXT_FILTER);
        }
    }
    match value {
        Value::Double(d) if d.is_nan() => ui.clear(n, prop),
        // For a nullable bool, null is a state of its own (indeterminate), not
        // the default.
        Value::Null if convert::is_nullable_bool(&props::name(prop)) => {
            ui.set(n, prop, Value::Null)
        }
        Value::Null => ui.clear(n, prop),
        v => ui.set(n, prop, v),
    }
}

/// .NET's `FormatException`, `InvalidOperationException` and
/// `FileNotFoundException` as HRESULTs.
const COR_E_FORMAT: i32 = 0x8013_1537_u32 as i32;
const COR_E_INVALIDOPERATION: i32 = 0x8013_1509_u32 as i32;
const COR_E_FILENOTFOUND: i32 = 0x8007_0002_u32 as i32;

/// The error the .NET host returns for text it cannot convert to the
/// property's type, as an HRESULT and message; `None` when it converts.
fn rejects(ui: &Ui, n: NodeId, prop: Prop, value: &Value) -> Option<(i32, String)> {
    use props::{p, PropType};
    let Value::Str(s) = value else {
        return None;
    };
    let text = s.trim();
    let name = props::name(prop);
    let format = || Some((COR_E_FORMAT, format!("'{s}' is not a valid {name}.")));
    let ty = ui.node(n).ty;
    let is = |base| rustolonia_core::types::is_a(ty, base);
    match props::prop_type(prop) {
        PropType::Enum(def) if def.parse(text).is_none() => return format(),
        // `decimal` text (`NumericUpDown`); empty is null.
        PropType::Double if !text.is_empty() && text.parse::<f64>().is_err() => return format(),
        _ => {}
    }
    let date = matches!(
        prop,
        p::DISPLAY_DATE
            | p::DISPLAY_DATE_START
            | p::DISPLAY_DATE_END
            | p::SELECTED_DATE
            | p::MIN_YEAR
            | p::MAX_YEAR
    );
    if date && !text.is_empty() && rustolonia_core::date::date_of(value).is_none() {
        return format();
    }
    if prop == p::SELECTED_TIME
        && !text.is_empty()
        && rustolonia_core::date::time_of(value).is_none()
    {
        return format();
    }
    if prop == p::BOX_SHADOW && rustolonia_core::shadow::parse(text).is_none() {
        return format();
    }
    if prop == p::WIDTH
        && is("TableViewColumn")
        && rustolonia_core::value::GridLength::parse(text).is_none()
    {
        return format();
    }
    if prop == p::REQUESTED_THEME_VARIANT
        && !text.is_empty()
        && !["Default", "Light", "Dark"]
            .iter()
            .any(|v| v.eq_ignore_ascii_case(text))
    {
        return format();
    }
    if prop == p::TEXT_DECORATIONS && !s.is_empty() {
        if let Err(e) = text_decorations(s) {
            return Some(e);
        }
    }
    if prop == p::RENDER_TRANSFORM
        && !text.is_empty()
        && rustolonia_core::value::Transform::parse(text).is_none()
    {
        return Some((COR_E_FORMAT, format!("Invalid transform string: '{s}'.")));
    }
    if prop == p::RENDER_TRANSFORM_ORIGIN && parse_relative_point(text).is_none() {
        return Some((COR_E_FORMAT, "Invalid RelativePoint.".to_string()));
    }
    if prop == p::CURSOR
        && !text.is_empty()
        && rustolonia_core::input::standard_cursor(text).is_none()
    {
        return Some((E_INVALIDARG, format!("Unrecognized cursor type '{s}'.")));
    }
    if prop == p::CLOCK_IDENTIFIER && !matches!(text, "12HourClock" | "24HourClock") {
        return Some((
            E_INVALIDARG,
            format!("'{s}' is not a clock identifier: use 12HourClock or 24HourClock."),
        ));
    }
    if prop == p::SOURCE
        && is("Image")
        && !text.is_empty()
        && rustolonia_core::resources::load_image(text).is_none()
    {
        return Some((
            COR_E_FILENOTFOUND,
            format!("Could not find or load image '{s}'."),
        ));
    }
    None
}

/// Avalonia's coercions of values set through the ABI.
fn coerce(ui: &Ui, n: NodeId, prop: Prop, value: Value) -> Value {
    use props::p;
    let ty = ui.node(n).ty;
    let is = |base| rustolonia_core::types::is_a(ty, base);
    // Opening needs a place to show in: a flyout's target, a tooltip's
    // owner, an attached drop-down.
    let opens = value.as_bool() == Some(true)
        && (prop == p::IS_OPEN && is("FlyoutBase")
            || prop == p::IS_DROP_DOWN_OPEN && is("AutoCompleteBox")
            || prop == p::TOOLTIP_IS_OPEN);
    if opens {
        let anchor = match ui.get(n, p::PLACEMENT_TARGET) {
            Value::Node(t) if ui.exists(t) => t,
            _ => ui.node(n).inheritance_parent.unwrap_or(n),
        };
        if attached_root(ui, anchor).is_none() {
            return Value::Bool(false);
        }
    }
    let int = |v: &Value| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64));
    // `SelectedPageIndex` stays within the pages.
    if prop == p::SELECTED_PAGE_INDEX && is("PipsPager") {
        if let Some(i) = int(&value) {
            let pages = ui.get_i64(n, p::NUMBER_OF_PAGES);
            return Value::Int(i.min(pages - 1).max(0));
        }
    }
    // Text that does not parse as the property's type reads back as
    // Avalonia's parse of it: an empty collection, or null.
    if let Value::Str(s) = &value {
        use rustolonia_core::props::{prop_type, PropType};
        match prop_type(prop) {
            PropType::Points | PropType::Doubles
                if rustolonia_core::geom::parse_numbers(s).is_none() =>
            {
                return Value::str("");
            }
            _ => {}
        }
        if prop == p::FONT_FEATURES {
            return Value::str(&font_features(s));
        }
        if prop == p::FONT_VARIATIONS && !valid_font_variations(s) {
            return Value::Null;
        }
        // An icon is a file or resource that loads.
        if prop == p::ICON && (is("Window") || is("TrayIcon")) {
            let loads = s.contains("://") || std::path::Path::new(&**s).is_file();
            if !loads {
                return Value::Null;
            }
        }
    }
    // Text for a transform, an origin or a cursor reads back as Avalonia
    // prints it; empty text clears a transform or cursor.
    if let Value::Str(s) = &value {
        let text = s.trim();
        if prop == p::TEXT_DECORATIONS {
            if s.is_empty() {
                return Value::Null;
            }
            return text_decorations(s).map_or(Value::Null, Value::from);
        }
        if prop == p::RENDER_TRANSFORM {
            return rustolonia_core::value::Transform::parse(text)
                .map_or(Value::Null, |t| Value::Transform(Rc::new(t)));
        }
        if prop == p::RENDER_TRANSFORM_ORIGIN {
            return Value::from(relative_point_text(&value));
        }
        if prop == p::CURSOR {
            return rustolonia_core::input::standard_cursor(text).map_or(Value::Null, Value::str);
        }
    }
    // A scroll offset stays within the scrollable extent.
    if prop == p::OFFSET && is("ScrollViewer") {
        if let Value::Point(pt) = &value {
            let size = |prop| match ui.get(n, prop) {
                Value::Size(s) => s,
                _ => rustolonia_core::geom::Size::new(0.0, 0.0),
            };
            let (extent, viewport) = (size(p::EXTENT), size(p::VIEWPORT));
            let max_x = (extent.width - viewport.width).max(0.0);
            let max_y = (extent.height - viewport.height).max(0.0);
            return Value::Point(rustolonia_core::geom::Point::new(
                pt.x.clamp(0.0, max_x),
                pt.y.clamp(0.0, max_y),
            ));
        }
    }
    // A selection stays within the text.
    if (prop == p::SELECTION_START || prop == p::SELECTION_END) && is("SelectableTextBlock") {
        if let Some(i) = int(&value) {
            let len = ui.get_string(n, p::TEXT).encode_utf16().count() as i64;
            return Value::Int(i.clamp(0, len));
        }
    }
    value
}

/// Lays out a window being shown at its client size, as Avalonia's `Show`
/// runs the first layout pass before returning; the platform lays it out
/// again once its native window exists.
fn initial_layout(window: NodeId) {
    with_host_ui(|ui| {
        let size = match ui.get(window, props::p::CLIENT_SIZE) {
            Value::Size(s) => Some(s),
            _ => platform::default_window_sizes().map(|(client, _)| client),
        };
        if let Some(size) = size {
            rustolonia_core::layout::update_layout(ui, window, size);
        }
    });
}

/// `TextDecorationCollection.Parse`: locations separated by white space
/// and at most one comma, each named (ignoring case) or numbered, printed
/// back as the collection's locations joined by ", ".
fn text_decorations(s: &str) -> std::result::Result<String, (i32, String)> {
    let format = || (COR_E_FORMAT, "Invalid text decoration.".to_string());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    let mut tokens = Vec::new();
    while i < chars.len() {
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != ',' {
            i += 1;
        }
        let token: String = chars[start..i].iter().collect();
        if i < chars.len() {
            let mut commas = 0;
            while i < chars.len() {
                if chars[i] == ',' {
                    commas += 1;
                    i += 1;
                    if commas > 1 {
                        return Err(format());
                    }
                } else if chars[i].is_whitespace() {
                    i += 1;
                } else {
                    break;
                }
            }
            if commas > 0 && i >= chars.len() {
                return Err(format());
            }
        }
        if token.is_empty() {
            return Err(format());
        }
        tokens.push(token);
    }
    const NAMES: [&str; 4] = ["Underline", "Overline", "Strikethrough", "Baseline"];
    let mut locations: Vec<i64> = Vec::new();
    for token in tokens {
        let location = NAMES
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&token))
            .map(|i| i as i64)
            .or_else(|| {
                token
                    .parse::<i64>()
                    .ok()
                    .filter(|v| i32::try_from(*v).is_ok())
            });
        let Some(location) = location else {
            return Err((
                E_INVALIDARG,
                "Could not parse text decoration. (Parameter 's')".to_string(),
            ));
        };
        if locations.contains(&location) {
            return Err((
                E_INVALIDARG,
                "Text decoration already specified. (Parameter 's')".to_string(),
            ));
        }
        locations.push(location);
    }
    Ok(locations
        .iter()
        .map(|l| {
            NAMES
                .get(*l as usize)
                .map_or_else(|| l.to_string(), |n| n.to_string())
        })
        .collect::<Vec<_>>()
        .join(", "))
}

/// A `RelativePoint` as Avalonia's parser reads it: two numbers (comma or
/// space separated), both `%` (relative, as fractions) or neither.
fn parse_relative_point(text: &str) -> Option<(f64, f64, bool)> {
    let parts: Vec<&str> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let [x, y] = parts[..] else {
        return None;
    };
    let relative = x.ends_with('%');
    if relative != y.ends_with('%') {
        return None;
    }
    let number = |t: &str| t.trim_end_matches('%').parse::<f64>().ok();
    let scale = if relative { 0.01 } else { 1.0 };
    Some((number(x)? * scale, number(y)? * scale, relative))
}

/// A `RenderTransformOrigin` value printed as Avalonia's
/// `RelativePoint.ToString` does; the centre when unset.
fn relative_point_text(value: &Value) -> String {
    let (x, y, relative) = match value {
        Value::Str(s) => parse_relative_point(s).unwrap_or((0.5, 0.5, true)),
        // Points the core sets itself are relative.
        Value::Point(p) => (p.x, p.y, true),
        _ => (0.5, 0.5, true),
    };
    if relative {
        format!("{}%, {}%", x * 100.0, y * 100.0)
    } else {
        format!("{x}, {y}")
    }
}

/// `FontFeatureCollection` text as Avalonia parses and prints it: each
/// feature (`liga`, `+kern`, `-calt`, `ss01=2`), one empty entry for each
/// word that is not one.
fn font_features(s: &str) -> String {
    let feature = |t: &str| {
        let t = t.trim_start_matches(['+', '-']);
        let (tag, value) = t.split_once('=').unwrap_or((t, "1"));
        tag.len() == 4
            && tag.chars().all(|c| c.is_ascii_alphanumeric())
            && (value.parse::<i64>().is_ok() || matches!(value, "on" | "off"))
    };
    s.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .map(|t| if feature(t) { t } else { "" })
        .collect::<Vec<_>>()
        .join(",")
}

/// Whether `s` holds at least one `tag=value` font variation.
fn valid_font_variations(s: &str) -> bool {
    s.split(',').any(|item| {
        item.split_once('=').is_some_and(|(tag, v)| {
            let tag = tag.trim().trim_matches(['"', '\'']);
            tag.len() == 4 && v.trim().parse::<f64>().is_ok_and(f64::is_finite)
        })
    })
}

/// The window `n` is in (itself for a window), through popups' owners.
fn attached_root(ui: &rustolonia_core::tree::Ui, n: NodeId) -> Option<NodeId> {
    if ui.node(n).is_root {
        return Some(n);
    }
    ui.ancestors(n).into_iter().find(|a| ui.node(*a).is_root)
}

fn node(n: NodeId, iface: &str, member: &'static str, args: &mut [Arg]) -> i32 {
    // Removing a handler works on a destroyed control too: subscriptions
    // are often released after their control.
    if member.starts_with("unadvise_") {
        unadvise(args[0].i64());
        return S_OK;
    }
    if !with_host_ui(|ui| ui.exists(n)) {
        return fail(format!("{iface}::{member}: the control was destroyed"));
    }
    unsafe {
        match member {
            "get_object_id" => {
                out(args[0].ptr() as *mut i64, n.to_u64() as i64);
                return S_OK;
            }
            // Initialized once in a logical tree (a window is its own).
            "get_is_initialized" => {
                let initialized = with_host_ui(|ui| attached_root(ui, n).is_some());
                out(args[0].ptr() as *mut i32, initialized as i32);
                return S_OK;
            }
            "get_parent" | "get_templated_parent" | "get_visual_parent" => {
                let parent = with_host_ui(|ui| {
                    let node = ui.node(n);
                    if member == "get_templated_parent" {
                        node.templated_parent
                    } else {
                        node.logical_parent.or(node.parent)
                    }
                });
                write_value(
                    "",
                    &args[0],
                    &parent.map(Value::Node).unwrap_or(Value::Null),
                );
                return S_OK;
            }
            // Inherited from the tree: none while detached.
            "get_actual_theme_variant" => {
                let v = with_host_ui(|ui| {
                    attached_root(ui, n)
                        .map(|_| rustolonia_core::resources::theme_variant(ui, n).to_string())
                });
                out(
                    args[0].ptr() as *mut *mut u16,
                    v.map_or(ptr::null_mut(), |v| alloc_str(&v)),
                );
                return S_OK;
            }
            "get_is_attached_to_visual_tree" => {
                let attached = with_host_ui(|ui| attached_root(ui, n).is_some());
                out(args[0].ptr() as *mut i32, attached as i32);
                return S_OK;
            }
            // Loaded once its window has opened.
            "get_is_loaded" => {
                let root = with_host_ui(|ui| attached_root(ui, n));
                let loaded = root.is_some_and(platform::is_window_loaded);
                out(args[0].ptr() as *mut i32, loaded as i32);
                return S_OK;
            }
            // A window is visible while it is shown, as in Avalonia.
            "get_is_visible" | "set_is_visible"
                if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "Window")) =>
            {
                if member == "set_is_visible" {
                    if args[0].i32() != 0 {
                        platform::show_window(n);
                        initial_layout(n);
                    } else {
                        platform::hide_window(n);
                    }
                } else {
                    out(
                        args[0].ptr() as *mut i32,
                        platform::is_window_shown(n) as i32,
                    );
                }
                return S_OK;
            }
            // The character after the access text's `_` marker.
            "get_access_key"
                if with_host_ui(|ui| rustolonia_core::controls::menu::is_access_text(ui, n)) =>
            {
                let key = with_host_ui(|ui| {
                    rustolonia_core::controls::menu::access_key_of(
                        &ui.get_string(n, props::p::TEXT),
                    )
                });
                let value = key.map_or(Value::Null, |k| Value::from(k.to_string()));
                write_value("AccessKey", &args[0], &value);
                return S_OK;
            }
            // Avalonia's Window.Position, in desktop pixels.
            "get_position" | "set_position"
                if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "Window")) =>
            {
                if member == "set_position" {
                    let p = args[0].pixel_point();
                    platform::set_window_position(n, p.x, p.y);
                } else {
                    let (x, y) = platform::window_position(n);
                    out(args[0].ptr() as *mut AvnPixelPoint, AvnPixelPoint { x, y });
                }
                return S_OK;
            }
            // A window is visible while shown, and so is what it holds.
            "get_is_effectively_visible" => {
                let visible = with_host_ui(|ui| {
                    std::iter::once(n).chain(ui.ancestors(n)).all(|a| {
                        if rustolonia_core::types::is_a(ui.node(a).ty, "Window") {
                            platform::is_window_shown(a)
                        } else {
                            ui.get_bool(a, props::prop("IsVisible"))
                        }
                    })
                });
                out(args[0].ptr() as *mut i32, visible as i32);
                return S_OK;
            }
            "get_is_effectively_enabled" => {
                let enabled =
                    with_host_ui(|ui| rustolonia_core::controls::is_effectively_enabled(ui, n));
                out(args[0].ptr() as *mut i32, enabled as i32);
                return S_OK;
            }
            "get_bounds" => {
                let b = with_host_ui(|ui| ui.node(n).bounds);
                write_value("Bounds", &args[0], &Value::Rect(b));
                return S_OK;
            }
            // Inlines replaced by another list (shared) or null.
            "set_inlines" => {
                let value = arg_value("Inlines", &args[0]);
                with_host_ui(|ui| {
                    for c in rustolonia_core::controls::inlines::inlines_of(ui, n) {
                        if ui.node(c).logical_parent == Some(n) {
                            ui.node_mut(c).logical_parent = None;
                        }
                    }
                    match value {
                        Value::List(list) => {
                            for i in 0..list.len() {
                                if let Value::Node(c) = list.get(i) {
                                    if ui.exists(c) && ui.node(c).logical_parent.is_none() {
                                        ui.node_mut(c).logical_parent = Some(n);
                                    }
                                }
                            }
                            ui.set(n, props::p::INLINES, Value::List(list));
                        }
                        _ => ui.set(n, props::p::INLINES, Value::Null),
                    }
                });
                changed(n);
                return S_OK;
            }
            "get_desired_size" => {
                let d = with_host_ui(|ui| ui.node(n).desired);
                write_value("DesiredSize", &args[0], &Value::Size(d));
                return S_OK;
            }
            "get_is_focused" => {
                let focused = with_host_ui(|ui| ui.focus == Some(n));
                out(args[0].ptr() as *mut i32, focused as i32);
                return S_OK;
            }
            "get_is_keyboard_focus_within" => {
                let within =
                    with_host_ui(|ui| ui.focus.is_some_and(|f| ui.is_ancestor_or_self(n, f)));
                out(args[0].ptr() as *mut i32, within as i32);
                return S_OK;
            }
            "get_is_pointer_over" => {
                let over = with_host_ui(|ui| ui.hover_path.contains(&n));
                out(args[0].ptr() as *mut i32, over as i32);
                return S_OK;
            }
            // Avalonia prints a transform as its matrix.
            "get_render_transform" => {
                let text = with_host_ui(|ui| match ui.get(n, props::p::RENDER_TRANSFORM) {
                    Value::Transform(t) => Some(t.to_abi_string()),
                    Value::Str(s) => {
                        rustolonia_core::value::Transform::parse(&s).map(|t| t.to_abi_string())
                    }
                    _ => None,
                });
                write_value(
                    "RenderTransform",
                    &args[0],
                    &text.map_or(Value::Null, Value::from),
                );
                return S_OK;
            }
            "get_render_transform_origin" => {
                let text = with_host_ui(|ui| {
                    relative_point_text(&ui.get(n, props::p::RENDER_TRANSFORM_ORIGIN))
                });
                write_value("RenderTransformOrigin", &args[0], &Value::from(text));
                return S_OK;
            }
            "get_cursor" => {
                let name = with_host_ui(|ui| match ui.get(n, props::p::CURSOR) {
                    Value::Str(s) => rustolonia_core::input::standard_cursor(&s),
                    _ => None,
                });
                write_value("Cursor", &args[0], &name.map_or(Value::Null, Value::str));
                return S_OK;
            }
            // Before it is shown, a window has the system's default size.
            "get_client_size"
                if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "Window")) =>
            {
                let size = with_host_ui(|ui| match ui.get(n, props::p::CLIENT_SIZE) {
                    Value::Size(s) => Some(s),
                    _ => None,
                })
                .or_else(|| platform::default_window_sizes().map(|(client, _)| client))
                .unwrap_or_default();
                write_value("ClientSize", &args[0], &Value::Size(size));
                return S_OK;
            }
            "get_frame_size"
                if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "Window")) =>
            {
                let size = platform::window_frame_size(n)
                    .or_else(|| platform::default_window_sizes().map(|(_, frame)| frame));
                write_value(
                    "FrameSize",
                    &args[0],
                    &size.map_or(Value::Null, Value::Size),
                );
                return S_OK;
            }
            "get_render_scaling" | "get_desktop_scaling"
                if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "Window")) =>
            {
                out(args[0].ptr() as *mut f64, platform::scale_or_primary(n));
                return S_OK;
            }
            "set_topmost"
                if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "Window")) =>
            {
                platform::set_window_topmost(n, args[0].i32() != 0);
                return S_OK;
            }
            "get_item_count" => {
                let count = with_host_ui(|ui| rustolonia_core::controls::items::item_count(ui, n));
                out(args[0].ptr() as *mut i32, count as i32);
                return S_OK;
            }
            "get_actual_width" => {
                let w = with_host_ui(|ui| {
                    // A column is not a visual: the table sets its width.
                    if ui.type_name(n) == "TableViewColumn" {
                        ui.get_f64(n, props::prop("ActualWidth"))
                    } else {
                        ui.node(n).bounds.width
                    }
                });
                out(args[0].ptr() as *mut f64, w);
                return S_OK;
            }
            _ => {}
        }
        if let Some(hr) = crate::composite::getter(n, member, args) {
            return hr;
        }
        if let Some(hr) = crate::composite::method(n, member, args) {
            return hr;
        }
        if let Some(hr) = method(n, member, args) {
            return hr;
        }
        if let Some(rest) = member.strip_prefix("get_") {
            return get(n, rest, &args[0]);
        }
        if let Some(rest) = member.strip_prefix("set_") {
            let name = pascal(rest);
            coverage::mark_prop(&name);
            let prop = props::prop(&name);
            let value = arg_value(&name, &args[0]);
            if let Some((hr, message)) = with_host_ui(|ui| rejects(ui, n, prop, &value)) {
                crate::set_last_error(&message);
                return hr;
            }
            with_host_ui(|ui| set_prop(ui, n, prop, value));
            return S_OK;
        }
        if let Some(rest) = member.strip_prefix("advise_") {
            coverage::mark(Route::Advise);
            return advise(n, &pascal(rest), args);
        }
    }
    E_NOTIMPL
}

unsafe fn get(n: NodeId, rest: &str, arg: &Arg) -> i32 {
    let name = pascal(rest);
    if let Arg::OutIface(p, iface) = *arg {
        if name == "Classes" {
            out(p, new_obj(iface, Target::Classes(n)));
            return S_OK;
        }
        if iface.ends_with("List") && !matches!(iface, "IAvnStringList")
            || iface == "IAvnStringList" && name != "Classes"
        {
            let prop: &'static str = Box::leak(name.clone().into_boxed_str());
            let target = if matches!(iface, "IAvnControlList" | "IAvnItemList" | "IAvnInlineList") {
                // A text block's inlines set to null read back as null.
                if iface == "IAvnInlineList"
                    && with_host_ui(|ui| {
                        matches!(ui.get_set_value(n, props::prop(prop)), Some(Value::Null))
                    })
                {
                    out(p, ptr::null_mut::<c_void>());
                    return S_OK;
                }
                Target::ControlList { node: n, prop }
            } else {
                // A source collection is null until one is set.
                if with_host_ui(|ui| {
                    nullable_list(ui, n, &name) && ui.get(n, props::prop(prop)).is_null()
                }) {
                    out(p, ptr::null_mut::<c_void>());
                    return S_OK;
                }
                Target::ValueList(list_of(n, props::prop(prop)))
            };
            out(p, new_obj(iface, target));
            coverage::mark(Route::List);
            return S_OK;
        }
    }
    if let Arg::OutIface(p, iface) = *arg {
        // Avalonia's filter for the `FilterMode`, unless one is set.
        if iface == "IAvnTextFilter" {
            coverage::mark_prop(&name);
            let filter = with_host_ui(|ui| crate::composite::text_filter_of(ui, n));
            out(
                p,
                filter.map_or(ptr::null_mut(), |f| {
                    new_obj(iface, Target::Other(Box::new(f)))
                }),
            );
            return S_OK;
        }
        // A flyout's popup, created on first use.
        if iface == "IAvnPopup" && name == "Popup" {
            coverage::mark_prop(&name);
            let popup = with_host_ui(|ui| {
                let prop = props::prop("Popup");
                if let Value::Node(pp) = ui.get(n, prop) {
                    if ui.exists(pp) {
                        return pp;
                    }
                }
                let pp = ui.create("Popup");
                ui.node_mut(pp).logical_parent = Some(n);
                ui.set(n, prop, Value::Node(pp));
                pp
            });
            out(p, new_obj(iface, Target::Node(popup)));
            return S_OK;
        }
    }
    coverage::mark_prop(&name);
    let prop = props::prop(&name);
    let value = with_host_ui(|ui| ui.get(n, prop));
    write_value(&name, arg, &value);
    S_OK
}

/// Source collections Avalonia leaves null until the application sets one
/// (a `CalendarDatePicker`'s blackout dates until its calendar exists).
fn nullable_list(ui: &Ui, n: NodeId, name: &str) -> bool {
    match name {
        "ItemsSource" => true,
        "BlackoutDates" => rustolonia_core::types::is_a(ui.node(n).ty, "CalendarDatePicker"),
        _ => false,
    }
}

/// Members with behaviour beyond a property. `None` when not one of them.
unsafe fn method(n: NodeId, member: &str, args: &mut [Arg]) -> Option<i32> {
    let ok = Some(S_OK);
    match member {
        "show" => {
            platform::show_window(n);
            initial_layout(n);
            ok
        }
        "show_with_window" => {
            if let Some(owner) = node_of(args[0].ptr()) {
                with_host_ui(|ui| {
                    let owner_window = ui.window_of(owner).unwrap_or(owner);
                    ui.set(n, props::prop("Owner"), Value::Node(owner_window));
                });
            }
            platform::show_window(n);
            initial_layout(n);
            ok
        }
        "hide" => {
            platform::hide_window(n);
            ok
        }
        "close" => {
            platform::close_window(n, true);
            ok
        }
        "close_with_object" => {
            let result = convert::variant_to_value(&args[0].variant());
            with_host_ui(|ui| ui.set(n, props::prop("DialogResult"), result));
            platform::close_window(n, true);
            ok
        }
        "activate" => {
            platform::activate_window(n);
            ok
        }
        "focus"
        | "focus_with_navigation_method_and_key_modifiers"
        | "focus_with_navigation_method" => {
            // NavigationMethod.Tab (1) and Directional (2) show the focus
            // adorner, like keyboard focus.
            let keyboard =
                matches!(args.first(), Some(a) if member != "focus" && matches!(a.i32(), 1 | 2));
            let focused = with_host_ui(|ui| rustolonia_core::input::try_focus(ui, n, keyboard));
            if let Some(Arg::OutI32(p)) = args.last() {
                out(*p, i32::from(focused));
            }
            ok
        }
        "unselect_all" => {
            with_host_ui(|ui| rustolonia_core::controls::items::unselect_all(ui, n));
            ok
        }
        "select_all"
            if with_host_ui(|ui| rustolonia_core::controls::items::is_selecting(ui.kind(n))) =>
        {
            // `SelectionMode.Multiple` is the first flag; a `TreeView`
            // selects what its mode allows instead of throwing.
            if with_host_ui(|ui| {
                ui.kind(n) != rustolonia_core::types::Kind::TreeView
                    && ui.get_i64(n, props::p::SELECTION_MODE) & 1 == 0
            }) {
                crate::set_last_error("Can only select all items in multiple selection mode.");
                return Some(COR_E_INVALIDOPERATION);
            }
            with_host_ui(|ui| rustolonia_core::controls::items::select_all(ui, n));
            ok
        }
        "expand_sub_tree_with_tree_view_item" | "collapse_sub_tree_with_tree_view_item" => {
            if let Some(item) = node_of(args[0].ptr()) {
                let expand = member.starts_with("expand");
                with_host_ui(|ui| {
                    rustolonia_core::controls::items::set_sub_tree_expanded(ui, item, expand)
                });
            }
            ok
        }
        "tree_container_from_item_with_object" => {
            let item = convert::variant_to_value(&args[0].variant());
            let c = with_host_ui(|ui| {
                rustolonia_core::controls::items::tree_container_from_item(ui, n, &item)
            });
            write_value("", &args[1], &c.map(Value::Node).unwrap_or(Value::Null));
            ok
        }
        "tree_item_from_container_with_control" => {
            let item = node_of(args[0].ptr())
                .and_then(|c| {
                    with_host_ui(|ui| {
                        rustolonia_core::controls::items::tree_item_from_container(ui, n, c)
                    })
                })
                .unwrap_or(Value::Null);
            write_value("", &args[1], &item);
            ok
        }
        "register_anchor_candidate_with_control" | "unregister_anchor_candidate_with_control" => {
            if let Some(c) = node_of(args[0].ptr()) {
                let add = member.starts_with("register");
                with_host_ui(|ui| rustolonia_core::layout::set_anchor_candidate(ui, n, c, add));
            }
            ok
        }
        "invalidate_measure" => {
            with_host_ui(|ui| ui.invalidate_measure(n));
            ok
        }
        "invalidate_arrange" => {
            with_host_ui(|ui| ui.invalidate_arrange(n));
            ok
        }
        "invalidate_visual" => {
            with_host_ui(|ui| ui.render_dirty = true);
            platform::request_update();
            ok
        }
        // Lays out the control's window now, as Avalonia's `UpdateLayout`.
        "update_layout" => {
            with_host_ui(|ui| {
                // Avalonia's layout pass applies templates and presents new
                // content first.
                rustolonia_core::controls::reconcile(ui);
                if let Some(root) = attached_root(ui, n) {
                    let size = match ui.get(root, props::p::CLIENT_SIZE) {
                        Value::Size(s) => s,
                        _ => ui.node(root).bounds.size(),
                    };
                    rustolonia_core::layout::update_layout(ui, root, size);
                }
            });
            ok
        }
        "line_up" | "line_down" | "line_left" | "line_right" | "page_up" | "page_down"
        | "page_left" | "page_right" | "scroll_to_home" | "scroll_to_end" => {
            with_host_ui(|ui| scroll(ui, n, member));
            ok
        }
        "container_from_index_with_int32" => {
            let i = args[0].i32();
            let c = with_host_ui(|ui| {
                rustolonia_core::controls::items::container_at(ui, n, i.max(0) as usize)
            });
            write_value("", &args[1], &c.map(Value::Node).unwrap_or(Value::Null));
            ok
        }
        "index_from_container_with_control" => {
            let c = node_of(args[0].ptr());
            let i = c.and_then(|c| {
                with_host_ui(|ui| rustolonia_core::controls::items::container_index(ui, n, c))
            });
            out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            ok
        }
        "container_from_item_with_object" => {
            let item = convert::variant_to_value(&args[0].variant());
            let c = with_host_ui(|ui| {
                let list = rustolonia_core::controls::items::items_of(ui, n)?;
                let index = (0..list.len()).find(|i| list.get(*i).same(&item))?;
                rustolonia_core::controls::items::container_at(ui, n, index)
            });
            write_value("", &args[1], &c.map(Value::Node).unwrap_or(Value::Null));
            ok
        }
        "item_from_container_with_control" => {
            let c = node_of(args[0].ptr());
            let item = c
                .and_then(|c| {
                    with_host_ui(|ui| {
                        let index = rustolonia_core::controls::items::container_index(ui, n, c)?;
                        Some(rustolonia_core::controls::items::items_of(ui, n)?.get(index))
                    })
                })
                .unwrap_or(Value::Null);
            write_value("", &args[1], &item);
            ok
        }
        "scroll_into_view_with_int32" | "scroll_into_view_with_object" | "bring_into_view" => ok,
        "select_all" | "copy" | "cut" | "paste" | "undo" | "redo" | "clear_selection" | "clear" => {
            let command = match member {
                "select_all" => "SelectAll",
                "copy" => "Copy",
                "cut" => "Cut",
                "paste" => "Paste",
                "undo" => "Undo",
                "redo" => "Redo",
                "clear_selection" => "ClearSelection",
                _ => "Clear",
            };
            with_host_ui(|ui| rustolonia_core::input::text_box_command(ui, n, command));
            ok
        }
        // Set by the `TabControl` the item is in; null outside one.
        "get_tab_strip_placement"
            if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "TabItem")) =>
        {
            let v = with_host_ui(|ui| {
                let prop = props::p::TAB_STRIP_PLACEMENT;
                ui.get_set_value(n, prop).unwrap_or_else(|| {
                    ui.ancestors(n)
                        .into_iter()
                        .find(|a| ui.kind(*a) == rustolonia_core::types::Kind::TabControl)
                        .map_or(Value::Null, |tc| ui.get(tc, prop))
                })
            });
            write_value("TabStripPlacement", &args[0], &v);
            ok
        }
        // Today until set (or the selected date's), as Avalonia's
        // constructor sets it.
        "get_display_date"
            if with_host_ui(|ui| {
                let ty = ui.node(n).ty;
                rustolonia_core::types::is_a(ty, "Calendar")
                    || rustolonia_core::types::is_a(ty, "CalendarDatePicker")
            }) =>
        {
            let v = with_host_ui(|ui| match ui.get(n, props::p::DISPLAY_DATE) {
                Value::Null => match ui.get(n, props::p::SELECTED_DATE) {
                    Value::Null => Value::str(&rustolonia_core::date::Date::today().iso()),
                    selected => selected,
                },
                v => v,
            });
            write_value("DisplayDate", &args[0], &v);
            ok
        }
        // A hundred years either side of today until set.
        "get_min_year" | "get_max_year"
            if with_host_ui(|ui| rustolonia_core::types::is_a(ui.node(n).ty, "DatePicker")) =>
        {
            let min = member == "get_min_year";
            let prop = if min {
                props::p::MIN_YEAR
            } else {
                props::p::MAX_YEAR
            };
            let v = with_host_ui(|ui| ui.get(n, prop));
            let v = if v.is_null() {
                let year = rustolonia_core::date::Date::today().year + if min { -100 } else { 100 };
                let off = rustolonia_core::date::local_offset_seconds() / 60;
                let sign = if off < 0 { '-' } else { '+' };
                let (h, m) = (off.abs() / 60, off.abs() % 60);
                let day = if min { "01-01" } else { "12-31" };
                Value::str(&format!(
                    "{year:04}-{day}T00:00:00.0000000{sign}{h:02}:{m:02}"
                ))
            } else {
                v
            };
            write_value(if min { "MinYear" } else { "MaxYear" }, &args[0], &v);
            ok
        }
        // A border clips to its corner radius.
        "get_clip_to_bounds_radius" => {
            let v = with_host_ui(|ui| ui.get(n, props::p::CORNER_RADIUS));
            write_value("ClipToBoundsRadius", &args[0], &v);
            ok
        }
        // Pasting needs an editable box.
        "get_can_paste" => {
            let can = with_host_ui(|ui| !ui.get_bool(n, props::prop("IsReadOnly")));
            out(args[0].ptr() as *mut i32, can as i32);
            ok
        }
        // A window that can't resize can't maximize.
        "get_can_maximize" => {
            let can = with_host_ui(|ui| {
                ui.get_bool(n, props::p::CAN_MAXIMIZE) && ui.get_bool(n, props::p::CAN_RESIZE)
            });
            out(args[0].ptr() as *mut i32, can as i32);
            ok
        }
        // -1 until the text box has been laid out, as in Avalonia.
        "get_line_count" => {
            let lines = with_host_ui(|ui| {
                let node = ui.node(n);
                if !node.measure_valid && node.bounds.width <= 0.0 && node.bounds.height <= 0.0 {
                    -1
                } else {
                    ui.get_string(n, props::prop("Text")).split('\n').count() as i32
                }
            });
            out(args[0].ptr() as *mut i32, lines);
            ok
        }
        "scroll_to_line_with_int32" => ok,
        "open" | "show_at_with_control" | "show_at_with_control_and_boolean" => {
            let target = args.first().and_then(|a| node_of(a.ptr()));
            with_host_ui(|ui| {
                if let Some(t) = target {
                    ui.set(n, props::prop("PlacementTarget"), Value::Node(t));
                }
                ui.set(n, props::prop("IsOpen"), Value::Bool(true));
            });
            ok
        }
        "hide_flyout" => {
            with_host_ui(|ui| ui.set(n, props::prop("IsOpen"), Value::Bool(false)));
            ok
        }
        _ => None,
    }
}

fn scroll(ui: &mut Ui, n: NodeId, member: &str) {
    let offset_prop = props::prop("Offset");
    let state = &ui.node(n).state;
    let (extent, viewport) = (state.extent, state.viewport);
    let current = match ui.get(n, offset_prop) {
        Value::Point(p) => p,
        _ => state.offset,
    };
    let max_x = (extent.width - viewport.width).max(0.0);
    let max_y = (extent.height - viewport.height).max(0.0);
    let (x, y) = match member {
        "line_up" => (current.x, current.y - 16.0),
        "line_down" => (current.x, current.y + 16.0),
        "line_left" => (current.x - 16.0, current.y),
        "line_right" => (current.x + 16.0, current.y),
        "page_up" => (current.x, current.y - viewport.height),
        "page_down" => (current.x, current.y + viewport.height),
        "page_left" => (current.x - viewport.width, current.y),
        "page_right" => (current.x + viewport.width, current.y),
        "scroll_to_home" => (0.0, 0.0),
        _ => (current.x, max_y),
    };
    ui.set(
        n,
        offset_prop,
        Value::Point(rustolonia_core::Point::new(
            x.clamp(0.0, max_x),
            y.clamp(0.0, max_y),
        )),
    );
}

// ----- events ------------------------------------------------------------------------------------

/// Events the core raises itself; other `XxxChanged` events observe property `Xxx`.
const RAISED: &[&str] = &[
    "Activated",
    "Checked",
    "ChildrenChanged",
    "Click",
    "Closed",
    "Closing",
    "Collapsed",
    "CopyingToClipboard",
    "CuttingToClipboard",
    "DataContextChanged",
    "Deactivated",
    "DoubleTapped",
    "DragCompleted",
    "DragDelta",
    "DragStarted",
    "DropDownClosed",
    "DropDownOpened",
    "Expanded",
    "GotFocus",
    "Indeterminate",
    "IsCheckedChanged",
    "ItemsChanged",
    "KeyDown",
    "KeyUp",
    "Loaded",
    "LostFocus",
    "Opened",
    "PastingFromClipboard",
    "PointerEntered",
    "PointerExited",
    "PointerMoved",
    "PointerPressed",
    "PointerReleased",
    "PointerWheelChanged",
    "ScrollChanged",
    "SelectionChanged",
    "SizeChanged",
    "Spinned",
    "SubmenuOpened",
    "Tapped",
    "TemplateApplied",
    "TextChanged",
    "TextChanging",
    "TextInput",
    "Unchecked",
    "Unloaded",
    "ValueChanged",
];

enum Subscription {
    Handler(NodeId, u64),
    Observer(u64),
}

thread_local! {
    static SUBSCRIPTIONS: RefCell<HashMap<i64, Subscription>> = RefCell::new(HashMap::new());
    static NEXT_SUBSCRIPTION: std::cell::Cell<i64> = const { std::cell::Cell::new(1) };
}

unsafe fn advise(n: NodeId, event: &str, args: &mut [Arg]) -> i32 {
    let Arg::Iface(hp, hname) = args[0] else {
        return E_INVALIDARG;
    };
    let Some(handler) = Foreign::add_ref(hp, hname) else {
        return E_POINTER;
    };
    let event: Rc<str> = Rc::from(event);
    let callback: rustolonia_core::tree::Handler =
        Rc::new(move |e: &mut RoutedEvent| invoke_handler(&handler, n, e));
    let sub = with_host_ui(|ui| {
        if !RAISED.contains(&&*event) && !crate::composite::raises(ui, n, &event) {
            if let Some(prop) = event.strip_suffix("Changed").and_then(props::find_prop) {
                return Subscription::Observer(ui.observe(n, prop, callback));
            }
        }
        Subscription::Handler(n, ui.add_handler(n, &event, callback))
    });
    let id = NEXT_SUBSCRIPTION.with(|c| {
        let id = c.get();
        c.set(id + 1);
        id
    });
    SUBSCRIPTIONS.with(|s| s.borrow_mut().insert(id, sub));
    out(args[1].ptr() as *mut i64, id);
    S_OK
}

fn unadvise(id: i64) {
    if let Some(sub) = SUBSCRIPTIONS.with(|s| s.borrow_mut().remove(&id)) {
        with_host_ui(|ui| match sub {
            Subscription::Handler(n, token) => ui.remove_handler(n, token),
            Subscription::Observer(token) => ui.unobserve(token),
        });
    }
}

/// Calls an application event handler with arguments taken from `e`, by
/// parameter name.
fn invoke_handler(handler: &Foreign, n: NodeId, e: &mut RoutedEvent) {
    let params = crate::abi::params(handler.iface, "invoke");
    let mut flags = [0i32; 4];
    let mut strings: Vec<Vec<u16>> = Vec::new();
    let mut flag_index = 0;
    let mut call_args: Vec<Arg> = Vec::with_capacity(params.len());
    let (pointer, key) = match &e.args {
        EventArgs::Pointer(p) => (Some(p.clone()), None),
        EventArgs::Key(k) => (None, Some(k.clone())),
        _ => (None, None),
    };
    let changed = match &e.args {
        EventArgs::Changed { old, new, .. } => Some((old.clone(), new.clone())),
        _ => None,
    };
    // `old_x` / `removed_x` take the previous value, other names the new one.
    let pick = |name: &str| {
        changed.as_ref().map(|(o, nw)| {
            if name.starts_with("old") || name.starts_with("removed") {
                o.clone()
            } else {
                nw.clone()
            }
        })
    };
    for (name, ctype) in params {
        let arg = match (*name, *ctype) {
            (_, "int32_t*") => {
                let slot = flag_index.min(3);
                flag_index += 1;
                Arg::OutI32(&mut flags[slot])
            }
            ("key", _) => Arg::I32(key.as_ref().map_or(0, |k| k.key)),
            ("physical_key", _) => Arg::I32(key.as_ref().map_or(0, |k| k.physical_key)),
            ("key_modifiers", _) => Arg::I32(
                key.as_ref()
                    .map(|k| k.modifiers)
                    .or(pointer.as_ref().map(|p| p.modifiers))
                    .unwrap_or(0) as i32,
            ),
            ("direction", "int32_t") | ("old_mode" | "new_mode", "int32_t") => {
                Arg::I32(pick(name).and_then(|v| v.as_i64()).unwrap_or(0) as i32)
            }
            (_, "AvnOptionalDateTime") => {
                let d = pick(name).and_then(|v| rustolonia_core::date::date_of(&v));
                Arg::OptionalDateTime(AvnOptionalDateTime {
                    has_value: d.is_some() as i32,
                    ticks: d.map_or(0, |d| d.ticks()),
                })
            }
            (_, "AvnOptionalTimeSpan") => {
                let t = pick(name).and_then(|v| rustolonia_core::date::time_of(&v));
                Arg::OptionalTimeSpan(AvnOptionalTimeSpan {
                    has_value: t.is_some() as i32,
                    ticks: t.map_or(0, |t| t.ticks()),
                })
            }
            ("click_count", _) => Arg::I32(pointer.as_ref().map_or(0, |p| p.click_count as i32)),
            // Avalonia's MouseButton: None (0), Left (1), Right (2), Middle (3).
            ("initial_press_mouse_button", _) => {
                Arg::I32(pointer.as_ref().map_or(0, |p| p.button + 1))
            }
            ("holding_state", _) => Arg::I32(match &e.args {
                EventArgs::Holding(state) => *state,
                _ => 0,
            }),
            ("client_size", "AvnSize") => {
                let s = match &e.args {
                    EventArgs::Resized { client_size, .. } => *client_size,
                    _ => with_host_ui(|ui| {
                        ui.try_node(n).map(|x| x.bounds.size()).unwrap_or_default()
                    }),
                };
                Arg::Size(AvnSize {
                    width: s.width,
                    height: s.height,
                })
            }
            ("reason", "int32_t") => Arg::I32(match &e.args {
                EventArgs::Resized { reason, .. } => *reason,
                _ => 0,
            }),
            ("key_symbol", _) | ("text", _) | ("parameter", "const uint16_t*") => {
                let text = match &e.args {
                    EventArgs::Key(k) => k.key_symbol.clone().or(k.text.clone()),
                    EventArgs::Text(t) => Some(t.clone()),
                    _ => None,
                };
                match text {
                    Some(t) => {
                        strings.push(t.encode_utf16().chain(Some(0)).collect());
                        Arg::Str(strings.last().unwrap().as_ptr())
                    }
                    None => Arg::Str(ptr::null()),
                }
            }
            ("delta" | "vector", "AvnVector") => {
                let d = pointer.as_ref().map(|p| p.delta).unwrap_or_default();
                Arg::Vector(AvnVector { x: d.x, y: d.y })
            }
            ("new_size" | "previous_size", "AvnSize") => {
                let b = with_host_ui(|ui| ui.try_node(n).map(|x| x.bounds).unwrap_or_default());
                Arg::Size(AvnSize {
                    width: b.width,
                    height: b.height,
                })
            }
            ("is_programmatic", _) => Arg::I32(match &e.args {
                EventArgs::Close { result } => result.as_i64().unwrap_or(0) as i32,
                _ => 0,
            }),
            ("old_value" | "new_value", "double") => {
                let v = changed
                    .as_ref()
                    .map(|(o, nw)| if *name == "old_value" { o } else { nw });
                Arg::F64(v.and_then(|v| v.as_f64()).unwrap_or(0.0))
            }
            ("old_value" | "new_value", "const uint16_t*") => {
                let v = changed
                    .as_ref()
                    .map(|(o, nw)| if *name == "old_value" { o } else { nw });
                match v.filter(|v| !v.is_null()) {
                    Some(v) => {
                        strings.push(v.display_string().encode_utf16().chain(Some(0)).collect());
                        Arg::Str(strings.last().unwrap().as_ptr())
                    }
                    None => Arg::Str(ptr::null()),
                }
            }
            ("args", t) if t.starts_with("IAvn") => {
                let iface = t.trim_end_matches('*');
                let lists = match &e.args {
                    EventArgs::Selection { added, removed } => vec![added.clone(), removed.clone()],
                    _ => {
                        let added =
                            with_host_ui(|ui| match ui.get(n, props::prop("SelectedItem")) {
                                Value::Null => Vec::new(),
                                v => vec![v],
                            });
                        vec![added, Vec::new()]
                    }
                };
                // The handler owns this reference: event handler thunks
                // take it (`ComPtr::from_raw`) and release it.
                let obj = match iface_by_name(iface) {
                    Some(d) => new_obj(d.name, Target::Args(lists)),
                    None => ptr::null_mut(),
                };
                Arg::Iface(obj, "IAvnUnknown")
            }
            (_, "int32_t") => Arg::I32(0),
            (_, "int64_t") => Arg::I64(0),
            (_, "double") => Arg::F64(0.0),
            (_, "const uint16_t*") => Arg::Str(ptr::null()),
            (_, "AvnVariant") => Arg::Variant(AvnVariant::default()),
            (_, "AvnVector") => Arg::Vector(AvnVector { x: 0.0, y: 0.0 }),
            (_, "AvnSize") => Arg::Size(AvnSize {
                width: 0.0,
                height: 0.0,
            }),
            _ => Arg::Iface(ptr::null_mut(), "IAvnUnknown"),
        };
        call_args.push(arg);
    }
    handler.call("invoke", &call_args);
    if flags.iter().any(|f| *f != 0) {
        e.handled = true;
    }
}

// ----- collections -------------------------------------------------------------------------------

thread_local! {
    static LISTS: RefCell<HashMap<(NodeId, Prop), Rc<VecList>>> = RefCell::new(HashMap::new());
}

/// The host-owned mutable list behind a collection property, created (and
/// seeded from the current value) on first use.
pub fn list_of(n: NodeId, prop: Prop) -> Rc<VecList> {
    with_host_ui(|ui| {
        if prop == props::p::SELECTED_ITEMS
            && rustolonia_core::controls::items::is_selecting(ui.kind(n))
        {
            // The core's own list: changing it changes the selection.
            return rustolonia_core::controls::items::selected_items(ui, n);
        }
        let current = ui.get(n, prop);
        let existing = LISTS.with(|l| l.borrow().get(&(n, prop)).cloned());
        if let (Some(list), Value::List(cur)) = (&existing, &current) {
            if std::ptr::addr_eq(Rc::as_ptr(cur), Rc::as_ptr(list)) {
                return list.clone();
            }
        }
        let seed = match &current {
            Value::List(l) => (0..l.len()).map(|i| l.get(i)).collect(),
            Value::Strings(s) => s.iter().map(Value::str).collect(),
            _ => Vec::new(),
        };
        let list = VecList::from_vec(seed);
        ui.set(n, prop, Value::List(list.clone()));
        LISTS.with(|l| l.borrow_mut().insert((n, prop), list.clone()));
        list
    })
}

fn changed(n: NodeId) {
    rustolonia_core::data::notify_data_changed();
    with_host_ui(|ui| {
        ui.invalidate_measure(n);
        ui.render_dirty = true;
    });
}

fn control_list(n: NodeId, prop: &'static str, member: &str, args: &mut [Arg]) -> i32 {
    if prop == "Children" {
        return children(n, member, args);
    }
    if prop == "Inlines" {
        return inline_list(n, member, args);
    }
    let list = list_of(n, props::prop(prop));
    unsafe {
        match member {
            "get_count" => out(args[0].ptr() as *mut i32, list.len() as i32),
            "get_at" => {
                let v = list.get(args[0].i32().max(0) as usize);
                write_value("", &args[1], &v);
            }
            "add" => {
                let Some(c) = node_of(args[0].ptr()) else {
                    return E_INVALIDARG;
                };
                list.push(Value::Node(c));
                changed(n);
            }
            "insert" => {
                let Some(c) = node_of(args[1].ptr()) else {
                    return E_INVALIDARG;
                };
                list.insert(args[0].i32().max(0) as usize, Value::Node(c));
                changed(n);
            }
            "index_of" => {
                let c = node_of(args[0].ptr());
                let i = c.and_then(|c| list.index_of(&Value::Node(c)));
                out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            }
            "remove_at" => {
                list.remove(args[0].i32().max(0) as usize);
                changed(n);
            }
            "clear" => {
                list.clear();
                changed(n);
            }
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

/// A `TextBlock`'s or `Span`'s `Inlines`: inlines added take the owner
/// as their logical parent, which they inherit their font from.
fn inline_list(n: NodeId, member: &str, args: &mut [Arg]) -> i32 {
    let list = list_of(n, props::p::INLINES);
    let adopt = |c: NodeId| {
        with_host_ui(|ui| {
            if ui.node(c).logical_parent.is_none() {
                ui.node_mut(c).logical_parent = Some(n);
            }
        })
    };
    let release = |v: Value| {
        if let Value::Node(c) = v {
            with_host_ui(|ui| {
                if ui.exists(c) && ui.node(c).logical_parent == Some(n) {
                    ui.node_mut(c).logical_parent = None;
                }
            });
        }
    };
    let inline = |p: *mut c_void| {
        unsafe { node_of(p) }
            .filter(|c| with_host_ui(|ui| ui.kind(*c) == rustolonia_core::types::Kind::Inline))
    };
    unsafe {
        match member {
            "get_count" => out(args[0].ptr() as *mut i32, list.len() as i32),
            "get_at" => {
                let v = list.get(args[0].i32().max(0) as usize);
                write_value("", &args[1], &v);
            }
            "add" => {
                let Some(c) = inline(args[0].ptr()) else {
                    return E_INVALIDARG;
                };
                // A text block's plain text moves into a run first, as
                // Avalonia's `InlineCollection.Add` does.
                let text = with_host_ui(|ui| {
                    (ui.kind(n) == rustolonia_core::types::Kind::TextBlock)
                        .then(|| ui.get_string(n, props::p::TEXT))
                        .filter(|t| !t.is_empty())
                });
                if let Some(text) = text {
                    let run = with_host_ui(|ui| {
                        let run = ui.create("Run");
                        ui.set(run, props::p::TEXT, Value::from(text));
                        ui.set(n, props::p::TEXT, Value::Null);
                        run
                    });
                    list.push(Value::Node(run));
                    adopt(run);
                }
                list.push(Value::Node(c));
                adopt(c);
                changed(n);
            }
            "insert" => {
                let Some(c) = inline(args[1].ptr()) else {
                    return E_INVALIDARG;
                };
                list.insert(args[0].i32().max(0) as usize, Value::Node(c));
                adopt(c);
                changed(n);
            }
            "index_of" => {
                let c = node_of(args[0].ptr());
                let i = c.and_then(|c| list.index_of(&Value::Node(c)));
                out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            }
            "remove_at" => {
                if let Some(v) = list.remove(args[0].i32().max(0) as usize) {
                    release(v);
                }
                changed(n);
            }
            "clear" => {
                for i in 0..list.len() {
                    release(list.get(i));
                }
                list.clear();
                changed(n);
            }
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

fn children(n: NodeId, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "get_count" => {
                let count = with_host_ui(|ui| ui.children(n).len());
                out(args[0].ptr() as *mut i32, count as i32);
            }
            "get_at" => {
                let c =
                    with_host_ui(|ui| ui.children(n).get(args[0].i32().max(0) as usize).copied());
                write_value("", &args[1], &c.map(Value::Node).unwrap_or(Value::Null));
            }
            "add" => {
                let Some(c) = node_of(args[0].ptr()) else {
                    return E_INVALIDARG;
                };
                with_host_ui(|ui| {
                    ui.add_child(n, c);
                    ui.node_mut(c).logical_parent = Some(n);
                    children_changed(ui, n);
                });
            }
            "insert" => {
                let Some(c) = node_of(args[1].ptr()) else {
                    return E_INVALIDARG;
                };
                with_host_ui(|ui| {
                    ui.insert_child(n, args[0].i32().max(0) as usize, c);
                    ui.node_mut(c).logical_parent = Some(n);
                    children_changed(ui, n);
                });
            }
            "index_of" => {
                let c = node_of(args[0].ptr());
                let i =
                    c.and_then(|c| with_host_ui(|ui| ui.children(n).iter().position(|x| *x == c)));
                out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            }
            "remove_at" => {
                with_host_ui(|ui| {
                    if let Some(c) = ui.children(n).get(args[0].i32().max(0) as usize).copied() {
                        ui.detach(c);
                        children_changed(ui, n);
                    }
                });
            }
            "clear" => with_host_ui(|ui| {
                ui.clear_children(n);
                children_changed(ui, n);
            }),
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

/// A panel's `Children` changed: the projection's `ChildrenChanged` event.
fn children_changed(ui: &mut Ui, n: NodeId) {
    ui.raise(n, "ChildrenChanged", EventArgs::None);
}

/// Avalonia's `Classes`: its pseudo-classes (`:pointerover`, `:empty`, as
/// the control sets them) then the style classes. Only style classes can
/// be added or removed.
fn class_list(ui: &rustolonia_core::tree::Ui, n: NodeId) -> Vec<String> {
    rustolonia_core::controls::pseudo_classes::avalonia_pseudo_classes(ui, n)
        .into_iter()
        .map(str::to_string)
        .chain(ui.node(n).classes.iter().map(|c| c.to_string()))
        .collect()
}

fn classes(n: NodeId, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "get_count" => {
                let c = with_host_ui(|ui| class_list(ui, n).len());
                out(args[0].ptr() as *mut i32, c as i32);
            }
            "get_at" => {
                let c = with_host_ui(|ui| {
                    class_list(ui, n)
                        .get(args[0].i32().max(0) as usize)
                        .cloned()
                });
                out(
                    args[1].ptr() as *mut *mut u16,
                    c.map_or(ptr::null_mut(), |c| alloc_str(&c)),
                );
            }
            "add" | "insert" => {
                let text = read_str(args.last().unwrap().str_ptr()).unwrap_or_default();
                if text.starts_with(':') {
                    return fail("Classes: pseudo-classes cannot be added".to_string());
                }
                with_host_ui(|ui| ui.add_class(n, &text));
            }
            "index_of" => {
                let text = read_str(args[0].str_ptr()).unwrap_or_default();
                let i = with_host_ui(|ui| class_list(ui, n).iter().position(|c| *c == text));
                out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            }
            "remove_at" => {
                let c = with_host_ui(|ui| {
                    class_list(ui, n)
                        .get(args[0].i32().max(0) as usize)
                        .cloned()
                });
                match c {
                    Some(c) if c.starts_with(':') => {
                        return fail("Classes: pseudo-classes cannot be removed".to_string());
                    }
                    Some(c) => with_host_ui(|ui| ui.remove_class(n, &c)),
                    None => {}
                }
            }
            "clear" => with_host_ui(|ui| ui.set_classes(n, Vec::new())),
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

fn value_list(list: &Rc<VecList>, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "get_count" => out(args[0].ptr() as *mut i32, list.len() as i32),
            "get_at" => {
                let v = list.get(args[0].i32().max(0) as usize);
                write_value("", &args[1], &v);
            }
            "add" => list.push(arg_value("", &args[0])),
            "insert" => list.insert(args[0].i32().max(0) as usize, arg_value("", &args[1])),
            "index_of" => {
                let v = arg_value("", &args[0]);
                let i = (0..list.len()).find(|i| list.get(*i).same(&v));
                out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            }
            "remove_at" => {
                list.remove(args[0].i32().max(0) as usize);
            }
            "clear" => list.clear(),
            _ => return E_NOTIMPL,
        }
    }
    rustolonia_core::data::notify_data_changed();
    S_OK
}

fn selection_args(lists: &[Vec<Value>], member: &str, args: &mut [Arg]) -> i32 {
    let which = if member.contains("removed") { 1 } else { 0 };
    let list = lists.get(which).map(Vec::as_slice).unwrap_or(&[]);
    unsafe {
        if member.ends_with("_count") {
            out(args[0].ptr() as *mut i32, list.len() as i32);
        } else if member.ends_with("_at") {
            let v = list
                .get(args[0].i32().max(0) as usize)
                .cloned()
                .unwrap_or(Value::Null);
            write_value("", &args[1], &v);
        } else {
            return E_NOTIMPL;
        }
    }
    S_OK
}

/// A new control object for `n` exposing `iface` when it supports it.
pub fn control_as(n: NodeId, iface: &str) -> *mut c_void {
    let obj = node_obj(n);
    if iface == "IAvnControl" || obj.is_null() {
        return obj;
    }
    let mut want: *mut c_void = ptr::null_mut();
    if let Some(d) = iface_by_name(iface) {
        unsafe {
            crate::com::query_raw(obj, &d.iid, &mut want);
            release_raw(obj);
        }
    }
    want
}
