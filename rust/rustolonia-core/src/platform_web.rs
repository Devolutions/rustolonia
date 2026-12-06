//! Browser platform (`wasm32-unknown-emscripten`), in place of the winit
//! backend, which has no Emscripten support.
//!
//! The browser has a single view, as Avalonia's browser lifetime does: the
//! first window shown fills a canvas the platform adds to `<div id="out">`
//! (or the page body), and further windows are not shown. Popups draw in
//! that view's overlay layer. The page's animation frames drive the frame
//! pump; JavaScript listeners queue input in a buffer in wasm memory, so
//! nothing depends on the layout of Emscripten's event structures; frames
//! are copied to the canvas with `putImageData`.
//!
//! The glue runs through `emscripten_run_script`, whose `eval` sees the
//! runtime's `HEAP32` and `HEAPU8` views: link without the Closure
//! compiler, which renames them.

use crate::geom::{Point, Rect, Size};
use crate::props::p;
use crate::tree::{self, modifiers, EventArgs, KeyArgs, NodeId, RoutedEvent};
use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{c_char, c_int, CString};
use std::rc::Rc;
use std::sync::Mutex;
use web_time::{Duration, Instant};

type SendTask = Box<dyn FnOnce() + Send>;

static POSTED: Mutex<Vec<SendTask>> = Mutex::new(Vec::new());

/// Shutdown modes (Avalonia `ShutdownMode`).
pub const SHUTDOWN_ON_LAST_WINDOW_CLOSE: i32 = 0;
pub const SHUTDOWN_ON_MAIN_WINDOW_CLOSE: i32 = 1;
pub const SHUTDOWN_ON_EXPLICIT_SHUTDOWN: i32 = 2;

extern "C" {
    fn emscripten_run_script(script: *const c_char);
    fn emscripten_set_main_loop(func: extern "C" fn(), fps: c_int, simulate_infinite_loop: c_int);
    fn emscripten_cancel_main_loop();
}

fn run_script(script: &str) {
    if let Ok(s) = CString::new(script) {
        // SAFETY: a NUL-terminated script that outlives the call.
        unsafe { emscripten_run_script(s.as_ptr()) };
    }
}

/// Input records JavaScript appends: `[kind, payload length, payload...]`
/// after a leading count of the integers written.
const QUEUE_LEN: usize = 16 * 1024;
struct Queue(std::cell::UnsafeCell<[i32; QUEUE_LEN]>);
// SAFETY: the browser runs JavaScript and wasm on this one thread, never at
// the same time; the queue is only touched there.
unsafe impl Sync for Queue {}
static QUEUE: Queue = Queue(std::cell::UnsafeCell::new([0; QUEUE_LEN]));

mod record {
    pub const MOVE: i32 = 1;
    pub const DOWN: i32 = 2;
    pub const UP: i32 = 3;
    pub const WHEEL: i32 = 4;
    pub const LEAVE: i32 = 5;
    pub const KEY_DOWN: i32 = 6;
    pub const KEY_UP: i32 = 7;
    pub const RESIZE: i32 = 8;
    pub const FOCUS: i32 = 9;
    pub const TOUCH: i32 = 10;
    pub const THEME: i32 = 11;
}

/// Coordinates and deltas cross as 1/64 units.
const FIXED: f64 = 64.0;

const GLUE: &str = r#"(function(){
var M = Module;
if (M.rustoloniaReady) return;
var Q = __QUEUE__ >> 2, CAP = __CAP__;
var host = document.getElementById('out');
if (!host) {
  host = document.body;
  document.documentElement.style.height = '100%';
  host.style.height = '100%';
  host.style.margin = '0';
}
var c = document.createElement('canvas');
c.tabIndex = 0;
var s = c.style;
s.display = 'block'; s.width = '100%'; s.height = '100%';
s.outline = 'none'; s.touchAction = 'none';
host.appendChild(c);
var ctx = c.getContext('2d');
function push(rec) {
  var n = HEAP32[Q];
  if (1 + n + rec.length > CAP) return;
  for (var i = 0; i < rec.length; i++) HEAP32[Q + 1 + n + i] = rec[i] | 0;
  HEAP32[Q] = n + rec.length;
}
function mods(e) { return (e.altKey?1:0)|(e.ctrlKey?2:0)|(e.shiftKey?4:0)|(e.metaKey?8:0); }
function at(e) {
  var r = c.getBoundingClientRect();
  return [Math.round((e.clientX - r.left) * 64), Math.round((e.clientY - r.top) * 64)];
}
function chars(t) { var o = []; for (var ch of t) o.push(ch.codePointAt(0)); return o; }
var touchPhase = { pointerdown: 0, pointermove: 1, pointerup: 2, pointercancel: 3 };
function pointer(kind) {
  return function(e) {
    var p = at(e);
    if (e.pointerType === 'touch') {
      push([10, 4, e.pointerId, touchPhase[e.type], p[0], p[1]]);
      e.preventDefault();
      return;
    }
    if (kind === 1) push([1, 3, p[0], p[1], mods(e)]);
    else {
      if (kind === 2) { c.focus(); c.setPointerCapture(e.pointerId); }
      push([kind, 4, p[0], p[1], e.button, mods(e)]);
    }
  };
}
c.addEventListener('pointermove', pointer(1));
c.addEventListener('pointerdown', pointer(2));
c.addEventListener('pointerup', pointer(3));
c.addEventListener('pointercancel', pointer(3));
c.addEventListener('pointerleave', function(e) { if (e.pointerType !== 'touch') push([5, 0]); });
c.addEventListener('contextmenu', function(e) { e.preventDefault(); });
c.addEventListener('wheel', function(e) {
  e.preventDefault();
  var k = e.deltaMode === 0 ? 1 / 50 : e.deltaMode === 1 ? 1 : 3;
  var p = at(e);
  push([4, 5, p[0], p[1], Math.round(-e.deltaX * k * 64), Math.round(-e.deltaY * k * 64), mods(e)]);
}, { passive: false });
function key(kind) {
  return function(e) {
    var k = chars(e.key || ''), d = chars(e.code || '');
    push([kind, 4 + k.length + d.length, mods(e), e.repeat ? 1 : 0, k.length, d.length].concat(k, d));
    var browserKey = e.key === 'F5' || e.key === 'F12' ||
      ((e.ctrlKey || e.metaKey) && /^[rlt]$/i.test(e.key));
    if (!browserKey) e.preventDefault();
  };
}
c.addEventListener('keydown', key(6));
c.addEventListener('keyup', key(7));
c.addEventListener('focus', function() { push([9, 1, 1]); });
c.addEventListener('blur', function() { push([9, 1, 0]); });
function resized() {
  push([8, 3, Math.round(c.clientWidth * 64), Math.round(c.clientHeight * 64),
        Math.round((window.devicePixelRatio || 1) * 64)]);
}
if (window.ResizeObserver) new ResizeObserver(resized).observe(c);
window.addEventListener('resize', resized);
resized();
if (window.matchMedia) {
  var dark = window.matchMedia('(prefers-color-scheme: dark)');
  push([11, 1, dark.matches ? 1 : 0]);
  dark.addEventListener('change', function(e) { push([11, 1, e.matches ? 1 : 0]); });
}
M.rustoloniaBlit = function(ptr, w, h) {
  if (c.width !== w) c.width = w;
  if (c.height !== h) c.height = h;
  ctx.putImageData(new ImageData(new Uint8ClampedArray(HEAPU8.buffer, ptr, w * h * 4), w, h), 0, 0);
};
M.rustoloniaCursor = function(css) { c.style.cursor = css; };
M.rustoloniaTitle = function(t) { document.title = t; };
M.rustoloniaCanvas = c;
M.rustoloniaReady = true;
c.focus();
})();"#;

struct Timer {
    due: Instant,
    task: Box<dyn FnOnce()>,
}

/// The canvas and the window shown in it.
struct View {
    node: NodeId,
    /// Client size in CSS pixels, and the device pixel ratio.
    size: Size,
    scale: f64,
    pointer: Point,
    pointer_inside: bool,
    last_click: Option<(Instant, Point, i32, u32)>,
    pixmap: Option<tiny_skia::Pixmap>,
    /// Straight-alpha RGBA for `putImageData`.
    rgba: Vec<u8>,
    cursor: &'static str,
    title: String,
    hidden: bool,
}

struct Platform {
    view: Option<View>,
    /// The canvas size before a window is shown in it.
    canvas: (Size, f64),
    pending_show: Vec<NodeId>,
    pending_loaded: Vec<NodeId>,
    loaded: HashSet<NodeId>,
    pending_close: Vec<(NodeId, bool)>,
    positions: HashMap<NodeId, (i32, i32)>,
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
    warned_second_window: bool,
}

thread_local! {
    static PLATFORM: RefCell<Platform> = RefCell::new(Platform {
        view: None,
        canvas: (Size::new(800.0, 600.0), 1.0),
        pending_show: Vec::new(),
        pending_loaded: Vec::new(),
        loaded: HashSet::new(),
        pending_close: Vec::new(),
        positions: HashMap::new(),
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
        warned_second_window: false,
    });
    static START: Instant = Instant::now();
    static CARET_ON: Cell<bool> = const { Cell::new(true) };
    static CARET_INTERVAL: Cell<Duration> = const { Cell::new(Duration::from_millis(500)) };
    static SYSTEM_THEME: RefCell<&'static str> = const { RefCell::new("Light") };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static PUMPING: Cell<bool> = const { Cell::new(false) };
}

fn with_platform<R>(f: impl FnOnce(&mut Platform) -> R) -> R {
    PLATFORM.with(|p| f(&mut p.borrow_mut()))
}

fn view_of<R>(window: NodeId, f: impl FnOnce(&View) -> R) -> Option<R> {
    PLATFORM.with(|p| {
        let p = p.try_borrow().ok()?;
        p.view.as_ref().filter(|v| v.node == window).map(f)
    })
}

// ----- public services ---------------------------------------------------------------

/// "Light" or "Dark", as the browser reports `prefers-color-scheme`.
pub fn system_theme_variant() -> &'static str {
    SYSTEM_THEME.with(|t| *t.borrow())
}

/// Asks the frame pump to run on the next animation frame.
pub fn request_update() {
    let _ = PLATFORM.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            p.update_requested = true;
        }
    });
}

/// Seconds since the platform started, for animations.
pub fn animation_time() -> f64 {
    START.with(|s| s.elapsed().as_secs_f64())
}

/// Requests another frame for running animations.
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

thread_local! {
    /// Copy and paste work within the page: the asynchronous browser
    /// clipboard has no synchronous equivalent.
    static CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn clipboard_set_text(text: &str) {
    CLIPBOARD.with(|t| *t.borrow_mut() = Some(text.to_string()));
}

pub fn clipboard_get_text() -> Option<String> {
    CLIPBOARD.with(|t| t.borrow().clone())
}

pub fn clipboard_clear() {
    CLIPBOARD.with(|t| *t.borrow_mut() = None);
}

/// Posts work to the UI thread; it runs on the next animation frame.
pub fn post(task: SendTask) {
    POSTED.lock().unwrap_or_else(|e| e.into_inner()).push(task);
}

/// The page has one thread.
pub fn check_access() -> bool {
    true
}

/// Runs `work`, then `done` with its result on a later frame: the page has
/// no worker threads to run it on.
pub fn run_in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let result = work();
    set_timer(Duration::ZERO, Box::new(move || done(result)));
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

/// Stops the frame loop with `code`.
pub fn shutdown(code: i32) {
    with_platform(|p| p.exit = Some(code));
}

pub fn is_running() -> bool {
    RUNNING.with(|r| r.get())
}

/// Shows `window`: the first window fills the page's view.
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
        match p.view.as_mut() {
            Some(v) if v.node == window => v.hidden = false,
            Some(_) => {
                if !std::mem::replace(&mut p.warned_second_window, true) {
                    eprintln!("rustolonia-core: the browser shows a single view; other windows are not shown");
                }
            }
            None => {
                if !p.pending_show.contains(&window) {
                    p.pending_show.push(window);
                }
            }
        }
    });
    realize_windows();
    request_update();
}

/// Requests `window` to close (raises `Closing`, which may cancel).
pub fn close_window(window: NodeId, programmatic: bool) {
    with_platform(|p| p.pending_close.push((window, programmatic)));
    request_update();
}

pub fn activate_window(window: NodeId) {
    if view_of(window, |_| ()).is_some() {
        run_script("Module.rustoloniaCanvas && Module.rustoloniaCanvas.focus()");
    }
    request_update();
}

/// Hides the view's window without closing it.
pub fn hide_window(window: NodeId) {
    with_platform(|p| {
        p.pending_show.retain(|n| *n != window);
        if let Some(v) = p.view.as_mut().filter(|v| v.node == window) {
            v.hidden = true;
        }
    });
    tree::with_ui(|ui| ui.render_dirty = true);
    request_update();
}

/// The view does not move: the position is recorded and read back.
pub fn set_window_position(window: NodeId, x: i32, y: i32) {
    with_platform(|p| p.positions.insert(window, (x, y)));
}

pub fn window_position(window: NodeId) -> (i32, i32) {
    with_platform(|p| p.positions.get(&window).copied()).unwrap_or_default()
}

pub fn is_window_shown(window: NodeId) -> bool {
    with_platform(|p| {
        p.pending_show.contains(&window)
            || p.view
                .as_ref()
                .is_some_and(|v| v.node == window && !v.hidden)
    })
}

/// Whether `window` has raised `Loaded` and not closed since.
pub fn is_window_loaded(window: NodeId) -> bool {
    with_platform(|p| p.loaded.contains(&window))
}

/// The view's size: the page draws no frame. `None` until it is shown.
pub fn window_frame_size(window: NodeId) -> Option<Size> {
    with_platform(|p| p.view.as_ref().filter(|v| v.node == window).map(|v| v.size))
}

/// The page creates no native windows: no default sizes.
pub fn default_window_sizes() -> Option<(Size, Size)> {
    None
}

/// The page has no native window handles.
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
    request_update();
}

pub fn set_cursor_visible_for(window: NodeId, visible: bool) {
    if view_of(window, |_| ()).is_some() {
        run_script(&format!(
            "Module.rustoloniaCursor && Module.rustoloniaCursor('{}')",
            if visible { "default" } else { "none" }
        ));
    }
}

pub fn window_scale(window: NodeId) -> f64 {
    view_of(window, |v| v.scale).unwrap_or_else(primary_scale)
}

pub fn scale_or_primary(window: NodeId) -> f64 {
    window_scale(window)
}

/// The device pixel ratio.
pub fn primary_scale() -> f64 {
    PLATFORM.with(|p| p.try_borrow().map_or(1.0, |p| p.canvas.1))
}

pub fn window_scale_or_one(window: NodeId) -> f64 {
    view_of(window, |v| v.scale).unwrap_or(1.0)
}

/// The view does not move.
pub fn begin_move_drag(_window: NodeId) {}

/// Starts the frame loop; `started` runs once the canvas exists. Returns at
/// once (the page keeps running), as Avalonia's browser lifetime does.
pub fn run(started: Box<dyn FnOnce()>) -> i32 {
    let queue = QUEUE.0.get() as usize;
    run_script(
        &GLUE
            .replace("__QUEUE__", &queue.to_string())
            .replace("__CAP__", &QUEUE_LEN.to_string()),
    );
    with_platform(|p| p.exit = None);
    RUNNING.with(|r| r.set(true));
    drain_events();
    started();
    tree::flush_effects();
    pump();
    // SAFETY: `frame` lives for the program; without simulating an infinite
    // loop the call returns and the browser calls `frame` on each animation
    // frame.
    unsafe { emscripten_set_main_loop(frame, 0, 0) };
    0
}

extern "C" fn frame() {
    drain_events();
    raise_loaded();
    run_posted();
    pump();
    if let Some(code) = with_platform(|p| p.exit) {
        let _ = code;
        stop();
        return;
    }
    let animating = with_platform(|p| std::mem::take(&mut p.animation_requested));
    let redraw = tree::with_ui(|ui| std::mem::take(&mut ui.render_dirty));
    if redraw || animating {
        render();
    }
}

fn stop() {
    // SAFETY: cancels the loop `run` registered.
    unsafe { emscripten_cancel_main_loop() };
    RUNNING.with(|r| r.set(false));
    let hooks = with_platform(|p| std::mem::take(&mut p.on_exit));
    for h in hooks {
        h();
    }
}

fn set_system_theme(dark: bool) {
    let v: &'static str = if dark { "Dark" } else { "Light" };
    let changed = SYSTEM_THEME.with(|t| std::mem::replace(&mut *t.borrow_mut(), v) != v);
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

fn run_posted() {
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

fn run_due_timers() {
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

/// The keyboard modifiers held now.
pub fn modifiers() -> u32 {
    with_platform(|p| p.modifiers)
}

/// Opens `uri` in a new browser tab. Only absolute URIs with a scheme.
pub fn open_uri(uri: &str) -> bool {
    let has_scheme = uri.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if !has_scheme {
        return false;
    }
    run_script(&format!("window.open({}, '_blank')", js_string(uri)));
    true
}

/// `s` as a JavaScript string literal.
fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The pointer position in `window`, if the pointer is inside it.
pub fn pointer_position(window: NodeId) -> Option<Point> {
    view_of(window, |v| v.pointer_inside.then_some(v.pointer)).flatten()
}

/// The page's view size, in CSS pixels.
pub fn primary_screen_size() -> Size {
    with_platform(|p| p.canvas.0)
}

// ----- frame pump --------------------------------------------------------------------

fn pump() {
    if PUMPING.with(|p| p.replace(true)) {
        return;
    }
    with_platform(|p| p.update_requested = false);
    run_due_timers();
    if crate::anim::is_active() {
        tree::with_ui(crate::anim::tick);
    }
    for _ in 0..16 {
        tree::flush_effects();
        process_closes();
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
        realize_windows();
        layout_view();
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
    sync_view();
    tree::with_ui(|ui| {
        if ui.created_since_gc > 4000 {
            ui.collect_garbage();
        }
    });
    PUMPING.with(|p| p.set(false));
}

/// Shows the first pending window in the canvas.
fn realize_windows() {
    let pending = with_platform(|p| {
        if p.view.is_some() {
            return Vec::new();
        }
        std::mem::take(&mut p.pending_show)
    });
    let mut pending = pending.into_iter();
    let Some(node) = pending.next() else {
        return;
    };
    // Windows shown together with the first stay unshown (single view).
    if pending.next().is_some() {
        with_platform(|p| {
            if !std::mem::replace(&mut p.warned_second_window, true) {
                eprintln!(
                    "rustolonia-core: the browser shows a single view; other windows are not shown"
                );
            }
        });
    }
    let alive = tree::with_ui(|ui| {
        if !ui.exists(node) {
            return false;
        }
        crate::controls::reconcile(ui);
        true
    });
    if !alive {
        return;
    }
    tree::flush_effects();
    let (size, scale) = with_platform(|p| p.canvas);
    let title = tree::with_ui(|ui| ui.get_string(node, p::TITLE));
    with_platform(|p| {
        p.view = Some(View {
            node,
            size,
            scale,
            pointer: Point::default(),
            pointer_inside: false,
            last_click: None,
            pixmap: None,
            rgba: Vec::new(),
            cursor: "default",
            title: String::new(),
            hidden: false,
        });
        p.pending_loaded.push(node);
    });
    set_title(&title);
    crate::layout::set_scale(scale);
    tree::with_ui(|ui| {
        ui.set(node, p::CLIENT_SIZE, Value::Size(size));
        follow_client_size(ui, node, size);
        ui.raise(node, "Opened", EventArgs::None);
        ui.render_dirty = true;
        ui.layout_dirty = true;
        if ui.focus.is_none() {
            ui.set(node, p::IS_ACTIVE, Value::Bool(true));
        }
    });
}

/// Avalonia's `HandleResized`: the window's `Width`/`Height` follow its
/// client size.
fn follow_client_size(ui: &mut tree::Ui, node: NodeId, size: Size) {
    ui.set(node, p::WIDTH, Value::Double(size.width));
    ui.set(node, p::HEIGHT, Value::Double(size.height));
}

fn layout_view() {
    let Some((node, size, scale)) =
        with_platform(|p| p.view.as_ref().map(|v| (v.node, v.size, v.scale)))
    else {
        return;
    };
    crate::layout::set_scale(scale);
    crate::layout::set_screen_area(Some(Rect::from_size(size)));
    tree::with_ui(|ui| {
        if ui.exists(node) {
            crate::layout::update_layout(ui, node, size);
        }
    });
}

/// Keeps the page title on the view's window title.
fn sync_view() {
    let Some(node) = with_platform(|p| p.view.as_ref().map(|v| v.node)) else {
        return;
    };
    let title = tree::with_ui(|ui| ui.exists(node).then(|| ui.get_string(node, p::TITLE)));
    if let Some(title) = title {
        set_title(&title);
    }
}

fn set_title(title: &str) {
    let changed = with_platform(|p| {
        let v = p.view.as_mut()?;
        (v.title != title).then(|| v.title = title.to_string())
    });
    if changed.is_some() && !title.is_empty() {
        run_script(&format!(
            "Module.rustoloniaTitle && Module.rustoloniaTitle({})",
            js_string(title)
        ));
    }
}

/// Raises `Loaded` for the windows opened on an earlier frame.
fn raise_loaded() {
    let opened = with_platform(|p| std::mem::take(&mut p.pending_loaded));
    for node in opened {
        let open = with_platform(|p| {
            let open = p.view.as_ref().is_some_and(|v| v.node == node);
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

fn render() {
    let Some((node, size, scale, hidden)) =
        with_platform(|p| p.view.as_ref().map(|v| (v.node, v.size, v.scale, v.hidden)))
    else {
        return;
    };
    let pw = ((size.width * scale).round() as u32).clamp(1, 1 << 14);
    let ph = ((size.height * scale).round() as u32).clamp(1, 1 << 14);
    let pixmap = with_platform(|p| p.view.as_mut().and_then(|v| v.pixmap.take()))
        .filter(|pm| pm.width() == pw && pm.height() == ph)
        .or_else(|| tiny_skia::Pixmap::new(pw, ph));
    let Some(mut pm) = pixmap else {
        return;
    };
    if hidden {
        pm.fill(tiny_skia::Color::TRANSPARENT);
    } else {
        let caret = caret_visible();
        tree::with_ui(|ui| {
            if ui.exists(node) {
                crate::render::render_window(ui, node, &mut pm, scale as f32, caret);
            }
        });
    }
    with_platform(|p| {
        let Some(v) = p.view.as_mut() else {
            return;
        };
        v.rgba.resize(pm.data().len(), 0);
        for (dst, px) in v.rgba.chunks_exact_mut(4).zip(pm.pixels()) {
            let c = px.demultiply();
            dst.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        run_script(&format!(
            "Module.rustoloniaBlit({},{},{})",
            v.rgba.as_ptr() as usize,
            pw,
            ph
        ));
        v.pixmap = Some(pm);
    });
}

// ----- closing -----------------------------------------------------------------------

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

fn process_closes() {
    let closes = with_platform(|p| std::mem::take(&mut p.pending_close));
    for (node, programmatic) in closes {
        if !tree::with_ui(|ui| ui.exists(node)) || run_closing(node, programmatic) {
            continue;
        }
        destroy_window(node);
        let (mode, main, remaining) = with_platform(|p| {
            (
                p.shutdown_mode,
                p.main_window,
                usize::from(p.view.is_some()) + p.pending_show.len(),
            )
        });
        let exit = match mode {
            SHUTDOWN_ON_LAST_WINDOW_CLOSE => remaining == 0,
            SHUTDOWN_ON_MAIN_WINDOW_CLOSE => main == Some(node),
            _ => false,
        };
        if exit && with_platform(|p| p.exit_requested_handler.clone()).map_or(true, |h| h()) {
            with_platform(|p| {
                if p.exit.is_none() {
                    p.exit = Some(0);
                }
            });
        }
    }
}

fn destroy_window(node: NodeId) {
    crate::window_style::forget(node);
    with_platform(|p| {
        p.positions.remove(&node);
        p.pending_show.retain(|n| *n != node);
        if p.view.as_ref().is_some_and(|v| v.node == node) {
            p.view = None;
        }
    });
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

// ----- input -------------------------------------------------------------------------

/// Takes the queued input records.
fn take_records() -> Vec<i32> {
    // SAFETY: single-threaded; JavaScript writes only between frames.
    let q = unsafe { &mut *QUEUE.0.get() };
    let n = (q[0].max(0) as usize).min(QUEUE_LEN - 1);
    let records = q[1..1 + n].to_vec();
    q[0] = 0;
    records
}

fn drain_events() {
    let records = take_records();
    let mut i = 0;
    while i + 1 < records.len() {
        let kind = records[i];
        let len = records[i + 1].max(0) as usize;
        let Some(payload) = records.get(i + 2..i + 2 + len) else {
            break;
        };
        handle(kind, payload);
        i += 2 + len;
    }
}

fn fixed(v: i32) -> f64 {
    f64::from(v) / FIXED
}

/// The core's button numbers from DOM `MouseEvent.button`.
fn button(dom: i32) -> i32 {
    match dom {
        0 => 0,
        1 => 2,
        2 => 1,
        3 => 3,
        4 => 4,
        _ => 5,
    }
}

fn handle(kind: i32, a: &[i32]) {
    let arg = |i: usize| a.get(i).copied().unwrap_or(0);
    if kind == record::RESIZE {
        resized(
            Size::new(fixed(arg(0)), fixed(arg(1))),
            fixed(arg(2)).max(0.25),
        );
        return;
    }
    if kind == record::THEME {
        set_system_theme(arg(0) != 0);
        return;
    }
    let Some(node) = with_platform(|p| p.view.as_ref().filter(|v| !v.hidden).map(|v| v.node))
    else {
        return;
    };
    match kind {
        record::MOVE => {
            let pos = Point::new(fixed(arg(0)), fixed(arg(1)));
            let mods = arg(2) as u32;
            with_platform(|p| {
                p.modifiers = mods;
                if let Some(v) = p.view.as_mut() {
                    v.pointer = pos;
                    v.pointer_inside = true;
                }
            });
            tree::with_ui(|ui| crate::input::pointer_moved(ui, node, pos, mods));
            update_cursor();
        }
        record::DOWN | record::UP => {
            let pos = Point::new(fixed(arg(0)), fixed(arg(1)));
            let b = button(arg(2));
            let mods = arg(3) as u32;
            with_platform(|p| {
                p.modifiers = mods;
                if let Some(v) = p.view.as_mut() {
                    v.pointer = pos;
                    v.pointer_inside = true;
                }
            });
            if kind == record::DOWN {
                let count = with_platform(|p| {
                    let v = p.view.as_mut()?;
                    let now = Instant::now();
                    let count = match v.last_click {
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
                    v.last_click = Some((now, pos, b, count));
                    Some(count)
                })
                .unwrap_or(1);
                tree::with_ui(|ui| crate::input::pointer_pressed(ui, node, pos, b, mods, count));
            } else {
                tree::with_ui(|ui| crate::input::pointer_released(ui, node, pos, b, mods));
            }
            update_cursor();
        }
        record::WHEEL => {
            let pos = Point::new(fixed(arg(0)), fixed(arg(1)));
            let delta = Point::new(fixed(arg(2)), fixed(arg(3)));
            let mods = arg(4) as u32;
            tree::with_ui(|ui| crate::input::wheel(ui, node, pos, delta, mods));
        }
        record::LEAVE => {
            with_platform(|p| {
                if let Some(v) = p.view.as_mut() {
                    v.pointer_inside = false;
                }
            });
            tree::with_ui(crate::input::pointer_left);
        }
        record::TOUCH => {
            let phase = match arg(1) {
                0 => crate::touch::Phase::Started,
                1 => crate::touch::Phase::Moved,
                2 => crate::touch::Phase::Ended,
                _ => crate::touch::Phase::Cancelled,
            };
            let pos = Point::new(fixed(arg(2)), fixed(arg(3)));
            let now = crate::anim::now();
            tree::with_ui(|ui| crate::touch::touch(ui, node, arg(0) as u64, phase, pos, now));
            update_cursor();
        }
        record::KEY_DOWN | record::KEY_UP => {
            let mods = arg(0) as u32;
            let (key_len, code_len) = (arg(2).max(0) as usize, arg(3).max(0) as usize);
            let text = |from: usize, len: usize| -> String {
                a.get(from..from + len)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|c| char::from_u32(*c as u32))
                    .collect()
            };
            let dom_key = text(4, key_len);
            let dom_code = text(4 + key_len, code_len);
            with_platform(|p| p.modifiers = mods);
            key_event(node, kind == record::KEY_DOWN, mods, &dom_key, &dom_code);
        }
        record::FOCUS => {
            let focused = arg(0) != 0;
            tree::with_ui(|ui| {
                if ui.exists(node) {
                    ui.set(node, p::IS_ACTIVE, Value::Bool(focused));
                    ui.set_pseudo(node, crate::tree::pseudo::ACTIVE, focused);
                    ui.raise(
                        node,
                        if focused { "Activated" } else { "Deactivated" },
                        EventArgs::None,
                    );
                    if !focused {
                        crate::controls::close_popups(ui, node, None);
                    }
                }
            });
        }
        _ => {}
    }
}

fn resized(size: Size, scale: f64) {
    if size.width <= 0.0 || size.height <= 0.0 {
        return;
    }
    let node = with_platform(|p| {
        p.canvas = (size, scale);
        let v = p.view.as_mut()?;
        let rescaled = (v.scale - scale).abs() > f64::EPSILON;
        v.size = size;
        v.scale = scale;
        Some((v.node, rescaled))
    });
    let Some((node, rescaled)) = node else {
        return;
    };
    if rescaled {
        tree::with_ui(|ui| {
            ui.invalidate_all_layout();
            if ui.exists(node) {
                ui.raise(node, "ScalingChanged", EventArgs::None);
            }
        });
        crate::text::clear_cache();
    }
    tree::with_ui(|ui| {
        if ui.exists(node) {
            ui.set(node, p::CLIENT_SIZE, Value::Size(size));
            follow_client_size(ui, node, size);
            ui.raise(
                node,
                "Resized",
                EventArgs::Resized {
                    client_size: size,
                    reason: 0,
                },
            );
            ui.invalidate_measure(node);
            ui.layout_dirty = true;
            ui.render_dirty = true;
        }
    });
    request_update();
}

fn key_event(node: NodeId, down: bool, mods: u32, dom_key: &str, dom_code: &str) {
    let key = map_key(dom_key, dom_code);
    let physical = map_code(dom_code);
    // A printable key's text is the key value itself (one character).
    let symbol = (dom_key.chars().count() == 1).then(|| dom_key.to_string());
    let args = KeyArgs {
        key,
        modifiers: mods,
        text: symbol.clone(),
        physical_key: physical,
        key_symbol: symbol.clone(),
    };
    if down {
        let handled = tree::with_ui(|ui| crate::input::key_down(ui, node, args));
        let ctrl_like = mods & (modifiers::CONTROL | modifiers::META) != 0;
        if !handled && !ctrl_like {
            if let Some(t) = symbol.filter(|t| !t.chars().all(char::is_control)) {
                tree::with_ui(|ui| crate::input::text_input(ui, node, &t));
            }
        }
    } else {
        tree::with_ui(|ui| crate::input::key_up(ui, node, args));
    }
}

fn update_cursor() {
    let css = match crate::input::current_cursor() {
        "Hand" => "pointer",
        "Ibeam" => "text",
        "UpArrow" => "n-resize",
        "SizeWestEast" | "LeftSide" | "RightSide" => "ew-resize",
        "SizeNorthSouth" | "TopSide" | "BottomSide" => "ns-resize",
        "SizeAll" | "DragMove" => "move",
        "DragCopy" => "copy",
        "DragLink" => "alias",
        "Wait" => "wait",
        "Cross" => "crosshair",
        "No" => "not-allowed",
        "Help" => "help",
        "AppStarting" => "progress",
        "TopLeftCorner" | "BottomRightCorner" => "nwse-resize",
        "TopRightCorner" | "BottomLeftCorner" => "nesw-resize",
        "None" => "none",
        _ => "default",
    };
    let changed = with_platform(|p| {
        let v = p.view.as_mut()?;
        (v.cursor != css).then(|| v.cursor = css)
    });
    if changed.is_some() {
        run_script(&format!("Module.rustoloniaCursor('{css}')"));
    }
}

/// Avalonia's `Key` from a DOM `KeyboardEvent.key` and `code`.
fn map_key(key: &str, code: &str) -> i32 {
    let named = map_named(key);
    if named != 0 {
        return named;
    }
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let u = c.to_ascii_uppercase();
        if u.is_ascii_uppercase() {
            return 44 + (u as i32 - 'A' as i32);
        }
        if c.is_ascii_digit() {
            // Keep numpad digits distinct.
            let k = map_code(code);
            if (74..=83).contains(&k) {
                return k;
            }
            return 34 + (c as i32 - '0' as i32);
        }
    }
    map_code(code)
}

/// Named DOM key values (`KeyboardEvent.key`).
fn map_named(key: &str) -> i32 {
    match key {
        "Backspace" => 2,
        "Tab" => 3,
        "Clear" => 5,
        "Enter" => 6,
        "Pause" => 7,
        "CapsLock" => 8,
        "Escape" => 13,
        " " => 18,
        "PageUp" => 19,
        "PageDown" => 20,
        "End" => 21,
        "Home" => 22,
        "ArrowLeft" => 23,
        "ArrowUp" => 24,
        "ArrowRight" => 25,
        "ArrowDown" => 26,
        "Select" => 27,
        "Print" => 28,
        "Execute" => 29,
        "PrintScreen" => 30,
        "Insert" => 31,
        "Delete" => 32,
        "Help" => 33,
        "Meta" | "OS" => 70,
        "ContextMenu" => 72,
        "NumLock" => 114,
        "ScrollLock" => 115,
        "Shift" => 116,
        "Control" => 118,
        "Alt" => 120,
        f if f.len() > 1 && f.starts_with('F') => match f[1..].parse::<i32>() {
            Ok(n @ 1..=24) => 89 + n,
            _ => 0,
        },
        _ => 0,
    }
}

/// Physical keys from DOM `KeyboardEvent.code` (the names winit's
/// `KeyCode` mirrors).
fn map_code(code: &str) -> i32 {
    if let Some(l) = code.strip_prefix("Key") {
        if let [c @ b'A'..=b'Z'] = l.as_bytes() {
            return 44 + i32::from(c - b'A');
        }
    }
    if let Some(d) = code.strip_prefix("Digit") {
        if let [c @ b'0'..=b'9'] = d.as_bytes() {
            return 34 + i32::from(c - b'0');
        }
    }
    if let Some(d) = code.strip_prefix("Numpad") {
        if let [c @ b'0'..=b'9'] = d.as_bytes() {
            return 74 + i32::from(c - b'0');
        }
    }
    if let Some(f) = code.strip_prefix('F') {
        if let Ok(n @ 1..=24) = f.parse::<i32>() {
            return 89 + n;
        }
    }
    match code {
        "Backspace" => 2,
        "Tab" => 3,
        "Enter" | "NumpadEnter" => 6,
        "Pause" => 7,
        "CapsLock" => 8,
        "Escape" => 13,
        "Space" => 18,
        "PageUp" => 19,
        "PageDown" => 20,
        "End" => 21,
        "Home" => 22,
        "ArrowLeft" => 23,
        "ArrowUp" => 24,
        "ArrowRight" => 25,
        "ArrowDown" => 26,
        "PrintScreen" => 30,
        "Insert" => 31,
        "Delete" => 32,
        "MetaLeft" | "OSLeft" => 70,
        "MetaRight" | "OSRight" => 71,
        "ContextMenu" => 72,
        "NumpadMultiply" => 84,
        "NumpadAdd" => 85,
        "NumpadSubtract" => 87,
        "NumpadDecimal" => 88,
        "NumpadDivide" => 89,
        "NumLock" => 114,
        "ScrollLock" => 115,
        "ShiftLeft" => 116,
        "ShiftRight" => 117,
        "ControlLeft" => 118,
        "ControlRight" => 119,
        "AltLeft" => 120,
        "AltRight" => 121,
        "Semicolon" => 140,
        "Equal" => 141,
        "Comma" => 142,
        "Minus" => 143,
        "Period" => 144,
        "Slash" => 145,
        "Backquote" => 146,
        "BracketLeft" => 149,
        "Backslash" => 150,
        "BracketRight" => 151,
        "Quote" => 152,
        "IntlBackslash" => 154,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dom_keys_map_like_the_winit_backend() {
        assert_eq!(map_key("a", "KeyA"), 44);
        assert_eq!(map_key("Z", "KeyZ"), 69);
        assert_eq!(map_key("7", "Numpad7"), 81);
        assert_eq!(map_key("7", "Digit7"), 41);
        assert_eq!(map_key("Enter", "NumpadEnter"), 6);
        assert_eq!(map_key("F5", "F5"), 94);
        assert_eq!(map_key(" ", "Space"), 18);
        assert_eq!(map_key(";", "Semicolon"), 140);
        assert_eq!(js_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
