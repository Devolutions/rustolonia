//! Windowing platform: the winit event loop, softbuffer presentation, the UI
//! frame pump (effects, bindings, reconcile, layout, render), timers, the
//! cross-thread dispatcher and the clipboard.

use crate::geom::{Point, Rect, Size};
use crate::props::p;
use crate::tree::{self, modifiers, EventArgs, KeyArgs, NodeId, RoutedEvent};
use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use web_time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, Window, WindowId, WindowLevel};

type SendTask = Box<dyn FnOnce() + Send>;

static POSTED: Mutex<Vec<SendTask>> = Mutex::new(Vec::new());
static PROXY: OnceLock<Mutex<EventLoopProxy<()>>> = OnceLock::new();
static UI_THREAD: OnceLock<std::thread::ThreadId> = OnceLock::new();

/// Shutdown modes (Avalonia `ShutdownMode`).
pub const SHUTDOWN_ON_LAST_WINDOW_CLOSE: i32 = 0;
pub const SHUTDOWN_ON_MAIN_WINDOW_CLOSE: i32 = 1;
pub const SHUTDOWN_ON_EXPLICIT_SHUTDOWN: i32 = 2;

struct NativeWindow {
    node: NodeId,
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pixmap: Option<tiny_skia::Pixmap>,
    pointer: Point,
    pointer_inside: bool,
    last_click: Option<(Instant, Point, i32, u32)>,
    title: String,
    can_resize: bool,
    topmost: bool,
    /// Left out of the taskbar (`ShowInTaskbar` false).
    skip_taskbar: bool,
    state: i64,
    min_size: (f64, f64),
    icon: usize,
    size_to_content: i64,
    last_desired: Size,
    /// For a popup's window: the window that owns the popup, and the
    /// popup's origin in that window's coordinates.
    popup_owner: Option<NodeId>,
    popup_offset: Point,
    /// Hidden by [`hide_window`]: the window stays open and can be shown
    /// again.
    hidden: bool,
    /// The AccessKit adapter (main windows).
    a11y: Option<accesskit_winit::Adapter>,
    /// GPU presentation, when available.
    #[cfg(feature = "wgpu-present")]
    gpu: Option<crate::gpu::GpuSurface>,
    /// Skia drawing on the GPU, when available.
    #[cfg(rustolonia_skia_gpu)]
    skia_gl: Option<crate::skia::gl::GlSurface>,
}

struct Timer {
    due: Instant,
    task: Box<dyn FnOnce()>,
}

struct Platform {
    windows: HashMap<WindowId, NativeWindow>,
    by_node: HashMap<NodeId, WindowId>,
    /// Popup roots shown in windows of their own.
    popups: HashMap<NodeId, WindowId>,
    pending_show: Vec<NodeId>,
    /// Windows opened this turn: `Loaded` follows on the next, as
    /// Avalonia posts it.
    pending_loaded: Vec<NodeId>,
    /// Windows that raised `Loaded` and have not closed.
    loaded: HashSet<NodeId>,
    pending_close: Vec<(NodeId, bool)>,
    pending_activate: Vec<NodeId>,
    /// `Window.Position` set by the application, in desktop pixels.
    positions: HashMap<NodeId, PhysicalPosition<i32>>,
    context: Option<softbuffer::Context<Rc<Window>>>,
    timers: BTreeMap<(Instant, u64), ()>,
    timer_tasks: HashMap<u64, Timer>,
    next_timer: u64,
    update_requested: bool,
    animation_requested: bool,
    exit: Option<i32>,
    shutdown_mode: i32,
    main_window: Option<NodeId>,
    started: Option<Box<dyn FnOnce()>>,
    modifiers: u32,
    repeat_timer: Option<u64>,
    caret_timer: Option<u64>,
    on_exit: Vec<Box<dyn FnOnce()>>,
    exit_requested_handler: Option<Rc<dyn Fn() -> bool>>,
}

thread_local! {
    static PLATFORM: RefCell<Platform> = RefCell::new(Platform {
        windows: HashMap::new(),
        by_node: HashMap::new(),
        popups: HashMap::new(),
        pending_show: Vec::new(),
        pending_loaded: Vec::new(),
        loaded: HashSet::new(),
        pending_close: Vec::new(),
        pending_activate: Vec::new(),
        positions: HashMap::new(),
        context: None,
        timers: BTreeMap::new(),
        timer_tasks: HashMap::new(),
        next_timer: 1,
        update_requested: true,
        animation_requested: false,
        exit: None,
        shutdown_mode: SHUTDOWN_ON_LAST_WINDOW_CLOSE,
        main_window: None,
        started: None,
        modifiers: 0,
        repeat_timer: None,
        caret_timer: None,
        on_exit: Vec::new(),
        exit_requested_handler: None,
    });
    static START: Instant = Instant::now();
    static CARET_ON: Cell<bool> = const { Cell::new(true) };
    static SYSTEM_THEME: RefCell<&'static str> = const { RefCell::new("Light") };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

fn with_platform<R>(f: impl FnOnce(&mut Platform) -> R) -> R {
    PLATFORM.with(|p| f(&mut p.borrow_mut()))
}

// ----- public services ---------------------------------------------------------------

/// "Light" or "Dark", as reported by the OS.
pub fn system_theme_variant() -> &'static str {
    SYSTEM_THEME.with(|t| *t.borrow())
}

/// Asks the frame pump to run (bindings, reconcile, layout, render).
pub fn request_update() {
    let _ = PLATFORM.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            p.update_requested = true;
        }
    });
    wake();
}

/// Seconds since the platform started, for animations.
pub fn animation_time() -> f64 {
    START.with(|s| s.elapsed().as_secs_f64())
}

/// Requests another frame soon (~60 Hz) for running animations.
pub fn request_animation_frame() {
    let _ = PLATFORM.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            p.animation_requested = true;
        }
    });
}

pub fn caret_visible() -> bool {
    CARET_ON.with(|c| c.get())
}

thread_local! {
    /// Half the blink period of the focused text box's caret
    /// (`CaretBlinkInterval`); zero keeps the caret shown.
    static CARET_INTERVAL: Cell<Duration> = const { Cell::new(Duration::from_millis(500)) };
}

/// Sets the caret blink interval (from the focused text box).
pub fn set_caret_blink_interval(interval: Duration) {
    CARET_INTERVAL.with(|c| c.set(interval));
}

/// Restarts the caret blink with the caret shown.
pub fn reset_caret_blink() {
    CARET_ON.with(|c| c.set(true));
    let old = with_platform(|p| p.caret_timer.take());
    if let Some(t) = old {
        cancel_timer(t);
    }
    schedule_caret();
}

/// Stops the caret blink, with the caret shown for the next text box that takes focus.
pub fn stop_caret_blink() {
    CARET_ON.with(|c| c.set(true));
    let old = with_platform(|p| p.caret_timer.take());
    if let Some(t) = old {
        cancel_timer(t);
    }
}

fn schedule_caret() {
    let interval = CARET_INTERVAL.with(|c| c.get());
    if interval.is_zero() {
        return;
    }
    let id = set_timer(
        interval,
        Box::new(|| {
            let focused_text = tree::with_ui(|ui| {
                ui.focus
                    .filter(|f| ui.exists(*f) && ui.kind(*f) == crate::types::Kind::TextBox)
                    .is_some()
            });
            with_platform(|p| p.caret_timer = None);
            if focused_text {
                CARET_ON.with(|c| c.set(!c.get()));
                tree::with_ui(|ui| ui.render_dirty = true);
                request_update();
                schedule_caret();
            }
        }),
    );
    with_platform(|p| p.caret_timer = Some(id));
}

/// Runs `task` on the UI thread after `delay`. Returns a cancellation id.
pub fn set_timer(delay: Duration, task: Box<dyn FnOnce()>) -> u64 {
    let due = Instant::now() + delay;
    with_platform(|p| {
        let id = p.next_timer;
        p.next_timer += 1;
        p.timers.insert((due, id), ());
        p.timer_tasks.insert(id, Timer { due, task });
        id
    })
}

pub fn cancel_timer(id: u64) {
    with_platform(|p| {
        if let Some(t) = p.timer_tasks.remove(&id) {
            p.timers.remove(&(t.due, id));
        }
    });
}

/// Auto-repeat for a pressed `RepeatButton`.
/// Repeats a `RepeatButton`'s click: after `delay` ms, then every
/// `interval` ms while it stays pressed.
pub fn start_repeat(node: NodeId, delay: u64, interval: u64) {
    stop_repeat();
    fn tick(node: NodeId, delay: u64, interval: u64) {
        let id = set_timer(
            Duration::from_millis(delay),
            Box::new(move || {
                let pressed = tree::with_ui(|ui| {
                    if ui.exists(node) && ui.captured == Some(node) {
                        crate::input::click(ui, node);
                        true
                    } else {
                        false
                    }
                });
                with_platform(|p| p.repeat_timer = None);
                if pressed {
                    request_update();
                    tick(node, interval, interval);
                }
            }),
        );
        with_platform(|p| p.repeat_timer = Some(id));
    }
    tick(node, delay, interval);
}

pub fn stop_repeat() {
    if let Some(t) = with_platform(|p| p.repeat_timer.take()) {
        cancel_timer(t);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
mod clipboard {
    pub fn set_text(text: &str) {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.to_string());
        }
    }

    pub fn get_text() -> Option<String> {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }

    pub fn clear() {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.clear();
        }
    }
}

/// Where there is no system clipboard access, copy and paste work within
/// the application.
#[cfg(any(target_os = "android", target_os = "ios", target_family = "wasm"))]
mod clipboard {
    use std::cell::RefCell;

    thread_local! {
        static TEXT: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub fn set_text(text: &str) {
        TEXT.with(|t| *t.borrow_mut() = Some(text.to_string()));
    }

    pub fn get_text() -> Option<String> {
        TEXT.with(|t| t.borrow().clone())
    }

    pub fn clear() {
        TEXT.with(|t| *t.borrow_mut() = None);
    }
}

pub fn clipboard_set_text(text: &str) {
    clipboard::set_text(text);
}

pub fn clipboard_get_text() -> Option<String> {
    clipboard::get_text()
}

pub fn clipboard_clear() {
    clipboard::clear();
}

/// Posts work to the UI thread from any thread.
pub fn post(task: SendTask) {
    POSTED.lock().unwrap_or_else(|e| e.into_inner()).push(task);
    wake();
}

/// Set while a wake-up event is queued, so that at most one is.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

/// Makes the event loop run [`pump`] soon.
///
/// On the UI thread, inside an event loop callback, nothing needs posting:
/// `about_to_wait` pumps once the queued messages are handled, and polls
/// again while work is left. Posting there instead would chain wake-ups
/// (each pump requests another) and the loop would never be idle, starving
/// posted window messages such as `WM_CLOSE`. From elsewhere one wake-up
/// event at a time is queued.
fn wake() {
    crate::offscreen::wake_embedder();
    if check_access() && ACTIVE_LOOP.with(|a| !a.get().is_null()) {
        return;
    }
    if WAKE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some(proxy) = PROXY.get() {
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(());
        }
    }
}

/// True on the UI thread.
pub fn check_access() -> bool {
    match UI_THREAD.get() {
        Some(t) => *t == std::thread::current().id(),
        None => true,
    }
}

/// Runs blocking `work` on a worker thread and `done` with its result on the UI thread.
pub fn run_in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    struct NotSend<F>(F);
    // SAFETY: the wrapped closure is only ever invoked on the UI thread, which
    // created it; the worker thread merely moves it back through `post`.
    unsafe impl<F> Send for NotSend<F> {}
    let done = NotSend(done);
    std::thread::spawn(move || {
        let result = work();
        let done = done;
        post(Box::new(move || {
            let done = done;
            (done.0)(result);
        }));
    });
}

pub fn set_shutdown_mode(mode: i32) {
    with_platform(|p| p.shutdown_mode = mode);
}

pub fn set_main_window(node: NodeId) {
    with_platform(|p| p.main_window = Some(node));
}

/// A handler asked when the last window closes or shutdown is requested;
/// returning false cancels the exit.
pub fn set_exit_requested_handler(handler: Option<Rc<dyn Fn() -> bool>>) {
    with_platform(|p| p.exit_requested_handler = handler);
}

pub fn on_exit(f: Box<dyn FnOnce()>) {
    with_platform(|p| p.on_exit.push(f));
}

/// Ends the event loop with `code`.
pub fn shutdown(code: i32) {
    with_platform(|p| p.exit = Some(code));
    wake();
}

pub fn is_running() -> bool {
    RUNNING.with(|r| r.get())
}

/// Shows `window` (a `Window` node); the native window is created on the next pump.
pub fn show_window(window: NodeId) {
    tree::with_ui(|ui| {
        if !ui.windows.contains(&window) {
            ui.windows.push(window);
        }
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        ui.any_style_dirty = true;
        ui.mark_subtree_style_dirty(window);
        ui.bindings_dirty = true;
    });
    with_platform(|p| {
        if p.main_window.is_none() {
            p.main_window = Some(window);
        }
        if !p.by_node.contains_key(&window) && !p.pending_show.contains(&window) {
            p.pending_show.push(window);
        }
    });
    // Shown again after hide_window.
    let unhidden = with_platform(|p| {
        let w = p.windows.get_mut(p.by_node.get(&window)?)?;
        if !std::mem::replace(&mut w.hidden, false) {
            return None;
        }
        w.window.set_visible(true);
        w.window.request_redraw();
        Some(raw_handle(&w.window))
    });
    if let Some(handle) = unhidden {
        crate::window_style::apply(window, handle);
    }
    // Create it now when the event loop is at hand.
    with_active_loop(realize_windows);
    request_update();
}

/// Requests `window` to close (raises `Closing`, which may cancel).
pub fn close_window(window: NodeId, programmatic: bool) {
    with_platform(|p| p.pending_close.push((window, programmatic)));
    request_update();
}

pub fn activate_window(window: NodeId) {
    with_platform(|p| p.pending_activate.push(window));
    request_update();
}

/// Hides a window without closing it (Avalonia's `Window.Hide`): no
/// Closing or Closed event, and [`show_window`] shows it again.
pub fn hide_window(window: NodeId) {
    with_platform(|p| {
        p.pending_show.retain(|n| *n != window);
        if let Some(w) = p.by_node.get(&window).and_then(|id| p.windows.get_mut(id)) {
            w.hidden = true;
            w.window.set_visible(false);
        }
    });
    request_update();
}

/// Moves the window's top-left corner to `(x, y)` in desktop pixels
/// (Avalonia's `Window.Position`). A window without a native window yet is
/// created there.
pub fn set_window_position(window: NodeId, x: i32, y: i32) {
    let position = PhysicalPosition::new(x, y);
    let native = with_platform(|p| {
        p.positions.insert(window, position);
        let id = p.by_node.get(&window)?;
        p.windows.get(id).map(|w| w.window.clone())
    });
    // Outside the borrow: the move reports back to the event loop.
    if let Some(native) = native {
        native.set_outer_position(position);
    }
}

/// The window's top-left corner in desktop pixels.
pub fn window_position(window: NodeId) -> (i32, i32) {
    let live = with_native(window, |w| w.window.outer_position().ok()).flatten();
    // Before it is shown, the position Windows will give it, kept so the
    // window opens there (Avalonia creates the native window up front).
    let position = live
        .or_else(|| with_platform(|p| p.positions.get(&window).copied()))
        .or_else(|| {
            let default = system_default_position()?;
            with_platform(|p| p.positions.insert(window, default));
            Some(default)
        })
        .unwrap_or_default();
    (position.x, position.y)
}

pub fn is_window_shown(window: NodeId) -> bool {
    with_platform(|p| {
        p.pending_show.contains(&window)
            || p.by_node
                .get(&window)
                .and_then(|id| p.windows.get(id))
                .is_some_and(|w| !w.hidden)
    })
}

/// Whether `window` has raised `Loaded` (the turn after it opened) and
/// not closed since.
pub fn is_window_loaded(window: NodeId) -> bool {
    with_platform(|p| p.loaded.contains(&window)) || crate::offscreen::is_loaded(window)
}

/// Where Windows puts a new top-level window that asks for the default
/// position (`CW_USEDEFAULT`), in desktop pixels.
fn system_default_position() -> Option<PhysicalPosition<i32>> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetWindowRect, CW_USEDEFAULT, WS_OVERLAPPEDWINDOW,
        };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a hidden window of a system class, destroyed before
        // returning; the class name outlives the call.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let ok = GetWindowRect(hwnd, &mut rect) != 0;
            DestroyWindow(hwnd);
            return ok.then(|| PhysicalPosition::new(rect.left, rect.top));
        }
    }
    #[cfg(not(windows))]
    None
}

/// The client and frame sizes the system gives a new window that asks for
/// the default size (`CW_USEDEFAULT`), in device-independent pixels of
/// the primary screen: what Avalonia reports for a window not yet shown,
/// whose native window it creates at construction. `None` elsewhere.
pub fn default_window_sizes() -> Option<(Size, Size)> {
    thread_local! {
        static SIZES: std::cell::OnceCell<Option<(Size, Size)>> = const { std::cell::OnceCell::new() };
    }
    SIZES.with(|s| *s.get_or_init(probe_default_window_sizes))
}

fn probe_default_window_sizes() -> Option<(Size, Size)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetClientRect, GetWindowRect, CW_USEDEFAULT,
            WS_OVERLAPPEDWINDOW,
        };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let empty = || RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: a hidden window of a system class, destroyed before
        // returning; the class name outlives the call.
        let (client, frame) = unsafe {
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let (mut client, mut frame) = (empty(), empty());
            let ok = GetClientRect(hwnd, &mut client) != 0 && GetWindowRect(hwnd, &mut frame) != 0;
            DestroyWindow(hwnd);
            if !ok {
                return None;
            }
            (client, frame)
        };
        let scale = primary_scale();
        let size = |r: RECT| {
            Size::new(
                (r.right - r.left) as f64 / scale,
                (r.bottom - r.top) as f64 / scale,
            )
        };
        Some((size(client), size(frame)))
    }
    #[cfg(not(windows))]
    None
}

fn with_native<R>(window: NodeId, f: impl FnOnce(&NativeWindow) -> R) -> Option<R> {
    with_platform(|p| {
        let id = p.by_node.get(&window)?;
        p.windows.get(id).map(f)
    })
}

/// The OS handle of a window (HWND, NSView, X11 window id).
pub fn native_window_handle(window: NodeId) -> i64 {
    with_native(window, |w| raw_handle(&w.window)).unwrap_or(0)
}

fn raw_handle(window: &Window) -> i64 {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as i64,
        Ok(RawWindowHandle::AppKit(h)) => h.ns_view.as_ptr() as i64,
        Ok(RawWindowHandle::Xlib(h)) => h.window as i64,
        Ok(RawWindowHandle::Xcb(h)) => h.window.get() as i64,
        Ok(RawWindowHandle::Wayland(h)) => h.surface.as_ptr() as i64,
        _ => 0,
    }
}

/// Makes the window's background show what is behind it (Windows: a
/// layered window), or opaque again.
pub fn set_window_transparent(window: NodeId, transparent: bool) {
    crate::window_style::set_transparent(window, transparent);
    with_native(window, |w| {
        crate::window_style::apply(window, raw_handle(&w.window));
        w.window.request_redraw();
    });
}

/// Leaves the window out of screen captures (Windows), or puts it back.
pub fn set_window_excluded_from_capture(window: NodeId, excluded: bool) {
    crate::window_style::set_excluded_from_capture(window, excluded);
    with_native(window, |w| {
        crate::window_style::apply(window, raw_handle(&w.window))
    });
}

pub fn set_window_topmost(window: NodeId, topmost: bool) {
    tree::with_ui(|ui| ui.set(window, p::TOPMOST, Value::Bool(topmost)));
    request_update();
}

pub fn set_cursor_visible_for(window: NodeId, visible: bool) {
    with_native(window, |w| w.window.set_cursor_visible(visible));
}

/// `window`'s size with its frame, in device-independent pixels: `None`
/// until it is shown, as Avalonia's `FrameSize`.
pub fn window_frame_size(window: NodeId) -> Option<Size> {
    with_native(window, |w| {
        let outer: LogicalSize<f64> = w.window.outer_size().to_logical(w.window.scale_factor());
        Size::new(outer.width, outer.height)
    })
    .or_else(|| crate::offscreen::view_size(window))
}

pub fn window_scale(window: NodeId) -> f64 {
    with_native(window, |w| w.window.scale_factor())
        .or_else(|| crate::offscreen::view_scale(window))
        .unwrap_or(1.0)
}

/// The scale `window` renders at: its own once shown, else the primary
/// screen's (Avalonia's default for a window not yet shown). Safe to call
/// while the platform is busy.
pub fn scale_or_primary(window: NodeId) -> f64 {
    let own = PLATFORM.with(|p| {
        let p = p.try_borrow().ok()?;
        let id = p.by_node.get(&window)?;
        p.windows.get(id).map(|w| w.window.scale_factor())
    });
    own.or_else(|| crate::offscreen::view_scale(window))
        .unwrap_or_else(primary_scale)
}

/// The primary screen's scale factor.
pub fn primary_scale() -> f64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
        // SAFETY: the screen DC is released before returning.
        let dpi = unsafe {
            let dc = GetDC(std::ptr::null_mut());
            if dc.is_null() {
                return 1.0;
            }
            let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
            ReleaseDC(std::ptr::null_mut(), dc);
            dpi
        };
        if dpi > 0 {
            return f64::from(dpi) / 96.0;
        }
    }
    1.0
}

/// [`window_scale`] that is safe to call while the platform is busy
/// (1 then, or when the window has no native window yet).
pub fn window_scale_or_one(window: NodeId) -> f64 {
    PLATFORM
        .with(|p| {
            let p = p.try_borrow().ok()?;
            p.by_node
                .get(&window)
                .and_then(|id| p.windows.get(id))
                .map(|w| w.window.scale_factor())
        })
        .or_else(|| crate::offscreen::view_scale(window))
        .unwrap_or(1.0)
}

/// Avalonia's `Window.BeginMoveDrag`: the window follows the pointer
/// until the button is released.
pub fn begin_move_drag(window: NodeId) {
    PLATFORM.with(|p| {
        if let Ok(p) = p.try_borrow() {
            if let Some(w) = p.by_node.get(&window).and_then(|id| p.windows.get(id)) {
                let _ = w.window.drag_window();
            }
        }
    });
}

// ----- event loop --------------------------------------------------------------------

/// Runs the event loop; `started` runs once the platform is ready.
/// Returns the exit code.
#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<winit::platform::android::activity::AndroidApp> =
    std::sync::OnceLock::new();

/// Android: the activity `android_main` received; call before [`run`].
#[cfg(target_os = "android")]
pub fn set_android_app(app: winit::platform::android::activity::AndroidApp) {
    let _ = ANDROID_APP.set(app);
}

pub fn run(started: Box<dyn FnOnce()>) -> i32 {
    let _ = UI_THREAD.set(std::thread::current().id());
    // A list of renderers none of which this build can use is an error,
    // not a quiet fall back to tiny-skia.
    if let Err(e) = crate::renderer::renderers() {
        eprintln!("rustolonia-core: {e}");
        return 1;
    }
    #[allow(unused_mut)]
    let mut builder = EventLoop::<()>::with_user_event();
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        match ANDROID_APP.get() {
            Some(app) => {
                builder.with_android_app(app.clone());
            }
            None => {
                eprintln!(
                    "rustolonia-core: call platform::set_android_app from android_main first"
                );
                return 1;
            }
        }
    }
    let event_loop = match builder.build() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("rustolonia-core: cannot create the event loop: {e}");
            return 1;
        }
    };
    let proxy = event_loop.create_proxy();
    if PROXY.set(Mutex::new(proxy.clone())).is_err() {
        if let Some(m) = PROXY.get() {
            *m.lock().unwrap_or_else(|e| e.into_inner()) = proxy;
        }
    }
    with_platform(|p| {
        p.started = Some(started);
        p.exit = None;
    });
    RUNNING.with(|r| r.set(true));
    let mut app = App;
    let _ = event_loop.run_app(&mut app);
    RUNNING.with(|r| r.set(false));
    let hooks = with_platform(|p| std::mem::take(&mut p.on_exit));
    for h in hooks {
        h();
    }
    with_platform(|p| {
        p.windows.clear();
        p.by_node.clear();
        p.context = None;
        p.exit.unwrap_or(0)
    })
}

struct App;

thread_local! {
    /// The event loop of the winit callback running now, if any: lets
    /// [`show_window`] create the native window at once, as Avalonia's
    /// `Window.Show` does, so its handle is available to the caller.
    static ACTIVE_LOOP: Cell<*const ActiveEventLoop> = const { Cell::new(std::ptr::null()) };
}

/// Makes `el` the active event loop until the guard drops.
struct ActiveLoop(*const ActiveEventLoop);

impl ActiveLoop {
    fn enter(el: &ActiveEventLoop) -> ActiveLoop {
        ActiveLoop(ACTIVE_LOOP.with(|a| a.replace(el)))
    }
}

impl Drop for ActiveLoop {
    fn drop(&mut self) {
        ACTIVE_LOOP.with(|a| a.set(self.0));
    }
}

fn with_active_loop<R>(f: impl FnOnce(&ActiveEventLoop) -> R) -> Option<R> {
    let el = ACTIVE_LOOP.with(|a| a.get());
    // SAFETY: set only while a winit callback borrowing the loop runs, and
    // restored when it returns.
    (!el.is_null()).then(|| f(unsafe { &*el }))
}

impl ApplicationHandler<()> for App {
    fn new_events(&mut self, _el: &ActiveEventLoop, _cause: StartCause) {}

    fn resumed(&mut self, el: &ActiveEventLoop) {
        let _active = ActiveLoop::enter(el);
        if let Some(theme) = el.system_theme() {
            set_system_theme(theme);
        }
        let started = with_platform(|p| p.started.take());
        if let Some(s) = started {
            s();
            tree::flush_effects();
        }
        pump(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, _event: ()) {
        let _active = ActiveLoop::enter(el);
        WAKE_PENDING.store(false, Ordering::Release);
        run_posted();
        pump(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let _active = ActiveLoop::enter(el);
        // A popup's window routes input to its owner window, in the owner's
        // coordinates.
        let Some((node, popup_offset)) = with_platform(|p| {
            p.windows.get(&id).map(|w| {
                (
                    w.popup_owner.unwrap_or(w.node),
                    w.popup_owner.map(|_| w.popup_offset),
                )
            })
        }) else {
            return;
        };
        with_platform(|p| {
            if let Some(NativeWindow {
                a11y: Some(a),
                window,
                ..
            }) = p.windows.get_mut(&id)
            {
                a.process_event(window, &event);
            }
        });
        if popup_offset.is_some()
            && matches!(
                event,
                WindowEvent::CloseRequested
                    | WindowEvent::Resized(_)
                    | WindowEvent::Focused(_)
                    | WindowEvent::Moved(_)
                    | WindowEvent::DroppedFile(_)
            )
        {
            return;
        }
        match event {
            WindowEvent::RedrawRequested => {
                pump(el);
                render(id);
                return;
            }
            WindowEvent::CloseRequested => {
                close_window(node, false);
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    let scale =
                        with_platform(|p| p.windows.get(&id).map(|w| w.window.scale_factor()))
                            .unwrap_or(1.0);
                    let logical: LogicalSize<f64> = size.to_logical(scale);
                    tree::with_ui(|ui| {
                        if ui.exists(node) {
                            ui.set(
                                node,
                                p::CLIENT_SIZE,
                                Value::Size(Size::new(logical.width, logical.height)),
                            );
                            follow_client_size(ui, node, Size::new(logical.width, logical.height));
                            ui.raise(
                                node,
                                "Resized",
                                EventArgs::Resized {
                                    client_size: Size::new(logical.width, logical.height),
                                    reason: 0,
                                },
                            );
                            ui.invalidate_measure(node);
                            ui.layout_dirty = true;
                            ui.render_dirty = true;
                        }
                    });
                    request_redraw_all();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                tree::with_ui(|ui| {
                    ui.invalidate_all_layout();
                    if ui.exists(node) {
                        ui.raise(node, "ScalingChanged", EventArgs::None);
                    }
                });
                crate::text::clear_cache();
                request_redraw_all();
            }
            WindowEvent::ThemeChanged(theme) => set_system_theme(theme),
            WindowEvent::Focused(focused) => {
                tree::with_ui(|ui| {
                    if ui.exists(node) {
                        ui.set(node, p::IS_ACTIVE, Value::Bool(focused));
                        ui.set_pseudo(node, crate::tree::pseudo::ACTIVE, focused);
                        ui.raise(
                            node,
                            if focused { "Activated" } else { "Deactivated" },
                            EventArgs::None,
                        );
                        // Clicking a popup's own window may take focus from
                        // its owner on some systems: that is not a dismissal.
                        if !focused && !pointer_in_popup(node) {
                            crate::controls::close_popups(ui, node, None);
                        }
                    }
                });
            }
            WindowEvent::ModifiersChanged(m) => {
                with_platform(|p| p.modifiers = map_modifiers(m.state()));
            }
            WindowEvent::CursorMoved { position, .. } => {
                let mut pos = to_logical(id, position);
                if let Some(o) = popup_offset {
                    pos = Point::new(pos.x + o.x, pos.y + o.y);
                }
                with_platform(|p| {
                    if let Some(w) = p.windows.get_mut(&id) {
                        w.pointer = pos;
                        w.pointer_inside = true;
                    }
                });
                let mods = current_modifiers();
                tree::with_ui(|ui| crate::input::pointer_moved(ui, node, pos, mods));
                update_cursor(id);
            }
            WindowEvent::Touch(t) => {
                let mut pos = to_logical(id, t.location);
                if let Some(o) = popup_offset {
                    pos = Point::new(pos.x + o.x, pos.y + o.y);
                }
                let phase = match t.phase {
                    winit::event::TouchPhase::Started => crate::touch::Phase::Started,
                    winit::event::TouchPhase::Moved => crate::touch::Phase::Moved,
                    winit::event::TouchPhase::Ended => crate::touch::Phase::Ended,
                    winit::event::TouchPhase::Cancelled => crate::touch::Phase::Cancelled,
                };
                let now = crate::anim::now();
                tree::with_ui(|ui| crate::touch::touch(ui, node, t.id, phase, pos, now));
                update_cursor(id);
            }
            WindowEvent::CursorLeft { .. } => {
                with_platform(|p| {
                    if let Some(w) = p.windows.get_mut(&id) {
                        w.pointer_inside = false;
                    }
                });
                tree::with_ui(crate::input::pointer_left);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Back => 3,
                    MouseButton::Forward => 4,
                    MouseButton::Other(_) => 5,
                };
                let pos =
                    with_platform(|p| p.windows.get(&id).map(|w| w.pointer)).unwrap_or_default();
                let mods = current_modifiers();
                match state {
                    ElementState::Pressed => {
                        let count = with_platform(|p| {
                            let w = p.windows.get_mut(&id)?;
                            let now = Instant::now();
                            let count = match w.last_click {
                                Some((t, pt, lb, c))
                                    if lb == b
                                        && now.duration_since(t) < Duration::from_millis(500)
                                        && (pt.x - pos.x).abs() < 4.0
                                        && (pt.y - pos.y).abs() < 4.0 =>
                                {
                                    c + 1
                                }
                                _ => 1,
                            };
                            w.last_click = Some((now, pos, b, count));
                            Some(count)
                        })
                        .unwrap_or(1);
                        tree::with_ui(|ui| {
                            crate::input::pointer_pressed(ui, node, pos, b, mods, count)
                        });
                    }
                    ElementState::Released => {
                        tree::with_ui(|ui| crate::input::pointer_released(ui, node, pos, b, mods));
                    }
                }
                update_cursor(id);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let pos =
                    with_platform(|p| p.windows.get(&id).map(|w| w.pointer)).unwrap_or_default();
                let scale = window_scale(node);
                let d = match delta {
                    MouseScrollDelta::LineDelta(x, y) => Point::new(x as f64, y as f64),
                    MouseScrollDelta::PixelDelta(p) => {
                        Point::new(p.x / scale / 50.0, p.y / scale / 50.0)
                    }
                };
                let mods = current_modifiers();
                tree::with_ui(|ui| crate::input::wheel(ui, node, pos, d, mods));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let mods = current_modifiers();
                let key = map_key(&event.logical_key, event.physical_key);
                let physical = match event.physical_key {
                    PhysicalKey::Code(c) => map_key_code(c),
                    _ => 0,
                };
                let symbol = event.text.as_ref().map(|t| t.to_string());
                let args = KeyArgs {
                    key,
                    modifiers: mods,
                    text: symbol.clone(),
                    physical_key: physical,
                    key_symbol: symbol.clone(),
                };
                if event.state == ElementState::Pressed {
                    let handled = tree::with_ui(|ui| crate::input::key_down(ui, node, args));
                    let ctrl_like = mods & (modifiers::CONTROL | modifiers::META) != 0
                        && !(cfg!(windows) && mods & modifiers::ALT != 0);
                    if !handled && !ctrl_like {
                        if let Some(t) = symbol.filter(|t| !t.chars().all(char::is_control)) {
                            tree::with_ui(|ui| crate::input::text_input(ui, node, &t));
                        }
                    }
                } else {
                    tree::with_ui(|ui| crate::input::key_up(ui, node, args));
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                tree::with_ui(|ui| crate::input::set_preedit(ui, &text, cursor));
                update_ime_area(id);
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                tree::with_ui(|ui| crate::input::text_input(ui, node, &text));
                update_ime_area(id);
            }
            WindowEvent::Ime(Ime::Disabled) => {
                tree::with_ui(|ui| crate::input::set_preedit(ui, "", None));
            }
            WindowEvent::DroppedFile(path) => {
                let pos =
                    with_platform(|p| p.windows.get(&id).map(|w| w.pointer)).unwrap_or_default();
                let path = path.to_string_lossy().to_string();
                tree::with_ui(|ui| {
                    let target = crate::input::hit_test(ui, node, pos).unwrap_or(node);
                    ui.raise_bubbling(target, "Drop", EventArgs::Text(path));
                });
            }
            _ => {}
        }
        pump(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let _active = ActiveLoop::enter(el);
        raise_loaded();
        run_posted();
        pump(el);
        if let Some(code) = with_platform(|p| p.exit) {
            let _ = code;
            el.exit();
            return;
        }
        let (next_timer, animating) = with_platform(|p| {
            (
                p.timers.keys().next().map(|(t, _)| *t),
                std::mem::take(&mut p.animation_requested),
            )
        });
        let mut deadline = next_timer;
        if animating {
            let frame = Instant::now() + Duration::from_millis(16);
            deadline = Some(deadline.map_or(frame, |d| d.min(frame)));
            request_redraw_all();
        }
        // Work requested while pumping runs on the next turn of the loop,
        // after the messages that arrived meanwhile.
        let pending = with_platform(|p| p.update_requested)
            || !POSTED.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        if pending {
            el.set_control_flow(ControlFlow::Poll);
            return;
        }
        match deadline {
            Some(d) => el.set_control_flow(ControlFlow::WaitUntil(d)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn set_system_theme(theme: winit::window::Theme) {
    let v: &'static str = match theme {
        winit::window::Theme::Dark => "Dark",
        winit::window::Theme::Light => "Light",
    };
    let changed = SYSTEM_THEME.with(|t| {
        let changed = *t.borrow() != v;
        *t.borrow_mut() = v;
        changed
    });
    if changed {
        let _ = tree::try_with_ui(|ui| {
            if ui.theme.requested.is_none() {
                ui.theme.variant = Rc::from(v);
                ui.mark_all_style_dirty();
                ui.render_dirty = true;
            }
        });
        crate::controls::invalidate_dynamic_resources();
        request_update();
    }
}

/// Runs the work posted from other threads.
pub fn run_posted() {
    loop {
        let tasks: Vec<SendTask> =
            std::mem::take(&mut *POSTED.lock().unwrap_or_else(|e| e.into_inner()));
        if tasks.is_empty() {
            break;
        }
        for t in tasks {
            t();
            tree::flush_effects();
        }
    }
}

/// Runs the timers that are due.
pub fn run_due_timers() {
    let now = Instant::now();
    loop {
        let task = with_platform(|p| {
            let (&(due, id), _) = p.timers.iter().next()?;
            if due > now {
                return None;
            }
            p.timers.remove(&(due, id));
            p.timer_tasks.remove(&id).map(|t| t.task)
        });
        match task {
            Some(t) => {
                t();
                tree::flush_effects();
            }
            None => break,
        }
    }
}

fn current_modifiers() -> u32 {
    with_platform(|p| p.modifiers)
}

/// Records the modifiers held (`tree::modifiers` bits), for input that does
/// not come through winit (offscreen views).
pub fn set_modifiers(modifiers: u32) {
    with_platform(|p| p.modifiers = modifiers);
}

/// Whether work was posted and has not run yet.
pub fn has_posted() -> bool {
    !POSTED.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// When the next timer is due.
pub fn next_timer_due() -> Option<Instant> {
    with_platform(|p| p.timers.keys().next().map(|(t, _)| *t))
}

/// Takes the pending update and animation-frame requests. Offscreen views
/// call this when they settle the UI themselves; the next frame pump of
/// the event loop then finds nothing requested.
pub fn take_requests() -> (bool, bool) {
    with_platform(|p| {
        (
            std::mem::take(&mut p.update_requested),
            std::mem::take(&mut p.animation_requested),
        )
    })
}

/// Whether an update or animation frame was requested since
/// [`take_requests`].
pub fn has_requests() -> bool {
    with_platform(|p| p.update_requested || p.animation_requested)
}

/// Asks every native window to redraw.
pub fn request_redraw_windows() {
    request_redraw_all();
}

/// Records the calling thread as the UI thread.
pub(crate) fn claim_ui_thread() {
    let _ = UI_THREAD.set(std::thread::current().id());
}

/// The keyboard modifiers held now.
pub fn modifiers() -> u32 {
    current_modifiers()
}

/// Opens `uri` with the system's handler (a browser for web links), as
/// `ILauncher.LaunchUriAsync` does. Only absolute URIs with a scheme.
pub fn open_uri(uri: &str) -> bool {
    let has_scheme = uri.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if !has_scheme {
        return false;
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler").arg(uri);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(uri);
        c
    };
    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "android", target_os = "ios"))
    ))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(uri);
        c
    };
    // No process launcher here: the host platform opens links.
    #[cfg(any(target_os = "android", target_os = "ios", target_family = "wasm"))]
    return false;
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    cmd.spawn().is_ok()
}

fn to_logical(id: WindowId, pos: PhysicalPosition<f64>) -> Point {
    let scale =
        with_platform(|p| p.windows.get(&id).map(|w| w.window.scale_factor())).unwrap_or(1.0);
    let l: LogicalPosition<f64> = pos.to_logical(scale);
    Point::new(l.x, l.y)
}

fn update_cursor(id: WindowId) {
    let name = crate::input::current_cursor();
    let icon = match name {
        "Hand" => CursorIcon::Pointer,
        "Ibeam" => CursorIcon::Text,
        "UpArrow" => CursorIcon::NResize,
        "SizeWestEast" | "LeftSide" | "RightSide" => CursorIcon::EwResize,
        "SizeNorthSouth" | "TopSide" | "BottomSide" => CursorIcon::NsResize,
        "SizeAll" | "DragMove" => CursorIcon::Move,
        "DragCopy" => CursorIcon::Copy,
        "DragLink" => CursorIcon::Alias,
        "Wait" => CursorIcon::Wait,
        "Cross" => CursorIcon::Crosshair,
        "No" => CursorIcon::NotAllowed,
        "Help" => CursorIcon::Help,
        "AppStarting" => CursorIcon::Progress,
        "TopLeftCorner" | "BottomRightCorner" => CursorIcon::NwseResize,
        "TopRightCorner" | "BottomLeftCorner" => CursorIcon::NeswResize,
        _ => CursorIcon::Default,
    };
    with_platform(|p| {
        if let Some(w) = p.windows.get(&id) {
            w.window.set_cursor(icon);
            // `None` hides the cursor over the control.
            w.window.set_cursor_visible(name != "None");
        }
    });
}

fn request_redraw_all() {
    with_platform(|p| {
        for w in p.windows.values() {
            w.window.request_redraw();
        }
    });
}

thread_local! {
    static PUMPING: Cell<bool> = const { Cell::new(false) };
}

/// The frame pump: posted work, timers, effects, bindings, reconcile, layout.
fn pump(el: &ActiveEventLoop) {
    if PUMPING.with(|p| p.replace(true)) {
        return;
    }
    // Requests made from here on are for the next pump.
    with_platform(|p| p.update_requested = false);
    run_due_timers();
    crate::tray::sync();
    if crate::anim::is_active() {
        tree::with_ui(crate::anim::tick);
    }
    for _ in 0..16 {
        tree::flush_effects();
        process_closes(el);
        tree::flush_effects();
        let epoch = crate::data::data_epoch();
        tree::with_ui(|ui| {
            if ui.last_data_epoch != epoch {
                ui.last_data_epoch = epoch;
                ui.bindings_dirty = true;
            }
            crate::controls::reconcile(ui);
        });
        tree::flush_effects();
        realize_windows(el);
        layout_windows();
        sync_popups(el);
        tree::flush_effects();
        let settled = tree::with_ui(|ui| {
            ui.effects.is_empty()
                && !ui.any_style_dirty
                && ui.last_data_epoch == crate::data::data_epoch()
        });
        if settled {
            break;
        }
    }
    sync_windows();
    let redraw = tree::with_ui(|ui| {
        let r = ui.render_dirty;
        ui.render_dirty = false;
        if r {
            crate::offscreen::invalidate_views();
        }
        if ui.created_since_gc > 4000 {
            ui.collect_garbage();
        }
        r
    });
    if redraw {
        request_redraw_all();
    }
    if with_platform(|p| p.exit.is_some()) {
        el.exit();
    }
    PUMPING.with(|p| p.set(false));
}

/// Whether Avalonia's `WindowDecorations` value draws the system title bar
/// and border; `None` (0) and `BorderOnly` (1) leave them out.
fn has_title_bar(decorations: i64) -> bool {
    decorations >= 2
}

/// The decorations the OS draws: a window extended into its decorations
/// keeps only the frame (BorderOnly, 1), the core drawing the title bar.
fn native_decorations(ui: &tree::Ui, node: NodeId) -> i64 {
    let d = ui.get_i64(node, p::WINDOW_DECORATIONS);
    if d >= 2 && ui.get_bool(node, p::EXTEND_CLIENT_AREA_TO_DECORATIONS_HINT) {
        1
    } else {
        d
    }
}

/// False for the client size Windows can report, as a negative number
/// wrapped, for a window moved far off screen: there is nothing to lay out
/// or draw then.
fn plausible_size(size: PhysicalSize<u32>) -> bool {
    const MAX_SIDE: u32 = 1 << 15;
    size.width <= MAX_SIDE && size.height <= MAX_SIDE
}

fn layout_windows() {
    let windows: Vec<(NodeId, f64, Size, Option<Rect>)> = with_platform(|p| {
        p.windows
            .values()
            .filter(|w| w.popup_owner.is_none() && plausible_size(w.window.inner_size()))
            .map(|w| {
                let s = w.window.scale_factor();
                let size: LogicalSize<f64> = w.window.inner_size().to_logical(s);
                (
                    w.node,
                    s,
                    Size::new(size.width, size.height),
                    screen_area(&w.window),
                )
            })
            .collect()
    });
    for (node, scale, size, area) in windows {
        crate::layout::set_scale(scale);
        crate::layout::set_screen_area(area);
        let resize = tree::with_ui(|ui| {
            if !ui.exists(node) {
                return None;
            }
            let stc = ui.get_i64(node, p::SIZE_TO_CONTENT);
            let mut target = None;
            if stc != 0 {
                let avail = Size::new(
                    if stc & 1 != 0 {
                        f64::INFINITY
                    } else {
                        size.width
                    },
                    if stc & 2 != 0 {
                        f64::INFINITY
                    } else {
                        size.height
                    },
                );
                let desired = crate::layout::measure(ui, node, avail);
                let want = Size::new(
                    if stc & 1 != 0 {
                        desired.width.ceil()
                    } else {
                        size.width
                    },
                    if stc & 2 != 0 {
                        desired.height.ceil()
                    } else {
                        size.height
                    },
                );
                if (want.width - size.width).abs() > 0.5 || (want.height - size.height).abs() > 0.5
                {
                    target = Some(want);
                }
            }
            crate::layout::update_layout(ui, node, size);
            target
        });
        if let Some(want) = resize {
            let changed = with_platform(|p| {
                let id = *p.by_node.get(&node)?;
                let w = p.windows.get_mut(&id)?;
                if w.last_desired == want {
                    return None;
                }
                w.last_desired = want;
                Some(
                    w.window
                        .request_inner_size(LogicalSize::new(want.width, want.height)),
                )
            });
            if changed.is_some() {
                tree::with_ui(|ui| ui.render_dirty = true);
            }
        }
    }
}

/// Raises `Loaded` for the windows opened on an earlier turn.
fn raise_loaded() {
    let opened = with_platform(|p| std::mem::take(&mut p.pending_loaded));
    if opened.is_empty() {
        return;
    }
    for node in opened {
        let open = with_platform(|p| {
            let open = p.by_node.contains_key(&node);
            if open {
                p.loaded.insert(node);
            }
            open
        });
        if open {
            tree::with_ui(|ui| {
                if ui.exists(node) {
                    ui.raise_subtree(node, "Loaded");
                }
            });
        }
    }
    tree::flush_effects();
}

fn realize_windows(el: &ActiveEventLoop) {
    let pending = with_platform(|p| std::mem::take(&mut p.pending_show));
    for node in pending {
        if let Err(e) = realize(el, node) {
            eprintln!("rustolonia-core: cannot create a window: {e}");
        }
    }
    let activate = with_platform(|p| std::mem::take(&mut p.pending_activate));
    for node in activate {
        with_native(node, |w| {
            w.window.set_minimized(false);
            w.window.focus_window();
        });
    }
}

fn realize(el: &ActiveEventLoop, node: NodeId) -> Result<(), String> {
    let (
        title,
        size,
        stc,
        location,
        can_resize,
        topmost,
        state,
        min,
        decorations,
        skip_taskbar,
        show_activated,
    ) = tree::with_ui(|ui| {
        if !ui.exists(node) {
            return Err("window node was destroyed".to_string());
        }
        crate::controls::reconcile(ui);
        let title = ui.get_string(node, p::TITLE);
        let stc = ui.get_i64(node, p::SIZE_TO_CONTENT);
        let w = ui.get_f64(node, p::WIDTH);
        let h = ui.get_f64(node, p::HEIGHT);
        let mut size = Size::new(
            if w.is_finite() { w } else { 800.0 },
            if h.is_finite() { h } else { 600.0 },
        );
        if stc != 0 {
            let avail = Size::new(
                if stc & 1 != 0 {
                    f64::INFINITY
                } else {
                    size.width
                },
                if stc & 2 != 0 {
                    f64::INFINITY
                } else {
                    size.height
                },
            );
            let desired = crate::layout::measure(ui, node, avail);
            if stc & 1 != 0 {
                size.width = desired.width.ceil().max(1.0);
            }
            if stc & 2 != 0 {
                size.height = desired.height.ceil().max(1.0);
            }
        }
        let min = (
            ui.get_f64(node, p::MIN_WIDTH),
            ui.get_f64(node, p::MIN_HEIGHT),
        );
        Ok((
            title,
            size,
            stc,
            ui.get_i64(node, p::WINDOW_STARTUP_LOCATION),
            ui.get_bool(node, p::CAN_RESIZE),
            ui.get_bool(node, p::TOPMOST),
            ui.get_i64(node, p::WINDOW_STATE),
            min,
            native_decorations(ui, node),
            !ui.get_bool(node, p::SHOW_IN_TASKBAR),
            ui.get_bool(node, p::SHOW_ACTIVATED),
        ))
    })?;
    tree::flush_effects();
    // Handlers that just ran may have shown (and so created) it already.
    if with_platform(|p| p.by_node.contains_key(&node)) {
        return Ok(());
    }
    // Without a size, the system's default size, as Avalonia's Win32
    // backend gets it (winit would make it 800x600).
    let system_sized = tree::with_ui(|ui| {
        stc == 0
            && !ui.get_f64(node, p::WIDTH).is_finite()
            && !ui.get_f64(node, p::HEIGHT).is_finite()
    });
    let size = if system_sized {
        let scale = el.primary_monitor().map_or(1.0, |m| m.scale_factor());
        system_default_client_size(scale).unwrap_or(size)
    } else {
        size
    };
    let mut attrs = Window::default_attributes()
        .with_title(title.clone())
        .with_inner_size(LogicalSize::new(size.width, size.height))
        .with_resizable(can_resize)
        .with_decorations(has_title_bar(decorations))
        .with_active(show_activated)
        .with_visible(false);
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs = attrs
            .with_skip_taskbar(skip_taskbar)
            .with_undecorated_shadow(decorations == 1);
    }
    if min.0 > 0.0 || min.1 > 0.0 {
        attrs = attrs.with_min_inner_size(LogicalSize::new(min.0.max(1.0), min.1.max(1.0)));
    }
    if topmost {
        attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
    }
    if state == 2 {
        attrs = attrs.with_maximized(true);
    }
    let position = with_platform(|p| p.positions.get(&node).copied());
    if let (0, Some(position)) = (location, position) {
        attrs = attrs.with_position(position);
    } else if location == 1 || location == 2 {
        if let Some(m) = el.primary_monitor() {
            let scale = m.scale_factor();
            let ms: LogicalSize<f64> = m.size().to_logical(scale);
            let mp: LogicalPosition<f64> = m.position().to_logical(scale);
            let x = mp.x + (ms.width - size.width) / 2.0;
            let y = mp.y + (ms.height - size.height) / 2.0;
            attrs = attrs.with_position(LogicalPosition::new(x.max(0.0), y.max(0.0)));
        }
    }
    let window = Rc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
    window.set_ime_allowed(true);
    crate::window_style::apply(node, raw_handle(&window));
    if let Some(icon) = window_icon(node) {
        window.set_window_icon(Some(icon));
    }
    if let Some(theme) = window.theme() {
        set_system_theme(theme);
    }
    let context = with_platform(|p| p.context.take());
    let context = match context {
        Some(c) => c,
        None => softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?,
    };
    let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
    with_platform(|p| p.context = Some(context));
    let id = window.id();
    let scale = window.scale_factor();
    // Before the window is first shown, as AccessKit requires.
    let adapter = accesskit_winit::Adapter::with_direct_handlers(
        el,
        &window,
        A11yActivation(id),
        A11yActions,
        A11yDeactivation,
    );
    with_platform(|p| {
        p.by_node.insert(node, id);
        p.windows.insert(
            id,
            NativeWindow {
                node,
                window: window.clone(),
                surface,
                pixmap: None,
                pointer: Point::default(),
                pointer_inside: false,
                last_click: None,
                title,
                can_resize,
                topmost,
                skip_taskbar,
                state,
                min_size: min,
                icon: 0,
                size_to_content: stc,
                last_desired: size,
                popup_owner: None,
                popup_offset: Point::default(),
                hidden: false,
                a11y: Some(adapter),
                #[cfg(feature = "wgpu-present")]
                gpu: crate::gpu::enabled()
                    .then(|| crate::gpu::GpuSurface::new(window.clone()))
                    .flatten(),
                #[cfg(rustolonia_skia_gpu)]
                skia_gl: skia_gl_surface(&window),
            },
        );
    });
    crate::layout::set_scale(scale);
    if state == 1 {
        window.set_minimized(true);
    } else if state == 3 {
        window.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
    }
    window.set_visible(true);
    // Some styles (display affinity) only stick once the window is shown.
    crate::window_style::apply(node, raw_handle(&window));
    window.request_redraw();
    // `Loaded` follows on the next turn of the loop.
    with_platform(|p| p.pending_loaded.push(node));
    tree::with_ui(|ui| {
        ui.set(node, p::CLIENT_SIZE, Value::Size(size));
        follow_client_size(ui, node, size);
        ui.raise(node, "Opened", EventArgs::None);
        ui.render_dirty = true;
        ui.layout_dirty = true;
        // Focus the first focusable control.
        if ui.focus.is_none() {
            ui.set(node, p::IS_ACTIVE, Value::Bool(true));
        }
    });
    Ok(())
}

fn window_icon(node: NodeId) -> Option<winit::window::Icon> {
    let bmp = tree::with_ui(|ui| match ui.get(node, p::ICON) {
        Value::Image(b) => Some(b),
        Value::Str(s) => crate::resources::load_image(&s),
        _ => None,
    })?;
    let mut rgba = Vec::with_capacity((bmp.width * bmp.height * 4) as usize);
    for px in bmp.pixmap.pixels() {
        let c = px.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    winit::window::Icon::from_rgba(rgba, bmp.pixmap.width(), bmp.pixmap.height()).ok()
}

/// Pushes window property changes (title, resizability, topmost, state) to the OS.
/// The client size Windows gives a new top-level window that asks for the
/// default (`CW_USEDEFAULT`), in logical pixels at `scale`.
fn system_default_client_size(scale: f64) -> Option<Size> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetClientRect, CW_USEDEFAULT, WS_OVERLAPPEDWINDOW,
        };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a hidden window of a system class, destroyed before
        // returning; the class name outlives the call.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let ok = GetClientRect(hwnd, &mut rect) != 0;
            DestroyWindow(hwnd);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            if ok && w > 0 && h > 0 {
                let scale = if scale > 0.0 { scale } else { 1.0 };
                return Some(Size::new(f64::from(w) / scale, f64::from(h) / scale));
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = scale;
        None
    }
}

/// Avalonia's `Window.HandleResized`: a window sized by hand (no
/// `SizeToContent`) reports its client size as its `Width` and `Height`.
fn follow_client_size(ui: &mut tree::Ui, node: NodeId, size: Size) {
    if ui.get_i64(node, p::SIZE_TO_CONTENT) != 0 || ui.get_i64(node, p::WINDOW_STATE) != 0 {
        return;
    }
    for (prop, v) in [(p::WIDTH, size.width), (p::HEIGHT, size.height)] {
        if !((ui.get_f64(node, prop) - v).abs() <= 0.01) {
            ui.set_from_ui(node, prop, Value::Double(v));
        }
    }
    // The native window already has this size: only a size the application
    // sets afterwards resizes it (a stale size must not be pushed back).
    PLATFORM.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(w) = p
                .by_node
                .get(&node)
                .copied()
                .and_then(|id| p.windows.get_mut(&id))
            {
                w.last_desired = size;
            }
        }
    });
}

fn sync_windows() {
    let ids: Vec<(WindowId, NodeId)> = with_platform(|p| {
        p.windows
            .iter()
            .filter(|(_, w)| w.popup_owner.is_none())
            .map(|(id, w)| (*id, w.node))
            .collect()
    });
    for (id, node) in ids {
        let props = tree::with_ui(|ui| {
            if !ui.exists(node) {
                return None;
            }
            let icon = match ui.get(node, p::ICON) {
                Value::Image(b) => Rc::as_ptr(&b) as usize,
                Value::Str(s) => s.as_ptr() as usize,
                _ => 0,
            };
            Some((
                ui.get_string(node, p::TITLE),
                ui.get_bool(node, p::CAN_RESIZE),
                ui.get_bool(node, p::TOPMOST),
                ui.get_i64(node, p::WINDOW_STATE),
                (
                    ui.get_f64(node, p::MIN_WIDTH),
                    ui.get_f64(node, p::MIN_HEIGHT),
                ),
                icon,
                ui.get_i64(node, p::SIZE_TO_CONTENT),
                native_decorations(ui, node),
                !ui.get_bool(node, p::SHOW_IN_TASKBAR),
                window_buttons(ui, node),
                Size::new(ui.get_f64(node, p::WIDTH), ui.get_f64(node, p::HEIGHT)),
            ))
        });
        let Some((
            title,
            can_resize,
            topmost,
            state,
            min,
            icon,
            stc,
            decorations,
            skip_taskbar,
            buttons,
            wanted,
        )) = props
        else {
            continue;
        };
        let icon_changed = with_platform(|p| {
            let w = p.windows.get_mut(&id)?;
            // `Width` / `Height` set on a shown window resize it.
            if stc == 0
                && state == 0
                && wanted.width.is_finite()
                && wanted.height.is_finite()
                && wanted != w.last_desired
            {
                let scale = w.window.scale_factor();
                let current: LogicalSize<f64> = w.window.inner_size().to_logical(scale);
                w.last_desired = wanted;
                if (current.width - wanted.width).abs() > 0.5
                    || (current.height - wanted.height).abs() > 0.5
                {
                    let _ = w
                        .window
                        .request_inner_size(LogicalSize::new(wanted.width, wanted.height));
                }
            }
            if w.title != title {
                w.window.set_title(&title);
                w.title = title;
            }
            if w.can_resize != can_resize {
                w.window.set_resizable(can_resize);
                w.can_resize = can_resize;
            }
            if w.window.enabled_buttons() != buttons {
                w.window.set_enabled_buttons(buttons);
            }
            let decorated = has_title_bar(decorations);
            if w.window.is_decorated() != decorated {
                w.window.set_decorations(decorated);
                // BorderOnly keeps the frame's shadow.
                #[cfg(windows)]
                {
                    use winit::platform::windows::WindowExtWindows;
                    w.window.set_undecorated_shadow(decorations == 1);
                }
            }
            if w.skip_taskbar != skip_taskbar {
                #[cfg(windows)]
                {
                    use winit::platform::windows::WindowExtWindows;
                    w.window.set_skip_taskbar(skip_taskbar);
                }
                w.skip_taskbar = skip_taskbar;
            }
            if w.topmost != topmost {
                w.window.set_window_level(if topmost {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                });
                w.topmost = topmost;
            }
            if w.state != state {
                match state {
                    1 => w.window.set_minimized(true),
                    2 => w.window.set_maximized(true),
                    3 => w
                        .window
                        .set_fullscreen(Some(winit::window::Fullscreen::Borderless(None))),
                    _ => {
                        w.window.set_fullscreen(None);
                        w.window.set_maximized(false);
                        w.window.set_minimized(false);
                    }
                }
                w.state = state;
            }
            if w.min_size != min {
                w.window
                    .set_min_inner_size(Some(LogicalSize::new(min.0.max(1.0), min.1.max(1.0))));
                w.min_size = min;
            }
            w.size_to_content = stc;
            let changed = w.icon != icon;
            w.icon = icon;
            Some(changed)
        });
        if icon_changed == Some(true) {
            let icon = window_icon(node);
            with_platform(|p| {
                if let Some(w) = p.windows.get(&id) {
                    w.window.set_window_icon(icon);
                }
            });
        }
    }
}

/// The title bar buttons `CanMinimize`, `CanMaximize` and `CanResize`
/// allow.
fn window_buttons(ui: &tree::Ui, node: NodeId) -> winit::window::WindowButtons {
    use winit::window::WindowButtons as B;
    let mut b = B::CLOSE;
    if ui.get_bool(node, p::CAN_MINIMIZE) {
        b |= B::MINIMIZE;
    }
    if ui.get_bool(node, p::CAN_MAXIMIZE) && ui.get_bool(node, p::CAN_RESIZE) {
        b |= B::MAXIMIZE;
    }
    b
}

/// The open windows `owner` owns (shown with it as `Owner`).
fn owned_windows(owner: NodeId) -> Vec<NodeId> {
    tree::with_ui(|ui| {
        ui.windows
            .iter()
            .copied()
            .filter(|w| {
                *w != owner
                    && ui.exists(*w)
                    && ui.get(*w, crate::props::prop("Owner")).as_node() == Some(owner)
            })
            .collect()
    })
}

/// Runs `node`'s `Closing` handlers; true when one cancels.
fn run_closing(node: NodeId, programmatic: bool) -> bool {
    let handlers = tree::with_ui(|ui| ui.handlers_for(node, "Closing"));
    let mut e = RoutedEvent {
        name: Rc::from("Closing"),
        source: node,
        current: node,
        handled: false,
        args: EventArgs::Close {
            result: Value::Int(if programmatic { 1 } else { 0 }),
        },
    };
    for h in handlers {
        h(&mut e);
    }
    tree::flush_effects();
    e.handled
}

/// Avalonia's `ShouldCancelClose`: with `ClosingBehavior`
/// OwnerAndChildWindows the owned windows are asked first, and any of
/// them cancelling cancels the owner too.
fn should_cancel_close(node: NodeId, programmatic: bool) -> bool {
    let behavior = tree::with_ui(|ui| ui.get_i64(node, p::CLOSING_BEHAVIOR));
    if behavior == 0 {
        let mut cancel = false;
        for child in owned_windows(node) {
            cancel |= should_cancel_close(child, programmatic);
        }
        if cancel {
            return true;
        }
    }
    run_closing(node, programmatic)
}

/// Closes `node` and, first, the windows it owns.
fn destroy_with_owned(node: NodeId) {
    for child in owned_windows(node) {
        destroy_with_owned(child);
    }
    destroy_window(node);
}

fn process_closes(el: &ActiveEventLoop) {
    let closes = with_platform(|p| std::mem::take(&mut p.pending_close));
    for (node, programmatic) in closes {
        let alive = tree::with_ui(|ui| ui.exists(node));
        if !alive {
            continue;
        }
        // Closing handlers run synchronously so they can cancel.
        if should_cancel_close(node, programmatic) {
            continue;
        }
        destroy_with_owned(node);
        let (mode, main) = with_platform(|p| (p.shutdown_mode, p.main_window));
        let remaining = with_platform(|p| p.windows.len() + p.pending_show.len());
        let exit = match mode {
            SHUTDOWN_ON_LAST_WINDOW_CLOSE => remaining == 0,
            SHUTDOWN_ON_MAIN_WINDOW_CLOSE => main == Some(node),
            _ => false,
        };
        if exit {
            let allow = with_platform(|p| p.exit_requested_handler.clone()).map_or(true, |h| h());
            if allow {
                with_platform(|p| {
                    if p.exit.is_none() {
                        p.exit = Some(0);
                    }
                });
                el.exit();
            }
        }
    }
}

fn destroy_window(node: NodeId) {
    crate::window_style::forget(node);
    with_platform(|p| p.positions.remove(&node));
    let native = with_platform(|p| {
        let id = p.by_node.remove(&node)?;
        p.pending_show.retain(|n| *n != node);
        p.windows.remove(&id)
    });
    // winit destroys the native window from a message it posts when the
    // `Window` is dropped; hide it now so it is gone when Close returns.
    if let Some(n) = &native {
        n.window.set_visible(false);
    }
    drop(native);
    tree::with_ui(|ui| {
        ui.windows.retain(|w| *w != node);
        if ui.exists(node) {
            if ui
                .focus
                .is_some_and(|f| ui.window_of(f) == Some(node) || f == node)
            {
                ui.focus = None;
            }
            ui.hover_path.clear();
            ui.captured = None;
            ui.node_mut(node).is_root = false;
            ui.raise(node, "Closed", EventArgs::None);
            let was_loaded = with_platform(|p| {
                p.pending_loaded.retain(|n| *n != node);
                p.loaded.remove(&node)
            });
            if was_loaded {
                ui.raise_subtree(node, "Unloaded");
            }
        }
    });
    tree::flush_effects();
}

/// Places the IME candidate window at the focused text box's caret.
fn update_ime_area(id: WindowId) {
    let rect = tree::with_ui(|ui| {
        let f = ui.focus.filter(|f| ui.exists(*f))?;
        crate::input::caret_rect(ui, f)
    });
    if let Some(r) = rect {
        with_platform(|p| {
            if let Some(w) = p.windows.get(&id) {
                w.window.set_ime_cursor_area(
                    winit::dpi::LogicalPosition::new(r.x, r.y),
                    winit::dpi::LogicalSize::new(r.width.max(1.0), r.height),
                );
            }
        });
    }
}

/// The monitor area around `window`, in its client coordinates (logical),
/// where it can be measured.
fn screen_area(window: &Window) -> Option<Rect> {
    let scale = window.scale_factor();
    let client: LogicalPosition<f64> = window.inner_position().ok()?.to_logical(scale);
    let m = window.current_monitor()?;
    let mp: LogicalPosition<f64> = m.position().to_logical(scale);
    let ms: LogicalSize<f64> = m.size().to_logical(scale);
    Some(Rect::new(
        mp.x - client.x,
        mp.y - client.y,
        ms.width,
        ms.height,
    ))
}

/// True when the pointer is over one of `owner`'s popup windows.
fn pointer_in_popup(owner: NodeId) -> bool {
    with_platform(|p| {
        p.windows
            .values()
            .any(|w| w.popup_owner == Some(owner) && w.pointer_inside)
    })
}

/// Keeps popups that do not fit their window in borderless, non-activating
/// windows of their own: creates, moves and removes those windows.
fn sync_popups(el: &ActiveEventLoop) {
    // (root, owner window, bounds in the owner's coordinates)
    let wanted: Vec<(NodeId, NodeId, Rect)> = tree::with_ui(|ui| {
        let mut out = Vec::new();
        for w in ui.windows.clone() {
            // A hidden window's popups go with it.
            if !is_window_shown(w) {
                continue;
            }
            let Some(overlay) = crate::controls::overlay_of(ui, w) else {
                continue;
            };
            for root in ui.children(overlay).to_vec() {
                let n = ui.node(root);
                if n.state.os_popup && ui.get_bool(root, p::IS_VISIBLE) {
                    out.push((root, w, n.bounds));
                }
            }
        }
        out
    });
    let stale: Vec<(NodeId, WindowId)> = with_platform(|p| {
        p.popups
            .iter()
            .filter(|(root, _)| !wanted.iter().any(|(r, _, _)| r == *root))
            .map(|(r, id)| (*r, *id))
            .collect()
    });
    for (root, id) in stale {
        with_platform(|p| {
            p.popups.remove(&root);
            p.windows.remove(&id);
        });
    }
    for (root, owner, bounds) in wanted {
        let Some(origin) = with_native(owner, |w| {
            let s = w.window.scale_factor();
            w.window
                .inner_position()
                .ok()
                .map(|pos| pos.to_logical::<f64>(s))
        })
        .flatten() else {
            continue;
        };
        let pos = LogicalPosition::new(origin.x + bounds.x, origin.y + bounds.y);
        let size = LogicalSize::new(bounds.width.max(1.0), bounds.height.max(1.0));
        let existing = with_platform(|p| p.popups.get(&root).copied());
        if let Some(id) = existing {
            with_platform(|p| {
                if let Some(w) = p.windows.get_mut(&id) {
                    if w.popup_offset != bounds.origin() || w.last_desired != bounds.size() {
                        w.popup_offset = bounds.origin();
                        w.last_desired = bounds.size();
                        w.window.set_outer_position(pos);
                        let _ = w.window.request_inner_size(size);
                    }
                    w.window.request_redraw();
                }
            });
            continue;
        }
        if let Err(e) = create_popup_window(el, root, owner, bounds, pos, size) {
            eprintln!("rustolonia-core: cannot create a popup window: {e}");
            // Fall back to drawing it inside its window.
            tree::with_ui(|ui| ui.node_mut(root).state.os_popup = false);
        }
    }
}

fn create_popup_window(
    el: &ActiveEventLoop,
    root: NodeId,
    owner: NodeId,
    bounds: Rect,
    pos: LogicalPosition<f64>,
    size: LogicalSize<f64>,
) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut attrs = Window::default_attributes()
        .with_decorations(false)
        .with_resizable(false)
        .with_visible(false)
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_position(pos)
        .with_inner_size(size);
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs = attrs.with_skip_taskbar(true);
    }
    let window = Rc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
    #[cfg(windows)]
    no_activate(&window);
    let (shadow, take_focus) = tree::with_ui(|ui| {
        let owner = ui.node(root).state.popup.filter(|o| ui.exists(*o));
        owner.map_or((false, true), |o| {
            (
                ui.get_bool(o, crate::props::p::WINDOW_MANAGER_ADD_SHADOW_HINT),
                ui.get_bool(o, crate::props::p::TAKES_FOCUS_FROM_NATIVE_CONTROL),
            )
        })
    });
    #[cfg(windows)]
    {
        drop_shadow(&window, shadow);
        if take_focus {
            if let Some(o) = with_native(owner, |w| w.window.clone()) {
                take_focus_from_native_control(&o);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (shadow, take_focus);
    let context = with_platform(|p| p.context.take());
    let context = match context {
        Some(c) => c,
        None => softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?,
    };
    let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
    with_platform(|p| p.context = Some(context));
    let id = window.id();
    with_platform(|p| {
        p.popups.insert(root, id);
        p.windows.insert(
            id,
            NativeWindow {
                node: root,
                window: window.clone(),
                surface,
                pixmap: None,
                pointer: Point::default(),
                pointer_inside: false,
                last_click: None,
                title: String::new(),
                can_resize: false,
                skip_taskbar: true,
                topmost: true,
                state: 0,
                min_size: (0.0, 0.0),
                icon: 0,
                size_to_content: 0,
                last_desired: bounds.size(),
                popup_owner: Some(owner),
                popup_offset: bounds.origin(),
                hidden: false,
                a11y: None,
                #[cfg(feature = "wgpu-present")]
                gpu: None,
                #[cfg(rustolonia_skia_gpu)]
                skia_gl: None,
            },
        );
    });
    window.set_visible(true);
    window.request_redraw();
    Ok(())
}

/// Keeps a popup's window from taking activation from its owner when
/// clicked (`WS_EX_NOACTIVATE`).
#[cfg(windows)]
/// `WindowManagerAddShadowHint`: the system drop shadow under a popup
/// window (`CS_DROPSHADOW`, as Avalonia's Win32 popups).
#[cfg(windows)]
fn drop_shadow(window: &Window, enabled: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassLongPtrW, SetClassLongPtrW, CS_DROPSHADOW, GCL_STYLE,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) {
        let hwnd = h.hwnd.get() as _;
        // SAFETY: `hwnd` is this live window's handle.
        unsafe {
            let style = GetClassLongPtrW(hwnd, GCL_STYLE);
            let style = if enabled {
                style | CS_DROPSHADOW as usize
            } else {
                style & !(CS_DROPSHADOW as usize)
            };
            SetClassLongPtrW(hwnd, GCL_STYLE, style as _);
        }
    }
}

/// `TakesFocusFromNativeControl`: when a native child of the owner window
/// has the keyboard focus, the owner window takes it (Avalonia's Win32
/// `PopupImpl.TakeFocus`).
#[cfg(windows)]
fn take_focus_from_native_control(owner: &Window) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(RawWindowHandle::Win32(h)) = owner.window_handle().map(|h| h.as_raw()) {
        let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
        // SAFETY: plain Win32 focus queries on this thread's windows.
        unsafe {
            let focus = GetFocus();
            if !focus.is_null() && focus != hwnd && GetAncestor(focus, GA_ROOT) == hwnd {
                SetFocus(hwnd);
            }
        }
    }
}

#[cfg(windows)]
fn no_activate(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) {
        let hwnd = h.hwnd.get() as _;
        // SAFETY: `hwnd` is this live window's handle.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
        }
    }
}

// ----- accessibility ------------------------------------------------------------------------

/// AccessKit asks for the tree (on a platform-dependent thread): it is sent
/// from the UI thread.
struct A11yActivation(WindowId);

impl accesskit::ActivationHandler for A11yActivation {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        let id = self.0;
        post(Box::new(move || push_a11y(id)));
        None
    }
}

struct A11yActions;

impl accesskit::ActionHandler for A11yActions {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        post(Box::new(move || {
            tree::with_ui(|ui| crate::a11y::perform(ui, request));
            request_update();
        }));
    }
}

struct A11yDeactivation;

impl accesskit::DeactivationHandler for A11yDeactivation {
    fn deactivate_accessibility(&mut self) {}
}

/// Sends `id`'s current tree to its adapter when assistive technology is
/// listening.
fn push_a11y(id: WindowId) {
    with_platform(|p| {
        let Some(NativeWindow {
            a11y: Some(a),
            window,
            node,
            ..
        }) = p.windows.get_mut(&id)
        else {
            return;
        };
        let (node, scale) = (*node, window.scale_factor());
        a.update_if_active(|| {
            tree::with_ui(|ui| {
                if ui.exists(node) {
                    crate::a11y::build(ui, node, scale)
                } else {
                    accesskit::TreeUpdate {
                        nodes: vec![(
                            crate::a11y::ak_id(node),
                            accesskit::Node::new(accesskit::Role::Window),
                        )],
                        tree: Some(accesskit::Tree::new(crate::a11y::ak_id(node))),
                        focus: crate::a11y::ak_id(node),
                    }
                }
            })
        });
    });
}

fn render(id: WindowId) {
    let info = with_platform(|p| {
        let w = p.windows.get(&id)?;
        Some((w.node, w.window.inner_size(), w.window.scale_factor()))
    });
    let Some((node, size, scale)) = info else {
        return;
    };
    if !plausible_size(size) {
        return;
    }
    let popup = with_platform(|p| p.windows.get(&id).is_some_and(|w| w.popup_owner.is_some()));
    let (pw, ph) = (size.width.max(1), size.height.max(1));
    let caret = caret_visible();
    #[cfg(rustolonia_skia_gpu)]
    if render_skia_gl(id, node, (pw, ph), scale as f32, caret) {
        rendered(id, node, popup);
        return;
    }
    // A resized window keeps its frame's memory (every pixel is drawn again),
    // so a resize does not fault in a fresh allocation each frame.
    let pixmap = match with_platform(|p| p.windows.get_mut(&id).and_then(|w| w.pixmap.take())) {
        Some(pm) if pm.width() == pw && pm.height() == ph => Some(pm),
        Some(pm) => {
            let mut data = pm.take();
            data.resize(pw as usize * ph as usize * 4, 0);
            tiny_skia::IntSize::from_wh(pw, ph)
                .and_then(|size| tiny_skia::Pixmap::from_vec(data, size))
        }
        None => tiny_skia::Pixmap::new(pw, ph),
    };
    let Some(mut pm) = pixmap else {
        return;
    };
    tree::with_ui(|ui| {
        if !ui.exists(node) {
            return;
        }
        if popup {
            crate::render::render_popup(ui, node, &mut pm, scale as f32, caret);
        } else {
            crate::render::render_window(ui, node, &mut pm, scale as f32, caret);
        }
    });
    rendered(id, node, popup);
    with_platform(|p| {
        let Some(w) = p.windows.get_mut(&id) else {
            return;
        };
        if crate::window_style::present(w.node, raw_handle(&w.window), &pm) {
            w.pixmap = Some(pm);
            return;
        }
        #[cfg(feature = "wgpu-present")]
        if let Some(gpu) = w.gpu.as_mut() {
            if gpu.present(&pm) {
                w.pixmap = Some(pm);
                return;
            }
            // Lost the device: software presentation from now on.
            w.gpu = None;
        }
        let (Some(nw), Some(nh)) = (NonZeroU32::new(pw), NonZeroU32::new(ph)) else {
            return;
        };
        if w.surface.resize(nw, nh).is_err() {
            return;
        }
        if let Ok(mut buffer) = w.surface.buffer_mut() {
            for (dst, src) in buffer.iter_mut().zip(pm.data().chunks_exact(4)) {
                *dst = ((src[0] as u32) << 16) | ((src[1] as u32) << 8) | src[2] as u32;
            }
            let _ = buffer.present();
        }
        w.pixmap = Some(pm);
    });
}

/// After a window's frame is drawn: its accessibility tree, and the
/// popups that show the same frame.
fn rendered(id: WindowId, node: NodeId, popup: bool) {
    if popup {
        return;
    }
    push_a11y(id);
    with_platform(|p| {
        for w in p.windows.values() {
            if w.popup_owner == Some(node) {
                w.window.request_redraw();
            }
        }
    });
}

/// The GPU surface of a new window, when windows draw with Skia on the GPU.
#[cfg(rustolonia_skia_gpu)]
fn skia_gl_surface(window: &Window) -> Option<crate::skia::gl::GlSurface> {
    if !crate::skia::gl::enabled() {
        return None;
    }
    match crate::skia::gl::GlSurface::new(window) {
        Ok(s) => Some(s),
        Err(e) => {
            crate::renderer::log_once(format!(
                "skia-gpu is unavailable in a window, drawing with {} on the CPU: {e}",
                cpu_renderer_name()
            ));
            None
        }
    }
}

/// The name of the renderer a window falls back to from Skia on the GPU.
#[cfg(rustolonia_skia_gpu)]
fn cpu_renderer_name() -> &'static str {
    match crate::canvas::backend() {
        crate::canvas::Backend::Skia => "skia-cpu",
        crate::canvas::Backend::Software => "software",
    }
}

/// Draws a window's frame with Skia on the GPU. False when the window has
/// no GPU surface or it failed (it is then dropped, and frames are drawn on
/// the CPU from now on); transparent windows are presented from a pixmap.
#[cfg(rustolonia_skia_gpu)]
fn render_skia_gl(id: WindowId, node: NodeId, size: (u32, u32), scale: f32, caret: bool) -> bool {
    if crate::window_style::is_transparent(node) {
        return false;
    }
    let Some(mut gl) = with_platform(|p| p.windows.get_mut(&id).and_then(|w| w.skia_gl.take()))
    else {
        return false;
    };
    let ok = tree::with_ui(|ui| {
        !ui.exists(node)
            || gl.draw(size.0, size.1, |canvas| {
                crate::render::render_window_to(ui, node, canvas, scale, caret)
            })
    });
    if ok {
        with_platform(|p| {
            if let Some(w) = p.windows.get_mut(&id) {
                w.skia_gl = Some(gl);
            }
        });
    } else {
        crate::renderer::log_once(format!(
            "skia-gpu failed in a window, drawing with {} on the CPU",
            cpu_renderer_name()
        ));
    }
    ok
}

// ----- keyboard mapping -------------------------------------------------------------

fn map_modifiers(m: ModifiersState) -> u32 {
    let mut out = 0;
    if m.alt_key() {
        out |= modifiers::ALT;
    }
    if m.control_key() {
        out |= modifiers::CONTROL;
    }
    if m.shift_key() {
        out |= modifiers::SHIFT;
    }
    if m.super_key() {
        out |= modifiers::META;
    }
    out
}

fn map_key(logical: &Key, physical: PhysicalKey) -> i32 {
    match logical {
        Key::Named(n) => {
            let k = map_named(*n);
            if k != 0 {
                return k;
            }
        }
        Key::Character(s) => {
            if let Some(c) = s.chars().next() {
                let u = c.to_ascii_uppercase();
                if u.is_ascii_uppercase() {
                    return 44 + (u as i32 - 'A' as i32);
                }
                if c.is_ascii_digit() {
                    // Keep numpad digits distinct.
                    if let PhysicalKey::Code(code) = physical {
                        let k = map_key_code(code);
                        if (74..=83).contains(&k) {
                            return k;
                        }
                    }
                    return 34 + (c as i32 - '0' as i32);
                }
            }
        }
        _ => {}
    }
    match physical {
        PhysicalKey::Code(c) => map_key_code(c),
        _ => 0,
    }
}

fn map_named(n: NamedKey) -> i32 {
    use NamedKey as N;
    match n {
        N::Backspace => 2,
        N::Tab => 3,
        N::Clear => 5,
        N::Enter => 6,
        N::Pause => 7,
        N::CapsLock => 8,
        N::Escape => 13,
        N::Space => 18,
        N::PageUp => 19,
        N::PageDown => 20,
        N::End => 21,
        N::Home => 22,
        N::ArrowLeft => 23,
        N::ArrowUp => 24,
        N::ArrowRight => 25,
        N::ArrowDown => 26,
        N::Select => 27,
        N::Print => 28,
        N::Execute => 29,
        N::PrintScreen => 30,
        N::Insert => 31,
        N::Delete => 32,
        N::Help => 33,
        N::Super => 70,
        N::ContextMenu => 72,
        N::F1 => 90,
        N::F2 => 91,
        N::F3 => 92,
        N::F4 => 93,
        N::F5 => 94,
        N::F6 => 95,
        N::F7 => 96,
        N::F8 => 97,
        N::F9 => 98,
        N::F10 => 99,
        N::F11 => 100,
        N::F12 => 101,
        N::NumLock => 114,
        N::ScrollLock => 115,
        N::Shift => 116,
        N::Control => 118,
        N::Alt => 120,
        _ => 0,
    }
}

fn map_key_code(c: KeyCode) -> i32 {
    use KeyCode as K;
    match c {
        K::Backspace => 2,
        K::Tab => 3,
        K::Enter | K::NumpadEnter => 6,
        K::Pause => 7,
        K::CapsLock => 8,
        K::Escape => 13,
        K::Space => 18,
        K::PageUp => 19,
        K::PageDown => 20,
        K::End => 21,
        K::Home => 22,
        K::ArrowLeft => 23,
        K::ArrowUp => 24,
        K::ArrowRight => 25,
        K::ArrowDown => 26,
        K::PrintScreen => 30,
        K::Insert => 31,
        K::Delete => 32,
        K::Digit0 => 34,
        K::Digit1 => 35,
        K::Digit2 => 36,
        K::Digit3 => 37,
        K::Digit4 => 38,
        K::Digit5 => 39,
        K::Digit6 => 40,
        K::Digit7 => 41,
        K::Digit8 => 42,
        K::Digit9 => 43,
        K::KeyA => 44,
        K::KeyB => 45,
        K::KeyC => 46,
        K::KeyD => 47,
        K::KeyE => 48,
        K::KeyF => 49,
        K::KeyG => 50,
        K::KeyH => 51,
        K::KeyI => 52,
        K::KeyJ => 53,
        K::KeyK => 54,
        K::KeyL => 55,
        K::KeyM => 56,
        K::KeyN => 57,
        K::KeyO => 58,
        K::KeyP => 59,
        K::KeyQ => 60,
        K::KeyR => 61,
        K::KeyS => 62,
        K::KeyT => 63,
        K::KeyU => 64,
        K::KeyV => 65,
        K::KeyW => 66,
        K::KeyX => 67,
        K::KeyY => 68,
        K::KeyZ => 69,
        K::SuperLeft => 70,
        K::SuperRight => 71,
        K::ContextMenu => 72,
        K::Numpad0 => 74,
        K::Numpad1 => 75,
        K::Numpad2 => 76,
        K::Numpad3 => 77,
        K::Numpad4 => 78,
        K::Numpad5 => 79,
        K::Numpad6 => 80,
        K::Numpad7 => 81,
        K::Numpad8 => 82,
        K::Numpad9 => 83,
        K::NumpadMultiply => 84,
        K::NumpadAdd => 85,
        K::NumpadSubtract => 87,
        K::NumpadDecimal => 88,
        K::NumpadDivide => 89,
        K::F1 => 90,
        K::F2 => 91,
        K::F3 => 92,
        K::F4 => 93,
        K::F5 => 94,
        K::F6 => 95,
        K::F7 => 96,
        K::F8 => 97,
        K::F9 => 98,
        K::F10 => 99,
        K::F11 => 100,
        K::F12 => 101,
        K::NumLock => 114,
        K::ScrollLock => 115,
        K::ShiftLeft => 116,
        K::ShiftRight => 117,
        K::ControlLeft => 118,
        K::ControlRight => 119,
        K::AltLeft => 120,
        K::AltRight => 121,
        K::Semicolon => 140,
        K::Equal => 141,
        K::Comma => 142,
        K::Minus => 143,
        K::Period => 144,
        K::Slash => 145,
        K::Backquote => 146,
        K::BracketLeft => 149,
        K::Backslash => 150,
        K::BracketRight => 151,
        K::Quote => 152,
        K::IntlBackslash => 154,
        _ => 0,
    }
}

/// The pointer position in `window`, if the pointer is inside it.
pub fn pointer_position(window: NodeId) -> Option<Point> {
    with_native(window, |w| w.pointer_inside.then_some(w.pointer))
        .flatten()
        .or_else(|| crate::offscreen::view_pointer(window))
}

/// Size of the primary screen in logical pixels (0x0 before the loop runs).
pub fn primary_screen_size() -> Size {
    with_platform(|p| {
        p.windows.values().next().and_then(|w| {
            let m = w.window.current_monitor()?;
            let s: LogicalSize<f64> = m.size().to_logical(m.scale_factor());
            Some(Size::new(s.width, s.height))
        })
    })
    .unwrap_or(Size::new(0.0, 0.0))
}

#[allow(dead_code)]
fn physical(size: PhysicalSize<u32>) -> (u32, u32) {
    (size.width, size.height)
}
