//! The platform without the `windowing` feature: no event loop and no
//! operating-system windows. An embedder draws views in memory with
//! [`crate::offscreen`] and drives them: [`crate::offscreen::OffscreenView::update`]
//! runs posted work, due timers and animations, then settles the UI.
//!
//! Windows can still be created and shown as nodes, but nothing presents
//! them; only offscreen views are drawn. The clipboard stays within the
//! process unless the embedder installs its own ([`set_clipboard`]).

use crate::geom::{Point, Size};
use crate::props::p;
use crate::tree::{self, NodeId};
use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use web_time::{Duration, Instant};

type SendTask = Box<dyn FnOnce() + Send>;

static POSTED: Mutex<Vec<SendTask>> = Mutex::new(Vec::new());
static UI_THREAD: OnceLock<std::thread::ThreadId> = OnceLock::new();

/// Shutdown modes (Avalonia `ShutdownMode`).
pub const SHUTDOWN_ON_LAST_WINDOW_CLOSE: i32 = 0;
pub const SHUTDOWN_ON_MAIN_WINDOW_CLOSE: i32 = 1;
pub const SHUTDOWN_ON_EXPLICIT_SHUTDOWN: i32 = 2;

struct Timer {
    due: Instant,
    task: Box<dyn FnOnce()>,
}

struct Platform {
    timers: BTreeMap<(Instant, u64), ()>,
    timer_tasks: HashMap<u64, Timer>,
    next_timer: u64,
    update_requested: bool,
    animation_requested: bool,
    exit: Option<i32>,
    shutdown_mode: i32,
    main_window: Option<NodeId>,
    modifiers: u32,
    repeat_timer: Option<u64>,
    caret_timer: Option<u64>,
    on_exit: Vec<Box<dyn FnOnce()>>,
    exit_requested_handler: Option<Rc<dyn Fn() -> bool>>,
    positions: HashMap<NodeId, (i32, i32)>,
    shown: Vec<NodeId>,
}

/// The clipboard an embedder supplies in place of the in-process one.
pub trait Clipboard {
    fn set_text(&self, text: &str);
    fn get_text(&self) -> Option<String>;
    fn clear(&self);
}

thread_local! {
    static PLATFORM: RefCell<Platform> = RefCell::new(Platform {
        timers: BTreeMap::new(),
        timer_tasks: HashMap::new(),
        next_timer: 1,
        update_requested: true,
        animation_requested: false,
        exit: None,
        shutdown_mode: SHUTDOWN_ON_LAST_WINDOW_CLOSE,
        main_window: None,
        modifiers: 0,
        repeat_timer: None,
        caret_timer: None,
        on_exit: Vec::new(),
        exit_requested_handler: None,
        positions: HashMap::new(),
        shown: Vec::new(),
    });
    static START: Instant = Instant::now();
    static CARET_ON: Cell<bool> = const { Cell::new(true) };
    static CARET_INTERVAL: Cell<Duration> = const { Cell::new(Duration::from_millis(500)) };
    static SYSTEM_THEME: Cell<&'static str> = const { Cell::new("Light") };
    static CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
    static CLIPBOARD_HOOK: RefCell<Option<Rc<dyn Clipboard>>> = const { RefCell::new(None) };
}

fn with_platform<R>(f: impl FnOnce(&mut Platform) -> R) -> R {
    PLATFORM.with(|p| f(&mut p.borrow_mut()))
}

// ----- public services ---------------------------------------------------------------

/// "Light" or "Dark": "Light" unless the embedder says otherwise with
/// [`set_system_theme_variant`].
pub fn system_theme_variant() -> &'static str {
    SYSTEM_THEME.with(|t| t.get())
}

/// Sets what [`system_theme_variant`] reports, restyling a UI that follows
/// the system variant.
pub fn set_system_theme_variant(dark: bool) {
    let v = if dark { "Dark" } else { "Light" };
    if SYSTEM_THEME.with(|t| t.replace(v)) == v {
        return;
    }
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

/// Asks for the UI to be settled again (bindings, reconcile, layout).
pub fn request_update() {
    let _ = PLATFORM.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            p.update_requested = true;
        }
    });
    crate::offscreen::wake_embedder();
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

/// Sets the caret blink interval (from the focused text box).
pub fn set_caret_blink_interval(interval: Duration) {
    CARET_INTERVAL.with(|c| c.set(interval));
}

/// Restarts the caret blink with the caret shown.
pub fn reset_caret_blink() {
    CARET_ON.with(|c| c.set(true));
    if let Some(t) = with_platform(|p| p.caret_timer.take()) {
        cancel_timer(t);
    }
    schedule_caret();
}

/// Stops the caret blink, with the caret shown for the next text box that takes focus.
pub fn stop_caret_blink() {
    CARET_ON.with(|c| c.set(true));
    if let Some(t) = with_platform(|p| p.caret_timer.take()) {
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
    let id = with_platform(|p| {
        let id = p.next_timer;
        p.next_timer += 1;
        p.timers.insert((due, id), ());
        p.timer_tasks.insert(id, Timer { due, task });
        id
    });
    crate::offscreen::wake_embedder();
    id
}

pub fn cancel_timer(id: u64) {
    with_platform(|p| {
        if let Some(t) = p.timer_tasks.remove(&id) {
            p.timers.remove(&(t.due, id));
        }
    });
}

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

/// Replaces the in-process clipboard with the embedder's (`None` restores
/// the in-process one).
pub fn set_clipboard(clipboard: Option<Rc<dyn Clipboard>>) {
    CLIPBOARD_HOOK.with(|c| *c.borrow_mut() = clipboard);
}

fn clipboard_hook() -> Option<Rc<dyn Clipboard>> {
    CLIPBOARD_HOOK.with(|c| c.borrow().clone())
}

pub fn clipboard_set_text(text: &str) {
    match clipboard_hook() {
        Some(c) => c.set_text(text),
        None => CLIPBOARD.with(|t| *t.borrow_mut() = Some(text.to_string())),
    }
}

pub fn clipboard_get_text() -> Option<String> {
    match clipboard_hook() {
        Some(c) => c.get_text(),
        None => CLIPBOARD.with(|t| t.borrow().clone()),
    }
}

pub fn clipboard_clear() {
    match clipboard_hook() {
        Some(c) => c.clear(),
        None => CLIPBOARD.with(|t| *t.borrow_mut() = None),
    }
}

/// Posts work to the UI thread from any thread; it runs in the next
/// [`crate::offscreen::OffscreenView::update`] (or [`run_posted`]).
pub fn post(task: SendTask) {
    POSTED.lock().unwrap_or_else(|e| e.into_inner()).push(task);
    crate::offscreen::wake_embedder();
}

/// True on the UI thread: the thread that first settled a view.
pub fn check_access() -> bool {
    match UI_THREAD.get() {
        Some(t) => *t == std::thread::current().id(),
        None => true,
    }
}

/// Records the calling thread as the UI thread.
pub(crate) fn claim_ui_thread() {
    let _ = UI_THREAD.set(std::thread::current().id());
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

/// A handler asked when shutdown is requested; returning false cancels it.
pub fn set_exit_requested_handler(handler: Option<Rc<dyn Fn() -> bool>>) {
    with_platform(|p| p.exit_requested_handler = handler);
}

pub fn on_exit(f: Box<dyn FnOnce()>) {
    with_platform(|p| p.on_exit.push(f));
}

/// Records a shutdown request, read back with [`exit_code`], and runs the
/// exit handlers.
pub fn shutdown(code: i32) {
    let handler = with_platform(|p| p.exit_requested_handler.clone());
    if handler.is_some_and(|h| !h()) {
        return;
    }
    with_platform(|p| p.exit = Some(code));
    let handlers = with_platform(|p| std::mem::take(&mut p.on_exit));
    for h in handlers {
        h();
    }
}

/// The code passed to [`shutdown`], once it was called.
pub fn exit_code() -> Option<i32> {
    with_platform(|p| p.exit)
}

/// There is no event loop to run.
pub fn is_running() -> bool {
    false
}

/// Marks `window` shown and styles it; nothing presents it.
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
        if !p.shown.contains(&window) {
            p.shown.push(window);
        }
        if p.main_window.is_none() {
            p.main_window = Some(window);
        }
    });
    request_update();
}

/// Closes `window` after raising `Closing`, whose handlers may cancel.
pub fn close_window(window: NodeId, programmatic: bool) {
    let handlers = tree::with_ui(|ui| {
        ui.exists(window)
            .then(|| ui.handlers_for(window, "Closing"))
    });
    let Some(handlers) = handlers else {
        return;
    };
    let mut e = tree::RoutedEvent {
        name: Rc::from("Closing"),
        source: window,
        current: window,
        handled: false,
        args: tree::EventArgs::Close {
            result: Value::Int(if programmatic { 1 } else { 0 }),
        },
    };
    for h in handlers {
        h(&mut e);
    }
    tree::flush_effects();
    if e.handled {
        return;
    }
    with_platform(|p| {
        p.shown.retain(|n| *n != window);
        p.positions.remove(&window);
    });
    crate::window_style::forget(window);
    tree::with_ui(|ui| {
        ui.windows.retain(|w| *w != window);
        if ui.exists(window) {
            if ui
                .focus
                .is_some_and(|f| ui.window_of(f) == Some(window) || f == window)
            {
                ui.focus = None;
            }
            ui.node_mut(window).is_root = false;
            ui.raise(window, "Closed", tree::EventArgs::None);
        }
    });
    tree::flush_effects();
}

pub fn activate_window(_window: NodeId) {
    request_update();
}

pub fn hide_window(window: NodeId) {
    with_platform(|p| p.shown.retain(|n| *n != window));
    request_update();
}

pub fn set_window_position(window: NodeId, x: i32, y: i32) {
    with_platform(|p| p.positions.insert(window, (x, y)));
}

pub fn window_position(window: NodeId) -> (i32, i32) {
    with_platform(|p| p.positions.get(&window).copied()).unwrap_or_default()
}

pub fn is_window_shown(window: NodeId) -> bool {
    with_platform(|p| p.shown.contains(&window)) || crate::offscreen::view_size(window).is_some()
}

/// Whether `window` has raised `Loaded`: an offscreen view's window after
/// its first update.
pub fn is_window_loaded(window: NodeId) -> bool {
    crate::offscreen::is_loaded(window)
}

/// An offscreen view's size in device-independent pixels.
pub fn window_frame_size(window: NodeId) -> Option<Size> {
    crate::offscreen::view_size(window)
}

pub fn default_window_sizes() -> Option<(Size, Size)> {
    None
}

pub fn native_window_handle(_window: NodeId) -> i64 {
    0
}

pub fn set_window_transparent(window: NodeId, transparent: bool) {
    crate::window_style::set_transparent(window, transparent);
}

pub fn set_window_excluded_from_capture(window: NodeId, excluded: bool) {
    crate::window_style::set_excluded_from_capture(window, excluded);
}

pub fn set_window_topmost(window: NodeId, topmost: bool) {
    tree::with_ui(|ui| ui.set(window, p::TOPMOST, Value::Bool(topmost)));
}

pub fn set_cursor_visible_for(_window: NodeId, _visible: bool) {}

pub fn window_scale(window: NodeId) -> f64 {
    crate::offscreen::view_scale(window).unwrap_or(1.0)
}

pub fn scale_or_primary(window: NodeId) -> f64 {
    window_scale(window)
}

pub fn primary_scale() -> f64 {
    1.0
}

pub fn window_scale_or_one(window: NodeId) -> f64 {
    window_scale(window)
}

pub fn begin_move_drag(_window: NodeId) {}

/// Runs `started` and returns: there is no event loop, the embedder drives
/// views with [`crate::offscreen`].
pub fn run(started: Box<dyn FnOnce()>) -> i32 {
    claim_ui_thread();
    started();
    tree::flush_effects();
    exit_code().unwrap_or(0)
}

/// The keyboard modifiers held now, as the embedder last reported them.
pub fn modifiers() -> u32 {
    with_platform(|p| p.modifiers)
}

/// Records the modifiers held (`tree::modifiers` bits).
pub fn set_modifiers(modifiers: u32) {
    with_platform(|p| p.modifiers = modifiers);
}

/// Links are not opened.
pub fn open_uri(_uri: &str) -> bool {
    false
}

/// The pointer position in an offscreen view's window, if it is inside.
pub fn pointer_position(window: NodeId) -> Option<Point> {
    crate::offscreen::view_pointer(window)
}

pub fn primary_screen_size() -> Size {
    Size::new(1920.0, 1080.0)
}

/// Nothing to redraw: offscreen views track their own invalidation.
pub fn request_redraw_windows() {}

// ----- driving the UI ----------------------------------------------------------------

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

/// Whether work was posted and has not run yet.
pub fn has_posted() -> bool {
    !POSTED.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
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

/// When the next timer is due.
pub fn next_timer_due() -> Option<Instant> {
    with_platform(|p| p.timers.keys().next().map(|(t, _)| *t))
}

/// Takes the pending update and animation-frame requests.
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
