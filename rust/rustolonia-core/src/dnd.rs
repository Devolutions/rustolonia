//! Drag-and-drop between controls (`DragDrop.DoDragDrop`).
//!
//! A drag starts from a pointer handler with [`do_drag_drop`]; from then on
//! the pointer drives it: moves raise `DragEnter`, `DragOver` and `DragLeave`
//! on the control under the pointer whose `DragDrop.AllowDrop` is true,
//! releasing raises `Drop` there, and Escape cancels. Handlers read the data
//! and set [`DragArgs::effect`] to say what a drop would do; the result
//! reaches the `on_complete` callback of the drag.

use crate::geom::Point;
use crate::props::p;
use crate::tree::{EventArgs, NodeId, RoutedEvent, Ui};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// `DragDropEffects` flags.
pub mod effects {
    pub const NONE: i32 = 0;
    pub const COPY: i32 = 1;
    pub const MOVE: i32 = 2;
    pub const LINK: i32 = 4;
}

/// What is being dragged.
#[derive(Clone, Debug, Default)]
pub struct DataObject {
    pub text: Option<String>,
    pub files: Vec<String>,
    /// Application formats.
    pub formats: Vec<(String, Value)>,
}

impl DataObject {
    pub fn text(text: impl Into<String>) -> Self {
        DataObject {
            text: Some(text.into()),
            ..Default::default()
        }
    }

    pub fn get(&self, format: &str) -> Option<Value> {
        match format {
            "Text" | "text/plain" => self.text.clone().map(Value::from),
            _ => self
                .formats
                .iter()
                .find(|(f, _)| f == format)
                .map(|(_, v)| v.clone()),
        }
    }

    pub fn contains(&self, format: &str) -> bool {
        match format {
            "Files" => !self.files.is_empty(),
            _ => self.get(format).is_some(),
        }
    }
}

/// Arguments of `DragEnter`, `DragOver`, `DragLeave` and `Drop`.
#[derive(Clone, Debug)]
pub struct DragArgs {
    pub data: Rc<DataObject>,
    /// Pointer position in window coordinates.
    pub position: Point,
    /// The effects the source allows.
    pub allowed: i32,
    /// The effect a drop would have; handlers narrow it.
    pub effect: i32,
    pub modifiers: u32,
}

struct Session {
    window: NodeId,
    data: Rc<DataObject>,
    allowed: i32,
    target: Option<NodeId>,
    effect: i32,
    on_complete: Option<Box<dyn FnOnce(i32)>>,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// True while a drag is in progress.
pub fn is_dragging() -> bool {
    SESSION.with(|s| s.borrow().is_some())
}

/// The effect a drop would have now (for the cursor).
pub fn current_effect() -> Option<i32> {
    SESSION.with(|s| s.borrow().as_ref().map(|s| s.effect))
}

/// Starts dragging `data` from `source`, allowing `allowed` effects.
/// `on_complete` receives the effect of the drop (`NONE` when cancelled).
pub fn do_drag_drop(
    ui: &mut Ui,
    source: NodeId,
    data: DataObject,
    allowed: i32,
    on_complete: impl FnOnce(i32) + 'static,
) {
    cancel(ui);
    let Some(window) = ui.window_of(source) else {
        on_complete(effects::NONE);
        return;
    };
    SESSION.with(|s| {
        *s.borrow_mut() = Some(Session {
            window,
            data: Rc::new(data),
            allowed,
            target: None,
            effect: effects::NONE,
            on_complete: Some(Box::new(on_complete)),
        })
    });
}

/// The effect to offer first: Ctrl copies, Shift moves, else move when
/// allowed.
fn preferred(allowed: i32, mods: u32) -> i32 {
    use crate::tree::modifiers::{CONTROL, SHIFT};
    let pick = |e: i32| allowed & e != 0;
    if mods & CONTROL != 0 && pick(effects::COPY) {
        effects::COPY
    } else if mods & SHIFT != 0 && pick(effects::MOVE) {
        effects::MOVE
    } else if pick(effects::MOVE) {
        effects::MOVE
    } else if pick(effects::COPY) {
        effects::COPY
    } else {
        allowed & effects::LINK
    }
}

/// The drop target under `pos`: the hit control or nearest ancestor that
/// allows drops.
fn target_at(ui: &Ui, window: NodeId, pos: Point) -> Option<NodeId> {
    let hit = crate::input::hit_test(ui, window, pos)?;
    std::iter::once(hit)
        .chain(ui.ancestors(hit))
        .find(|n| ui.get_bool(*n, p::ALLOW_DROP))
}

fn args(s: &Session, pos: Point, mods: u32) -> DragArgs {
    DragArgs {
        data: s.data.clone(),
        position: pos,
        allowed: s.allowed,
        effect: preferred(s.allowed, mods),
        modifiers: mods,
    }
}

/// Raises a bubbling drag event and records the effect the handlers left.
fn raise(ui: &mut Ui, target: NodeId, event: &str, a: DragArgs, done: impl FnOnce(i32) + 'static) {
    let mut route = vec![target];
    route.extend(ui.ancestors(target));
    let route: Vec<_> = route
        .into_iter()
        .map(|n| (n, ui.handlers_for(n, event)))
        .filter(|(_, h)| !h.is_empty())
        .collect();
    let allowed = a.allowed;
    if route.is_empty() {
        // Nobody handles it: a target that allows drops takes the default.
        done(a.effect & allowed);
        return;
    }
    let name: Rc<str> = Rc::from(event);
    ui.defer(move || {
        let mut e = RoutedEvent {
            name,
            source: target,
            current: target,
            handled: false,
            args: EventArgs::Drag(a),
        };
        for (node, handlers) in route {
            e.current = node;
            for h in handlers {
                h(&mut e);
            }
            if e.handled {
                break;
            }
        }
        let effect = match &e.args {
            EventArgs::Drag(d) => d.effect & allowed,
            _ => effects::NONE,
        };
        done(effect);
    });
}

fn set_effect(effect: i32) {
    SESSION.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.effect = effect;
        }
    });
}

/// Pointer moved during a drag. Returns false when no drag is active.
pub fn pointer_moved(ui: &mut Ui, window: NodeId, pos: Point, mods: u32) -> bool {
    let Some((own_window, old, a)) = SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| (s.window, s.target, args(s, pos, mods)))
    }) else {
        return false;
    };
    if own_window != window {
        return true;
    }
    let target = target_at(ui, window, pos);
    if old != target {
        if let Some(o) = old.filter(|o| ui.exists(*o)) {
            raise(ui, o, "DragLeave", a.clone(), |_| {});
        }
        SESSION.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.target = target;
            }
        });
        if let Some(t) = target {
            raise(ui, t, "DragEnter", a.clone(), set_effect);
        }
    }
    match target {
        Some(t) => raise(ui, t, "DragOver", a, set_effect),
        None => set_effect(effects::NONE),
    }
    ui.render_dirty = true;
    true
}

/// Pointer released during a drag: drops on the current target. Returns
/// false when no drag is active.
pub fn pointer_released(ui: &mut Ui, window: NodeId, pos: Point, mods: u32) -> bool {
    let Some(s) = SESSION.with(|s| s.borrow_mut().take()) else {
        return false;
    };
    let Session {
        window: own_window,
        data,
        allowed,
        on_complete,
        ..
    } = s;
    let complete = on_complete.unwrap_or_else(|| Box::new(|_| {}));
    let target = (own_window == window)
        .then(|| target_at(ui, window, pos))
        .flatten();
    match target {
        Some(t) => {
            let a = DragArgs {
                data,
                position: pos,
                allowed,
                effect: preferred(allowed, mods),
                modifiers: mods,
            };
            raise(ui, t, "Drop", a, complete);
        }
        None => ui.defer(move || complete(effects::NONE)),
    }
    true
}

/// Cancels a drag in progress (Escape, capture loss).
pub fn cancel(ui: &mut Ui) {
    let Some(s) = SESSION.with(|s| s.borrow_mut().take()) else {
        return;
    };
    if let Some(t) = s.target.filter(|t| ui.exists(*t)) {
        let a = DragArgs {
            data: s.data.clone(),
            position: Point::default(),
            allowed: s.allowed,
            effect: effects::NONE,
            modifiers: 0,
        };
        raise(ui, t, "DragLeave", a, |_| {});
    }
    if let Some(f) = s.on_complete {
        ui.defer(move || f(effects::NONE));
    }
}
