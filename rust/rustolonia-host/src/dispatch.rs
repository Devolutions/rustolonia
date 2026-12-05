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
    let mut upper = true;
    for ch in snake.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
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
    match value {
        Value::Double(d) if d.is_nan() => ui.clear(n, prop),
        Value::Null => ui.clear(n, prop),
        v => ui.set(n, prop, v),
    }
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
            "get_is_initialized" => {
                out(args[0].ptr() as *mut i32, 1);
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
            "get_actual_theme_variant" => {
                let v = with_host_ui(|ui| rustolonia_core::resources::theme_variant(ui, n));
                out(args[0].ptr() as *mut *mut u16, alloc_str(&v));
                return S_OK;
            }
            "get_is_loaded" | "get_is_attached_to_visual_tree" => {
                let loaded = with_host_ui(|ui| ui.window_of(n).is_some_and(|w| ui.node(w).is_root));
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
            "get_is_effectively_visible" => {
                let visible = with_host_ui(|ui| {
                    std::iter::once(n)
                        .chain(ui.ancestors(n))
                        .all(|a| ui.get_bool(a, props::prop("IsVisible")))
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
            "get_item_count" => {
                let count = with_host_ui(|ui| rustolonia_core::controls::items::item_count(ui, n));
                out(args[0].ptr() as *mut i32, count as i32);
                return S_OK;
            }
            "get_actual_width" => {
                let w = with_host_ui(|ui| ui.node(n).bounds.width);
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
            let target = if iface == "IAvnControlList" || iface == "IAvnItemList" {
                Target::ControlList { node: n, prop }
            } else {
                Target::ValueList(list_of(n, props::prop(prop)))
            };
            out(p, new_obj(iface, target));
            coverage::mark(Route::List);
            return S_OK;
        }
    }
    coverage::mark_prop(&name);
    let prop = props::prop(&name);
    let value = with_host_ui(|ui| ui.get(n, prop));
    write_value(&name, arg, &value);
    S_OK
}

/// Members with behaviour beyond a property. `None` when not one of them.
unsafe fn method(n: NodeId, member: &str, args: &mut [Arg]) -> Option<i32> {
    let ok = Some(S_OK);
    match member {
        "show" => {
            platform::show_window(n);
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
        "update_layout" | "invalidate_measure" | "invalidate_arrange" | "invalidate_visual" => {
            with_host_ui(|ui| ui.invalidate_measure(n));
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
        "get_line_count" => {
            let lines =
                with_host_ui(|ui| ui.get_string(n, props::prop("Text")).split('\n').count());
            out(args[0].ptr() as *mut i32, lines as i32);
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
                });
            }
            "insert" => {
                let Some(c) = node_of(args[1].ptr()) else {
                    return E_INVALIDARG;
                };
                with_host_ui(|ui| {
                    ui.insert_child(n, args[0].i32().max(0) as usize, c);
                    ui.node_mut(c).logical_parent = Some(n);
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
                    }
                });
            }
            "clear" => with_host_ui(|ui| ui.clear_children(n)),
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

fn classes(n: NodeId, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "get_count" => {
                let c = with_host_ui(|ui| ui.node(n).classes.len());
                out(args[0].ptr() as *mut i32, c as i32);
            }
            "get_at" => {
                let c = with_host_ui(|ui| {
                    ui.node(n)
                        .classes
                        .get(args[0].i32().max(0) as usize)
                        .map(|c| c.to_string())
                });
                out(
                    args[1].ptr() as *mut *mut u16,
                    c.map_or(ptr::null_mut(), |c| alloc_str(&c)),
                );
            }
            "add" | "insert" => {
                let text = read_str(args.last().unwrap().str_ptr()).unwrap_or_default();
                with_host_ui(|ui| ui.add_class(n, &text));
            }
            "index_of" => {
                let text = read_str(args[0].str_ptr()).unwrap_or_default();
                let i = with_host_ui(|ui| ui.node(n).classes.iter().position(|c| **c == *text));
                out(args[1].ptr() as *mut i32, i.map_or(-1, |i| i as i32));
            }
            "remove_at" => {
                with_host_ui(|ui| {
                    if let Some(c) = ui
                        .node(n)
                        .classes
                        .get(args[0].i32().max(0) as usize)
                        .cloned()
                    {
                        ui.remove_class(n, &c);
                    }
                });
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
