//! Pointer, keyboard and focus handling: hit testing, pseudo-class state,
//! routed input events and the built-in behavior of controls.

use crate::controls::{self, items, menu, table};
use crate::geom::*;
use crate::layout::{self, absolute_bounds};
use crate::props::{p, Prop};
use crate::text;
use crate::tree::{modifiers, pseudo, EventArgs, KeyArgs, NodeId, PointerArgs, Ui};
use crate::types::Kind;
use crate::value::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Avalonia `Key` values used by the built-in behaviors.
pub mod key {
    pub const BACK: i32 = 2;
    pub const TAB: i32 = 3;
    pub const ENTER: i32 = 6;
    pub const ESCAPE: i32 = 13;
    pub const SPACE: i32 = 18;
    pub const PAGE_UP: i32 = 19;
    pub const PAGE_DOWN: i32 = 20;
    pub const END: i32 = 21;
    pub const HOME: i32 = 22;
    pub const LEFT: i32 = 23;
    pub const UP: i32 = 24;
    pub const RIGHT: i32 = 25;
    pub const DOWN: i32 = 26;
    pub const INSERT: i32 = 31;
    pub const DELETE: i32 = 32;
    pub const D0: i32 = 34;
    pub const A: i32 = 44;
    pub const C: i32 = 46;
    pub const V: i32 = 65;
    pub const X: i32 = 67;
    pub const Y: i32 = 68;
    pub const Z: i32 = 69;
    pub const F1: i32 = 90;
    pub const F4: i32 = 93;
    pub const LEFT_ALT: i32 = 120;
    pub const RIGHT_ALT: i32 = 121;
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Drag {
    None,
    Button,
    Thumb {
        start: Point,
        value: f64,
    },
    Slider,
    /// A slider's thumb, dragged from `start` where the value was `value`.
    SliderThumb {
        start: Point,
        value: f64,
    },
    ScrollThumb {
        vertical: bool,
        start: Point,
        offset: f64,
    },
    TextSelect,
    Splitter {
        start: Point,
    },
    TableResize {
        index: usize,
        start: Point,
        width: f64,
    },
}

struct InputState {
    drag: Drag,
    press_point: Point,
    press_target: Option<NodeId>,
    click_count: u32,
    cursor: &'static str,
    key_bindings: Vec<KeyBinding>,
    pointer: Point,
    tooltip_owner: Option<NodeId>,
    tooltip: Option<NodeId>,
    /// When the last open tool tip closed: another opens without its
    /// `ShowDelay` within `BetweenShowDelay`.
    tooltip_closed: Option<std::time::Instant>,
    /// The next release raises no `Tapped`: a touch hold ended it, and
    /// raised `RightTapped` instead.
    suppress_tap: bool,
}

pub struct KeyBinding {
    pub token: u64,
    pub window: NodeId,
    pub key: i32,
    pub modifiers: u32,
    pub action: Rc<dyn Fn()>,
}

thread_local! {
    static STATE: RefCell<InputState> = RefCell::new(InputState {
        drag: Drag::None,
        press_point: Point::default(),
        press_target: None,
        click_count: 0,
        cursor: "Arrow",
        suppress_tap: false,
        key_bindings: Vec::new(),
        pointer: Point::default(),
        tooltip_owner: None,
        tooltip: None,
        tooltip_closed: None,
    });
}

fn with_state<R>(f: impl FnOnce(&mut InputState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// The cursor the pointer should show (Avalonia `StandardCursorType` name).
/// The keyboard modifiers held now.
pub fn modifiers_down() -> u32 {
    crate::platform::modifiers()
}

pub fn current_cursor() -> &'static str {
    with_state(|s| s.cursor)
}

pub fn add_key_binding(window: NodeId, gesture: &str, action: Rc<dyn Fn()>, token: u64) -> bool {
    let Some((key, mods)) = parse_gesture(gesture) else {
        return false;
    };
    with_state(|s| {
        s.key_bindings.push(KeyBinding {
            token,
            window,
            key,
            modifiers: mods,
            action,
        })
    });
    true
}

pub fn remove_key_binding(token: u64) {
    with_state(|s| s.key_bindings.retain(|b| b.token != token));
}

// ----- gestures ------------------------------------------------------------------

/// Parses `"Ctrl+Shift+O"` into an Avalonia key and modifiers.
pub fn parse_gesture(s: &str) -> Option<(i32, u32)> {
    let mut mods = 0;
    let mut key = None;
    for part in s.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= modifiers::CONTROL,
            "shift" => mods |= modifiers::SHIFT,
            "alt" | "option" => mods |= modifiers::ALT,
            "meta" | "cmd" | "win" | "command" => mods |= modifiers::META,
            "" => {}
            _ => key = key_from_name(part),
        }
    }
    key.map(|k| (k, mods))
}

pub fn key_from_name(name: &str) -> Option<i32> {
    let n = name.trim();
    if n.len() == 1 {
        let c = n.chars().next()?.to_ascii_uppercase();
        if c.is_ascii_uppercase() {
            return Some(key::A + (c as i32 - 'A' as i32));
        }
        if c.is_ascii_digit() {
            return Some(key::D0 + (c as i32 - '0' as i32));
        }
        return match c {
            '+' | '=' => Some(141),
            '-' => Some(143),
            ',' => Some(142),
            '.' => Some(144),
            '/' => Some(145),
            _ => None,
        };
    }
    let lower = n.to_ascii_lowercase();
    if let Some(num) = lower.strip_prefix('f') {
        if let Ok(v) = num.parse::<i32>() {
            if (1..=24).contains(&v) {
                return Some(key::F1 + v - 1);
            }
        }
    }
    if let Some(d) = lower.strip_prefix('d') {
        if let Ok(v) = d.parse::<i32>() {
            if (0..=9).contains(&v) {
                return Some(key::D0 + v);
            }
        }
    }
    Some(match lower.as_str() {
        "enter" | "return" => key::ENTER,
        "escape" | "esc" => key::ESCAPE,
        "space" => key::SPACE,
        "tab" => key::TAB,
        "back" | "backspace" => key::BACK,
        "delete" | "del" => key::DELETE,
        "insert" => key::INSERT,
        "home" => key::HOME,
        "end" => key::END,
        "pageup" | "prior" => key::PAGE_UP,
        "pagedown" | "next" => key::PAGE_DOWN,
        "left" => key::LEFT,
        "right" => key::RIGHT,
        "up" => key::UP,
        "down" => key::DOWN,
        "oemplus" | "add" | "plus" => 141,
        "oemminus" | "subtract" | "minus" => 143,
        "oemcomma" => 142,
        "oemperiod" => 144,
        _ => return None,
    })
}

/// Display form of a gesture (`Ctrl+O`, `⌘O` on macOS).
pub fn format_gesture(s: &str) -> String {
    let Some((k, mods)) = parse_gesture(s) else {
        return s.to_string();
    };
    let mut parts = Vec::new();
    let mac = cfg!(target_os = "macos");
    if mods & modifiers::CONTROL != 0 {
        parts.push(if mac { "⌃" } else { "Ctrl" }.to_string());
    }
    if mods & modifiers::ALT != 0 {
        parts.push(if mac { "⌥" } else { "Alt" }.to_string());
    }
    if mods & modifiers::SHIFT != 0 {
        parts.push(if mac { "⇧" } else { "Shift" }.to_string());
    }
    if mods & modifiers::META != 0 {
        parts.push(if mac { "⌘" } else { "Win" }.to_string());
    }
    parts.push(key_display(k));
    if mac {
        parts.concat()
    } else {
        parts.join("+")
    }
}

fn key_display(k: i32) -> String {
    match k {
        k if (key::A..=key::Z).contains(&k) => ((b'A' + (k - key::A) as u8) as char).to_string(),
        k if (key::D0..key::D0 + 10).contains(&k) => {
            ((b'0' + (k - key::D0) as u8) as char).to_string()
        }
        k if (key::F1..key::F1 + 24).contains(&k) => format!("F{}", k - key::F1 + 1),
        key::ENTER => "Enter".into(),
        key::ESCAPE => "Esc".into(),
        key::DELETE => "Del".into(),
        key::SPACE => "Space".into(),
        key::TAB => "Tab".into(),
        key::BACK => "Backspace".into(),
        141 => "+".into(),
        143 => "-".into(),
        142 => ",".into(),
        144 => ".".into(),
        key::LEFT => "Left".into(),
        key::RIGHT => "Right".into(),
        key::UP => "Up".into(),
        key::DOWN => "Down".into(),
        key::HOME => "Home".into(),
        key::END => "End".into(),
        key::PAGE_UP => "PgUp".into(),
        key::PAGE_DOWN => "PgDn".into(),
        _ => format!("Key{k}"),
    }
}

// ----- hit testing -----------------------------------------------------------------

fn is_hittable_self(ui: &Ui, id: NodeId) -> bool {
    let kind = ui.kind(id);
    if ui.node(id).state.template_root.is_some() {
        return false;
    }
    let has_bg = |prop| ui.get(id, prop).as_brush().is_some();
    match kind {
        Kind::TextBlock
        | Kind::TextBox
        | Kind::Image
        | Kind::PixelSurface
        | Kind::ProgressBar
        | Kind::Slider
        | Kind::ToggleSwitch
        | Kind::ComboBox
        | Kind::ScrollBar
        | Kind::Thumb
        | Kind::GridSplitter
        | Kind::MenuItem
        | Kind::TreeViewItem
        | Kind::Expander
        | Kind::TabItem
        | Kind::NumericUpDown
        | Kind::Window
        | Kind::ListBoxItem
        | Kind::TableViewRow
        | Kind::ComboBoxItem => true,
        Kind::Rectangle
        | Kind::Ellipse
        | Kind::Path
        | Kind::Polygon
        | Kind::Sector
        | Kind::PathIcon => has_bg(p::FILL) || kind == Kind::PathIcon,
        Kind::Line | Kind::Polyline | Kind::Arc => has_bg(p::STROKE),
        _ => has_bg(p::BACKGROUND),
    }
}

/// The topmost hit-testable node at window position `pos`.
pub fn hit_test(ui: &Ui, window: NodeId, pos: Point) -> Option<NodeId> {
    let children: Vec<NodeId> = ui.children(window).to_vec();
    for c in children.into_iter().rev() {
        if let Some(h) = hit_node(ui, c, pos) {
            return Some(h);
        }
    }
    Some(window)
}

fn hit_node(ui: &Ui, id: NodeId, pos: Point) -> Option<NodeId> {
    let node = ui.try_node(id)?;
    if !ui.get_bool(id, p::IS_VISIBLE) || !ui.get_bool(id, p::IS_HIT_TEST_VISIBLE) {
        return None;
    }
    let b = node.bounds;
    let local = into_node(ui, id, pos);
    let inside = local.x >= 0.0 && local.y >= 0.0 && local.x < b.width && local.y < b.height;
    let clips = ui.get_bool(id, p::CLIP_TO_BOUNDS) || node.kind == Kind::OverlayLayer && false;
    if clips && !inside {
        return None;
    }
    let local = into_children(ui, id, local);
    let mut children: Vec<NodeId> = node.children.clone();
    if children
        .iter()
        .any(|c| ui.get(*c, p::ZINDEX).as_i64().unwrap_or(0) != 0)
    {
        children.sort_by_key(|c| ui.get(*c, p::ZINDEX).as_i64().unwrap_or(0));
    }
    for c in children.into_iter().rev() {
        if let Some(h) = hit_node(ui, c, local) {
            return Some(h);
        }
    }
    if inside && node.kind != Kind::OverlayLayer && is_hittable_self(ui, id) {
        return Some(id);
    }
    None
}

/// Position of window point `pos` relative to `id`.
pub fn to_local(ui: &Ui, id: NodeId, pos: Point) -> Point {
    let mut chain = vec![id];
    let mut cur = ui.parent(id);
    while let Some(c) = cur {
        if ui.node(c).is_root {
            break;
        }
        chain.push(c);
        cur = ui.parent(c);
    }
    let mut p = pos;
    for n in chain.iter().rev() {
        p = into_node(ui, *n, p);
        if *n != id {
            p = into_children(ui, *n, p);
        }
    }
    p
}

/// A point in `id`'s parent's space, in `id`'s own space: less its
/// offset, through the inverse of its `RenderTransform`.
fn into_node(ui: &Ui, id: NodeId, p: Point) -> Point {
    let b = ui.node(id).bounds;
    let local = Point::new(p.x - b.x, p.y - b.y);
    match layout::render_transform(ui, id).and_then(|m| m.invert()) {
        Some(inv) => inv.transform(local),
        None => local,
    }
}

/// A point in `id`'s own space, in its children's: through a Viewbox's
/// scale or a `LayoutTransformControl`'s transform.
fn into_children(ui: &Ui, id: NodeId, local: Point) -> Point {
    let node = ui.node(id);
    match node.kind {
        Kind::Viewbox => {
            let b = node.bounds;
            let s = node.state.offset;
            let vp = node.state.viewport;
            let ox = (b.width - vp.width) / 2.0;
            let oy = (b.height - vp.height) / 2.0;
            Point::new(
                (local.x - ox) / s.x.max(1e-9),
                (local.y - oy) / s.y.max(1e-9),
            )
        }
        Kind::LayoutTransform => {
            match layout::layout_transform_children(ui, id).and_then(|m| m.invert()) {
                Some(inv) => inv.transform(local),
                None => local,
            }
        }
        _ => local,
    }
}

/// `id` and its ancestors up to the window (through popup owners).
fn route(ui: &Ui, id: NodeId) -> Vec<NodeId> {
    let mut out = vec![id];
    out.extend(ui.ancestors(id));
    out
}

fn enabled(ui: &Ui, id: NodeId) -> bool {
    !ui.has_pseudo(id, pseudo::DISABLED)
}

// ----- focus ---------------------------------------------------------------------------

pub fn set_focus(ui: &mut Ui, target: Option<NodeId>) {
    set_focus_ex(ui, target, false);
}

pub fn set_focus_ex(ui: &mut Ui, target: Option<NodeId>, keyboard: bool) {
    let old = ui.focus;
    if old == target {
        if let Some(t) = target {
            ui.set_pseudo(t, pseudo::FOCUS_VISIBLE, keyboard);
        }
        return;
    }
    if let Some(o) = old.filter(|o| ui.exists(*o)) {
        ui.set_pseudo(o, pseudo::FOCUS, false);
        ui.set_pseudo(o, pseudo::FOCUS_VISIBLE, false);
        for a in route(ui, o) {
            ui.set_pseudo(a, pseudo::FOCUS_WITHIN, false);
        }
        ui.set(o, p::IS_FOCUSED, Value::Bool(false));
        controls::composite::mask_focus_changed(ui, o, false);
        ui.raise_bubbling(o, "LostFocus", EventArgs::None);
        let clear = match ui.kind(o) {
            Kind::TextBox => ui.get_bool(o, p::CLEAR_SELECTION_ON_LOST_FOCUS),
            Kind::TextBlock => true,
            _ => false,
        };
        if clear {
            ui.node_mut(o).state.selection_anchor = None;
            if ui.kind(o) == Kind::TextBlock {
                sync_block_selection(ui, o);
            } else {
                sync_box_selection(ui, o);
            }
        }
    }
    ui.focus = target;
    if let Some(t) = target {
        ui.set_pseudo(t, pseudo::FOCUS, true);
        ui.set_pseudo(t, pseudo::FOCUS_VISIBLE, keyboard);
        for a in route(ui, t) {
            ui.set_pseudo(a, pseudo::FOCUS_WITHIN, true);
        }
        ui.set(t, p::IS_FOCUSED, Value::Bool(true));
        controls::composite::mask_focus_changed(ui, t, true);
        ui.raise_bubbling(t, "GotFocus", EventArgs::None);
        // `ScrollViewer.BringIntoViewOnFocusChange`.
        if let Some(sv) = ui
            .ancestors(t)
            .into_iter()
            .find(|a| ui.kind(*a) == Kind::ScrollViewer)
        {
            if ui.get_bool(sv, p::BRING_INTO_VIEW_ON_FOCUS_CHANGE) && ui.window_of(t).is_some() {
                layout::bring_into_view(ui, t);
            }
        }
    }
    // Only a focused text box shows a caret: anything else stops its timer, so a blurred box does not keep waking.
    match target.filter(|t| ui.kind(*t) == Kind::TextBox) {
        Some(t) => {
            apply_caret_blink_interval(ui, t);
            crate::platform::reset_caret_blink();
        }
        None => crate::platform::stop_caret_blink(),
    }
    ui.render_dirty = true;
}

thread_local! {
    /// The `TextSearch` term being typed, its items control and when the
    /// last character came.
    static SEARCH: RefCell<(Option<NodeId>, String, f64)> = const { RefCell::new((None, String::new(), 0.0)) };
}

/// Typing into a selecting items control with `IsTextSearchEnabled`
/// selects the first item starting with what was typed in the last second.
fn text_search_input(ui: &mut Ui, target: NodeId, text: &str) {
    if text.chars().all(char::is_control) {
        return;
    }
    let owner = route(ui, target)
        .into_iter()
        .find(|n| items::is_selecting(ui.kind(*n)) && ui.get_bool(*n, p::IS_TEXT_SEARCH_ENABLED));
    let Some(owner) = owner else {
        return;
    };
    let now = crate::platform::animation_time();
    let term = SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        if s.0 != Some(owner) || now - s.2 > 1.0 {
            s.1.clear();
        }
        s.0 = Some(owner);
        s.1.push_str(text);
        s.2 = now;
        s.1.clone()
    });
    if items::text_search(ui, owner, &term) {
        let sel = ui.get_i64(owner, p::SELECTED_INDEX).max(0) as usize;
        items::scroll_index_into_view(ui, owner, sel);
        if let Some(c) = items::container_at(ui, owner, sel) {
            layout::bring_into_view(ui, c);
        }
    }
}

/// Hands the focused text box's `CaretBlinkInterval` (100 ns ticks) to
/// the platform's caret timer.
pub fn apply_caret_blink_interval(ui: &Ui, tb: NodeId) {
    if ui.kind(tb) == Kind::TextBox {
        let ticks = ui.get_i64(tb, p::CARET_BLINK_INTERVAL).max(0) as u64;
        crate::platform::set_caret_blink_interval(std::time::Duration::from_nanos(ticks * 100));
    }
}

/// `Focus()`: focuses `id` when it can take focus (attached, focusable,
/// enabled and visible) and reports whether it now has it.
pub fn try_focus(ui: &mut Ui, id: NodeId, keyboard: bool) -> bool {
    if ui.window_of(id).is_none() || !focusable(ui, id) {
        return false;
    }
    set_focus_ex(ui, Some(id), keyboard);
    ui.focus == Some(id)
}

fn focusable(ui: &Ui, id: NodeId) -> bool {
    // The core draws an expander's header itself: the expander takes the
    // focus Avalonia gives the header's toggle button.
    (ui.get_bool(id, p::FOCUSABLE) || ui.kind(id) == Kind::Expander)
        && enabled(ui, id)
        && ui.get_bool(id, p::IS_VISIBLE)
}

/// A control that passes its focus on to its text box, as Avalonia's
/// AutoCompleteBox and CalendarDatePicker do.
fn focus_delegate(ui: &Ui, id: NodeId) -> Option<NodeId> {
    let ty = ui.type_name(id);
    if !matches!(ty, "AutoCompleteBox" | "CalendarDatePicker") {
        return None;
    }
    ui.find_descendant(id, |ui, n| ui.kind(n) == Kind::TextBox && focusable(ui, n))
}

fn focus_target_from(ui: &Ui, id: NodeId) -> Option<NodeId> {
    let target = route(ui, id).into_iter().find(|n| focusable(ui, *n))?;
    Some(focus_delegate(ui, target).unwrap_or(target))
}

/// The list control (ListBox, TableView, TreeView) `id` is an item of.
fn list_owner(ui: &Ui, id: NodeId) -> Option<NodeId> {
    route(ui, id).into_iter().skip(1).find(|n| {
        matches!(
            ui.kind(*n),
            Kind::ListBox | Kind::TableView | Kind::TreeView
        )
    })
}

/// Focuses `root` if it can take focus, else the first tab stop in it.
pub fn focus_first_in(ui: &mut Ui, root: NodeId) {
    let target = if focusable(ui, root) {
        Some(focus_delegate(ui, root).unwrap_or(root))
    } else {
        tab_order(ui, root).into_iter().next()
    };
    if let Some(t) = target {
        set_focus(ui, Some(t));
    }
}

/// `ShowMode` TransientWithDismissOnPointerMoveAway: a flyout closes once
/// the pointer is more than 100px from it.
fn dismiss_far_flyouts(ui: &mut Ui, window: NodeId, pos: Point) {
    let Some(overlay) = controls::overlay_of(ui, window) else {
        return;
    };
    for root in ui.children(overlay).to_vec() {
        let Some(owner) = ui.node(root).state.popup.filter(|o| ui.exists(*o)) else {
            continue;
        };
        if ui.kind(owner) != Kind::Flyout || ui.get_i64(owner, p::SHOW_MODE) != 2 {
            continue;
        }
        let b = ui.node(root).bounds;
        let near = Rect::new(b.x - 100.0, b.y - 100.0, b.width + 200.0, b.height + 200.0);
        if !near.contains(pos) {
            ui.set_from_ui(owner, p::IS_OPEN, Value::Bool(false));
            controls::update_popup(ui, owner);
        }
    }
}

fn tab_order(ui: &Ui, window: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![window];
    while let Some(n) = stack.pop() {
        if !ui.get_bool(n, p::IS_VISIBLE) {
            continue;
        }
        if n != window
            && focusable(ui, n)
            // A NumericUpDown edits its own text: Avalonia's tab stop is
            // its text box, which the core does not create.
            && (ui.get_bool(n, p::IS_TAB_STOP) || ui.kind(n) == Kind::NumericUpDown)
            && ui.kind(n) != Kind::OverlayLayer
            && focus_delegate(ui, n).is_none()
        {
            out.push(n);
        }
        // Items inside a list are reached with arrow keys.
        if matches!(
            ui.kind(n),
            Kind::ListBox | Kind::TableView | Kind::TreeView | Kind::ComboBox
        ) && n != window
        {
            if focusable(ui, n) {
                continue;
            }
            // `TabNavigation` Once: one stop, at the selected item or the
            // first.
            if ui.kind(n) != Kind::ComboBox {
                let stop = ui
                    .find_descendant(n, |ui, c| {
                        focusable(ui, c) && ui.get_bool(c, p::IS_SELECTED)
                    })
                    .or_else(|| ui.find_descendant(n, |ui, c| focusable(ui, c)));
                if let Some(stop) = stop {
                    out.push(stop);
                }
                continue;
            }
        }
        // Within a container, lower `TabIndex` comes first; equal ones keep
        // their order.
        let mut children = ui.children(n).to_vec();
        children.sort_by_key(|c| ui.get_i64(*c, p::TAB_INDEX));
        stack.extend(children.into_iter().rev());
    }
    out
}

fn move_focus(ui: &mut Ui, window: NodeId, backwards: bool) {
    let order = tab_order(ui, window);
    if order.is_empty() {
        return;
    }
    let current = ui.focus.and_then(|f| {
        order
            .iter()
            .position(|n| *n == f || ui.is_ancestor_or_self(*n, f))
            .or_else(|| {
                // Another item of the list whose stop is in the order.
                let owner = list_owner(ui, f)?;
                order.iter().position(|n| list_owner(ui, *n) == Some(owner))
            })
    });
    let next = match (current, backwards) {
        (None, false) => 0,
        (None, true) => order.len() - 1,
        (Some(i), false) => (i + 1) % order.len(),
        (Some(i), true) => (i + order.len() - 1) % order.len(),
    };
    let target = order[next];
    set_focus_ex(ui, Some(target), true);
    layout::bring_into_view(ui, target);
    if ui.kind(target) == Kind::TextBox {
        let len = layout::display_text(ui, target).chars().count();
        let st = &mut ui.node_mut(target).state;
        st.selection_anchor = Some(0);
        st.caret = len;
        sync_box_selection(ui, target);
    }
}

// ----- pointer -----------------------------------------------------------------------

pub fn pointer_moved(ui: &mut Ui, window: NodeId, pos: Point, mods: u32) {
    dismiss_far_flyouts(ui, window, pos);
    with_state(|s| s.pointer = pos);
    if crate::dnd::pointer_moved(ui, window, pos, mods) {
        return;
    }
    let drag = with_state(|s| s.drag);
    if drag != Drag::None {
        continue_drag(ui, window, pos, drag);
    }
    let hit = if let Some(c) = ui.captured.filter(|c| ui.exists(*c)) {
        // While captured, pointer-over stays on the captured element.
        // A captured pixel surface sees every move, as Avalonia capture does.
        let b = absolute_bounds(ui, c);
        if b.contains(pos) || ui.kind(c) == Kind::PixelSurface {
            Some(c)
        } else {
            hit_test(ui, window, pos)
        }
    } else {
        hit_test(ui, window, pos)
    };
    update_hover(ui, hit);
    update_cursor(ui, hit, drag);
    if let Some(h) = hit {
        ui.raise_bubbling(
            h,
            "PointerMoved",
            EventArgs::Pointer(PointerArgs {
                position: pos,
                modifiers: mods,
                ..Default::default()
            }),
        );
        menu_hover(ui, h);
        tooltip_hover(ui, h, pos);
    }
}

fn update_hover(ui: &mut Ui, hit: Option<NodeId>) {
    let new_path: Vec<NodeId> = match hit {
        Some(h) => {
            let mut v = Vec::new();
            let mut cur = Some(h);
            while let Some(c) = cur {
                v.push(c);
                cur = ui.parent(c).or_else(|| ui.node(c).inheritance_parent);
            }
            v.reverse();
            v
        }
        None => Vec::new(),
    };
    let old_path = std::mem::take(&mut ui.hover_path);
    for o in &old_path {
        if !new_path.contains(o) && ui.exists(*o) {
            ui.set_pseudo(*o, pseudo::POINTEROVER, false);
            ui.set(*o, p::IS_POINTER_OVER, Value::Bool(false));
            ui.raise(*o, "PointerExited", EventArgs::None);
            ui.raise(*o, "PointerLeave", EventArgs::None);
        }
    }
    for n in &new_path {
        if !old_path.contains(n) {
            ui.set_pseudo(*n, pseudo::POINTEROVER, true);
            ui.set(*n, p::IS_POINTER_OVER, Value::Bool(true));
            ui.raise(*n, "PointerEntered", EventArgs::None);
            ui.raise(*n, "PointerEnter", EventArgs::None);
        }
    }
    ui.hover_path = new_path;
}

fn update_cursor(ui: &Ui, hit: Option<NodeId>, drag: Drag) {
    let cursor = match drag {
        Drag::TableResize { .. } => "SizeWestEast",
        Drag::Splitter { .. } => "SizeWestEast",
        Drag::TextSelect => "Ibeam",
        _ => {
            let mut c = "Arrow";
            if let Some(h) = hit {
                for n in route(ui, h) {
                    match ui.get(n, p::CURSOR) {
                        Value::Str(s) => {
                            c = cursor_name(&s);
                            break;
                        }
                        _ => {}
                    }
                    if ui.kind(n) == Kind::TextBox {
                        c = "Ibeam";
                        break;
                    }
                    if ui.kind(n) == Kind::GridSplitter {
                        c = if splitter_is_rows(ui, n) {
                            "SizeNorthSouth"
                        } else {
                            "SizeWestEast"
                        };
                        break;
                    }
                }
            }
            c
        }
    };
    with_state(|s| s.cursor = cursor);
}

/// Avalonia's `StandardCursorType` names, in enum order.
pub const STANDARD_CURSORS: [&str; 24] = [
    "Arrow",
    "Ibeam",
    "Wait",
    "Cross",
    "UpArrow",
    "SizeWestEast",
    "SizeNorthSouth",
    "SizeAll",
    "No",
    "Hand",
    "AppStarting",
    "Help",
    "TopSide",
    "BottomSide",
    "LeftSide",
    "RightSide",
    "TopLeftCorner",
    "TopRightCorner",
    "BottomLeftCorner",
    "BottomRightCorner",
    "DragMove",
    "DragCopy",
    "DragLink",
    "None",
];

/// A standard cursor name as Avalonia's `Cursor.Parse` reads it (ignoring
/// case) and prints it; `None` for text that names no standard cursor.
pub fn standard_cursor(s: &str) -> Option<&'static str> {
    let s = s.trim();
    STANDARD_CURSORS
        .iter()
        .copied()
        .find(|c| c.eq_ignore_ascii_case(s))
}

fn cursor_name(s: &str) -> &'static str {
    standard_cursor(s).unwrap_or("Arrow")
}

/// Keeps the next release from raising `Tapped` (a touch hold ends in
/// `RightTapped` instead).
pub fn suppress_next_tap() {
    with_state(|s| s.suppress_tap = true);
}

/// The last pointer position seen, relative to its window.
pub fn pointer_position() -> Point {
    with_state(|s| s.pointer)
}

pub fn pointer_left(ui: &mut Ui) {
    if ui.captured.is_none() {
        update_hover(ui, None);
    }
    hide_tooltip(ui);
}

pub fn pointer_pressed(
    ui: &mut Ui,
    window: NodeId,
    pos: Point,
    button: i32,
    mods: u32,
    click_count: u32,
) {
    hide_tooltip(ui);
    let Some(target) = hit_test(ui, window, pos) else {
        return;
    };
    controls::split_view_light_dismiss(ui, target);
    // Clicking outside popups closes them; some consume the press.
    if controls::close_popups(ui, window, Some(target)) {
        return;
    }
    with_state(|s| {
        s.press_point = pos;
        s.press_target = Some(target);
        s.click_count = click_count;
    });
    let args = PointerArgs {
        position: pos,
        button,
        modifiers: mods,
        click_count,
        left: button == 0,
        right: button == 1,
        middle: button == 2,
        ..Default::default()
    };
    // Controls that act on a left press mark it handled, as in Avalonia, so
    // a container's PointerPressed handler does not also see a button press.
    let handled_at = (button == 0)
        .then(|| {
            route(ui, target).into_iter().find(|n| {
                enabled(ui, *n)
                    && matches!(
                        ui.kind(*n),
                        Kind::Button
                            | Kind::RepeatButton
                            | Kind::ToggleButton
                            | Kind::CheckBox
                            | Kind::RadioButton
                            | Kind::TextBox
                            | Kind::ComboBox
                    )
            })
        })
        .flatten();
    ui.raise_bubbling_to(
        target,
        "PointerPressed",
        EventArgs::Pointer(args.clone()),
        handled_at,
    );
    if let Some(f) = focus_target_from(ui, target) {
        set_focus(ui, Some(f));
    }
    if button == 1 {
        // Right button: select the row under the pointer, then the context menu.
        select_from(ui, target);
        menu::open_context_menu(ui, target, pos);
        return;
    }
    if button != 0 {
        return;
    }
    press_behavior(ui, window, target, pos, mods, click_count);
}

fn press_behavior(
    ui: &mut Ui,
    window: NodeId,
    target: NodeId,
    pos: Point,
    mods: u32,
    click_count: u32,
) {
    for n in route(ui, target) {
        if !enabled(ui, n) {
            if matches!(
                ui.kind(n),
                Kind::Button
                    | Kind::ToggleButton
                    | Kind::CheckBox
                    | Kind::RadioButton
                    | Kind::MenuItem
            ) {
                return;
            }
            continue;
        }
        let kind = ui.kind(n);
        // A templated slider's track buttons and thumb: Avalonia's Slider
        // handles the press (`TrackPressed`) and the thumb's drag.
        if matches!(kind, Kind::Thumb | Kind::RepeatButton) {
            if let Some(s) = slider_of_part(ui, n) {
                ui.set(s, p::IS_PRESSED, Value::Bool(true));
                if kind == Kind::Thumb {
                    let value = ui.get_f64(s, p::VALUE);
                    start_drag(ui, s, Drag::SliderThumb { start: pos, value });
                } else {
                    set_slider_from_point(ui, s, pos);
                    start_drag(ui, s, Drag::Slider);
                }
                return;
            }
        }
        match kind {
            Kind::Thumb => {
                if ui.get(n, p::NAME).as_str() == Some("PART_Resizer") {
                    if let Some(t) = table::table_of(ui, n) {
                        let index = ui.get_i64(n, p::INDEX).max(0) as usize;
                        let width = table::column_widths(ui, t)
                            .get(index)
                            .copied()
                            .unwrap_or(100.0);
                        start_drag(
                            ui,
                            n,
                            Drag::TableResize {
                                index,
                                start: pos,
                                width,
                            },
                        );
                        return;
                    }
                }
                start_drag(
                    ui,
                    n,
                    Drag::Thumb {
                        start: pos,
                        value: 0.0,
                    },
                );
                ui.raise(n, "DragStarted", EventArgs::None);
                return;
            }
            Kind::GridSplitter => {
                start_drag(ui, n, Drag::Splitter { start: pos });
                return;
            }
            Kind::ScrollViewer => {
                if let Some(d) = scrollbar_hit(ui, n, pos) {
                    start_drag(ui, n, d);
                    if let Drag::ScrollThumb { vertical, .. } = d {
                        jump_scroll_if_track(ui, n, pos, vertical);
                    }
                    return;
                }
            }
            Kind::Slider => {
                set_slider_from_point(ui, n, pos);
                start_drag(ui, n, Drag::Slider);
                return;
            }
            Kind::TextBlock if controls::composite::is(ui, n, "SelectableTextBlock") => {
                let idx = block_index_at(ui, n, pos);
                set_focus(ui, Some(n));
                if click_count >= 2 {
                    select_word(ui, n, idx);
                } else {
                    let st = &mut ui.node_mut(n).state;
                    if mods & modifiers::SHIFT == 0 || st.selection_anchor.is_none() {
                        st.selection_anchor = Some(if mods & modifiers::SHIFT != 0 {
                            st.caret
                        } else {
                            idx
                        });
                    }
                    st.caret = idx;
                    start_drag(ui, n, Drag::TextSelect);
                }
                sync_block_selection(ui, n);
                ui.render_dirty = true;
                return;
            }
            Kind::TextBox => {
                let idx = text_index_at(ui, n, pos);
                if click_count >= 2 {
                    select_word(ui, n, idx);
                } else {
                    let st = &mut ui.node_mut(n).state;
                    if mods & modifiers::SHIFT != 0 {
                        if st.selection_anchor.is_none() {
                            st.selection_anchor = Some(st.caret);
                        }
                    } else {
                        st.selection_anchor = Some(idx);
                    }
                    st.caret = idx;
                    start_drag(ui, n, Drag::TextSelect);
                }
                sync_box_selection(ui, n);
                crate::platform::reset_caret_blink();
                ui.render_dirty = true;
                return;
            }
            Kind::Button
            | Kind::ToggleButton
            | Kind::CheckBox
            | Kind::RadioButton
            | Kind::RepeatButton
            | Kind::ToggleSwitch => {
                ui.set(n, p::IS_PRESSED, Value::Bool(true));
                start_drag(ui, n, Drag::Button);
                if ui.get_i64(n, p::CLICK_MODE) == 1 || kind == Kind::RepeatButton {
                    click(ui, n);
                }
                if kind == Kind::RepeatButton {
                    let delay = ui.get_i64(n, p::DELAY).max(0) as u64;
                    let interval = ui.get_i64(n, p::INTERVAL).max(1) as u64;
                    crate::platform::start_repeat(n, delay, interval);
                }
                return;
            }
            Kind::ComboBox => {
                let open = ui.get_bool(n, p::IS_DROP_DOWN_OPEN);
                ui.set_from_ui(n, p::IS_DROP_DOWN_OPEN, Value::Bool(!open));
                return;
            }
            Kind::ComboBoxItem | Kind::ListBoxItem | Kind::TableViewRow | Kind::TabItem => {
                if let Some(owner) = items::owner_of_container(ui, n) {
                    if ui.kind(owner) == Kind::ComboBox {
                        // Selected on release.
                        start_drag(ui, n, Drag::Button);
                        return;
                    }
                    if matches!(ui.kind(owner), Kind::ListBox) {
                        items::click_select(ui, owner, n, mods);
                    } else {
                        items::select_container(ui, owner, n, true);
                    }
                    if let Some(f) = focus_target_from(ui, owner) {
                        set_focus(ui, Some(f));
                    }
                }
                return;
            }
            Kind::TreeViewItem => {
                let local = to_local(ui, n, pos);
                let hh = layout::tree_header_height(ui, n);
                if local.y > hh {
                    continue;
                }
                let indent = 16.0 * layout::tree_depth(ui, n) as f64;
                let on_chevron = local.x >= indent && local.x < indent + 24.0;
                if on_chevron || click_count >= 2 {
                    if items::item_count(ui, n) > 0 {
                        let e = ui.get_bool(n, p::IS_EXPANDED);
                        ui.set_from_ui(n, p::IS_EXPANDED, Value::Bool(!e));
                    }
                }
                if let Some(tree) = tree_of(ui, n) {
                    items::click_select(ui, tree, n, mods);
                    if let Some(f) = focus_target_from(ui, tree) {
                        set_focus(ui, Some(f));
                    }
                }
                return;
            }
            Kind::Expander => {
                let local = to_local(ui, n, pos);
                let size = ui.node(n).bounds.size();
                if layout::expander_header_rect(ui, n, size).contains(local) {
                    let e = ui.get_bool(n, p::IS_EXPANDED);
                    ui.set_from_ui(n, p::IS_EXPANDED, Value::Bool(!e));
                    return;
                }
            }
            Kind::MenuItem => {
                if menu::is_top_level(ui, n) || items::item_count(ui, n) > 0 {
                    let open = ui.get_bool(n, p::IS_SUB_MENU_OPEN);
                    close_sibling_submenus(ui, n);
                    ui.set(
                        n,
                        p::IS_SUB_MENU_OPEN,
                        Value::Bool(!open && items::item_count(ui, n) > 0),
                    );
                    controls::update_popup(ui, n);
                    if items::item_count(ui, n) == 0 {
                        start_drag(ui, n, Drag::Button);
                    }
                } else {
                    start_drag(ui, n, Drag::Button);
                }
                return;
            }
            Kind::NumericUpDown => {
                let local = to_local(ui, n, pos);
                let b = ui.node(n).bounds;
                let left = ui.get_i64(n, p::BUTTON_SPINNER_LOCATION) == 0;
                let on_spinner = if left {
                    local.x < 32.0
                } else {
                    local.x > b.width - 32.0
                };
                if ui.get_bool(n, p::SHOW_BUTTON_SPINNER) && on_spinner {
                    let up = local.y < b.height / 2.0;
                    step_numeric(ui, n, if up { 1.0 } else { -1.0 });
                }
                return;
            }
            _ => {}
        }
    }
    let _ = window;
}

fn tree_of(ui: &Ui, item: NodeId) -> Option<NodeId> {
    let mut cur = ui.logical_parent(item);
    while let Some(c) = cur {
        if ui.kind(c) == Kind::TreeView {
            return Some(c);
        }
        cur = ui.logical_parent(c);
    }
    None
}

/// Selects the list container under `target` (right-click).
fn select_from(ui: &mut Ui, target: NodeId) {
    for n in route(ui, target) {
        match ui.kind(n) {
            Kind::ListBoxItem | Kind::TableViewRow => {
                if let Some(owner) = items::owner_of_container(ui, n) {
                    items::select_container(ui, owner, n, true);
                }
                return;
            }
            Kind::TreeViewItem => {
                if let Some(tree) = tree_of(ui, n) {
                    items::select_container(ui, tree, n, true);
                }
                return;
            }
            _ => {}
        }
    }
}

fn start_drag(ui: &mut Ui, n: NodeId, d: Drag) {
    ui.captured = Some(n);
    with_state(|s| s.drag = d);
    if let Drag::Thumb { .. } = d {
        ui.node_mut(n).state.drag_origin = Some(with_state(|s| s.press_point));
    }
}

fn continue_drag(ui: &mut Ui, window: NodeId, pos: Point, drag: Drag) {
    let Some(c) = ui.captured.filter(|c| ui.exists(*c)) else {
        with_state(|s| s.drag = Drag::None);
        return;
    };
    let _ = window;
    match drag {
        Drag::Slider => set_slider_from_point(ui, c, pos),
        Drag::SliderThumb { start, value } => drag_slider_thumb(ui, c, start, value, pos),
        Drag::TextSelect if ui.kind(c) == Kind::TextBlock => {
            let idx = block_index_at(ui, c, pos);
            ui.node_mut(c).state.caret = idx;
            sync_block_selection(ui, c);
            ui.render_dirty = true;
        }
        Drag::TextSelect => {
            let idx = text_index_at(ui, c, pos);
            ui.node_mut(c).state.caret = idx;
            sync_box_selection(ui, c);
            ensure_caret_visible(ui, c);
            ui.render_dirty = true;
        }
        Drag::ScrollThumb {
            vertical,
            start,
            offset,
        } => {
            let st = &ui.node(c).state;
            let (extent, viewport) = (st.extent, st.viewport);
            let b = ui.node(c).bounds;
            if vertical {
                let track = b.height - 4.0;
                let (_, len) =
                    crate::render::thumb_geometry(viewport.height, extent.height, 0.0, track);
                let range = (track - len).max(1.0);
                let delta = (pos.y - start.y) / range * (extent.height - viewport.height);
                let target = Point::new(
                    st.offset.x,
                    (offset + delta).clamp(0.0, (extent.height - viewport.height).max(0.0)),
                );
                scroll_thumb_to(ui, c, target);
            } else {
                let track = b.width - 4.0;
                let (_, len) =
                    crate::render::thumb_geometry(viewport.width, extent.width, 0.0, track);
                let range = (track - len).max(1.0);
                let delta = (pos.x - start.x) / range * (extent.width - viewport.width);
                let target = Point::new(
                    (offset + delta).clamp(0.0, (extent.width - viewport.width).max(0.0)),
                    st.offset.y,
                );
                scroll_thumb_to(ui, c, target);
            }
        }
        Drag::Thumb { start, .. } => {
            ui.raise(
                c,
                "DragDelta",
                EventArgs::Pointer(PointerArgs {
                    position: pos,
                    delta: Point::new(pos.x - start.x, pos.y - start.y),
                    ..Default::default()
                }),
            );
        }
        Drag::TableResize {
            index,
            start,
            width,
        } => {
            if let Some(t) = table::table_of(ui, c) {
                table::resize_column(ui, t, index, width + pos.x - start.x);
            }
        }
        Drag::Splitter { start } => {
            // Moves in `DragIncrement` steps; the rest waits for the next move.
            let inc = ui.get_f64(c, p::DRAG_INCREMENT);
            let step = |d: f64| {
                if inc > 0.0 && inc.is_finite() {
                    (d / inc).round() * inc
                } else {
                    d
                }
            };
            let (dx, dy) = (step(pos.x - start.x), step(pos.y - start.y));
            if ui.get_bool(c, p::SHOWS_PREVIEW) {
                // `ShowsPreview`: only the preview moves until release.
                ui.node_mut(c).state.offset = Point::new(dx, dy);
                ui.render_dirty = true;
            } else if dx != 0.0 || dy != 0.0 {
                drag_splitter(ui, c, dx, dy);
                with_state(|s| {
                    s.drag = Drag::Splitter {
                        start: Point::new(start.x + dx, start.y + dy),
                    }
                });
            }
        }
        Drag::Button | Drag::None => {}
    }
}

/// Ends a press without a click or release (a touch that became a pan).
pub fn cancel_press(ui: &mut Ui) {
    with_state(|s| {
        s.drag = Drag::None;
        s.press_target = None;
    });
    crate::platform::stop_repeat();
    if let Some(c) = ui.captured.take().filter(|c| ui.exists(*c)) {
        ui.set(c, p::IS_PRESSED, Value::Bool(false));
        ui.raise(c, "PointerCaptureLost", EventArgs::None);
    }
}

pub fn pointer_released(ui: &mut Ui, window: NodeId, pos: Point, button: i32, mods: u32) {
    if crate::dnd::is_dragging() {
        // The drag owns the release: no click on the source.
        with_state(|s| s.drag = Drag::None);
        if let Some(c) = ui.captured.take().filter(|c| ui.exists(*c)) {
            ui.set(c, p::IS_PRESSED, Value::Bool(false));
        }
        crate::dnd::pointer_released(ui, window, pos, mods);
        return;
    }
    let drag = with_state(|s| std::mem::replace(&mut s.drag, Drag::None));
    let captured = ui.captured.take().filter(|c| ui.exists(*c));
    crate::platform::stop_repeat();
    let target = hit_test(ui, window, pos);
    let args = PointerArgs {
        position: pos,
        button,
        modifiers: mods,
        ..Default::default()
    };
    // A captured pixel surface gets the release wherever it happens.
    let release_at = captured
        .filter(|c| ui.kind(*c) == Kind::PixelSurface)
        .or(target);
    if let Some(t) = release_at {
        ui.raise_bubbling(t, "PointerReleased", EventArgs::Pointer(args.clone()));
    }
    if let Some(c) = captured {
        match drag {
            Drag::Button => {
                ui.set(c, p::IS_PRESSED, Value::Bool(false));
                let over = target.is_some_and(|t| ui.is_ancestor_or_self(c, t));
                if over
                    && ui.get_i64(c, p::CLICK_MODE) != 1
                    && ui.kind(c) != Kind::RepeatButton
                    && button == 0
                {
                    match ui.kind(c) {
                        Kind::ComboBoxItem | Kind::ListBoxItem => {
                            if let Some(owner) = items::owner_of_container(ui, c) {
                                items::select_container(ui, owner, c, true);
                                if ui.kind(owner) == Kind::ComboBox {
                                    ui.set_from_ui(owner, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
                                }
                            }
                        }
                        _ => click(ui, c),
                    }
                }
            }
            Drag::Thumb { .. } => ui.raise(c, "DragCompleted", EventArgs::None),
            Drag::Slider | Drag::SliderThumb { .. } => ui.set(c, p::IS_PRESSED, Value::Bool(false)),
            Drag::ScrollThumb { .. } => {
                if let Some(o) = ui.node_mut(c).state.deferred_offset.take() {
                    layout::set_scroll_offset(ui, c, o);
                }
            }
            Drag::Splitter { .. } if ui.kind(c) == Kind::GridSplitter => {
                let preview = std::mem::take(&mut ui.node_mut(c).state.offset);
                if preview != Point::default() {
                    drag_splitter(ui, c, preview.x, preview.y);
                    ui.render_dirty = true;
                }
            }
            _ => {}
        }
    }
    // Tapped / DoubleTapped, or RightTapped for the right button.
    let press = with_state(|s| (s.press_target, s.press_point, s.click_count));
    let suppress_tap = with_state(|s| std::mem::take(&mut s.suppress_tap));
    if let (Some(t), Some(pt)) = (target, press.0) {
        let moved = (pos.x - press.1.x).abs() > 4.0 || (pos.y - press.1.y).abs() > 4.0;
        let same = t == pt || ui.is_ancestor_or_self(t, pt) || ui.is_ancestor_or_self(pt, t);
        if !moved && same && button == 0 && !suppress_tap {
            ui.raise_bubbling(pt, "Tapped", EventArgs::Pointer(args.clone()));
            if press.2 == 2 {
                ui.raise_bubbling(pt, "DoubleTapped", EventArgs::Pointer(args));
            }
        } else if !moved && same && button == 1 {
            ui.raise_bubbling(pt, "RightTapped", EventArgs::Pointer(args));
        }
    }
    update_hover(ui, target);
    ui.render_dirty = true;
}

pub fn wheel(ui: &mut Ui, window: NodeId, pos: Point, delta: Point, mods: u32) {
    hide_tooltip(ui);
    let Some(target) = hit_test(ui, window, pos) else {
        return;
    };
    ui.raise_bubbling(
        target,
        "PointerWheelChanged",
        EventArgs::Pointer(PointerArgs {
            position: pos,
            delta,
            modifiers: mods,
            ..Default::default()
        }),
    );
    let (dx, dy) = if mods & modifiers::SHIFT != 0 && delta.x == 0.0 {
        (delta.y, 0.0)
    } else {
        (delta.x, delta.y)
    };
    for n in route(ui, target) {
        if ui.kind(n) == Kind::ScrollViewer {
            let step = 50.0;
            if layout::scroll_by_snapped(ui, n, Point::new(-dx * step, -dy * step)) {
                // Re-evaluate hover under the moved content.
                let hit = hit_test(ui, window, pos);
                update_hover(ui, hit);
                return;
            }
            // Without `IsScrollChainingEnabled` the wheel stops here.
            if !ui.get_bool(n, p::IS_SCROLL_CHAINING_ENABLED) {
                return;
            }
        }
        if ui.kind(n) == Kind::NumericUpDown && ui.has_pseudo(n, pseudo::FOCUS) {
            step_numeric(ui, n, dy.signum());
            return;
        }
    }
}

/// A dragged scroll thumb: moves the content, or only the thumb while
/// `IsDeferredScrollingEnabled`.
fn scroll_thumb_to(ui: &mut Ui, sv: NodeId, offset: Point) {
    if ui.get_bool(sv, p::IS_DEFERRED_SCROLLING_ENABLED) {
        ui.node_mut(sv).state.deferred_offset = Some(offset);
        ui.render_dirty = true;
    } else {
        layout::set_scroll_offset(ui, sv, offset);
    }
}

fn scrollbar_hit(ui: &Ui, sv: NodeId, pos: Point) -> Option<Drag> {
    let local = to_local(ui, sv, pos);
    let b = ui.node(sv).bounds;
    let st = &ui.node(sv).state;
    if st.extent.height > st.viewport.height + 0.5 && local.x >= b.width - 12.0 {
        return Some(Drag::ScrollThumb {
            vertical: true,
            start: pos,
            offset: st.offset.y,
        });
    }
    if st.extent.width > st.viewport.width + 0.5 && local.y >= b.height - 12.0 {
        return Some(Drag::ScrollThumb {
            vertical: false,
            start: pos,
            offset: st.offset.x,
        });
    }
    None
}

/// Clicking the scroll track outside the thumb pages toward the pointer.
fn jump_scroll_if_track(ui: &mut Ui, sv: NodeId, pos: Point, vertical: bool) {
    let local = to_local(ui, sv, pos);
    let st = &ui.node(sv).state;
    let b = ui.node(sv).bounds;
    if vertical {
        let (y, len) = crate::render::thumb_geometry(
            st.viewport.height,
            st.extent.height,
            st.offset.y,
            b.height - 4.0,
        );
        if local.y < y || local.y > y + len {
            let page = if local.y < y {
                -st.viewport.height
            } else {
                st.viewport.height
            };
            layout::scroll_by(ui, sv, Point::new(0.0, page));
            let off = ui.node(sv).state.offset.y;
            with_state(|s| {
                s.drag = Drag::ScrollThumb {
                    vertical,
                    start: pos,
                    offset: off,
                }
            });
        }
    } else {
        let (x, len) = crate::render::thumb_geometry(
            st.viewport.width,
            st.extent.width,
            st.offset.x,
            b.width - 4.0,
        );
        if local.x < x || local.x > x + len {
            let page = if local.x < x {
                -st.viewport.width
            } else {
                st.viewport.width
            };
            layout::scroll_by(ui, sv, Point::new(page, 0.0));
            let off = ui.node(sv).state.offset.x;
            with_state(|s| {
                s.drag = Drag::ScrollThumb {
                    vertical,
                    start: pos,
                    offset: off,
                }
            });
        }
    }
}

/// The slider whose template holds `part` (a track button or thumb).
fn slider_of_part(ui: &Ui, part: NodeId) -> Option<NodeId> {
    ui.node(part)
        .templated_parent
        .filter(|s| ui.kind(*s) == Kind::Slider)
}

/// A templated slider's `PART_Track`.
fn slider_track(ui: &Ui, slider: NodeId) -> Option<NodeId> {
    ui.node(slider)
        .state
        .parts
        .get("PART_Track")
        .copied()
        .filter(|t| ui.exists(*t) && ui.kind(*t) == Kind::Track)
}

/// The slider's minimum and maximum, finite.
fn slider_range(ui: &Ui, slider: NodeId) -> (f64, f64) {
    let min = ui.get_f64(slider, p::MINIMUM);
    let max = ui.get_f64(slider, p::MAXIMUM);
    (
        if min.is_finite() { min } else { 0.0 },
        if max.is_finite() { max } else { 100.0 },
    )
}

/// Avalonia's `Track.OnThumbDragDelta` with the slider's snapping: the value
/// moves by the pointer's travel since the drag started, at the track's
/// density (value per pixel).
fn drag_slider_thumb(ui: &mut Ui, slider: NodeId, start: Point, value: f64, pos: Point) {
    let Some(track) = slider_track(ui, slider) else {
        return;
    };
    let size = ui.node(track).bounds.size();
    let (_, thumb, _) = layout::track_lengths(ui, track, size);
    let vertical = ui.get_i64(track, p::ORIENTATION) == 1;
    let remaining = if vertical { size.height } else { size.width } - thumb;
    if remaining <= 0.0 {
        return;
    }
    let (min, max) = slider_range(ui, slider);
    let density = (max - min) / remaining;
    let reversed = ui.get_bool(track, p::IS_DIRECTION_REVERSED);
    let d = if vertical {
        start.y - pos.y
    } else {
        pos.x - start.x
    };
    let d = if reversed { -d } else { d };
    let v = snap_to_tick(ui, slider, value + d * density, min, max);
    ui.set_from_ui(slider, p::VALUE, Value::Double(v.clamp(min, max)));
}

fn set_slider_from_point(ui: &mut Ui, slider: NodeId, pos: Point) {
    if let Some(track) = slider_track(ui, slider) {
        // Avalonia's `Slider.MoveToPoint`: the thumb's centre under the
        // pointer.
        let local = to_local(ui, track, pos);
        let b = ui.node(track).bounds;
        let horizontal = ui.get_i64(track, p::ORIENTATION) == 0;
        let thumb = ui
            .get(track, p::THUMB)
            .as_node()
            .filter(|t| ui.exists(*t))
            .map(|t| {
                let tb = ui.node(t).bounds;
                if horizontal {
                    tb.width
                } else {
                    tb.height
                }
            })
            .unwrap_or(0.0)
            + f64::EPSILON;
        let length = if horizontal { b.width } else { b.height } - thumb;
        let at = if horizontal { local.x } else { local.y };
        let logical = ((at - thumb * 0.5) / length).clamp(0.0, 1.0);
        let reversed = ui.get_bool(slider, p::IS_DIRECTION_REVERSED);
        let invert = if horizontal == reversed { 1.0 } else { 0.0 };
        let (min, max) = slider_range(ui, slider);
        let v = (invert - logical).abs() * (max - min) + min;
        let v = snap_to_tick(ui, slider, v, min, max);
        ui.set_from_ui(slider, p::VALUE, Value::Double(v.clamp(min, max)));
        return;
    }
    let local = to_local(ui, slider, pos);
    let b = ui.node(slider).bounds;
    let horizontal = ui.get_i64(slider, p::ORIENTATION) == 0;
    let frac = if horizontal {
        ((local.x - 10.0) / (b.width - 20.0).max(1.0)).clamp(0.0, 1.0)
    } else {
        1.0 - ((local.y - 10.0) / (b.height - 20.0).max(1.0)).clamp(0.0, 1.0)
    };
    // `IsDirectionReversed`: the maximum is at the start.
    let frac = if ui.get_bool(slider, p::IS_DIRECTION_REVERSED) {
        1.0 - frac
    } else {
        frac
    };
    let min = ui.get_f64(slider, p::MINIMUM);
    let max = ui.get_f64(slider, p::MAXIMUM);
    let (min, max) = (
        if min.is_finite() { min } else { 0.0 },
        if max.is_finite() { max } else { 100.0 },
    );
    let v = snap_to_tick(ui, slider, min + frac * (max - min), min, max);
    ui.set_from_ui(slider, p::VALUE, Value::Double(v.clamp(min, max)));
}

/// A slider's `Ticks`, when set and not empty.
fn ticks(ui: &Ui, slider: NodeId) -> Option<Vec<f64>> {
    match ui.get(slider, p::TICKS) {
        Value::Any(a) => a
            .downcast_ref::<Vec<f64>>()
            .filter(|t| !t.is_empty())
            .cloned(),
        _ => None,
    }
}

/// Avalonia's `Slider.SnapToTick`: the nearer of the ticks (`Ticks`, else
/// multiples of `TickFrequency`) on either side of `v`.
fn snap_to_tick(ui: &Ui, slider: NodeId, v: f64, min: f64, max: f64) -> f64 {
    if !ui.get_bool(slider, p::IS_SNAP_TO_TICK_ENABLED) {
        return v;
    }
    let (mut previous, mut next) = (min, max);
    if let Some(ticks) = ticks(ui, slider) {
        for t in ticks {
            if (t - v).abs() < 1e-9 {
                return v;
            }
            if t < v && t > previous {
                previous = t;
            } else if t > v && t < next {
                next = t;
            }
        }
    } else {
        let f = ui.get_f64(slider, p::TICK_FREQUENCY);
        if f > 0.0 {
            previous = min + ((v - min) / f).round() * f;
            next = (previous + f).min(max);
        } else {
            return v;
        }
    }
    if v >= (previous + next) * 0.5 {
        next
    } else {
        previous
    }
}

/// Avalonia's `Slider.MoveToNextTick`: the next tick past `v` in the
/// direction of `d`, or `v + d` without ticks.
fn next_tick(ui: &Ui, slider: NodeId, v: f64, d: f64) -> f64 {
    if let Some(mut ticks) = ticks(ui, slider) {
        ticks.sort_by(f64::total_cmp);
        let found = if d > 0.0 {
            ticks.iter().copied().find(|t| *t > v + 1e-9)
        } else {
            ticks.iter().rev().copied().find(|t| *t < v - 1e-9)
        };
        return found.unwrap_or(v);
    }
    let f = ui.get_f64(slider, p::TICK_FREQUENCY);
    if f > 0.0 {
        let min = ui.get_f64(slider, p::MINIMUM);
        let k = ((v - min) / f).round() + d.signum();
        return min + k * f;
    }
    v + d
}

fn step_numeric(ui: &mut Ui, n: NodeId, dir: f64) {
    let inc = ui.get_f64(n, p::INCREMENT);
    let inc = if inc.is_finite() && inc > 0.0 {
        inc
    } else {
        1.0
    };
    let v = ui.get_f64(n, p::VALUE);
    let v = if v.is_finite() { v } else { 0.0 };
    let min = ui.get_f64(n, p::MINIMUM);
    let max = ui.get_f64(n, p::MAXIMUM);
    let nv = (v + dir * inc).clamp(
        if min.is_finite() { min } else { f64::MIN },
        if max.is_finite() { max } else { f64::MAX },
    );
    ui.set_from_ui(n, p::VALUE, Value::Double(nv));
    ui.raise(n, "Spinned", EventArgs::None);
}

fn splitter_is_rows(ui: &Ui, s: NodeId) -> bool {
    match ui.get_i64(s, p::RESIZE_DIRECTION) {
        1 => false,
        2 => true,
        _ => {
            let b = ui.node(s).bounds;
            // Auto: horizontal splitters (wider than tall) resize rows.
            ui.get_i64(s, p::HORIZONTAL_ALIGNMENT) == 0 && b.width > b.height
        }
    }
}

fn drag_splitter(ui: &mut Ui, s: NodeId, dx: f64, dy: f64) {
    let Some(grid) = ui.parent(s).filter(|g| ui.kind(*g) == Kind::Grid) else {
        return;
    };
    let rows = splitter_is_rows(ui, s);
    let (defs_prop, index) = if rows {
        (
            p::ROW_DEFINITIONS,
            ui.get(s, p::GRID_ROW).as_i64().unwrap_or(0) as usize,
        )
    } else {
        (
            p::COLUMN_DEFINITIONS,
            ui.get(s, p::GRID_COLUMN).as_i64().unwrap_or(0) as usize,
        )
    };
    let Value::GridLengths(defs) = ui.get(grid, defs_prop) else {
        return;
    };
    let mut defs = (*defs).clone();
    if index >= defs.len() {
        return;
    }
    // Current actual sizes of the neighboring tracks.
    let gb = ui.node(grid).bounds;
    let actual: Vec<f64> = {
        let children: Vec<NodeId> = ui.children(grid).to_vec();
        let mut sizes = vec![0.0f64; defs.len()];
        for c in children {
            let (r, col) = (
                ui.get(c, p::GRID_ROW).as_i64().unwrap_or(0) as usize,
                ui.get(c, p::GRID_COLUMN).as_i64().unwrap_or(0) as usize,
            );
            let span = if rows {
                ui.get(c, p::GRID_ROW_SPAN).as_i64().unwrap_or(1)
            } else {
                ui.get(c, p::GRID_COLUMN_SPAN).as_i64().unwrap_or(1)
            };
            if span != 1 {
                continue;
            }
            let i = if rows { r } else { col };
            if i < sizes.len() {
                let b = ui.node(c).bounds;
                let m = ui.get_thickness(c, p::MARGIN);
                let v = if rows {
                    b.height + m.vertical()
                } else {
                    b.width + m.horizontal()
                };
                sizes[i] = sizes[i].max(v);
            }
        }
        sizes
    };
    let _ = gb;
    let delta = if rows { dy } else { dx };
    // `ResizeBehavior`; BasedOnAlignment resizes the track before a
    // left/top aligned splitter and after a right/bottom aligned one.
    let behavior = match ui.get_i64(s, p::RESIZE_BEHAVIOR) {
        0 => {
            let align = if rows {
                ui.get_i64(s, p::VERTICAL_ALIGNMENT)
            } else {
                ui.get_i64(s, p::HORIZONTAL_ALIGNMENT)
            };
            match align {
                0 => 2,
                2 => 1,
                _ => 3,
            }
        }
        b => b,
    };
    let (a, b) = match behavior {
        1 => (index, index + 1),
        _ if index == 0 => return,
        2 => (index - 1, index),
        _ => (index - 1, index + 1),
    };
    if b >= defs.len() || b >= actual.len() {
        return;
    }
    let total = actual[a] + actual[b];
    let na = (actual[a] + delta).clamp(defs[a].min, total - defs[b].min.max(0.0));
    let nb = (total - na).max(defs[b].min);
    // Keep star tracks proportional; pixel tracks absolute.
    let star_a = defs[a].unit == GridUnit::Star;
    let star_b = defs[b].unit == GridUnit::Star;
    if star_a && star_b {
        let w = defs[a].value + defs[b].value;
        defs[a].value = w * na / total.max(1e-9);
        defs[b].value = w * nb / total.max(1e-9);
    } else {
        if !star_a {
            defs[a] = GridLength {
                value: na,
                unit: GridUnit::Pixel,
                ..defs[a]
            };
        }
        if !star_b {
            defs[b] = GridLength {
                value: nb,
                unit: GridUnit::Pixel,
                ..defs[b]
            };
        }
    }
    ui.set(grid, defs_prop, Value::GridLengths(Rc::new(defs)));
}

// ----- click -------------------------------------------------------------------------------

/// Performs a control's click action.
pub fn click(ui: &mut Ui, id: NodeId) {
    if !enabled(ui, id) {
        return;
    }
    let kind = ui.kind(id);
    match kind {
        Kind::ToggleButton | Kind::CheckBox | Kind::ToggleSwitch => {
            let three = ui.get_bool(id, p::IS_THREE_STATE);
            let next = match ui.get(id, p::IS_CHECKED).as_bool() {
                Some(true) if three => Value::Null,
                Some(true) => Value::Bool(false),
                None => Value::Bool(false),
                Some(false) => Value::Bool(true),
            };
            ui.set_from_ui(id, p::IS_CHECKED, next);
        }
        Kind::RadioButton => {
            if ui.get(id, p::IS_CHECKED).as_bool() != Some(true) {
                ui.set_from_ui(id, p::IS_CHECKED, Value::Bool(true));
            }
        }
        Kind::MenuItem => {
            let toggle = ui.get_i64(id, p::TOGGLE_TYPE);
            if toggle == 1 {
                let c = ui.get(id, p::IS_CHECKED).as_bool() == Some(true);
                ui.set_from_ui(id, p::IS_CHECKED, Value::Bool(!c));
            } else if toggle == 2 {
                ui.set_from_ui(id, p::IS_CHECKED, Value::Bool(true));
            }
            // `StaysOpenOnClick` keeps the menu open.
            if let Some(w) = ui
                .window_of(id)
                .or_else(|| ui.ancestors(id).into_iter().find(|a| ui.node(*a).is_root))
                .filter(|_| !ui.get_bool(id, p::STAYS_OPEN_ON_CLICK))
            {
                controls::close_popups(ui, w, None);
                close_all_submenus(ui, w);
            }
        }
        _ => {}
    }
    ui.raise_bubbling(id, "Click", EventArgs::None);
    controls::composite::clicked(ui, id);
    if let Value::Command(cmd) = ui.get(id, p::COMMAND) {
        let param = ui.get(id, p::COMMAND_PARAMETER);
        ui.defer(move || {
            if cmd.can_execute(&param) {
                cmd.execute(param);
            }
        });
    }
    if let Value::Node(flyout) = ui.get(id, p::FLYOUT) {
        if ui.exists(flyout) {
            ui.set(flyout, p::PLACEMENT_TARGET, Value::Node(id));
            ui.node_mut(flyout).inheritance_parent = Some(id);
            ui.node_mut(flyout).state.at_pointer = false;
            let open = ui.get_bool(flyout, p::IS_OPEN);
            ui.set(flyout, p::IS_OPEN, Value::Bool(!open));
            controls::update_popup(ui, flyout);
        }
    }
}

fn close_sibling_submenus(ui: &mut Ui, item: NodeId) {
    if let Some(owner) = items::owner_of_container(ui, item).or_else(|| ui.logical_parent(item)) {
        for c in items::containers(ui, owner) {
            if c != item && ui.get_bool(c, p::IS_SUB_MENU_OPEN) {
                close_submenu_tree(ui, c);
            }
        }
    }
}

fn close_submenu_tree(ui: &mut Ui, item: NodeId) {
    for c in items::containers(ui, item) {
        if ui.get_bool(c, p::IS_SUB_MENU_OPEN) {
            close_submenu_tree(ui, c);
        }
    }
    ui.set(item, p::IS_SUB_MENU_OPEN, Value::Bool(false));
    controls::update_popup(ui, item);
}

fn close_all_submenus(ui: &mut Ui, window: NodeId) {
    let mut stack = vec![window];
    let mut open = Vec::new();
    while let Some(n) = stack.pop() {
        if ui.kind(n) == Kind::MenuItem && ui.get_bool(n, p::IS_SUB_MENU_OPEN) {
            open.push(n);
        }
        stack.extend(ui.children(n).iter().copied());
    }
    for n in open {
        close_submenu_tree(ui, n);
    }
}

/// Hovering menu items: switches open top-level menus and opens submenus.
fn menu_hover(ui: &mut Ui, hit: NodeId) {
    let Some(item) = route(ui, hit)
        .into_iter()
        .find(|n| ui.kind(*n) == Kind::MenuItem)
    else {
        return;
    };
    if menu::is_top_level(ui, item) {
        let owner = items::owner_of_container(ui, item);
        let any_open = owner.is_some_and(|o| {
            items::containers(ui, o)
                .iter()
                .any(|c| *c != item && ui.get_bool(*c, p::IS_SUB_MENU_OPEN))
        });
        if any_open && !ui.get_bool(item, p::IS_SUB_MENU_OPEN) {
            close_sibling_submenus(ui, item);
            if items::item_count(ui, item) > 0 {
                ui.set(item, p::IS_SUB_MENU_OPEN, Value::Bool(true));
                controls::update_popup(ui, item);
            }
        }
    } else {
        close_sibling_submenus(ui, item);
        if items::item_count(ui, item) > 0
            && !ui.get_bool(item, p::IS_SUB_MENU_OPEN)
            && enabled(ui, item)
        {
            ui.set(item, p::IS_SUB_MENU_OPEN, Value::Bool(true));
            controls::update_popup(ui, item);
        }
    }
}

// ----- tooltips -------------------------------------------------------------------------

fn tooltip_hover(ui: &mut Ui, hit: NodeId, pos: Point) {
    // The nearest control with a tip, unless `ToolTip.ServiceEnabled` is
    // off there or it is disabled without `ToolTip.ShowOnDisabled`.
    let owner = route(ui, hit)
        .into_iter()
        .find(|n| !ui.get(*n, p::TOOLTIP_TIP).is_null())
        .filter(|n| {
            ui.get_bool(*n, p::TOOLTIP_SERVICE_ENABLED)
                && (controls::is_effectively_enabled(ui, *n)
                    || ui.get_bool(*n, p::TOOLTIP_SHOW_ON_DISABLED))
        });
    let current = with_state(|s| s.tooltip_owner);
    if owner == current {
        return;
    }
    hide_tooltip(ui);
    with_state(|s| s.tooltip_owner = owner);
    if let Some(o) = owner {
        let between = ui.get_i64(o, p::TOOLTIP_BETWEEN_SHOW_DELAY).max(0) as u64;
        let recent = with_state(|s| s.tooltip_closed)
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(between));
        let delay = if recent {
            0
        } else {
            ui.get_i64(o, p::TOOLTIP_SHOW_DELAY).max(0) as u64
        };
        crate::platform::set_timer(
            std::time::Duration::from_millis(delay),
            Box::new(move || {
                crate::tree::with_ui(|ui| show_tooltip(ui, o, pos));
            }),
        );
    }
}

/// `ToolTip.IsOpen` set on `owner`: opens or closes its tool tip.
pub fn tooltip_is_open_changed(ui: &mut Ui, owner: NodeId, open: bool) {
    let showing = with_state(|s| s.tooltip.is_some() && s.tooltip_owner == Some(owner));
    if open && !showing {
        if ui.get(owner, p::TOOLTIP_TIP).is_null() {
            return;
        }
        hide_tooltip(ui);
        with_state(|s| s.tooltip_owner = Some(owner));
        let pos = with_state(|s| s.pointer);
        show_tooltip(ui, owner, pos);
    } else if !open && showing {
        hide_tooltip(ui);
    }
}

fn show_tooltip(ui: &mut Ui, owner: NodeId, pos: Point) {
    if with_state(|s| s.tooltip_owner) != Some(owner) || !ui.exists(owner) {
        return;
    }
    let tip = ui.get(owner, p::TOOLTIP_TIP);
    let tt = match &tip {
        Value::Node(n) if ui.kind(*n) == Kind::ToolTip => *n,
        _ => {
            let tt = ui.create("ToolTip");
            ui.set(tt, p::CONTENT, tip.clone());
            tt
        }
    };
    ui.node_mut(tt).inheritance_parent = Some(owner);
    ui.node_mut(tt).logical_parent = Some(owner);
    ui.node_mut(tt).state.offset = pos;
    // The owner's `ToolTip.Placement` and offsets place the tip.
    ui.set(tt, p::PLACEMENT, ui.get(owner, p::TOOLTIP_PLACEMENT));
    ui.set(
        tt,
        p::HORIZONTAL_OFFSET,
        ui.get(owner, p::TOOLTIP_HORIZONTAL_OFFSET),
    );
    ui.set(
        tt,
        p::VERTICAL_OFFSET,
        ui.get(owner, p::TOOLTIP_VERTICAL_OFFSET),
    );
    ui.set(tt, p::IS_OPEN, Value::Bool(true));
    controls::update_popup(ui, tt);
    with_state(|s| s.tooltip = Some(tt));
    if !ui.get_bool(owner, p::TOOLTIP_IS_OPEN) {
        ui.set_from_ui(owner, p::TOOLTIP_IS_OPEN, Value::Bool(true));
    }
    ui.render_dirty = true;
}

fn hide_tooltip(ui: &mut Ui) {
    let (owner, tt) = with_state(|s| (s.tooltip_owner.take(), s.tooltip.take()));
    if let Some(tt) = tt.filter(|t| ui.exists(*t)) {
        with_state(|s| s.tooltip_closed = Some(std::time::Instant::now()));
        ui.set(tt, p::IS_OPEN, Value::Bool(false));
        controls::update_popup(ui, tt);
        if let Some(o) = owner.filter(|o| ui.exists(*o)) {
            if ui.get_bool(o, p::TOOLTIP_IS_OPEN) {
                ui.set_from_ui(o, p::TOOLTIP_IS_OPEN, Value::Bool(false));
            }
        }
    }
}

// ----- keyboard -----------------------------------------------------------------------------

/// Handles a key press; returns true if handled.
pub fn key_down(ui: &mut Ui, window: NodeId, args: KeyArgs) -> bool {
    let target = ui.focus.filter(|f| ui.exists(*f)).unwrap_or(window);
    ui.raise_bubbling(target, "KeyDown", EventArgs::Key(args.clone()));
    let k = args.key;
    if matches!(k, key::LEFT_ALT | key::RIGHT_ALT) {
        show_access_keys(ui, window, true);
    }
    let m = args.modifiers & !(modifiers::SHIFT * 0);
    if k == key::ESCAPE && crate::dnd::is_dragging() {
        crate::dnd::cancel(ui);
        return true;
    }
    // Composite controls (auto-complete, masks, pickers) first.
    if controls::composite::key_down(ui, target, k, m) {
        return true;
    }
    // Text editing first.
    if ui.kind(target) == Kind::TextBox && text_box_key(ui, target, k, m) {
        return true;
    }
    // Window key bindings.
    let bindings: Vec<Rc<dyn Fn()>> = with_state(|s| {
        s.key_bindings
            .iter()
            .filter(|b| b.window == window && b.key == k && b.modifiers == m)
            .map(|b| b.action.clone())
            .collect()
    });
    if !bindings.is_empty() {
        ui.defer(move || {
            for b in bindings {
                b();
            }
        });
        return true;
    }
    // Menu gestures (native menu bar items).
    if let Some(item) = find_gesture_item(ui, window, k, m) {
        click(ui, item);
        return true;
    }
    if access_key(ui, window, k, m) {
        return true;
    }
    // Button hot keys.
    if let Some(b) = ui.find_descendant(window, |ui, n| {
        ui.kind(n).is_button()
            && ui
                .get(n, p::HOT_KEY)
                .as_str()
                .and_then(parse_gesture)
                .is_some_and(|(hk, hm)| hk == k && hm == m)
    }) {
        click(ui, b);
        return true;
    }
    match k {
        key::TAB if m & (modifiers::CONTROL | modifiers::ALT) == 0 => {
            move_focus(ui, window, m & modifiers::SHIFT != 0);
            return true;
        }
        key::ESCAPE => {
            let open = ui
                .node(window)
                .state
                .panel
                .is_some_and(|o| ui.exists(o) && !ui.children(o).is_empty());
            if open {
                controls::close_popups(ui, window, None);
                close_all_submenus(ui, window);
                return true;
            }
            if let Some(c) = ui.find_descendant(window, |ui, n| {
                ui.kind(n).is_button() && ui.get_bool(n, p::IS_CANCEL)
            }) {
                click(ui, c);
                return true;
            }
        }
        key::ENTER => {
            if ui.kind(target).is_button() {
                click(ui, target);
                return true;
            }
            if let Some(d) = ui.find_descendant(window, |ui, n| {
                ui.kind(n).is_button() && ui.get_bool(n, p::IS_DEFAULT)
            }) {
                click(ui, d);
                return true;
            }
        }
        key::SPACE if ui.kind(target).is_button() => {
            click(ui, target);
            return true;
        }
        _ => {}
    }
    // List navigation.
    for n in route(ui, target) {
        match ui.kind(n) {
            Kind::ListBox | Kind::TableView | Kind::ComboBox => {
                let count = items::item_count(ui, n) as i64;
                if ui.kind(n) == Kind::ListBox
                    && k == key::A
                    && m & (modifiers::CONTROL | modifiers::META) != 0
                    && items::selection_mode(ui, n) & items::mode::MULTIPLE != 0
                {
                    items::select_all(ui, n);
                    return true;
                }
                let idx = if ui.kind(n) == Kind::ListBox {
                    items::key_cursor(ui, n)
                } else {
                    ui.get_i64(n, p::SELECTED_INDEX)
                };
                let page = 10;
                let new = match k {
                    key::UP => Some(idx - 1),
                    key::DOWN => Some(idx + 1),
                    key::HOME => Some(0),
                    key::END => Some(count - 1),
                    key::PAGE_UP => Some(idx - page),
                    key::PAGE_DOWN => Some(idx + page),
                    _ => None,
                };
                if ui.kind(n) == Kind::ComboBox {
                    if (k == key::DOWN && m & modifiers::ALT != 0) || k == key::F4 {
                        let open = ui.get_bool(n, p::IS_DROP_DOWN_OPEN);
                        ui.set_from_ui(n, p::IS_DROP_DOWN_OPEN, Value::Bool(!open));
                        return true;
                    }
                    if k == key::ENTER && ui.get_bool(n, p::IS_DROP_DOWN_OPEN) {
                        ui.set_from_ui(n, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
                        return true;
                    }
                }
                // `WrapSelection`: past either end continues at the other.
                let new = match new {
                    Some(i) if ui.get_bool(n, p::WRAP_SELECTION) && count > 0 => {
                        if k == key::UP && i < 0 {
                            Some(count - 1)
                        } else if k == key::DOWN && i >= count {
                            Some(0)
                        } else {
                            Some(i)
                        }
                    }
                    other => other,
                };
                if let Some(new) = new {
                    if count > 0 {
                        if ui.kind(n) == Kind::ListBox {
                            items::key_select(ui, n, new.clamp(0, count - 1), m);
                        } else {
                            items::select_index(ui, n, new.clamp(0, count - 1));
                        }
                        let sel = if ui.kind(n) == Kind::ListBox {
                            items::key_cursor(ui, n).max(0) as usize
                        } else {
                            ui.get_i64(n, p::SELECTED_INDEX).max(0) as usize
                        };
                        items::scroll_index_into_view(ui, n, sel);
                        if let Some(c) = items::container_at(ui, n, sel) {
                            layout::bring_into_view(ui, c);
                        }
                    }
                    return true;
                }
            }
            Kind::TreeView => {
                if tree_key(ui, n, k) {
                    return true;
                }
            }
            Kind::ScrollViewer => {
                let vp = ui.node(n).state.viewport;
                let d = match k {
                    key::PAGE_UP => Some(Point::new(0.0, -vp.height)),
                    key::PAGE_DOWN => Some(Point::new(0.0, vp.height)),
                    key::HOME if m & modifiers::CONTROL != 0 => Some(Point::new(0.0, -1e9)),
                    key::END if m & modifiers::CONTROL != 0 => Some(Point::new(0.0, 1e9)),
                    _ => None,
                };
                if let Some(d) = d {
                    layout::scroll_by(ui, n, d);
                    return true;
                }
            }
            Kind::Slider => {
                let small = ui.get_f64(n, p::SMALL_CHANGE);
                let v = ui.get_f64(n, p::VALUE);
                let d = match k {
                    key::LEFT | key::DOWN => -small,
                    key::RIGHT | key::UP => small,
                    _ => 0.0,
                };
                let d = if ui.get_bool(n, p::IS_DIRECTION_REVERSED) {
                    -d
                } else {
                    d
                };
                if d != 0.0 {
                    let min = ui.get_f64(n, p::MINIMUM);
                    let max = ui.get_f64(n, p::MAXIMUM);
                    let nv = if ui.get_bool(n, p::IS_SNAP_TO_TICK_ENABLED) {
                        next_tick(ui, n, v, d)
                    } else {
                        v + d
                    };
                    ui.set_from_ui(n, p::VALUE, Value::Double(nv.clamp(min, max)));
                    return true;
                }
            }
            // `KeyboardIncrement`: arrows move a focused splitter.
            Kind::GridSplitter => {
                let inc = ui.get_f64(n, p::KEYBOARD_INCREMENT);
                let rows = splitter_is_rows(ui, n);
                let d = match k {
                    key::LEFT if !rows => Some((-inc, 0.0)),
                    key::RIGHT if !rows => Some((inc, 0.0)),
                    key::UP if rows => Some((0.0, -inc)),
                    key::DOWN if rows => Some((0.0, inc)),
                    _ => None,
                };
                if let Some((dx, dy)) = d {
                    drag_splitter(ui, n, dx, dy);
                    return true;
                }
            }
            Kind::NumericUpDown => match k {
                key::UP => {
                    step_numeric(ui, n, 1.0);
                    return true;
                }
                key::DOWN => {
                    step_numeric(ui, n, -1.0);
                    return true;
                }
                _ => {}
            },
            _ => {}
        }
    }
    false
}

fn tree_key(ui: &mut Ui, tree: NodeId, k: i32) -> bool {
    let visible: Vec<NodeId> = {
        let mut out = Vec::new();
        fn walk(ui: &Ui, owner: NodeId, out: &mut Vec<NodeId>) {
            for c in items::containers(ui, owner) {
                out.push(c);
                if ui.get_bool(c, p::IS_EXPANDED) {
                    walk(ui, c, out);
                }
            }
        }
        walk(ui, tree, &mut out);
        out
    };
    let current = visible.iter().position(|c| ui.get_bool(*c, p::IS_SELECTED));
    let pick = |i: usize| visible.get(i).copied();
    let target = match k {
        key::UP => current
            .and_then(|i| i.checked_sub(1))
            .and_then(pick)
            .or_else(|| pick(0)),
        key::DOWN => current.map(|i| i + 1).and_then(pick).or_else(|| {
            if current.is_none() {
                pick(0)
            } else {
                None
            }
        }),
        key::RIGHT | key::LEFT => {
            if let Some(c) = current.and_then(pick) {
                let expand = k == key::RIGHT;
                if items::item_count(ui, c) > 0 && ui.get_bool(c, p::IS_EXPANDED) != expand {
                    ui.set_from_ui(c, p::IS_EXPANDED, Value::Bool(expand));
                    return true;
                }
            }
            None
        }
        key::ENTER | key::SPACE => {
            if let Some(c) = current.and_then(pick) {
                let e = ui.get_bool(c, p::IS_EXPANDED);
                ui.set_from_ui(c, p::IS_EXPANDED, Value::Bool(!e));
                return true;
            }
            None
        }
        _ => return false,
    };
    if let Some(t) = target {
        items::select_container(ui, tree, t, true);
        layout::bring_into_view(ui, t);
        return true;
    }
    false
}

/// Underlines access keys in `window` (while Alt is held), or stops.
fn show_access_keys(ui: &mut Ui, window: NodeId, show: bool) {
    if ui.exists(window) && ui.get_bool(window, p::SHOW_ACCESS_KEY) != show {
        ui.set(window, p::SHOW_ACCESS_KEY, Value::Bool(show));
        ui.render_dirty = true;
    }
}

/// The character an access key `k` types: a letter or a digit.
fn access_char(k: i32) -> Option<char> {
    match k {
        key::A..=key::Z => char::from_u32('a' as u32 + (k - key::A) as u32),
        key::D0..=43 => char::from_u32('0' as u32 + (k - key::D0) as u32),
        _ => None,
    }
}

/// The innermost open submenu of `window`'s menus.
fn open_submenu(ui: &Ui, window: NodeId) -> Option<NodeId> {
    let mut open = ui.find_descendant(window, |ui, n| {
        ui.kind(n) == Kind::MenuItem && ui.get_bool(n, p::IS_SUB_MENU_OPEN)
    })?;
    loop {
        let next = items::items_of(ui, open).and_then(|l| {
            (0..l.len()).find_map(|i| match l.get(i) {
                Value::Node(n)
                    if ui.exists(n)
                        && ui.kind(n) == Kind::MenuItem
                        && ui.get_bool(n, p::IS_SUB_MENU_OPEN) =>
                {
                    Some(n)
                }
                _ => None,
            })
        });
        match next {
            Some(n) => open = n,
            None => return Some(open),
        }
    }
}

/// The first visible access text under `roots` whose access key is `ch`.
/// A menu item is searched in its header only: its items show in its
/// submenu.
fn find_access_text(ui: &Ui, roots: &[NodeId], ch: char) -> Option<NodeId> {
    let mut stack: Vec<NodeId> = roots.iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        if !ui.exists(n) || !ui.get_bool(n, p::IS_VISIBLE) {
            continue;
        }
        if menu::is_access_text(ui, n)
            && menu::access_key_of(&ui.get_string(n, p::TEXT))
                .is_some_and(|k| k.to_lowercase().eq(ch.to_lowercase()))
        {
            return Some(n);
        }
        if ui.kind(n) == Kind::MenuItem {
            stack.extend(ui.node(n).state.header_child);
        } else {
            stack.extend(ui.children(n).iter().rev().copied());
        }
    }
    None
}

/// Avalonia's access keys: Alt+key, or the key alone while a menu is open,
/// activates the element whose access text has that key: it opens a menu,
/// clicks a menu item or button, or focuses a label's target or the
/// element.
fn access_key(ui: &mut Ui, window: NodeId, k: i32, m: u32) -> bool {
    let Some(ch) = access_char(k) else {
        return false;
    };
    let roots: Vec<NodeId> = match (open_submenu(ui, window), m) {
        (Some(item), 0) => items::items_of(ui, item)
            .map(|l| {
                (0..l.len())
                    .filter_map(|i| match l.get(i) {
                        Value::Node(n) => Some(n),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        (_, modifiers::ALT) => vec![window],
        _ => return false,
    };
    let Some(text) = find_access_text(ui, &roots, ch) else {
        return false;
    };
    let Some(target) = ui.ancestors(text).into_iter().find(|a| {
        let kind = ui.kind(*a);
        kind == Kind::MenuItem
            || kind.is_button()
            || crate::types::is_a(ui.node(*a).ty, "Label")
            || focusable(ui, *a)
    }) else {
        return false;
    };
    if !enabled(ui, target) {
        return false;
    }
    let kind = ui.kind(target);
    if kind == Kind::MenuItem && items::item_count(ui, target) > 0 {
        close_sibling_submenus(ui, target);
        ui.set(target, p::IS_SUB_MENU_OPEN, Value::Bool(true));
        controls::update_popup(ui, target);
        return true;
    }
    show_access_keys(ui, window, false);
    if kind == Kind::MenuItem {
        click(ui, target);
    } else if kind.is_button() {
        set_focus_ex(ui, Some(target), true);
        click(ui, target);
    } else if crate::types::is_a(ui.node(target).ty, "Label") {
        if let Value::Node(t) = ui.get(target, p::TARGET) {
            if ui.exists(t) {
                set_focus_ex(ui, Some(t), true);
            }
        }
    } else {
        set_focus_ex(ui, Some(target), true);
    }
    true
}

fn find_gesture_item(ui: &Ui, window: NodeId, k: i32, m: u32) -> Option<NodeId> {
    let menu = ui.get(window, menu::native_menu_prop());
    let mut stack: Vec<Value> = match &menu {
        Value::List(l) => (0..l.len()).map(|i| l.get(i)).collect(),
        _ => Vec::new(),
    };
    while let Some(v) = stack.pop() {
        let Value::Node(n) = v else {
            continue;
        };
        if !ui.exists(n) {
            continue;
        }
        if let Some(g) = ui.get(n, p::INPUT_GESTURE).as_str() {
            if parse_gesture(g) == Some((k, m)) && ui.get_bool(n, p::IS_ENABLED) {
                return Some(n);
            }
        }
        if let Some(l) = items::items_of(ui, n) {
            stack.extend((0..l.len()).map(|i| l.get(i)));
        }
    }
    // Menu items anywhere in the window (Menu controls).
    ui.find_descendant(window, |ui, n| {
        ui.kind(n) == Kind::MenuItem
            && ui
                .get(n, p::INPUT_GESTURE)
                .as_str()
                .and_then(parse_gesture)
                .is_some_and(|g| g == (k, m))
    })
}

pub fn key_up(ui: &mut Ui, window: NodeId, args: KeyArgs) {
    if matches!(args.key, key::LEFT_ALT | key::RIGHT_ALT) && open_submenu(ui, window).is_none() {
        show_access_keys(ui, window, false);
    }
    let target = ui.focus.filter(|f| ui.exists(*f)).unwrap_or(window);
    ui.raise_bubbling(target, "KeyUp", EventArgs::Key(args));
}

/// Text typed by the user.
/// Shows (or, with empty `text`, removes) an IME composition at the caret of
/// the focused text box. `cursor` is a byte range in `text`.
pub fn set_preedit(ui: &mut Ui, text: &str, cursor: Option<(usize, usize)>) {
    let Some(tb) = ui.focus.filter(|f| ui.exists(*f)) else {
        return;
    };
    if ui.kind(tb) != Kind::TextBox || ui.get_bool(tb, p::IS_READ_ONLY) {
        return;
    }
    let next = (!text.is_empty()).then(|| (text.to_string(), cursor));
    let st = &mut ui.node_mut(tb).state;
    if st.preedit == next {
        return;
    }
    if next.is_some() && st.preedit.is_none() {
        // Composition replaces the selection, as typing does.
        if let Some(a) = st.selection_anchor.take() {
            let (a, b) = (a.min(st.caret), a.max(st.caret));
            if a != b {
                let current = ui.get_string(tb, p::TEXT);
                let new: String = current
                    .chars()
                    .take(a)
                    .chain(current.chars().skip(b))
                    .collect();
                ui.node_mut(tb).state.caret = a;
                ui.set_from_ui(tb, p::TEXT, Value::from(new));
            }
        }
    }
    ui.node_mut(tb).state.preedit = next;
    ui.invalidate_measure(tb);
    // Template bindings read the composition (`PreeditText`).
    ui.bindings_dirty = true;
    ui.render_dirty = true;
}

/// The caret of text box `tb` in window coordinates (for placing the IME
/// candidate window).
pub fn caret_rect(ui: &Ui, tb: NodeId) -> Option<Rect> {
    if ui.kind(tb) != Kind::TextBox {
        return None;
    }
    let b = layout::absolute_bounds(ui, tb);
    let inner = layout::text_box_text_area(ui, tb, b.size());
    let text = layout::display_text(ui, tb);
    let l = layout::text_layout(ui, tb, inner.width);
    let st = &ui.node(tb).state;
    let mut at = text::byte_of_char(&text, st.caret);
    if let Some((pre, cursor)) = &st.preedit {
        at += cursor.map_or(pre.len(), |c| c.1.min(pre.len()));
    }
    let (li, x) = l.caret_position(at);
    let top = l.lines.get(li).map(|l| l.top).unwrap_or(0.0);
    Some(Rect::new(
        b.x + inner.x + x - st.scroll_x,
        b.y + inner.y + top,
        1.0,
        l.line_height,
    ))
}

pub fn text_input(ui: &mut Ui, window: NodeId, text: &str) {
    if let Some(f) = ui.focus.filter(|f| ui.exists(*f)) {
        if ui.node(f).state.preedit.is_some() {
            ui.node_mut(f).state.preedit = None;
            ui.invalidate_measure(f);
        }
    }
    let Some(target) = ui.focus.filter(|f| ui.exists(*f)) else {
        return;
    };
    let _ = window;
    ui.raise_bubbling(target, "TextInput", EventArgs::Text(text.to_string()));
    if ui.kind(target) != Kind::TextBox {
        text_search_input(ui, target, text);
        return;
    }
    if ui.get_bool(target, p::IS_READ_ONLY) {
        return;
    }
    let filtered: String = text
        .chars()
        .filter(|c| !c.is_control() || (*c == '\t' && ui.get_bool(target, p::ACCEPTS_TAB)))
        .collect();
    if filtered.is_empty() {
        return;
    }
    insert_text(ui, target, &filtered);
}

// ----- text box editing ---------------------------------------------------------------------

fn tb_text(ui: &Ui, tb: NodeId) -> String {
    match ui.get(tb, p::TEXT) {
        Value::Null => String::new(),
        v => v.display_string(),
    }
}

fn selection(ui: &Ui, tb: NodeId) -> Option<(usize, usize)> {
    let st = &ui.node(tb).state;
    st.selection_anchor
        .filter(|a| *a != st.caret)
        .map(|a| (a.min(st.caret), a.max(st.caret)))
}

fn replace_range(ui: &mut Ui, tb: NodeId, a: usize, b: usize, with: &str) {
    let text = tb_text(ui, tb);
    let max_len = ui.get_i64(tb, p::MAX_LENGTH);
    let chars: Vec<char> = text.chars().collect();
    let mut insert: Vec<char> = with.chars().collect();
    if max_len > 0 {
        let room = (max_len as usize).saturating_sub(chars.len() - (b - a));
        insert.truncate(room);
    }
    let mut out: Vec<char> = chars[..a.min(chars.len())].to_vec();
    out.extend(insert.iter());
    out.extend(chars[b.min(chars.len())..].iter());
    let new: String = out.into_iter().collect();
    push_undo(ui, tb, text);
    {
        let st = &mut ui.node_mut(tb).state;
        st.caret = a + insert.len();
        st.selection_anchor = None;
    }
    ui.set_from_ui(tb, p::TEXT, Value::from(new));
    sync_box_selection(ui, tb);
    ensure_caret_visible(ui, tb);
    crate::platform::reset_caret_blink();
}

/// Records `text` (before an edit) for undo, as `IsUndoEnabled` and
/// `UndoLimit` allow; an edit drops the redo history.
fn push_undo(ui: &mut Ui, tb: NodeId, text: String) {
    if !ui.get_bool(tb, p::IS_UNDO_ENABLED) {
        return;
    }
    let limit = ui.get_i64(tb, p::UNDO_LIMIT);
    let st = &mut ui.node_mut(tb).state;
    st.undo.push((text, st.caret));
    st.redo.clear();
    // -1 is unlimited.
    if limit >= 0 {
        while st.undo.len() > limit as usize {
            st.undo.remove(0);
        }
    }
    update_undo_state(ui, tb);
}

/// `CanUndo` and `CanRedo`.
fn update_undo_state(ui: &mut Ui, tb: NodeId) {
    let enabled = ui.get_bool(tb, p::IS_UNDO_ENABLED) && !ui.get_bool(tb, p::IS_READ_ONLY);
    let st = &ui.node(tb).state;
    let (can_undo, can_redo) = (
        enabled && !st.undo.is_empty(),
        enabled && !st.redo.is_empty(),
    );
    for (name, v) in [("CanUndo", can_undo), ("CanRedo", can_redo)] {
        let prop = crate::props::prop(name);
        if ui.get_bool(tb, prop) != v {
            ui.set(tb, prop, Value::Bool(v));
        }
    }
}

/// Undoes (or redoes) the last edit of a text box.
fn undo_redo(ui: &mut Ui, tb: NodeId, redo: bool) {
    if !ui.get_bool(tb, p::IS_UNDO_ENABLED) {
        return;
    }
    let current = (tb_text(ui, tb), ui.node(tb).state.caret);
    let st = &mut ui.node_mut(tb).state;
    let entry = if redo { st.redo.pop() } else { st.undo.pop() };
    let Some((t, c)) = entry else {
        return;
    };
    if redo {
        st.undo.push(current);
    } else {
        st.redo.push(current);
    }
    st.caret = c;
    st.selection_anchor = None;
    ui.set_from_ui(tb, p::TEXT, Value::from(t));
    sync_box_selection(ui, tb);
    update_undo_state(ui, tb);
}

/// Mirrors a text box's caret and selection into `CaretIndex`,
/// `SelectionStart` (the anchor), `SelectionEnd` and `SelectedText`.
pub fn sync_box_selection(ui: &mut Ui, tb: NodeId) {
    let text = tb_text(ui, tb);
    let len = text.chars().count();
    let st = &ui.node(tb).state;
    let caret = st.caret.min(len);
    let anchor = st.selection_anchor.map_or(caret, |a| a.min(len));
    let selected: String = if anchor == caret {
        String::new()
    } else {
        text.chars()
            .skip(anchor.min(caret))
            .take(anchor.max(caret) - anchor.min(caret))
            .collect()
    };
    for (prop, v) in [
        (p::CARET_INDEX, caret),
        (p::SELECTION_START, anchor),
        (p::SELECTION_END, caret),
    ] {
        if ui.get_i64(tb, prop) != v as i64 {
            ui.set(tb, prop, Value::Int(v as i64));
        }
    }
    if ui.get(tb, p::SELECTED_TEXT).as_str() != Some(selected.as_str()) {
        ui.set(tb, p::SELECTED_TEXT, Value::from(selected));
    }
}

/// Avalonia's caret index coercion: within the text, and never between
/// the `\r` and `\n` of a line break.
fn coerce_index(text: &[char], value: i64) -> usize {
    let len = text.len();
    let v = value.clamp(0, len as i64) as usize;
    if v > 0 && v < len && text[v - 1] == '\r' && text[v] == '\n' {
        v + 1
    } else {
        v
    }
}

/// A programmatic change of a text box's caret, selection or selected
/// text (`CaretIndex`, `SelectionStart`, `SelectionEnd`, `SelectedText`).
pub fn text_box_selection_changed(ui: &mut Ui, tb: NodeId, prop: Prop, new: &Value) {
    let chars: Vec<char> = tb_text(ui, tb).chars().collect();
    let st = &ui.node(tb).state;
    let caret = st.caret.min(chars.len());
    let anchor = st.selection_anchor.unwrap_or(caret);
    match prop {
        p::CARET_INDEX => {
            let v = coerce_index(&chars, new.as_i64().unwrap_or(0));
            let st = &mut ui.node_mut(tb).state;
            st.caret = v;
            st.selection_anchor = None;
        }
        p::SELECTION_START => {
            let v = coerce_index(&chars, new.as_i64().unwrap_or(0));
            ui.node_mut(tb).state.selection_anchor = (v != caret).then_some(v);
        }
        p::SELECTION_END => {
            let v = coerce_index(&chars, new.as_i64().unwrap_or(0));
            let st = &mut ui.node_mut(tb).state;
            st.caret = v;
            st.selection_anchor = (anchor != v).then_some(anchor);
        }
        p::SELECTED_TEXT => {
            let (a, b) = (anchor.min(caret), anchor.max(caret));
            let current: String = chars[a..b].iter().collect();
            let wanted = new.as_str().unwrap_or("");
            if wanted == current {
                return;
            }
            if wanted.is_empty() {
                replace_range(ui, tb, a, b, "");
            } else {
                insert_text(ui, tb, wanted);
            }
        }
        _ => return,
    }
    sync_box_selection(ui, tb);
    ensure_caret_visible(ui, tb);
    ui.render_dirty = true;
}

pub fn insert_text(ui: &mut Ui, tb: NodeId, s: &str) {
    if controls::composite::mask_input(ui, tb, s) {
        ensure_caret_visible(ui, tb);
        return;
    }
    let s = if ui.get_bool(tb, p::ACCEPTS_RETURN) {
        s.to_string()
    } else {
        s.replace(['\r', '\n'], "")
    };
    let (a, b) = selection(ui, tb).unwrap_or_else(|| {
        let c = ui.node(tb).state.caret;
        (c, c)
    });
    replace_range(ui, tb, a, b, &s);
}

fn text_index_at(ui: &Ui, tb: NodeId, pos: Point) -> usize {
    let local = to_local(ui, tb, pos);
    let b = ui.node(tb).bounds;
    let inner = layout::text_box_text_area(ui, tb, b.size());
    let l = layout::text_layout(ui, tb, inner.width);
    let scroll_x = ui.node(tb).state.scroll_x;
    let multiline = l.lines.len() > 1 || ui.get_bool(tb, p::ACCEPTS_RETURN);
    let y0 = if multiline {
        inner.y
    } else {
        layout::text_box_line_top(ui, tb, inner, l.line_height)
    };
    let text = layout::display_text(ui, tb);
    // The text reads left to right in a right-to-left text box.
    let x = if layout::is_right_to_left(ui, tb) {
        inner.x + inner.right() - local.x
    } else {
        local.x
    };
    let bi = l.hit_test(Point::new(x - inner.x + scroll_x, local.y - y0));
    text::char_of_byte(&text, bi)
}

/// The character index under `pos` in a text block.
fn block_index_at(ui: &Ui, tb: NodeId, pos: Point) -> usize {
    let local = to_local(ui, tb, pos);
    let pad = ui.get_thickness(tb, p::PADDING);
    let b = ui.node(tb).bounds;
    let inner = Rect::from_size(b.size()).deflate(pad);
    let l = layout::text_layout(ui, tb, inner.width);
    let x0 = match layout::text_alignment(ui, tb, &l.text) {
        1 if l.lines.len() <= 1 => inner.x + (inner.width - l.size.width) / 2.0,
        2 if l.lines.len() <= 1 => inner.x + inner.width - l.size.width,
        _ => inner.x,
    };
    let bi = l.hit_test(Point::new(local.x - x0, local.y - inner.y));
    text::char_of_byte(&l.text, bi)
}

/// Mirrors a selectable text block's selection into `SelectionStart` /
/// `SelectionEnd`.
fn sync_block_selection(ui: &mut Ui, tb: NodeId) {
    let st = &ui.node(tb).state;
    let (a, b) = match st.selection_anchor {
        Some(a) => (a.min(st.caret), a.max(st.caret)),
        None => (st.caret, st.caret),
    };
    if ui.get_i64(tb, p::SELECTION_START) != a as i64 {
        ui.set(tb, p::SELECTION_START, Value::Int(a as i64));
    }
    if ui.get_i64(tb, p::SELECTION_END) != b as i64 {
        ui.set(tb, p::SELECTION_END, Value::Int(b as i64));
    }
}

/// The selected text of a selectable text block.
pub fn block_selected_text(ui: &Ui, tb: NodeId) -> String {
    let text = layout::display_text(ui, tb);
    let st = &ui.node(tb).state;
    match st.selection_anchor {
        Some(a) if a != st.caret => {
            let (a, b) = (a.min(st.caret), a.max(st.caret));
            text.chars().skip(a).take(b - a).collect()
        }
        _ => String::new(),
    }
}

/// Copy and select-all in a focused selectable text block.
pub fn text_block_key(ui: &mut Ui, tb: NodeId, k: i32, m: u32) -> bool {
    let ctrl = m
        & (modifiers::CONTROL
            | if cfg!(target_os = "macos") {
                modifiers::META
            } else {
                0
            })
        != 0;
    if !ctrl {
        return false;
    }
    if k == key::C || k == key::INSERT {
        let s = block_selected_text(ui, tb);
        if !s.is_empty() {
            ui.raise(tb, "CopyingToClipboard", EventArgs::None);
            crate::platform::clipboard_set_text(&s);
        }
        true
    } else if k == key::A {
        let len = layout::display_text(ui, tb).chars().count();
        let st = &mut ui.node_mut(tb).state;
        st.selection_anchor = Some(0);
        st.caret = len;
        sync_block_selection(ui, tb);
        ui.render_dirty = true;
        true
    } else {
        false
    }
}

fn ensure_caret_visible(ui: &mut Ui, tb: NodeId) {
    let inset = ui
        .get_thickness(tb, p::PADDING)
        .add(ui.get_thickness(tb, p::BORDER_THICKNESS));
    let b = ui.node(tb).bounds;
    let inner_w = (b.width - inset.horizontal()).max(1.0);
    let l = layout::text_layout(ui, tb, inner_w);
    if l.lines.len() > 1 {
        ui.node_mut(tb).state.scroll_x = 0.0;
        return;
    }
    let text = layout::display_text(ui, tb);
    let caret = ui.node(tb).state.caret;
    let (_, x) = l.caret_position(text::byte_of_char(&text, caret));
    let st = &mut ui.node_mut(tb).state;
    if x - st.scroll_x > inner_w - 2.0 {
        st.scroll_x = x - inner_w + 2.0;
    } else if x < st.scroll_x {
        st.scroll_x = x;
    }
    if l.size.width <= inner_w {
        st.scroll_x = 0.0;
    }
    ui.render_dirty = true;
}

fn select_word(ui: &mut Ui, tb: NodeId, idx: usize) {
    let chars: Vec<char> = tb_text(ui, tb).chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut a = idx.min(chars.len());
    let mut b = a;
    while a > 0 && is_word(chars[a - 1]) {
        a -= 1;
    }
    while b < chars.len() && is_word(chars[b]) {
        b += 1;
    }
    let st = &mut ui.node_mut(tb).state;
    st.selection_anchor = Some(a);
    st.caret = b;
}

/// One character back, or over a whole `\r\n` line break.
fn step_back(chars: &[char], caret: usize) -> usize {
    if caret >= 2 && chars[caret - 2] == '\r' && chars[caret - 1] == '\n' {
        caret - 2
    } else {
        caret.saturating_sub(1)
    }
}

/// One character forward, or over a whole `\r\n` line break.
fn step_forward(chars: &[char], caret: usize) -> usize {
    if caret + 1 < chars.len() && chars[caret] == '\r' && chars[caret + 1] == '\n' {
        caret + 2
    } else {
        (caret + 1).min(chars.len())
    }
}

fn word_boundary(chars: &[char], from: usize, forward: bool) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = from;
    if forward {
        while i < chars.len() && !is_word(chars[i]) {
            i += 1;
        }
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
    } else {
        while i > 0 && !is_word(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(chars[i - 1]) {
            i -= 1;
        }
    }
    i
}

fn text_box_key(ui: &mut Ui, tb: NodeId, k: i32, m: u32) -> bool {
    let ctrl = m
        & (modifiers::CONTROL
            | if cfg!(target_os = "macos") {
                modifiers::META
            } else {
                0
            })
        != 0;
    let shift = m & modifiers::SHIFT != 0;
    let read_only = ui.get_bool(tb, p::IS_READ_ONLY);
    let text = tb_text(ui, tb);
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let caret = ui.node(tb).state.caret.min(len);
    let move_to = |ui: &mut Ui, to: usize| {
        let st = &mut ui.node_mut(tb).state;
        if shift {
            if st.selection_anchor.is_none() {
                st.selection_anchor = Some(st.caret);
            }
        } else {
            st.selection_anchor = None;
        }
        st.caret = to.min(len);
        sync_box_selection(ui, tb);
        ensure_caret_visible(ui, tb);
        crate::platform::reset_caret_blink();
        ui.render_dirty = true;
    };
    match k {
        key::LEFT => {
            if !shift {
                if let Some((a, _)) = selection(ui, tb) {
                    move_to(ui, a);
                    return true;
                }
            }
            let to = if ctrl {
                word_boundary(&chars, caret, false)
            } else {
                step_back(&chars, caret)
            };
            move_to(ui, to);
            true
        }
        key::RIGHT => {
            if !shift {
                if let Some((_, b)) = selection(ui, tb) {
                    move_to(ui, b);
                    return true;
                }
            }
            let to = if ctrl {
                word_boundary(&chars, caret, true)
            } else {
                step_forward(&chars, caret)
            };
            move_to(ui, to);
            true
        }
        key::HOME => {
            let to = if ctrl {
                0
            } else {
                chars[..caret]
                    .iter()
                    .rposition(|c| *c == '\n')
                    .map(|i| i + 1)
                    .unwrap_or(0)
            };
            move_to(ui, to);
            true
        }
        key::END => {
            let to = if ctrl {
                len
            } else {
                chars[caret..]
                    .iter()
                    .position(|c| *c == '\n' || *c == '\r')
                    .map(|i| caret + i)
                    .unwrap_or(len)
            };
            move_to(ui, to);
            true
        }
        key::UP | key::DOWN if ui.get_bool(tb, p::ACCEPTS_RETURN) => {
            let line_start = chars[..caret]
                .iter()
                .rposition(|c| *c == '\n')
                .map(|i| i + 1)
                .unwrap_or(0);
            let col = caret - line_start;
            let to = if k == key::UP {
                if line_start == 0 {
                    0
                } else {
                    let prev_start = chars[..line_start - 1]
                        .iter()
                        .rposition(|c| *c == '\n')
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    (prev_start + col).min(line_start - 1)
                }
            } else {
                match chars[caret..].iter().position(|c| *c == '\n') {
                    Some(i) => {
                        let next_start = caret + i + 1;
                        let next_end = chars[next_start..]
                            .iter()
                            .position(|c| *c == '\n')
                            .map(|j| next_start + j)
                            .unwrap_or(len);
                        (next_start + col).min(next_end)
                    }
                    None => len,
                }
            };
            move_to(ui, to);
            true
        }
        key::BACK if !read_only => {
            if let Some((a, b)) = selection(ui, tb) {
                replace_range(ui, tb, a, b, "");
            } else if caret > 0 {
                let a = if ctrl {
                    word_boundary(&chars, caret, false)
                } else {
                    step_back(&chars, caret)
                };
                replace_range(ui, tb, a, caret, "");
            }
            true
        }
        key::DELETE if !read_only => {
            if let Some((a, b)) = selection(ui, tb) {
                replace_range(ui, tb, a, b, "");
            } else if caret < len {
                let b = if ctrl {
                    word_boundary(&chars, caret, true)
                } else {
                    step_forward(&chars, caret)
                };
                replace_range(ui, tb, caret, b, "");
            }
            true
        }
        key::ENTER if ui.get_bool(tb, p::ACCEPTS_RETURN) && !read_only => {
            let new_line = match ui.get(tb, p::NEW_LINE) {
                Value::Str(s) => s.to_string(),
                _ => "\n".to_string(),
            };
            insert_text(ui, tb, &new_line);
            true
        }
        key::TAB if ui.get_bool(tb, p::ACCEPTS_TAB) && !read_only => {
            insert_text(ui, tb, "\t");
            true
        }
        key::A if ctrl => {
            let st = &mut ui.node_mut(tb).state;
            st.selection_anchor = Some(0);
            st.caret = len;
            sync_box_selection(ui, tb);
            ui.render_dirty = true;
            true
        }
        key::C | key::X if ctrl => {
            if let Some((a, b)) = selection(ui, tb) {
                if ui.get(tb, p::PASSWORD_CHAR).is_null() {
                    let s: String = chars[a..b].iter().collect();
                    crate::platform::clipboard_set_text(&s);
                    ui.raise(
                        tb,
                        if k == key::C {
                            "CopyingToClipboard"
                        } else {
                            "CuttingToClipboard"
                        },
                        EventArgs::None,
                    );
                    if k == key::X && !read_only {
                        replace_range(ui, tb, a, b, "");
                    }
                }
            }
            true
        }
        key::V if ctrl && !read_only => {
            ui.raise(tb, "PastingFromClipboard", EventArgs::None);
            if let Some(s) = crate::platform::clipboard_get_text() {
                insert_text(ui, tb, &s);
            }
            true
        }
        key::Z if ctrl && !read_only => {
            undo_redo(ui, tb, shift);
            true
        }
        key::Y if ctrl && !read_only => {
            undo_redo(ui, tb, true);
            true
        }
        _ => false,
    }
}

/// `TextBox.CanCut`, `CanCopy` and `CanPaste`, as Avalonia computes them:
/// a password box copies nothing, and a read-only one changes nothing.
pub fn text_box_can(ui: &Ui, tb: NodeId, what: &str) -> Option<bool> {
    let password = !ui.get(tb, p::PASSWORD_CHAR).is_null();
    let read_only = ui.get_bool(tb, p::IS_READ_ONLY);
    let selected = selection(ui, tb).is_some();
    Some(match what {
        "CanCut" => selected && !password && !read_only,
        "CanCopy" => selected && !password,
        "CanPaste" => !read_only,
        _ => return None,
    })
}

/// A `TextBox` method bound as a command, as `{Binding $parent[TextBox].Cut}`
/// in Fluent's context flyout.
struct TextBoxMethod {
    tb: NodeId,
    method: &'static str,
}

impl crate::data::Command for TextBoxMethod {
    fn can_execute(&self, _parameter: &Value) -> bool {
        true
    }

    fn execute(&self, _parameter: Value) {
        let (tb, method) = (self.tb, self.method);
        crate::tree::with_ui(|ui| {
            if ui.exists(tb) {
                text_box_command(ui, tb, method);
            }
        });
    }
}

/// `TextBox` method commands, by box and method name.
type MethodCommands =
    std::collections::HashMap<(NodeId, &'static str), Rc<dyn crate::data::Command>>;

/// The command for a `TextBox` method, one per box and method so a binding
/// that reads it again sees the same value.
pub fn text_box_method(tb: NodeId, name: &str) -> Option<Value> {
    const METHODS: [&str; 7] = ["Cut", "Copy", "Paste", "Undo", "Redo", "SelectAll", "Clear"];
    let method = *METHODS.iter().find(|m| **m == name)?;
    thread_local! {
        static CACHE: RefCell<MethodCommands> = RefCell::new(MethodCommands::new());
    }
    let cmd = CACHE.with(|c| {
        c.borrow_mut()
            .entry((tb, method))
            .or_insert_with(|| Rc::new(TextBoxMethod { tb, method }))
            .clone()
    });
    Some(Value::Command(cmd))
}

/// `TextBox` methods exposed through the ABI.
pub fn text_box_command(ui: &mut Ui, tb: NodeId, command: &str) {
    let len = tb_text(ui, tb).chars().count();
    match command {
        "SelectAll" => {
            let st = &mut ui.node_mut(tb).state;
            st.selection_anchor = Some(0);
            st.caret = len;
        }
        "ClearSelection" => ui.node_mut(tb).state.selection_anchor = None,
        "Copy" => {
            text_box_key(ui, tb, key::C, modifiers::CONTROL);
        }
        "Cut" => {
            text_box_key(ui, tb, key::X, modifiers::CONTROL);
        }
        "Paste" => {
            text_box_key(ui, tb, key::V, modifiers::CONTROL);
        }
        "Undo" => {
            text_box_key(ui, tb, key::Z, modifiers::CONTROL);
        }
        "Redo" => {
            text_box_key(ui, tb, key::Y, modifiers::CONTROL);
        }
        "Clear" => ui.set_from_ui(tb, p::TEXT, Value::str("")),
        _ => {}
    }
    sync_box_selection(ui, tb);
    ui.render_dirty = true;
}
