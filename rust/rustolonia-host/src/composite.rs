//! COM bindings for the composite controls: calendars and pickers,
//! `AutoCompleteBox` callbacks, notifications, `Carousel`, `RefreshContainer`,
//! `MaskedTextBox` and `CommandBar` state.

use crate::com::{new_obj, out, read_str, utf16z, Arg, Foreign, Target};
use crate::convert::{free_variant, release_raw, value_to_variant, variant_to_value, with_host_ui};
use rustolonia_core::controls::composite as c;
use rustolonia_core::props;
use rustolonia_core::tree::{NodeId, Ui};
use rustolonia_core::{platform, Value};
use rustolonia_sys::*;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;

/// `XxxChanged` events the composite controls raise with their own
/// arguments, rather than as property observers.
const RAISED: &[&str] = &[
    "SelectedDatesChanged",
    "DisplayDateChanged",
    "DisplayModeChanged",
    "SelectedDateChanged",
    "SelectedTimeChanged",
    "SelectedIndexChanged",
];

/// True when `event` on `n` is raised by a composite control.
pub fn raises(ui: &Ui, n: NodeId, event: &str) -> bool {
    RAISED.contains(&event) && c::role(ui, n).is_some()
}

/// `TimeSpan` ticks (100 ns) as seconds.
fn seconds(ticks: i64) -> f64 {
    ticks as f64 / 1e7
}

fn list_len(v: &Value) -> usize {
    match v {
        Value::List(l) => l.len(),
        Value::Strings(s) => s.len(),
        _ => 0,
    }
}

/// Getters computed from control state. `None` when `member` is not one.
///
/// # Safety
/// Out arguments must be valid.
pub unsafe fn getter(n: NodeId, member: &str, args: &[Arg]) -> Option<i32> {
    let value: i32 = with_host_ui(|ui| {
        let role = c::role(ui, n)?;
        Some(match (role, member) {
            ("MaskedTextBox", "get_mask_completed" | "get_mask_full") => {
                if ui.get_string(n, props::prop("Mask")).is_empty() {
                    -1
                } else {
                    c::mask_completed(ui, n) as i32
                }
            }
            ("CommandBar", "get_has_secondary_commands") => {
                (list_len(&ui.get(n, props::prop("SecondaryCommands"))) > 0) as i32
            }
            ("CommandBar", "get_is_overflow_button_visible") => {
                let has = list_len(&ui.get(n, props::prop("SecondaryCommands"))) > 0;
                // CommandBarOverflowButtonVisibility: Auto, Visible, Collapsed.
                match ui.get_i64(n, props::prop("OverflowButtonVisibility")) {
                    1 => 1,
                    2 => 0,
                    _ => has as i32,
                }
            }
            ("Carousel", "get_is_swiping") => 0,
            _ => return None,
        })
    })?;
    out(args[0].ptr() as *mut i32, value);
    Some(S_OK)
}

/// Methods of the composite controls. `None` when `member` is not one.
///
/// # Safety
/// Pointer arguments must be valid.
pub unsafe fn method(n: NodeId, member: &str, args: &[Arg]) -> Option<i32> {
    let role = with_host_ui(|ui| c::role(ui, n))?;
    match (role, member) {
        ("Carousel", "next" | "previous") => {
            let dir = if member == "next" { 1 } else { -1 };
            with_host_ui(|ui| c::carousel_step(ui, n, dir));
        }
        ("RefreshContainer", "request_refresh") => with_host_ui(|ui| c::request_refresh(ui, n)),
        ("AutoCompleteBox", "populate_complete") => with_host_ui(|ui| c::populate_complete(ui, n)),
        ("NotificationCard", "close") => with_host_ui(|ui| c::close_notification(ui, n)),
        ("WindowNotificationManager", "show_with_i_notification") => {
            show_notification(n, args[0].ptr())
        }
        ("WindowNotificationManager", "show_with_object") => {
            let content = variant_to_value(&args[0].variant());
            with_host_ui(|ui| c::show_content(ui, n, content, 0, 5.0));
        }
        ("WindowNotificationManager", "close_with_i_notification") => {
            let card = CARDS.with(|m| m.borrow_mut().remove(&(args[0].ptr() as usize)));
            if let Some(card) = card {
                with_host_ui(|ui| c::close_notification(ui, card));
            }
        }
        ("WindowNotificationManager", "close_with_object") => {
            let content = variant_to_value(&args[0].variant());
            with_host_ui(|ui| {
                let content_prop = props::prop("Content");
                let host = c::part(ui, n, "PART_Items").unwrap_or(n);
                for card in ui.children(host).to_vec() {
                    if ui.get(card, content_prop).same(&content) {
                        c::close_notification(ui, card);
                    }
                }
            });
        }
        ("WindowNotificationManager", "close_all") => {
            with_host_ui(|ui| c::close_all_notifications(ui, n))
        }
        _ => return None,
    }
    Some(S_OK)
}

thread_local! {
    /// Shown `IAvnNotification`s (by address) and their cards.
    static CARDS: RefCell<HashMap<usize, NodeId>> = RefCell::new(HashMap::new());
}

/// An application callback of a notification.
fn action(notification: &Foreign, getter: &str) -> Option<Box<dyn Fn()>> {
    let mut h: *mut c_void = ptr::null_mut();
    notification.call(
        getter,
        &[Arg::OutIface(&mut h, "IAvnNotificationActionHandler")],
    );
    // SAFETY: the getter returned a live (or null) object it added a
    // reference to; `add_ref` takes ours before that one is released.
    let handler = unsafe {
        let f = Foreign::add_ref(h, "IAvnNotificationActionHandler");
        release_raw(h);
        f
    }?;
    Some(Box::new(move || {
        handler.call("invoke", &[]);
    }))
}

unsafe fn show_notification(manager: NodeId, p: *mut c_void) {
    let Some(notification) = Foreign::add_ref(p, "IAvnNotification") else {
        return;
    };
    let text = |getter: &str| {
        let mut s: *const u16 = ptr::null();
        notification.call(getter, &[Arg::OutConstStr(&mut s)]);
        read_str(s).unwrap_or_default()
    };
    let (title, message) = (text("get_title"), text("get_message"));
    let mut kind = 0i32;
    notification.call("get_type", &[Arg::OutI32(&mut kind)]);
    let mut expiration = 0i64;
    notification.call("get_expiration", &[Arg::OutI64(&mut expiration)]);
    let callbacks = c::NotificationCallbacks {
        on_click: action(&notification, "get_on_click"),
        on_close: action(&notification, "get_on_close"),
    };
    let card = with_host_ui(|ui| {
        c::show_notification(
            ui,
            manager,
            &title,
            &message,
            kind as i64,
            seconds(expiration),
            callbacks,
        )
    });
    if let Some(card) = card {
        CARDS.with(|m| m.borrow_mut().insert(p as usize, card));
    }
}

// ----- AutoCompleteBox callbacks ------------------------------------------------------------

fn utf16_arg(s: &str, keep: &mut Vec<Vec<u16>>) -> Arg {
    keep.push(utf16z(s));
    Arg::Str(keep.last().unwrap().as_ptr())
}

/// Reads and frees a string a callback returned.
unsafe fn take_str(p: *mut u16) -> String {
    let s = read_str(p).unwrap_or_default();
    if !p.is_null() {
        crate::com::host_free(p as *mut c_void);
    }
    s
}

/// A text filter the host hands out: `AutoCompleteBox.TextFilter`.
pub struct HostTextFilter(pub Rc<dyn Any>);

/// `AutoCompleteBox.TextFilter` as Avalonia reports it: the one set, else
/// the predefined filter of its `FilterMode` (none for `None` and `Custom`).
pub fn text_filter_of(ui: &rustolonia_core::tree::Ui, n: NodeId) -> Option<HostTextFilter> {
    use rustolonia_core::props::p;
    match ui.get_set_value(n, p::TEXT_FILTER) {
        Some(Value::Any(a)) if a.is::<c::TextFilter>() => return Some(HostTextFilter(a)),
        Some(_) => return None,
        None => {}
    }
    let mode = ui.get_i64(n, p::FILTER_MODE);
    (1..=12).contains(&mode).then(|| {
        let f: Rc<dyn Any> = Rc::new(c::TextFilter(Box::new(move |search, text| {
            c::filter_matches(mode, search, text)
        })));
        HostTextFilter(f)
    })
}

/// The core value behind a host-implemented object, if it carries one.
pub fn host_value(data: &dyn Any) -> Option<Value> {
    data.downcast_ref::<HostTextFilter>()
        .map(|f| Value::Any(f.0.clone()))
}

/// `IAvnTextFilter` on a host filter.
pub fn text_filter(data: &dyn Any, member: &str, args: &mut [Arg]) -> i32 {
    let Some(f) = data
        .downcast_ref::<HostTextFilter>()
        .and_then(|f| f.0.clone().downcast::<c::TextFilter>().ok())
    else {
        return E_NOTIMPL;
    };
    if member != "invoke" {
        return E_NOTIMPL;
    }
    unsafe {
        let search = crate::com::read_str(args[0].str_ptr()).unwrap_or_default();
        let text = crate::com::read_str(args[1].str_ptr()).unwrap_or_default();
        crate::com::out(args[2].ptr() as *mut i32, (f.0)(&search, &text) as i32);
    }
    S_OK
}

/// Wraps an application filter, selector or populator as the core value
/// the `AutoCompleteBox` property holds. `None` for other interfaces.
///
/// # Safety
/// `p` must be a live COM object.
pub unsafe fn iface_value(p: *mut c_void, iface: &'static str) -> Option<Value> {
    let any: Rc<dyn Any> = match iface {
        "IAvnItemFilter" => {
            let f = Foreign::add_ref(p, iface)?;
            Rc::new(c::ItemFilter(Box::new(move |search, item| {
                let mut keep = Vec::new();
                let variant = value_to_variant(item);
                let mut result = 1i32;
                f.call(
                    "invoke",
                    &[
                        utf16_arg(search, &mut keep),
                        Arg::Variant(variant),
                        Arg::OutI32(&mut result),
                    ],
                );
                free_variant(variant);
                result != 0
            })))
        }
        "IAvnTextFilter" => {
            let f = Foreign::add_ref(p, iface)?;
            Rc::new(c::TextFilter(Box::new(move |search, text| {
                let mut keep = Vec::new();
                let mut result = 1i32;
                f.call(
                    "invoke",
                    &[
                        utf16_arg(search, &mut keep),
                        utf16_arg(text, &mut keep),
                        Arg::OutI32(&mut result),
                    ],
                );
                result != 0
            })))
        }
        "IAvnItemSelector" => {
            let f = Foreign::add_ref(p, iface)?;
            Rc::new(c::ItemSelector(Box::new(move |search, item| {
                let mut keep = Vec::new();
                let variant = value_to_variant(item);
                let mut text: *mut u16 = ptr::null_mut();
                f.call(
                    "invoke",
                    &[
                        utf16_arg(search, &mut keep),
                        Arg::Variant(variant),
                        Arg::OutStr(&mut text),
                    ],
                );
                free_variant(variant);
                take_str(text)
            })))
        }
        "IAvnTextSelector" => {
            let f = Foreign::add_ref(p, iface)?;
            Rc::new(c::TextSelector(Box::new(move |search, item| {
                let mut keep = Vec::new();
                let mut text: *mut u16 = ptr::null_mut();
                f.call(
                    "invoke",
                    &[
                        utf16_arg(search, &mut keep),
                        utf16_arg(item, &mut keep),
                        Arg::OutStr(&mut text),
                    ],
                );
                take_str(text)
            })))
        }
        "IAvnPopupPlacementCallback" => {
            let f = Foreign::add_ref(p, iface)?;
            Rc::new(c::PopupPlacementCallback(Box::new(move |size, anchor| {
                let (mut ox, mut oy) = (0.0f64, 0.0f64);
                let (mut a, mut g, mut adj) = (0i32, 0i32, 0i32);
                let hr = f.call(
                    "invoke",
                    &[
                        Arg::F64(size.width),
                        Arg::F64(size.height),
                        Arg::F64(anchor.x),
                        Arg::F64(anchor.y),
                        Arg::F64(anchor.width),
                        Arg::F64(anchor.height),
                        Arg::OutF64(&mut ox),
                        Arg::OutF64(&mut oy),
                        Arg::OutI32(&mut a),
                        Arg::OutI32(&mut g),
                        Arg::OutI32(&mut adj),
                    ],
                );
                (hr >= 0).then(|| c::CustomPlacement {
                    offset: rustolonia_core::geom::Point::new(ox, oy),
                    anchor: a as i64,
                    gravity: g as i64,
                    constraint: adj as i64,
                })
            })))
        }
        "IAvnAsyncPopulator" => {
            let f = Foreign::add_ref(p, iface)?;
            Rc::new(c::AsyncPopulator(Box::new(move |node, search| {
                begin_populate(&f, node, search)
            })))
        }
        _ => return None,
    };
    Some(Value::Any(any))
}

thread_local! {
    static NEXT_REQUEST: Cell<i64> = const { Cell::new(1) };
    /// The latest population request of each `AutoCompleteBox`.
    static LATEST: RefCell<HashMap<NodeId, i64>> = RefCell::new(HashMap::new());
}

/// The `IAvnAsyncPopulatorCompletion` handed to the application.
struct Completion {
    node: NodeId,
}

fn begin_populate(populator: &Foreign, node: NodeId, search: &str) {
    let request = NEXT_REQUEST.with(|c| {
        let id = c.get();
        c.set(id + 1);
        id
    });
    LATEST.with(|l| l.borrow_mut().insert(node, request));
    let completion = new_obj(
        "IAvnAsyncPopulatorCompletion",
        Target::Other(Box::new(Completion { node })),
    );
    let text = utf16z(search);
    populator.call(
        "begin_populate",
        &[
            Arg::I64(request),
            Arg::Iface(completion, "IAvnAsyncPopulatorCompletion"),
            Arg::Str(text.as_ptr()),
        ],
    );
    // SAFETY: `new_obj` returned a reference this function owns; the
    // application took its own if it keeps the completion.
    unsafe { release_raw(completion) };
}

/// Variants read on another thread, posted to the UI thread.
struct Variants(Vec<AvnVariant>);
// SAFETY: variants hold numbers or host-allocated strings, which any thread
// may free.
unsafe impl Send for Variants {}

fn populated(node: NodeId, request: i64, items: Variants) {
    let values: Vec<Value> = items.0.iter().map(variant_to_value).collect();
    for v in items.0 {
        free_variant(v);
    }
    if LATEST.with(|l| l.borrow().get(&node) != Some(&request)) {
        return;
    }
    rustolonia_core::with_ui(|ui| c::auto_complete_populated(ui, node, values));
    rustolonia_core::tree::flush_effects();
}

/// `IAvnAsyncPopulatorCompletion` members; callable from any thread.
pub fn completion(data: &dyn Any, member: &str, args: &mut [Arg]) -> i32 {
    let Some(completion) = data.downcast_ref::<Completion>() else {
        return E_FAIL;
    };
    if member != "complete" {
        return E_NOTIMPL;
    }
    let (request, hr, list) = (args[0].i64(), args[1].i32(), args[2].ptr());
    if hr < 0 {
        return S_OK;
    }
    // SAFETY: `list` is null or the application's live variant list.
    let mut items = Vec::new();
    if let Some(list) = unsafe { Foreign::add_ref(list, "IAvnVariantList") } {
        let mut count = 0i32;
        list.call("get_count", &[Arg::OutI32(&mut count)]);
        for i in 0..count.max(0) {
            let mut v = AvnVariant::default();
            if list.call("get_at", &[Arg::I32(i), Arg::OutVariant(&mut v)]) >= 0 {
                items.push(v);
            }
        }
    }
    let (node, items) = (completion.node, Variants(items));
    if platform::check_access() && rustolonia_core::tree::try_with_ui(|_| ()).is_some() {
        populated(node, request, items);
    } else {
        platform::post(Box::new(move || populated(node, request, items)));
    }
    S_OK
}

// ----- tray icons ------------------------------------------------------------------------------

/// The `IAvnShellTray` handed to the application.
struct ShellTray(u64);

/// `IAvnApplication.CreateTrayIcon`: a tray reporting to `handler`.
///
/// # Safety
/// `handler` must be null or a live `IAvnShellTrayHandler`; `result` valid.
pub unsafe fn create_tray(handler: *mut c_void, result: *mut *mut c_void) -> i32 {
    use rustolonia_core::tray::{self, TrayEvent};
    let handler = Foreign::add_ref(handler, "IAvnShellTrayHandler");
    let id = tray::create(Rc::new(move |e| {
        if let Some(h) = &handler {
            match e {
                TrayEvent::Activate => h.call("on_activate", &[]),
                TrayEvent::MenuItem(item) => h.call("on_menu_item", &[Arg::I32(item)]),
            };
        }
    }));
    out(
        result,
        new_obj("IAvnShellTray", Target::Other(Box::new(ShellTray(id)))),
    );
    S_OK
}

/// `IAvnShellTray` members.
pub fn shell_tray(data: &dyn Any, member: &str, args: &mut [Arg]) -> i32 {
    use rustolonia_core::tray;
    let Some(&ShellTray(t)) = data.downcast_ref::<ShellTray>() else {
        return E_FAIL;
    };
    // SAFETY: string arguments are null or valid UTF-16 from the caller.
    let text = |a: &Arg| unsafe { read_str(a.str_ptr()) };
    let found = match member {
        "set_icon" => tray::set_icon(t, text(&args[0]).as_deref()),
        "set_tool_tip" => tray::set_tool_tip(t, &text(&args[0]).unwrap_or_default()),
        "set_visible" => tray::set_visible(t, args[0].i32() != 0),
        "clear_menu" => tray::clear_menu(t),
        "add_menu_item" => {
            let header = text(&args[3]).unwrap_or_default();
            return match tray::add_menu_item(
                t,
                args[0].i32(),
                args[1].i32(),
                args[2].i32(),
                &header,
                args[4].i32(),
            ) {
                Ok(()) => S_OK,
                Err(e) => {
                    crate::set_last_error(&format!("IAvnShellTray::add_menu_item: {e}"));
                    E_INVALIDARG
                }
            };
        }
        "update_menu_item" => {
            tray::update_menu_item(t, args[0].i32(), text(&args[1]).as_deref(), args[2].i32())
        }
        "remove" => {
            tray::remove(t);
            true
        }
        _ => return E_NOTIMPL,
    };
    if found {
        S_OK
    } else {
        crate::set_last_error("IAvnShellTray: the tray icon was removed");
        E_FAIL
    }
}
