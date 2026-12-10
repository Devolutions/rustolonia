//! The hand-written host objects: activation factory, application,
//! dispatcher, echo, resource values, native menus and clipboard data.

use crate::com::{alloc_str, new_obj, node_of, out, read_str, Arg, Foreign, Target};
use crate::convert::{self, with_host_ui};
use rustolonia_core::props;
use rustolonia_core::tree::NodeId;
use rustolonia_core::{platform, Value};
use rustolonia_sys::*;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;
use std::time::Duration;

pub struct ActivationFactory;
pub struct Application;
pub struct Dispatcher;
pub struct Echo;
pub struct ResourceValue(pub Value);

#[derive(Default)]
pub struct ClipboardData {
    pub text: RefCell<Option<String>>,
    pub files: RefCell<Vec<String>>,
}

pub struct NativeMenu {
    pub handler: Foreign,
    pub items: RefCell<Vec<MenuEntry>>,
    /// Windows whose `NativeMenu.Menu` shows this menu, rebuilt when it changes.
    pub bars: RefCell<Vec<NodeId>>,
}

#[derive(Clone)]
pub struct MenuEntry {
    pub parent: i32,
    pub id: i32,
    pub kind: i32,
    pub header: Option<String>,
    pub gesture: Option<String>,
    pub flags: i32,
}

/// Dispatches a member of a hand-written host object.
pub(crate) fn dispatch_hand(
    iface: &str,
    data: &dyn Any,
    member: &'static str,
    args: &mut [Arg],
) -> i32 {
    match iface {
        "IAvnActivationFactory" => activation_factory(member, args),
        "IAvnDispatcher" => dispatcher(member, args),
        "IAvnEcho" => echo(member, args),
        "IAvnRustVmSink" => crate::vm::sink(data, member, args),
        // Applications may complete a population from a worker thread.
        "IAvnAsyncPopulatorCompletion" => crate::composite::completion(data, member, args),
        // Commands may raise CanExecuteChanged from any thread.
        "IAvnCommandCanExecuteChangedHandler" => {
            if let Some(c) = data.downcast_ref::<crate::convert::CanExecuteChanged>() {
                crate::convert::can_execute_changed(c.0);
            }
            S_OK
        }
        _ if !platform::check_access() => {
            crate::set_last_error(&format!("{iface}::{member} called off the UI thread"));
            E_FAIL
        }
        "IAvnApplication" => {
            let hr = application(member, args);
            if hr == E_NOTIMPL {
                crate::set_last_error(&format!(
                    "IAvnApplication::{member} is not supported by the Rust host"
                ));
            }
            platform::request_update();
            hr
        }
        "IAvnResourceValue" => {
            resource_value(data.downcast_ref::<ResourceValue>().unwrap(), member, args)
        }
        "IAvnClipboardData" => {
            clipboard_data(data.downcast_ref::<ClipboardData>().unwrap(), member, args)
        }
        "IAvnPixelSurface" => crate::pixel::dispatch(data, member, args),
        "IAvnOffscreenView" => crate::offscreen::dispatch(data, member, args),
        "IAvnTextFilter" => crate::composite::text_filter(data, member, args),
        "IAvnShellTray" => crate::composite::shell_tray(data, member, args),
        "IAvnNativeMenu" => {
            native_menu(data.downcast_ref::<Rc<NativeMenu>>().unwrap(), member, args)
        }
        "IAvnFilePickerOptions" | "IAvnStorageItem" | "IAvnStorageItemList" => {
            crate::storage::dispatch(iface, data, member, args)
        }
        _ => {
            crate::set_last_error(&format!(
                "{iface}::{member} is not supported by the Rust host"
            ));
            E_NOTIMPL
        }
    }
}

fn activation_factory(member: &str, args: &mut [Arg]) -> i32 {
    let p = args[0].ptr() as *mut *mut c_void;
    let obj = match member {
        "create_echo" => new_obj("IAvnEcho", Target::Other(Box::new(Echo))),
        "create_application" => new_obj("IAvnApplication", Target::Other(Box::new(Application))),
        "create_control_factory" => new_obj("IAvnControlFactory", Target::Factory),
        "create_dispatcher" => new_obj("IAvnDispatcher", Target::Other(Box::new(Dispatcher))),
        _ => return E_NOTIMPL,
    };
    unsafe { out(p, obj) };
    S_OK
}

fn dispatcher(member: &str, args: &mut [Arg]) -> i32 {
    match member {
        "check_access" => unsafe {
            out(args[0].ptr() as *mut i32, platform::check_access() as i32)
        },
        "post" => {
            let Some(action) = (unsafe { Foreign::add_ref(args[0].ptr(), "IAvnAction") }) else {
                return E_POINTER;
            };
            platform::post(Box::new(move || {
                action.call("invoke", &[]);
            }));
        }
        _ => return E_NOTIMPL,
    }
    S_OK
}

fn echo(member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "ping" => out(args[1].ptr() as *mut i32, args[0].i32()),
            "echo_string" => {
                let text = read_str(args[0].str_ptr()).unwrap_or_default();
                out(args[1].ptr() as *mut *mut u16, alloc_str(&text));
            }
            "fail" => {
                crate::set_last_error("Echo.Fail");
                return AVN_E_FIXTURE;
            }
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

fn resource_value(v: &ResourceValue, member: &str, args: &mut [Arg]) -> i32 {
    let p = args[0].ptr();
    unsafe {
        match member {
            "get_kind" => out(
                p as *mut i32,
                match &v.0 {
                    Value::Null => 0,
                    Value::Bool(_) => 1,
                    Value::Int(_) => 2,
                    Value::Double(_) => 3,
                    Value::Color(_) | Value::Brush(_) => 5,
                    _ => 4,
                },
            ),
            "get_boolean" => out(p as *mut i32, v.0.is_truthy() as i32),
            "get_integer" => out(p as *mut i64, v.0.as_i64().unwrap_or(0)),
            "get_double" => out(p as *mut f64, v.0.as_f64().unwrap_or(0.0)),
            "get_string" => out(p as *mut *mut u16, alloc_str(&v.0.display_string())),
            "get_color" => {
                let c =
                    v.0.as_color()
                        .or_else(|| v.0.as_brush().map(|b| b.approx_color()))
                        .unwrap_or_default();
                out(p as *mut i32, c.to_u32() as i32)
            }
            _ => return E_NOTIMPL,
        }
    }
    S_OK
}

fn clipboard_data(d: &ClipboardData, member: &str, args: &mut [Arg]) -> i32 {
    let text = unsafe { read_str(args[0].str_ptr()) };
    match member {
        "set_text" => *d.text.borrow_mut() = text,
        "add_file_uri" => d.files.borrow_mut().extend(text),
        _ => return E_NOTIMPL,
    }
    S_OK
}

// ----- application ----------------------------------------------------------------------------

#[derive(Default)]
struct AppState {
    startup_arguments: Vec<String>,
    application_name: Option<String>,
    activation_handlers: HashMap<i64, Foreign>,
    async_timers: HashMap<i64, u64>,
    key_bindings: HashMap<i64, u64>,
    styles: HashMap<i64, (Option<NodeId>, Vec<Rc<rustolonia_core::style::Style>>)>,
    file_drops: HashMap<i64, (NodeId, u64)>,
    culture: Option<String>,
    ui_culture: Option<String>,
    termination: Option<Foreign>,
    /// The window showing the single-view lifetime's main view.
    main_view_window: Option<NodeId>,
}

thread_local! {
    static STATE: RefCell<AppState> = RefCell::new(AppState::default());
    static NEXT_ID: std::cell::Cell<i64> = const { std::cell::Cell::new(1) };
    pub(crate) static CONVERTERS: RefCell<Option<Foreign>> = const { RefCell::new(None) };
}

pub fn next_id() -> i64 {
    NEXT_ID.with(|c| {
        let id = c.get();
        c.set(id + 1);
        id
    })
}

fn state<R>(f: impl FnOnce(&mut AppState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Completes an `IAvnAsyncCompletion`.
pub fn complete_async(
    completion: &Foreign,
    op: i64,
    hr: i32,
    value: Option<&Value>,
    error: Option<&str>,
) {
    let (kind, i, f, s) = match value {
        None | Some(Value::Null) => (0, 0, 0.0, None),
        Some(Value::Bool(b)) => (1, *b as i64, 0.0, None),
        Some(Value::Int(v)) => (2, *v, 0.0, None),
        Some(Value::Double(d)) => (3, 0, *d, None),
        Some(v) => (4, 0, 0.0, Some(crate::com::utf16z(&v.display_string()))),
    };
    let error = error.map(crate::com::utf16z);
    completion.call(
        "complete",
        &[
            Arg::I64(op),
            Arg::I32(hr),
            Arg::I32(kind),
            Arg::I64(i),
            Arg::F64(f),
            Arg::Str(s.as_ref().map_or(ptr::null(), |s| s.as_ptr())),
            Arg::Str(error.as_ref().map_or(ptr::null(), |s| s.as_ptr())),
        ],
    );
}

/// Starts an asynchronous operation that completes on a later UI turn.
fn start_async(
    completion_arg: &Arg,
    op_arg: &Arg,
    run: impl FnOnce(Foreign, i64) + 'static,
) -> i32 {
    let Some(completion) =
        (unsafe { Foreign::add_ref(completion_arg.ptr(), "IAvnAsyncCompletion") })
    else {
        return E_POINTER;
    };
    let op = next_id();
    unsafe { out(op_arg.ptr() as *mut i64, op) };
    let timer = platform::set_timer(
        Duration::ZERO,
        Box::new(move || {
            state(|s| s.async_timers.remove(&op));
            run(completion, op)
        }),
    );
    state(|s| s.async_timers.insert(op, timer));
    S_OK
}

fn window_of(arg: &Arg) -> Option<NodeId> {
    unsafe { node_of(arg.ptr()) }
}

fn theme_index(name: &str) -> i32 {
    match name {
        "Light" => 1,
        "Dark" => 2,
        _ => 0,
    }
}

fn system_culture() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.split('.').next().unwrap_or("").replace('_', "-");
            if !v.is_empty() && v != "C" && v != "POSIX" {
                return v;
            }
        }
    }
    "en-US".to_string()
}

fn application(member: &'static str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "run" => {
                let Some(handler) = Foreign::add_ref(args[0].ptr(), "IAvnAppHandler") else {
                    return E_POINTER;
                };
                // Like the .NET host, Run fails with the startup callback's
                // error.
                let started = Rc::new(std::cell::Cell::new(S_OK));
                let started_hr = started.clone();
                platform::run(Box::new(move || {
                    let hr = handler.call("on_started", &[]);
                    if hr < 0 {
                        started_hr.set(hr);
                        platform::shutdown(1);
                    }
                    if let Some(path) = std::env::var_os("RUSTOLONIA_SNAPSHOT") {
                        schedule_snapshot(std::path::PathBuf::from(path));
                    }
                    if let Ok(script) = std::env::var("RUSTOLONIA_SCRIPT") {
                        crate::automation::start(&script);
                    }
                }));
                // Tear the UI down while thread-locals are alive: dropping it
                // releases view-model adapters, which call back into the app.
                let teardown = || {
                    crate::presentation::shutdown();
                    drop(rustolonia_core::tree::take_ui());
                };
                // The browser's `run` returns once started and the page keeps
                // running, as Avalonia's browser lifetime does: the UI goes
                // when the loop stops.
                if cfg!(target_os = "emscripten") && platform::is_running() {
                    platform::on_exit(Box::new(teardown));
                } else {
                    teardown();
                }
                started.get()
            }
            "shutdown" => {
                platform::shutdown(0);
                S_OK
            }
            "get_requested_theme_variant" => {
                let v =
                    with_host_ui(|ui| ui.theme.requested.as_deref().map(theme_index).unwrap_or(0));
                out(args[0].ptr() as *mut i32, v);
                S_OK
            }
            "set_requested_theme_variant" => {
                let requested = match args[0].i32() {
                    1 => Some("Light"),
                    2 => Some("Dark"),
                    _ => None,
                };
                with_host_ui(|ui| {
                    ui.theme.requested = requested.map(Rc::from);
                    ui.theme.variant =
                        Rc::from(requested.unwrap_or(platform::system_theme_variant()));
                    ui.mark_all_style_dirty();
                    ui.render_dirty = true;
                });
                rustolonia_core::controls::invalidate_dynamic_resources();
                S_OK
            }
            "get_actual_theme_variant" => {
                let v = with_host_ui(|ui| theme_index(&ui.theme.variant));
                out(args[0].ptr() as *mut i32, v);
                S_OK
            }
            "try_get_resource" => {
                let key = read_str(args[0].str_ptr()).unwrap_or_default();
                let variant = match args[1].i32() {
                    1 => Rc::from("Light"),
                    2 => Rc::from("Dark"),
                    _ => with_host_ui(|ui| ui.theme.variant.clone()),
                };
                let value = with_host_ui(|ui| {
                    rustolonia_core::theme::ensure_installed(ui);
                    rustolonia_core::resources::find_app_resource(ui, &key, &variant)
                });
                out(args[2].ptr() as *mut i32, value.is_some() as i32);
                let obj = value.map_or(ptr::null_mut(), |v| {
                    new_obj(
                        "IAvnResourceValue",
                        Target::Other(Box::new(ResourceValue(v))),
                    )
                });
                out(args[3].ptr() as *mut *mut c_void, obj);
                S_OK
            }
            "start_delay" => {
                let Some(completion) = Foreign::add_ref(args[1].ptr(), "IAvnAsyncCompletion")
                else {
                    return E_POINTER;
                };
                let op = next_id();
                out(args[2].ptr() as *mut i64, op);
                let timer = platform::set_timer(
                    Duration::from_millis(args[0].i32().max(0) as u64),
                    Box::new(move || {
                        state(|s| s.async_timers.remove(&op));
                        complete_async(&completion, op, S_OK, None, None);
                    }),
                );
                state(|s| s.async_timers.insert(op, timer));
                S_OK
            }
            "cancel_async_operation" => {
                if let Some(timer) = state(|s| s.async_timers.remove(&args[0].i64())) {
                    platform::cancel_timer(timer);
                }
                S_OK
            }
            "start_clipboard_set_text" => {
                let text = read_str(args[1].str_ptr()).unwrap_or_default();
                start_async(&args[2], &args[3], move |c, op| {
                    platform::clipboard_set_text(&text);
                    complete_async(&c, op, S_OK, None, None);
                })
            }
            "start_clipboard_get_text" => start_async(&args[1], &args[2], |c, op| {
                let text = platform::clipboard_get_text();
                complete_async(&c, op, S_OK, text.map(Value::from).as_ref(), None);
            }),
            "start_clipboard_write" => {
                let data = crate::com::obj_ref(args[1].ptr()).and_then(|o| match &o.target {
                    Target::Other(d) => d
                        .downcast_ref::<ClipboardData>()
                        .map(|d| d.text.borrow().clone()),
                    _ => None,
                });
                start_async(&args[2], &args[3], move |c, op| {
                    if let Some(Some(text)) = data {
                        platform::clipboard_set_text(&text);
                    }
                    complete_async(&c, op, S_OK, None, None);
                })
            }
            "start_clipboard_clear" => start_async(&args[1], &args[2], |c, op| {
                platform::clipboard_clear();
                complete_async(&c, op, S_OK, None, None);
            }),
            "start_clipboard_read_files" => crate::storage::complete_empty(&args[1], &args[2]),
            "create_clipboard_data" => {
                out(
                    args[0].ptr() as *mut *mut c_void,
                    new_obj(
                        "IAvnClipboardData",
                        Target::Other(Box::new(ClipboardData::default())),
                    ),
                );
                S_OK
            }
            "get_clipboard_capabilities" => {
                out(args[1].ptr() as *mut i32, 1);
                S_OK
            }
            "create_rust_vm_window" => {
                let Some(model) = Foreign::add_ref(args[1].ptr(), "IAvnRustViewModel") else {
                    return E_POINTER;
                };
                match crate::presentation::create_window(args[0].i32(), model) {
                    Ok(window) => {
                        out(
                            args[2].ptr() as *mut *mut c_void,
                            crate::dispatch::control_as(window, "IAvnWindow"),
                        );
                        S_OK
                    }
                    Err(e) => {
                        crate::set_last_error(&e);
                        E_FAIL
                    }
                }
            }
            "set_value_converter_provider" => {
                let provider = Foreign::add_ref(args[0].ptr(), "IAvnRustValueConverterProvider");
                CONVERTERS.with(|c| *c.borrow_mut() = provider);
                S_OK
            }
            "create_picker_options" => {
                out(
                    args[0].ptr() as *mut *mut c_void,
                    crate::storage::new_picker_options(),
                );
                S_OK
            }
            "get_storage_capabilities" => {
                out(args[1].ptr() as *mut i32, 7);
                S_OK
            }
            "start_open_file_picker" | "start_open_folder_picker" | "start_save_file_picker" => {
                crate::storage::start_picker(member, args)
            }
            "subscribe_file_drop" => {
                let Some(control) = node_of(args[0].ptr()) else {
                    return E_INVALIDARG;
                };
                let Some(handler) = Foreign::add_ref(args[2].ptr(), "IAvnFileDropHandler") else {
                    return E_POINTER;
                };
                let id = next_id();
                out(args[3].ptr() as *mut i64, id);
                let callback: rustolonia_core::tree::Handler = Rc::new(move |e| {
                    if let rustolonia_core::tree::EventArgs::Text(path) = &e.args {
                        crate::storage::deliver_drop(&handler, id, path);
                        e.handled = true;
                    }
                });
                let token = with_host_ui(|ui| {
                    ui.set(
                        control,
                        props::prop("DragDrop.AllowDrop"),
                        Value::Bool(true),
                    );
                    ui.add_handler(control, "Drop", callback)
                });
                state(|s| s.file_drops.insert(id, (control, token)));
                S_OK
            }
            "unsubscribe_file_drop" => {
                if let Some((node, token)) = state(|s| s.file_drops.remove(&args[0].i64())) {
                    with_host_ui(|ui| ui.remove_handler(node, token));
                }
                S_OK
            }
            "clear_startup_arguments" => {
                state(|s| s.startup_arguments.clear());
                S_OK
            }
            "add_startup_argument" => {
                let a = read_str(args[0].str_ptr()).unwrap_or_default();
                state(|s| s.startup_arguments.push(a));
                S_OK
            }
            "get_startup_argument_count" => {
                out(
                    args[0].ptr() as *mut i32,
                    state(|s| s.startup_arguments.len()) as i32,
                );
                S_OK
            }
            "get_startup_argument" => {
                let a = state(|s| {
                    s.startup_arguments
                        .get(args[0].i32().max(0) as usize)
                        .cloned()
                });
                match a {
                    Some(a) => {
                        out(args[1].ptr() as *mut *mut u16, alloc_str(&a));
                        S_OK
                    }
                    None => E_INVALIDARG,
                }
            }
            "get_activation_items" => {
                out(
                    args[0].ptr() as *mut *mut c_void,
                    crate::storage::new_item_list(Vec::new()),
                );
                S_OK
            }
            "advise_activation" => {
                let Some(handler) = Foreign::add_ref(args[0].ptr(), "IAvnActivationHandler") else {
                    return E_POINTER;
                };
                let id = next_id();
                state(|s| s.activation_handlers.insert(id, handler));
                out(args[1].ptr() as *mut i64, id);
                S_OK
            }
            "unadvise_activation" => {
                state(|s| s.activation_handlers.remove(&args[0].i64()));
                S_OK
            }
            "start_show_dialog" => {
                // (owner, dialog, completion, operation id)
                let owner = window_of(&args[0]);
                let Some(window) = window_of(&args[1]) else {
                    return E_INVALIDARG;
                };
                let Some(completion) = Foreign::add_ref(args[2].ptr(), "IAvnAsyncCompletion")
                else {
                    return E_POINTER;
                };
                let op = next_id();
                out(args[3].ptr() as *mut i64, op);
                let completion = RefCell::new(Some(completion));
                with_host_ui(|ui| {
                    if let Some(owner) = owner {
                        ui.set(window, props::prop("Owner"), Value::Node(owner));
                    }
                    ui.add_handler(
                        window,
                        "Closed",
                        Rc::new(move |_| {
                            if let Some(c) = completion.borrow_mut().take() {
                                let result =
                                    with_host_ui(|ui| ui.get(window, props::prop("DialogResult")));
                                complete_async(&c, op, S_OK, Some(&result), None);
                            }
                        }),
                    );
                });
                platform::show_window(window);
                S_OK
            }
            "set_shutdown_mode" => {
                platform::set_shutdown_mode(args[0].i32());
                S_OK
            }
            "get_platform_handle" => {
                let h = window_of(&args[0]).map_or(0, platform::native_window_handle);
                out(args[1].ptr() as *mut i64, h);
                S_OK
            }
            "get_native_window_handle" => {
                let h = window_of(&args[0]).map_or(0, platform::native_window_handle);
                out(args[1].ptr() as *mut i64, h);
                let kind = if h == 0 {
                    0
                } else if cfg!(windows) {
                    1
                } else if cfg!(target_os = "macos") {
                    3
                } else {
                    2
                };
                out(args[2].ptr() as *mut i32, kind);
                S_OK
            }
            "set_window_topmost" => {
                if let Some(w) = window_of(&args[0]) {
                    platform::set_window_topmost(w, args[1].i32() != 0);
                }
                S_OK
            }
            "set_window_transparent" => {
                if let Some(w) = window_of(&args[0]) {
                    platform::set_window_transparent(w, args[1].i32() != 0);
                }
                S_OK
            }
            "set_window_excluded_from_capture" => {
                if let Some(w) = window_of(&args[0]) {
                    platform::set_window_excluded_from_capture(w, args[1].i32() != 0);
                }
                S_OK
            }
            "set_window_overlay_popups" | "set_native_popup_gate" | "acknowledge_native_popup" => {
                S_OK
            }
            "set_file_drag_handler" | "complete_file_drag" | "cancel_file_drag" => S_OK,
            "show_window" => {
                let Some(w) = window_of(&args[0]) else {
                    return E_INVALIDARG;
                };
                // As the .NET host: shown activated only when asked to. The
                // window is created later from ShowActivated, which therefore
                // keeps the requested value.
                let activate = args[1].i32() != 0;
                with_host_ui(|ui| ui.set(w, props::prop("ShowActivated"), Value::Bool(activate)));
                platform::show_window(w);
                if activate {
                    platform::activate_window(w);
                }
                S_OK
            }
            "activate_window" => {
                if let Some(w) = window_of(&args[0]) {
                    platform::activate_window(w);
                }
                S_OK
            }
            "set_termination_handler" => {
                let handler = Foreign::add_ref(args[0].ptr(), "IAvnTerminationHandler");
                state(|s| s.termination = handler);
                S_OK
            }
            "complete_termination" => S_OK,
            "set_application_name" => {
                let name = read_str(args[0].str_ptr());
                state(|s| s.application_name = name);
                S_OK
            }
            "create_native_menu" => {
                let Some(handler) = Foreign::add_ref(args[0].ptr(), "IAvnNativeMenuHandler") else {
                    return E_POINTER;
                };
                let menu = Rc::new(NativeMenu {
                    handler,
                    items: RefCell::new(Vec::new()),
                    bars: RefCell::new(Vec::new()),
                });
                out(
                    args[1].ptr() as *mut *mut c_void,
                    new_obj("IAvnNativeMenu", Target::Other(Box::new(menu))),
                );
                S_OK
            }
            "set_application_menu" => S_OK,
            "set_window_menu" => {
                let Some(window) = window_of(&args[0]) else {
                    return E_INVALIDARG;
                };
                let menu = crate::com::obj_ref(args[1].ptr()).and_then(|o| match &o.target {
                    Target::Other(d) => d.downcast_ref::<Rc<NativeMenu>>().cloned(),
                    _ => None,
                });
                if let Some(menu) = menu {
                    // The window's `NativeMenu.Menu`, shown by its NativeMenuBar.
                    menu.bars.borrow_mut().push(window);
                    rebuild_menu(&menu);
                }
                S_OK
            }
            "is_native_menu_exported" => {
                out(args[1].ptr() as *mut i32, 0);
                S_OK
            }
            "apply_styles" => {
                let target = node_of(args[0].ptr());
                let Some(text) = read_str(args[1].str_ptr()) else {
                    return E_POINTER;
                };
                // A declarative style sheet (JSON) or, for callers that pass
                // it, Avalonia XAML styles.
                let text = if text.trim_start().starts_with('{') {
                    match crate::stylesheet::to_xaml(&text) {
                        Ok(x) => x,
                        Err(e) => {
                            crate::set_last_error(&e);
                            return E_INVALIDARG;
                        }
                    }
                } else {
                    text
                };
                let loaded = with_host_ui(|ui| {
                    let ctx = rustolonia_core::xaml::XamlContext::new(Rc::new(
                        rustolonia_core::xaml::NoHooks,
                    ));
                    let (styles, dict) = rustolonia_core::xaml::load_styles(ui, &ctx, &text)?;
                    let added = styles.items.clone();
                    match target {
                        Some(n) => {
                            let node = ui.node_mut(n);
                            node.styles
                                .get_or_insert_with(Default::default)
                                .borrow_mut()
                                .extend(&styles);
                            if !dict.is_empty() {
                                node.resources = Some(dict);
                            }
                            ui.mark_subtree_style_dirty(n);
                        }
                        None => {
                            ui.app_styles.borrow_mut().extend(&styles);
                            ui.mark_all_style_dirty();
                        }
                    }
                    Ok::<_, String>(added)
                });
                match loaded {
                    Ok(added) => {
                        let id = next_id();
                        state(|s| s.styles.insert(id, (target, added)));
                        out(args[2].ptr() as *mut i64, id);
                        S_OK
                    }
                    Err(e) => {
                        crate::set_last_error(&e);
                        E_INVALIDARG
                    }
                }
            }
            "remove_styles" => {
                if let Some((target, added)) = state(|s| s.styles.remove(&args[0].i64())) {
                    with_host_ui(|ui| {
                        let styles = match target {
                            Some(n) => ui.try_node(n).and_then(|n| n.styles.clone()),
                            None => Some(ui.app_styles.clone()),
                        };
                        if let Some(styles) = styles {
                            let mut s = styles.borrow_mut();
                            s.items.retain(|x| !added.iter().any(|a| Rc::ptr_eq(a, x)));
                            s.version += 1;
                        }
                        ui.mark_all_style_dirty();
                    });
                }
                S_OK
            }
            "add_window_key_binding" => {
                let Some(window) = window_of(&args[0]) else {
                    return E_INVALIDARG;
                };
                let gesture = read_str(args[1].str_ptr()).unwrap_or_default();
                let command = convert::iface_value(args[2].ptr(), "IAvnCommand");
                let parameter = convert::variant_to_value(&args[3].variant());
                let id = next_id();
                let action: Rc<dyn Fn()> = Rc::new(move || {
                    if let Value::Command(c) = &command {
                        if c.can_execute(&parameter) {
                            c.execute(parameter.clone());
                        }
                    }
                });
                let token = with_host_ui(|ui| ui.next_id());
                if !rustolonia_core::input::add_key_binding(window, &gesture, action, token) {
                    crate::set_last_error(&format!("invalid key gesture '{gesture}'"));
                    return E_INVALIDARG;
                }
                state(|s| s.key_bindings.insert(id, token));
                out(args[4].ptr() as *mut i64, id);
                S_OK
            }
            "remove_window_key_binding" => {
                if let Some(token) = state(|s| s.key_bindings.remove(&args[1].i64())) {
                    rustolonia_core::input::remove_key_binding(token);
                }
                S_OK
            }
            "set_macos_background"
            | "promote_macos_to_foreground"
            | "set_macos_window_ignores_mouse_events" => S_OK,
            "get_macos_window_number" => {
                out(args[1].ptr() as *mut i32, 0);
                S_OK
            }
            "get_system_culture" => {
                out(args[0].ptr() as *mut *mut u16, alloc_str(&system_culture()));
                S_OK
            }
            "get_current_culture" => {
                let c = state(|s| s.culture.clone()).unwrap_or_else(system_culture);
                out(args[0].ptr() as *mut *mut u16, alloc_str(&c));
                S_OK
            }
            "get_current_ui_culture" => {
                let c = state(|s| s.ui_culture.clone().or(s.culture.clone()))
                    .unwrap_or_else(system_culture);
                out(args[0].ptr() as *mut *mut u16, alloc_str(&c));
                S_OK
            }
            "set_current_culture" => {
                let c = read_str(args[0].str_ptr());
                let u = read_str(args[1].str_ptr());
                state(|s| {
                    s.culture = c;
                    s.ui_culture = u;
                });
                S_OK
            }
            "set_application_resource" => {
                let key = read_str(args[0].str_ptr()).unwrap_or_default();
                let value = convert::variant_to_value(&args[1].variant());
                with_host_ui(|ui| {
                    if value.is_null() {
                        ui.app_resources.remove(&key);
                    } else {
                        ui.app_resources.insert(key, value);
                    }
                });
                rustolonia_core::controls::invalidate_dynamic_resources();
                S_OK
            }
            "get_theme" => {
                let name = rustolonia_core::theme::current()
                    .map(|t| t.name().to_string())
                    .unwrap_or_default();
                out(args[0].ptr() as *mut *mut u16, alloc_str(&name));
                S_OK
            }
            "set_theme" => {
                let name = read_str(args[0].str_ptr()).unwrap_or_default();
                if !rustolonia_core::theme::select(&name) {
                    return E_INVALIDARG;
                }
                with_host_ui(|ui| {
                    rustolonia_core::theme::ensure_installed(ui);
                    ui.mark_all_style_dirty();
                    ui.render_dirty = true;
                });
                rustolonia_core::controls::invalidate_dynamic_resources();
                S_OK
            }
            "describe_visual_tree" => {
                let Some(w) = window_of(&args[0]) else {
                    return E_INVALIDARG;
                };
                let text = with_host_ui(|ui| crate::diagnostics::describe(ui, w));
                out(args[1].ptr() as *mut *mut u16, alloc_str(&text));
                S_OK
            }
            "capture_window" => {
                let Some(w) = window_of(&args[0]) else {
                    return E_INVALIDARG;
                };
                let Some(path) = read_str(args[1].str_ptr()).filter(|p| !p.is_empty()) else {
                    return E_INVALIDARG;
                };
                match with_host_ui(|ui| {
                    crate::diagnostics::capture(ui, w, std::path::Path::new(&path))
                }) {
                    Ok(()) => S_OK,
                    Err(e) => {
                        eprintln!("rustolonia-host: capture_window failed: {e}");
                        E_FAIL
                    }
                }
            }
            "start_offscreen" => crate::offscreen::start(args[0].ptr()),
            "create_offscreen_view" => crate::offscreen::create(args),
            "set_renderers" => set_renderers(args[0].str_ptr()),
            "create_pixel_surface" => {
                crate::pixel::create(args[0].ptr(), args[1].ptr() as *mut *mut c_void)
            }
            "create_native_menu_bar" => {
                let bar = with_host_ui(|ui| ui.create("NativeMenuBar"));
                out(args[0].ptr() as *mut *mut c_void, crate::com::node_obj(bar));
                S_OK
            }
            "set_main_view" => {
                // A single-view lifetime (embedded framebuffer, mobile) shown
                // on the desktop: the main view fills a window of its own.
                let view = node_of(args[0].ptr());
                if view.is_none() && !args[0].ptr().is_null() {
                    return E_INVALIDARG;
                }
                if let Some(v) = view {
                    if with_host_ui(|ui| ui.kind(v) == rustolonia_core::types::Kind::Window) {
                        return E_INVALIDARG;
                    }
                }
                let existing =
                    state(|s| s.main_view_window).filter(|w| with_host_ui(|ui| ui.exists(*w)));
                let window = match existing {
                    Some(w) => w,
                    None => {
                        let title = state(|s| s.application_name.clone())
                            .unwrap_or_else(|| "Rustolonia".into());
                        let w = with_host_ui(|ui| {
                            let w = ui.create("Window");
                            ui.set(w, props::prop("Title"), Value::from(title));
                            ui.node_mut(w).external_refs += 1;
                            w
                        });
                        state(|s| s.main_view_window = Some(w));
                        w
                    }
                };
                with_host_ui(|ui| {
                    ui.set(
                        window,
                        props::prop("Content"),
                        view.map_or(Value::Null, Value::Node),
                    )
                });
                if existing.is_none() {
                    platform::show_window(window);
                }
                S_OK
            }
            "create_tray_icon" => {
                crate::composite::create_tray(args[0].ptr(), args[1].ptr() as *mut *mut c_void)
            }
            "create_rust_vm_tray" => {
                // As the .NET host without a generated view registry: trays
                // declared in a view-model schema need one.
                crate::set_last_error(&format!(
                    "No tray is registered for tray id {}.",
                    args[0].i32()
                ));
                E_FAIL
            }
            _ => E_NOTIMPL,
        }
    }
}

// ----- native menus ---------------------------------------------------------------------------

fn native_menu(menu: &Rc<NativeMenu>, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match member {
            "clear_menu" => menu.items.borrow_mut().clear(),
            "add_menu_item" => menu.items.borrow_mut().push(MenuEntry {
                parent: args[0].i32(),
                id: args[1].i32(),
                kind: args[2].i32(),
                header: read_str(args[3].str_ptr()),
                gesture: read_str(args[4].str_ptr()),
                flags: args[5].i32(),
            }),
            "update_menu_item" => {
                let id = args[0].i32();
                let header = read_str(args[1].str_ptr());
                let flags = args[2].i32();
                if let Some(e) = menu.items.borrow_mut().iter_mut().find(|e| e.id == id) {
                    if header.is_some() {
                        e.header = header;
                    }
                    e.flags = flags;
                }
            }
            _ => return E_NOTIMPL,
        }
    }
    rebuild_menu(menu);
    S_OK
}

/// Rebuilds the menu bars showing `menu`.
fn rebuild_menu(menu: &Rc<NativeMenu>) {
    let items = menu.items.borrow().clone();
    for bar in menu.bars.borrow().iter().copied() {
        let weak = Rc::downgrade(menu);
        with_host_ui(|ui| {
            if !ui.exists(bar) {
                return;
            }
            let mut nodes: HashMap<i32, NodeId> = HashMap::new();
            let mut top: Vec<Value> = Vec::new();
            let mut children: HashMap<i32, Vec<Value>> = HashMap::new();
            for e in &items {
                if e.flags & NATIVE_MENU_FLAG_HIDDEN != 0 {
                    continue;
                }
                let node = if e.kind == NATIVE_MENU_KIND_SEPARATOR {
                    ui.create("Separator")
                } else {
                    let item = ui.create("MenuItem");
                    ui.set(
                        item,
                        props::prop("Header"),
                        Value::from(e.header.clone().unwrap_or_default()),
                    );
                    if let Some(g) = &e.gesture {
                        ui.set(item, props::prop("InputGesture"), Value::from(g.clone()));
                    }
                    if e.flags & NATIVE_MENU_FLAG_DISABLED != 0 {
                        ui.set(item, props::prop("IsEnabled"), Value::Bool(false));
                    }
                    if e.kind == NATIVE_MENU_KIND_CHECK_BOX || e.kind == NATIVE_MENU_KIND_RADIO {
                        ui.set(
                            item,
                            props::prop("ToggleType"),
                            Value::Int(if e.kind == NATIVE_MENU_KIND_RADIO {
                                2
                            } else {
                                1
                            }),
                        );
                        ui.set(
                            item,
                            props::prop("IsChecked"),
                            Value::Bool(e.flags & NATIVE_MENU_FLAG_CHECKED != 0),
                        );
                    }
                    if e.kind != NATIVE_MENU_KIND_SUBMENU {
                        let id = e.id;
                        let weak = weak.clone();
                        ui.add_handler(
                            item,
                            "Click",
                            Rc::new(move |_| {
                                if let Some(menu) = weak.upgrade() {
                                    menu.handler.call("on_menu_item", &[Arg::I32(id)]);
                                }
                            }),
                        );
                    }
                    item
                };
                nodes.insert(e.id, node);
                if e.parent == 0 {
                    top.push(Value::Node(node));
                } else {
                    children
                        .entry(e.parent)
                        .or_default()
                        .push(Value::Node(node));
                }
            }
            for (parent, kids) in children {
                if let Some(p) = nodes.get(&parent) {
                    ui.set(
                        *p,
                        props::prop("Items"),
                        Value::List(rustolonia_core::data::VecList::from_vec(kids)),
                    );
                }
            }
            ui.set(
                bar,
                rustolonia_core::controls::menu::native_menu_prop(),
                Value::List(rustolonia_core::data::VecList::from_vec(top)),
            );
        });
    }
}

fn scalar(v: &Value) -> (i32, i64, f64, i32, Option<Vec<u16>>) {
    match v {
        Value::Null => (0, 0, 0.0, 0, None),
        Value::Str(s) => (1, 0, 0.0, 0, Some(crate::com::utf16z(s))),
        Value::Int(i) => (2, *i, 0.0, 0, None),
        Value::Bool(b) => (3, 0, 0.0, *b as i32, None),
        Value::Double(d) => (4, 0, *d, 0, None),
        other => (
            1,
            0,
            0.0,
            0,
            Some(crate::com::utf16z(&other.display_string())),
        ),
    }
}

/// Converts `value` with converter `id` of the app's converter provider.
pub fn convert_with_provider(id: i32, value: &Value, parameter: &Value) -> Option<Value> {
    let provider = CONVERTERS.with(|c| c.borrow().clone())?;
    let (vk, vi, vd, vb, vs) = scalar(value);
    let (pk, pi, pd, pb, ps) = scalar(parameter);
    let culture = crate::com::utf16z("");
    let (mut rk, mut ri, mut rd, mut rb) = (0i32, 0i64, 0f64, 0i32);
    let (mut rs, mut err): (*mut u16, *mut u16) = (ptr::null_mut(), ptr::null_mut());
    let sp = |s: &Option<Vec<u16>>| Arg::Str(s.as_ref().map_or(ptr::null(), |s| s.as_ptr()));
    let hr = provider.call(
        "convert",
        &[
            Arg::I32(id),
            Arg::I32(0),
            Arg::I32(vk),
            Arg::I64(vi),
            Arg::F64(vd),
            Arg::I32(vb),
            sp(&vs),
            Arg::I32(pk),
            Arg::I64(pi),
            Arg::F64(pd),
            Arg::I32(pb),
            sp(&ps),
            Arg::I32(7),
            Arg::Str(culture.as_ptr()),
            Arg::OutI32(&mut rk),
            Arg::OutI64(&mut ri),
            Arg::OutF64(&mut rd),
            Arg::OutI32(&mut rb),
            Arg::OutStr(&mut rs),
            Arg::OutStr(&mut err),
        ],
    );
    let text = unsafe {
        let t = read_str(rs);
        if !rs.is_null() {
            crate::com::host_free(rs as _);
        }
        if !err.is_null() {
            crate::com::host_free(err as _);
        }
        t
    };
    if hr < 0 {
        return None;
    }
    Some(match rk {
        1 => Value::from(text.unwrap_or_default()),
        2 => Value::Int(ri),
        3 => Value::Bool(rb != 0),
        4 => Value::Double(rd),
        _ => Value::Null,
    })
}

/// Diagnostics: `RUSTOLONIA_SNAPSHOT=out.png` renders every open window to a
/// PNG (`out.png`, `out-1.png`, ...) after `RUSTOLONIA_SNAPSHOT_DELAY_MS`
/// (default 3000) and exits, unless `RUSTOLONIA_SNAPSHOT_KEEP` is set.
fn schedule_snapshot(path: std::path::PathBuf) {
    let delay = std::env::var("RUSTOLONIA_SNAPSHOT_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    platform::set_timer(
        Duration::from_millis(delay),
        Box::new(move || {
            snapshot_windows(&path);
            if std::env::var_os("RUSTOLONIA_SNAPSHOT_KEEP").is_none() {
                platform::shutdown(0);
            }
        }),
    );
}

/// Renders every open window to `path` (`path`, `path-1.png`, ...); with
/// `RUSTOLONIA_SNAPSHOT_TREE` also writes the control tree beside it.
pub fn snapshot_windows(path: &std::path::Path) {
    let windows = with_host_ui(|ui| ui.windows.clone());
    for (i, w) in windows.into_iter().enumerate() {
        let file = if i == 0 {
            path.to_path_buf()
        } else {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            path.with_file_name(format!("{stem}-{i}.png"))
        };
        with_host_ui(|ui| {
            if !ui.exists(w) {
                return;
            }
            rustolonia_core::layout::update_layout(ui, w, ui.node(w).bounds.size());
            let b = ui.node(w).bounds;
            let (width, height) = (b.width.max(1.0) as u32, b.height.max(1.0) as u32);
            if let Some(mut pixmap) = tiny_skia::Pixmap::new(width, height) {
                rustolonia_core::render::render_window(ui, w, &mut pixmap, 1.0, false);
                if std::env::var_os("RUSTOLONIA_SNAPSHOT_TREE").is_some() {
                    let mut text = String::new();
                    dump_tree(ui, w, 0, &mut text);
                    let _ = std::fs::write(file.with_extension("txt"), text);
                }
                match pixmap.save_png(&file) {
                    Ok(()) => eprintln!("rustolonia-host: snapshot {}", file.display()),
                    Err(e) => eprintln!("rustolonia-host: snapshot failed: {e}"),
                }
            }
        });
    }
}

fn dump_tree(ui: &rustolonia_core::Ui, n: NodeId, depth: usize, out: &mut String) {
    use std::fmt::Write;
    let node = ui.node(n);
    let b = node.bounds;
    let name = ui.get(n, props::prop("Name"));
    let _ = writeln!(
        out,
        "{:indent$}{}{} [{:.0},{:.0} {:.0}x{:.0}]{}",
        "",
        node.ty.name,
        if name.is_null() {
            String::new()
        } else {
            format!(" #{}", name.display_string())
        },
        b.x,
        b.y,
        b.width,
        b.height,
        if ui.get(n, props::prop("IsVisible")).is_truthy() {
            ""
        } else {
            " hidden"
        },
        indent = depth * 2
    );
    if matches!(node.ty.name, "CheckBox" | "ToggleButton" | "RadioButton") {
        let dc = ui.get(n, props::prop("DataContext"));
        let _ = writeln!(
            out,
            "{:indent$}  IsChecked={:?} DataContext.IsSelected={:?}",
            "",
            ui.get(n, props::prop("IsChecked")),
            dc.as_object().and_then(|o| o.get("IsSelected")),
            indent = depth * 2
        );
    }
    for c in ui.children(n).to_vec() {
        dump_tree(ui, c, depth + 1, out);
    }
}

/// `IAvnApplication::SetRenderers`: the core's renderer list, before
/// anything draws. `E_INVALIDARG` for an unknown name or a list with no
/// available renderer; `E_FAIL` once the list is fixed.
fn set_renderers(list: *const u16) -> i32 {
    use rustolonia_core::renderer;
    if list.is_null() {
        return E_POINTER;
    }
    // SAFETY: a NUL-terminated UTF-16 string from the caller.
    let list = unsafe { read_str(list) }.unwrap_or_default();
    if renderer::is_fixed() {
        crate::set_last_error("the renderers must be set before anything draws");
        return E_FAIL;
    }
    match renderer::parse_list(&list).and_then(|l| renderer::set_renderers(&l)) {
        Ok(()) => S_OK,
        Err(e) => {
            crate::set_last_error(&e);
            E_INVALIDARG
        }
    }
}
