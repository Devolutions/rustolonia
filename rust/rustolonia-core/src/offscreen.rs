//! Views rendered in memory, for embedding a small UI in something that is
//! not a window: a remote desktop, a game overlay, a test.
//!
//! An [`OffscreenView`] is a `Window` node with a size in device pixels and a
//! scale factor. The embedder feeds it input in device pixels, calls
//! [`OffscreenView::update`] when the UI may have work to do and
//! [`OffscreenView::render`] to bring a caller-owned BGRA buffer up to date.
//! `render` draws only when something changed and returns the rectangles
//! whose pixels differ from what it last delivered, so only those need to be
//! sent on.
//!
//! The UI arena is per thread: create, drive and drop views on one thread,
//! the thread that owns the UI (a view is neither `Send` nor `Sync`). Work posted from other threads
//! ([`crate::platform::post`]) runs in the next `update`; [`set_waker`]
//! learns when there is some.
//!
//! Without the `windowing` feature the core has no event loop and links no
//! windowing or OS code: views are all there is. With it, views and native
//! windows can be used together on the event loop's thread.
//!
//! ```no_run
//! use rustolonia_core::offscreen::{OffscreenView, PointerButton};
//!
//! let mut view = OffscreenView::from_xaml(
//!     r#"<Button xmlns="https://github.com/avaloniaui" Name="Go" Content="Go"/>"#,
//!     200, 40, 1.5,
//! )
//! .unwrap();
//! let go = view.find("Go").unwrap();
//! view.on_click(go, || println!("clicked"));
//! let stride = 200 * 4;
//! let mut pixels = vec![0u8; stride * 40];
//! let damage = view.render(&mut pixels, stride); // the whole view, the first time
//! view.pointer_button(20.0, 20.0, PointerButton::Left, true);
//! view.pointer_button(20.0, 20.0, PointerButton::Left, false); // prints "clicked"
//! let damage = view.render(&mut pixels, stride); // only what changed
//! ```

use crate::geom::{Point, Size};
use crate::platform;
use crate::props::p;
use crate::tree::{self, flush_effects, pseudo, with_ui, EventArgs, KeyArgs, NodeId};
use crate::types::Kind;
use crate::value::Value;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use web_time::{Duration, Instant};

/// A rectangle of device pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(&self) -> u32 {
        self.x + self.width
    }

    pub const fn bottom(&self) -> u32 {
        self.y + self.height
    }

    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The smallest rectangle holding both.
    pub fn union(&self, other: &PixelRect) -> PixelRect {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        PixelRect::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }
}

/// A pointer button, as Avalonia numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    /// The "back" side button (XButton1).
    Back,
    /// The "forward" side button (XButton2).
    Forward,
}

impl PointerButton {
    fn index(self) -> i32 {
        match self {
            PointerButton::Left => 0,
            PointerButton::Right => 1,
            PointerButton::Middle => 2,
            PointerButton::Back => 3,
            PointerButton::Forward => 4,
        }
    }
}

/// Avalonia `Key` values for [`OffscreenView::key_down`]. Letters and digits
/// follow from [`key::A`] and [`key::D0`]; [`key::from_name`] maps names
/// such as `"Enter"`, `"F5"` or `"PageDown"`.
pub mod key {
    pub use crate::input::key::*;

    /// The Avalonia `Key` named `name` (`"Enter"`, `"Left"`, `"F5"`, `"A"`).
    pub fn from_name(name: &str) -> Option<i32> {
        crate::input::key_from_name(name)
    }
}

/// Modifier bits for [`OffscreenView::set_modifiers`].
pub use crate::tree::modifiers;

/// What the registry knows of a view, for the platform functions that take
/// a window node.
struct ViewEntry {
    window: NodeId,
    /// Device-independent size.
    size: Size,
    scale: f64,
    /// Something drawn may have changed since the view last rendered.
    dirty: bool,
    loaded: bool,
    pointer: Option<Point>,
}

thread_local! {
    static VIEWS: RefCell<Vec<ViewEntry>> = const { RefCell::new(Vec::new()) };
}

type Waker = Arc<dyn Fn() + Send + Sync>;

static WAKER: Mutex<Option<Waker>> = Mutex::new(None);

/// Sets a function called, from any thread, when the UI has work for the
/// next [`OffscreenView::update`]: work posted from another thread, a timer
/// set or an update requested. It may run while the UI is borrowed, so it
/// should only signal the embedder's loop.
pub fn set_waker(waker: Option<Arc<dyn Fn() + Send + Sync>>) {
    *WAKER.lock().unwrap_or_else(|e| e.into_inner()) = waker;
}

pub(crate) fn wake_embedder() {
    let waker = WAKER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(w) = waker {
        w();
    }
}

fn with_entry<R>(window: NodeId, f: impl FnOnce(&mut ViewEntry) -> R) -> Option<R> {
    VIEWS
        .try_with(|v| {
            let mut v = v.try_borrow_mut().ok()?;
            v.iter_mut().find(|e| e.window == window).map(f)
        })
        .ok()
        .flatten()
}

/// Marks every view as needing a render: something drawn changed.
pub(crate) fn invalidate_views() {
    let _ = VIEWS.try_with(|v| {
        if let Ok(mut v) = v.try_borrow_mut() {
            for e in v.iter_mut() {
                e.dirty = true;
            }
        }
    });
}

pub(crate) fn is_loaded(window: NodeId) -> bool {
    with_entry(window, |e| e.loaded).unwrap_or(false)
}

pub(crate) fn view_size(window: NodeId) -> Option<Size> {
    with_entry(window, |e| e.size)
}

pub(crate) fn view_scale(window: NodeId) -> Option<f64> {
    with_entry(window, |e| e.scale)
}

pub(crate) fn view_pointer(window: NodeId) -> Option<Point> {
    with_entry(window, |e| e.pointer).flatten()
}

/// Brings the UI up to date: posted work, due timers, animations, then
/// effects, bindings, reconcile and the layout of every view, until nothing
/// is left to do. Views whose drawing changed are marked for rendering.
pub fn settle() {
    platform::claim_ui_thread();
    let _ = platform::take_requests();
    platform::run_posted();
    platform::run_due_timers();
    if crate::anim::is_active() {
        with_ui(crate::anim::tick);
    }
    for _ in 0..16 {
        flush_effects();
        let epoch = crate::data::data_epoch();
        with_ui(|ui| {
            if ui.last_data_epoch != epoch {
                ui.last_data_epoch = epoch;
                ui.bindings_dirty = true;
            }
            crate::controls::reconcile(ui);
        });
        flush_effects();
        layout_views();
        flush_effects();
        let settled = with_ui(|ui| {
            ui.effects.is_empty()
                && !ui.any_style_dirty
                && ui.last_data_epoch == crate::data::data_epoch()
        });
        if settled {
            break;
        }
    }
    raise_loaded();
    let redraw = with_ui(|ui| std::mem::take(&mut ui.render_dirty));
    if redraw {
        invalidate_views();
        platform::request_redraw_windows();
    }
    // What settling asked for again (an animation frame, a binding's
    // update) is left for the next call.
}

fn layout_views() {
    let views: Vec<(NodeId, Size, f64)> = VIEWS.with(|v| {
        v.borrow()
            .iter()
            .map(|e| (e.window, e.size, e.scale))
            .collect()
    });
    for (window, size, scale) in views {
        crate::layout::set_scale(scale);
        crate::layout::set_screen_area(None);
        with_ui(|ui| crate::layout::update_layout(ui, window, size));
    }
}

/// Raises `Loaded` in the views settled for the first time.
fn raise_loaded() {
    let fresh: Vec<NodeId> = VIEWS.with(|v| {
        v.borrow_mut()
            .iter_mut()
            .filter(|e| !e.loaded)
            .map(|e| {
                e.loaded = true;
                e.window
            })
            .collect()
    });
    if fresh.is_empty() {
        return;
    }
    with_ui(|ui| {
        for w in fresh {
            if ui.exists(w) {
                ui.raise_subtree(w, "Loaded");
            }
        }
    });
    flush_effects();
}

/// How long the embedder may wait before calling
/// [`OffscreenView::update`] again: `Some(ZERO)` when work is pending, the
/// time to the next timer (caret blink, tooltip, repeat button), a frame
/// (16 ms) while animations run, and `None` when nothing is scheduled.
pub fn next_wakeup() -> Option<Duration> {
    if platform::has_posted() || platform::has_requests() {
        return Some(Duration::ZERO);
    }
    let frame = crate::anim::is_active().then(|| Duration::from_millis(16));
    let timer = platform::next_timer_due().map(|due| due.saturating_duration_since(Instant::now()));
    match (frame, timer) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// A view rendered in memory. See the [module documentation](self).
pub struct OffscreenView {
    window: NodeId,
    width: u32,
    height: u32,
    scale: f64,
    /// What the last render delivered (premultiplied RGBA).
    front: Option<tiny_skia::Pixmap>,
    /// The frame being drawn, compared with `front`.
    back: Option<tiny_skia::Pixmap>,
    /// The next render delivers the whole view.
    full: bool,
    last_click: Option<(Instant, Point, PointerButton, u32)>,
    max_rects: usize,
    /// The view lives in its thread's UI arena: it must not move threads.
    _thread_bound: PhantomData<*const ()>,
}

const TILE: u32 = 16;

impl OffscreenView {
    /// A view of `width` × `height` device pixels at `scale` device pixels
    /// per device-independent pixel, showing `content`: a `Window`, which
    /// the view then owns, or any other control, which it places in a new
    /// `Window`. Style the window or set its `Background` to change what
    /// shows behind the content.
    pub fn new(content: NodeId, width: u32, height: u32, scale: f64) -> Self {
        let scale = sanitize_scale(scale);
        let (width, height) = (width.max(1), height.max(1));
        let size = logical_size(width, height, scale);
        let window = with_ui(|ui| {
            let window = if ui.kind(content) == Kind::Window {
                content
            } else {
                let w = ui.create("Window");
                ui.set(w, p::CONTENT, Value::Node(content));
                w
            };
            if !ui.windows.contains(&window) {
                ui.windows.push(window);
            }
            let n = ui.node_mut(window);
            n.is_root = true;
            n.window = Some(window);
            ui.set(window, p::CLIENT_SIZE, Value::Size(size));
            ui.set(window, p::IS_ACTIVE, Value::Bool(true));
            ui.set_pseudo(window, pseudo::ACTIVE, true);
            ui.any_style_dirty = true;
            ui.mark_subtree_style_dirty(window);
            ui.bindings_dirty = true;
            ui.layout_dirty = true;
            ui.render_dirty = true;
            window
        });
        VIEWS.with(|v| {
            v.borrow_mut().push(ViewEntry {
                window,
                size,
                scale,
                dirty: true,
                loaded: false,
                pointer: None,
            })
        });
        flush_effects();
        OffscreenView {
            window,
            width,
            height,
            scale,
            front: None,
            back: None,
            full: true,
            last_click: None,
            max_rects: 32,
            _thread_bound: PhantomData,
        }
    }

    /// A view of the control (or `Window`) that `xaml` describes. Relative
    /// resource paths resolve against the asset roots
    /// ([`crate::resources::add_asset_root`]).
    pub fn from_xaml(xaml: &str, width: u32, height: u32, scale: f64) -> Result<Self, String> {
        let ctx = crate::xaml::XamlContext::new(Rc::new(crate::xaml::NoHooks));
        let content = with_ui(|ui| crate::xaml::load(ui, &ctx, xaml))?;
        Ok(Self::new(content, width, height, scale))
    }

    /// The view's `Window` node.
    pub fn window(&self) -> NodeId {
        self.window
    }

    /// The node named `name` (`Name` or `x:Name`) in the view.
    pub fn find(&self, name: &str) -> Option<NodeId> {
        with_ui(|ui| ui.find_name(self.window, name))
    }

    /// The size in device pixels.
    pub fn pixel_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The size in device-independent pixels, which layout works in.
    pub fn size(&self) -> Size {
        logical_size(self.width, self.height, self.scale)
    }

    /// The most rectangles [`Self::render`] returns; more are merged into
    /// their bounding box. 32 by default.
    pub fn set_max_damage_rects(&mut self, max: usize) {
        self.max_rects = max.max(1);
    }

    /// Changes the size or scale. The next render delivers the whole view.
    pub fn resize(&mut self, width: u32, height: u32, scale: f64) {
        let scale = sanitize_scale(scale);
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) && scale == self.scale {
            return;
        }
        let rescaled = scale != self.scale;
        self.width = width;
        self.height = height;
        self.scale = scale;
        self.full = true;
        self.front = None;
        self.back = None;
        let size = self.size();
        with_entry(self.window, |e| {
            e.size = size;
            e.scale = scale;
            e.dirty = true;
        });
        if rescaled {
            crate::text::clear_cache();
        }
        let window = self.window;
        with_ui(|ui| {
            if rescaled {
                ui.invalidate_all_layout();
                ui.raise(window, "ScalingChanged", EventArgs::None);
            }
            ui.set(window, p::CLIENT_SIZE, Value::Size(size));
            ui.raise(
                window,
                "Resized",
                EventArgs::Resized {
                    client_size: size,
                    reason: 0,
                },
            );
            ui.invalidate_measure(window);
            ui.layout_dirty = true;
            ui.render_dirty = true;
        });
        flush_effects();
    }

    /// Settles the UI ([`settle`]) and returns whether the view needs a
    /// render: whether its drawing may have changed since the last one.
    pub fn update(&mut self) -> bool {
        settle();
        self.needs_render()
    }

    /// Whether [`Self::render`] would draw: something drawn changed, or the
    /// whole view is due.
    pub fn needs_render(&self) -> bool {
        self.full || with_entry(self.window, |e| e.dirty).unwrap_or(true)
    }

    /// Makes the next render deliver the whole view, as when the target
    /// buffer lost what earlier renders put there.
    pub fn invalidate(&mut self) {
        self.full = true;
    }

    /// Settles the UI and brings `target`, BGRA rows of `stride` bytes from
    /// the top, up to date with the view. Returns the rectangles that
    /// changed, in device pixels; empty when nothing did, in which case
    /// nothing was drawn. The first render, and the first after
    /// [`Self::resize`] or [`Self::invalidate`], returns the whole view.
    ///
    /// Only the returned rectangles are written: `target` must hold what
    /// the previous render left there. Colors are premultiplied by alpha,
    /// which is opaque unless the window's background is transparent.
    ///
    /// # Panics
    ///
    /// If `target` is too small for the view at `stride`.
    pub fn render(&mut self, target: &mut [u8], stride: usize) -> Vec<PixelRect> {
        let (w, h) = (self.width as usize, self.height as usize);
        assert!(
            stride >= w * 4 && target.len() >= stride * (h - 1) + w * 4,
            "offscreen render target too small for {w}x{h} at stride {stride}"
        );
        settle();
        let dirty = with_entry(self.window, |e| std::mem::take(&mut e.dirty)).unwrap_or(true);
        if !dirty && !self.full && self.front.is_some() {
            return Vec::new();
        }
        if dirty || self.front.is_none() {
            let mut back = match self.back.take() {
                Some(pm) => pm,
                None => tiny_skia::Pixmap::new(self.width, self.height).expect("view size"),
            };
            let caret = platform::caret_visible();
            let scale = self.scale as f32;
            let window = self.window;
            with_ui(|ui| crate::render::render_window(ui, window, &mut back, scale, caret));
            let damage = match (&self.front, self.full) {
                (Some(front), false) => diff(front, &back, self.max_rects),
                _ => vec![PixelRect::new(0, 0, self.width, self.height)],
            };
            self.back = self.front.replace(back);
            self.full = false;
            let front = self.front.as_ref().expect("rendered");
            copy_bgra(front, target, stride, &damage);
            return damage;
        }
        // Nothing changed, but the whole view is due.
        self.full = false;
        let all = vec![PixelRect::new(0, 0, self.width, self.height)];
        copy_bgra(self.front.as_ref().expect("rendered"), target, stride, &all);
        all
    }

    /// Draws the whole view, as it is now, into `target` (BGRA rows of
    /// `stride` bytes from the top), which need not be the buffer
    /// [`Self::render`] keeps up to date: what `render` delivered, and so
    /// the damage it reports next, is unchanged. For screenshots and full
    /// recompositions elsewhere.
    ///
    /// # Panics
    ///
    /// If `target` is too small for the view at `stride`.
    pub fn snapshot(&mut self, target: &mut [u8], stride: usize) {
        let (w, h) = (self.width as usize, self.height as usize);
        assert!(
            stride >= w * 4 && target.len() >= stride * (h - 1) + w * 4,
            "offscreen snapshot target too small for {w}x{h} at stride {stride}"
        );
        settle();
        let mut pm = tiny_skia::Pixmap::new(self.width, self.height).expect("view size");
        let caret = platform::caret_visible();
        let scale = self.scale as f32;
        let window = self.window;
        with_ui(|ui| crate::render::render_window(ui, window, &mut pm, scale, caret));
        copy_bgra(
            &pm,
            target,
            stride,
            &[PixelRect::new(0, 0, self.width, self.height)],
        );
    }

    /// The last rendered frame: premultiplied RGBA, `pixel_size` wide and
    /// high, rows from the top. `None` before the first render.
    pub fn frame_rgba(&self) -> Option<&[u8]> {
        self.front.as_ref().map(|pm| pm.data())
    }

    // ----- input -------------------------------------------------------------------

    fn logical(&self, x: f64, y: f64) -> Point {
        Point::new(x / self.scale, y / self.scale)
    }

    /// Moves the pointer to (`x`, `y`) device pixels: updates hover
    /// (`:pointerover`), drags and the cursor.
    pub fn pointer_move(&mut self, x: f64, y: f64) {
        let pos = self.logical(x, y);
        with_entry(self.window, |e| e.pointer = Some(pos));
        let mods = platform::modifiers();
        let window = self.window;
        with_ui(|ui| crate::input::pointer_moved(ui, window, pos, mods));
        flush_effects();
    }

    /// Presses or releases `button` at (`x`, `y`) device pixels. A release
    /// over the control that was pressed clicks it (raises `Click`). Presses
    /// close together in time and place count as double and triple clicks.
    pub fn pointer_button(&mut self, x: f64, y: f64, button: PointerButton, pressed: bool) {
        let pos = self.logical(x, y);
        let moved = with_entry(self.window, |e| e.pointer != Some(pos)).unwrap_or(true);
        if moved {
            self.pointer_move(x, y);
        }
        let mods = platform::modifiers();
        let window = self.window;
        let b = button.index();
        if pressed {
            let now = Instant::now();
            let count = match self.last_click {
                Some((t, pt, lb, c))
                    if lb == button
                        && now.duration_since(t) < Duration::from_millis(500)
                        && (pt.x - pos.x).abs() < 4.0
                        && (pt.y - pos.y).abs() < 4.0 =>
                {
                    c + 1
                }
                _ => 1,
            };
            self.last_click = Some((now, pos, button, count));
            with_ui(|ui| crate::input::pointer_pressed(ui, window, pos, b, mods, count));
        } else {
            with_ui(|ui| crate::input::pointer_released(ui, window, pos, b, mods));
        }
        flush_effects();
    }

    /// Scrolls by (`delta_x`, `delta_y`) wheel lines at (`x`, `y`) device
    /// pixels; positive `delta_y` scrolls up.
    pub fn pointer_wheel(&mut self, x: f64, y: f64, delta_x: f64, delta_y: f64) {
        let pos = self.logical(x, y);
        with_entry(self.window, |e| e.pointer = Some(pos));
        let mods = platform::modifiers();
        let window = self.window;
        with_ui(|ui| crate::input::wheel(ui, window, pos, Point::new(delta_x, delta_y), mods));
        flush_effects();
    }

    /// The pointer left the view: clears hover and hides tooltips.
    pub fn pointer_leave(&mut self) {
        with_entry(self.window, |e| e.pointer = None);
        with_ui(crate::input::pointer_left);
        flush_effects();
    }

    /// Records the modifier keys held ([`modifiers`] bits), which pointer
    /// and key input carry from then on.
    pub fn set_modifiers(&mut self, modifiers: u32) {
        platform::set_modifiers(modifiers);
    }

    /// A key went down: `key` is an Avalonia `Key` ([`key`]), `text` what
    /// it types, if anything. Returns whether the view used it: a control
    /// or key binding handled it, or its text went into the focused text
    /// box. Text is not typed while Control or Meta is held (Alt+Control,
    /// AltGr, is typing on Windows).
    pub fn key_down(&mut self, key: i32, text: Option<&str>) -> bool {
        let mods = platform::modifiers();
        let window = self.window;
        let args = KeyArgs {
            key,
            modifiers: mods,
            text: text.map(str::to_string),
            physical_key: 0,
            key_symbol: text.map(str::to_string),
        };
        let mut handled = with_ui(|ui| crate::input::key_down(ui, window, args));
        flush_effects();
        let ctrl_like = mods & (modifiers::CONTROL | modifiers::META) != 0
            && !(cfg!(windows) && mods & modifiers::ALT != 0);
        if !handled && !ctrl_like {
            if let Some(t) = text.filter(|t| !t.is_empty() && !t.chars().all(char::is_control)) {
                handled = self.text_input(t);
            }
        }
        handled
    }

    /// A key went up.
    pub fn key_up(&mut self, key: i32) {
        let mods = platform::modifiers();
        let window = self.window;
        let args = KeyArgs {
            key,
            modifiers: mods,
            text: None,
            physical_key: 0,
            key_symbol: None,
        };
        with_ui(|ui| crate::input::key_up(ui, window, args));
        flush_effects();
    }

    /// Types `text` into the focused control, as an IME commit or a typed
    /// character does. Returns whether a control in the view has focus to
    /// take it.
    pub fn text_input(&mut self, text: &str) -> bool {
        let window = self.window;
        let focused = with_ui(|ui| {
            ui.focus
                .is_some_and(|f| ui.exists(f) && ui.window_of(f) == Some(window))
        });
        if !focused {
            return false;
        }
        with_ui(|ui| crate::input::text_input(ui, window, text));
        flush_effects();
        true
    }

    /// Whether the view is the active (focused) window, as when the
    /// embedder's own window or session gains or loses focus. Inactive, it
    /// closes its popups; focus visuals follow `:focus` and `IsActive`.
    pub fn set_active(&mut self, active: bool) {
        let window = self.window;
        with_ui(|ui| {
            if ui.get_bool(window, p::IS_ACTIVE) == active {
                return;
            }
            ui.set(window, p::IS_ACTIVE, Value::Bool(active));
            ui.set_pseudo(window, pseudo::ACTIVE, active);
            ui.raise(
                window,
                if active { "Activated" } else { "Deactivated" },
                EventArgs::None,
            );
            if !active {
                crate::controls::close_popups(ui, window, None);
            }
            ui.render_dirty = true;
        });
        flush_effects();
    }

    /// Moves keyboard focus to `node` (`None` clears it). With `keyboard`,
    /// focus shows as it does from Tab (`:focus-visible`, the focus ring).
    pub fn focus(&mut self, node: Option<NodeId>, keyboard: bool) {
        with_ui(|ui| crate::input::set_focus_ex(ui, node, keyboard));
        flush_effects();
    }

    /// The focused node, if it is in this view.
    pub fn focused(&self) -> Option<NodeId> {
        let window = self.window;
        with_ui(|ui| {
            ui.focus
                .filter(|f| ui.exists(*f) && ui.window_of(*f) == Some(window))
        })
    }

    /// The topmost control under (`x`, `y`) device pixels that takes input.
    pub fn hit_test(&self, x: f64, y: f64) -> Option<NodeId> {
        let pos = self.logical(x, y);
        let window = self.window;
        with_ui(|ui| crate::input::hit_test(ui, window, pos))
    }

    /// The cursor for where the pointer is, as an Avalonia
    /// `StandardCursorType` name (`"Arrow"`, `"Hand"`, `"Ibeam"`, ...).
    pub fn cursor(&self) -> &'static str {
        crate::input::current_cursor()
    }

    /// Whether `node` is under the pointer (`:pointerover`).
    pub fn is_pointer_over(&self, node: NodeId) -> bool {
        with_ui(|ui| ui.exists(node) && ui.has_pseudo(node, pseudo::POINTEROVER))
    }

    /// Whether `node` is pressed (`:pressed`).
    pub fn is_pressed(&self, node: NodeId) -> bool {
        with_ui(|ui| ui.exists(node) && ui.has_pseudo(node, pseudo::PRESSED))
    }

    /// Whether `node` has keyboard focus (`:focus`).
    pub fn is_focused(&self, node: NodeId) -> bool {
        with_ui(|ui| ui.exists(node) && ui.focus == Some(node))
    }

    /// Runs `handler` whenever `node` is clicked (`Click`: buttons, menu
    /// items, by pointer or keyboard). Returns a token for
    /// [`Self::remove_handler`]. The handler runs outside any UI borrow and
    /// may change the UI.
    pub fn on_click(&self, node: NodeId, handler: impl Fn() + 'static) -> u64 {
        self.on_event(node, "Click", move |_| handler())
    }

    /// Runs `handler` for each `event` (`"Click"`, `"PointerPressed"`,
    /// `"GotFocus"`, `"TextChanged"`, ...) raised on `node` or, for routed
    /// events, one of its descendants.
    pub fn on_event(
        &self,
        node: NodeId,
        event: &str,
        handler: impl Fn(&mut tree::RoutedEvent) + 'static,
    ) -> u64 {
        with_ui(|ui| ui.add_handler(node, event, Rc::new(handler)))
    }

    /// Removes a handler added with [`Self::on_click`] or [`Self::on_event`].
    pub fn remove_handler(&self, node: NodeId, token: u64) {
        with_ui(|ui| ui.remove_handler(node, token));
    }
}

impl Drop for OffscreenView {
    fn drop(&mut self) {
        let window = self.window;
        let _ = VIEWS.try_with(|v| {
            if let Ok(mut v) = v.try_borrow_mut() {
                v.retain(|e| e.window != window);
            }
        });
        let _ = tree::try_with_ui(|ui| {
            ui.windows.retain(|w| *w != window);
            if ui.exists(window) {
                if ui
                    .focus
                    .is_some_and(|f| ui.window_of(f) == Some(window) || f == window)
                {
                    ui.focus = None;
                }
                let hover: Vec<NodeId> = ui
                    .hover_path
                    .iter()
                    .copied()
                    .filter(|n| ui.window_of(*n) != Some(window))
                    .collect();
                ui.hover_path = hover;
                ui.raise_subtree(window, "Unloaded");
                ui.destroy(window);
            }
        });
    }
}

fn sanitize_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.25, 16.0)
    } else {
        1.0
    }
}

fn logical_size(width: u32, height: u32, scale: f64) -> Size {
    Size::new(width as f64 / scale, height as f64 / scale)
}

/// The rectangles where `new` differs from `old` (same size): tiles that
/// differ, merged into runs and bands, then tightened to the pixels that
/// changed. More than `max` merge into their bounding box.
fn diff(old: &tiny_skia::Pixmap, new: &tiny_skia::Pixmap, max: usize) -> Vec<PixelRect> {
    let (w, h) = (new.width(), new.height());
    let stride = w as usize * 4;
    let (a, b) = (old.data(), new.data());
    if a == b {
        return Vec::new();
    }
    let cols = w.div_ceil(TILE);
    let rows = h.div_ceil(TILE);
    // Rectangles still growing downwards, by column span, and finished ones.
    let mut open: Vec<PixelRect> = Vec::new();
    let mut done: Vec<PixelRect> = Vec::new();
    let mut dirty = vec![false; cols as usize];
    for ty in 0..rows {
        let y0 = ty * TILE;
        let y1 = (y0 + TILE).min(h);
        dirty.iter_mut().for_each(|d| *d = false);
        for y in y0..y1 {
            let row = y as usize * stride;
            if a[row..row + stride] == b[row..row + stride] {
                continue;
            }
            for (tx, d) in dirty.iter_mut().enumerate() {
                if *d {
                    continue;
                }
                let x0 = tx * TILE as usize * 4;
                let x1 = ((tx + 1) * TILE as usize * 4).min(stride);
                *d = a[row + x0..row + x1] != b[row + x0..row + x1];
            }
        }
        let mut spans = Vec::new();
        let mut tx = 0;
        while tx < cols as usize {
            if !dirty[tx] {
                tx += 1;
                continue;
            }
            let start = tx;
            while tx < cols as usize && dirty[tx] {
                tx += 1;
            }
            let x0 = start as u32 * TILE;
            let x1 = (tx as u32 * TILE).min(w);
            spans.push((x0, x1));
        }
        let mut still_open = Vec::new();
        for r in open.drain(..) {
            match spans
                .iter()
                .position(|&(x0, x1)| x0 == r.x && x1 == r.right())
            {
                Some(i) => {
                    spans.remove(i);
                    still_open.push(PixelRect::new(r.x, r.y, r.width, y1 - r.y));
                }
                None => done.push(r),
            }
        }
        for (x0, x1) in spans {
            still_open.push(PixelRect::new(x0, y0, x1 - x0, y1 - y0));
        }
        open = still_open;
    }
    done.extend(open);
    let mut rects: Vec<PixelRect> = done
        .into_iter()
        .filter_map(|r| tighten(a, b, stride, r))
        .collect();
    rects.sort_by_key(|r| (r.y, r.x));
    if rects.len() > max {
        let all = rects
            .iter()
            .fold(PixelRect::default(), |acc, r| acc.union(r));
        return vec![all];
    }
    rects
}

/// The part of `r` where `a` and `b` differ.
fn tighten(a: &[u8], b: &[u8], stride: usize, r: PixelRect) -> Option<PixelRect> {
    let (mut left, mut right, mut top, mut bottom) = (u32::MAX, 0, u32::MAX, 0);
    for y in r.y..r.bottom() {
        let row = y as usize * stride;
        let x0 = row + r.x as usize * 4;
        let x1 = row + r.right() as usize * 4;
        let (ra, rb) = (&a[x0..x1], &b[x0..x1]);
        if ra == rb {
            continue;
        }
        let px = |i: usize| ra[i * 4..i * 4 + 4] != rb[i * 4..i * 4 + 4];
        let n = r.width as usize;
        let first = (0..n).find(|&i| px(i)).unwrap_or(0);
        let last = (0..n).rev().find(|&i| px(i)).unwrap_or(first);
        left = left.min(r.x + first as u32);
        right = right.max(r.x + last as u32 + 1);
        top = top.min(y);
        bottom = y + 1;
    }
    (top != u32::MAX).then(|| PixelRect::new(left, top, right - left, bottom - top))
}

/// Copies `rects` of `frame` (RGBA) into `target` as BGRA.
fn copy_bgra(frame: &tiny_skia::Pixmap, target: &mut [u8], stride: usize, rects: &[PixelRect]) {
    let src_stride = frame.width() as usize * 4;
    let src = frame.data();
    for r in rects {
        for y in r.y..r.bottom() {
            let s = y as usize * src_stride + r.x as usize * 4;
            let d = y as usize * stride + r.x as usize * 4;
            let n = r.width as usize * 4;
            for (dst, px) in target[d..d + n]
                .chunks_exact_mut(4)
                .zip(src[s..s + n].chunks_exact(4))
            {
                dst[0] = px[2];
                dst[1] = px[1];
                dst[2] = px[0];
                dst[3] = px[3];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixmap(w: u32, h: u32) -> tiny_skia::Pixmap {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.fill(tiny_skia::Color::WHITE);
        pm
    }

    fn set(pm: &mut tiny_skia::Pixmap, x: u32, y: u32) {
        let i = (y * pm.width() + x) as usize * 4;
        pm.data_mut()[i] = 0;
    }

    #[test]
    fn identical_frames_have_no_damage() {
        let a = pixmap(100, 40);
        assert!(diff(&a, &a.clone(), 32).is_empty());
    }

    #[test]
    fn damage_is_tight_around_changed_pixels() {
        let a = pixmap(100, 40);
        let mut b = a.clone();
        set(&mut b, 20, 5);
        set(&mut b, 22, 7);
        set(&mut b, 90, 30);
        let d = diff(&a, &b, 32);
        assert_eq!(
            d,
            vec![PixelRect::new(20, 5, 3, 3), PixelRect::new(90, 30, 1, 1)]
        );
    }

    #[test]
    fn a_change_across_tiles_is_one_rectangle() {
        let a = pixmap(100, 40);
        let mut b = a.clone();
        for x in 10..60 {
            for y in 10..30 {
                set(&mut b, x, y);
            }
        }
        assert_eq!(diff(&a, &b, 32), vec![PixelRect::new(10, 10, 50, 20)]);
    }

    #[test]
    fn too_many_rectangles_merge() {
        let a = pixmap(100, 40);
        let mut b = a.clone();
        set(&mut b, 1, 1);
        set(&mut b, 50, 1);
        set(&mut b, 98, 38);
        assert_eq!(diff(&a, &b, 2), vec![PixelRect::new(1, 1, 98, 38)]);
    }
}
