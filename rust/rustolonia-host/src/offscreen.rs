//! `IAvnApplication::StartOffscreen`, `CreateOffscreenView` and
//! `IAvnOffscreenView`: the core's in-memory views
//! ([`rustolonia_core::offscreen`]) behind the ABI the .NET host serves, so an
//! application draws in memory the same way on either core.

use crate::com::{alloc_str, new_obj, node_obj, node_of, out, read_str, Arg, Foreign, Target};
use crate::convert::with_host_ui;
use rustolonia_core::offscreen::{self, OffscreenView, PointerButton};
use rustolonia_core::props::p;
use rustolonia_core::tree::{EventArgs, NodeId, Ui};
use rustolonia_core::Value;
use rustolonia_sys::*;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// The object behind an `IAvnOffscreenView`.
pub struct View {
    /// `None` once closed.
    view: RefCell<Option<OffscreenView>>,
    content: NodeId,
}

impl Drop for View {
    fn drop(&mut self) {
        close(self);
    }
}

/// `IAvnApplication::start_offscreen`: makes the calling thread the UI
/// thread, calls the handler and returns, with no event loop.
///
/// # Safety
/// `handler` must be null or an `IAvnAppHandler`.
pub unsafe fn start(handler: *mut c_void) -> i32 {
    let Some(handler) = Foreign::add_ref(handler, "IAvnAppHandler") else {
        return E_POINTER;
    };
    if STARTED.get() || rustolonia_core::platform::is_running() {
        crate::set_last_error("offscreen rendering is already started, or the app is running");
        return E_FAIL;
    }
    STARTED.set(true);
    // Settling claims the calling thread as the UI thread.
    offscreen::settle();
    let hr = handler.call("on_started", &[]);
    if hr < 0 {
        hr
    } else {
        S_OK
    }
}

/// `IAvnApplication::create_offscreen_view`.
///
/// # Safety
/// The arguments must be those of `create_offscreen_view`.
pub unsafe fn create(args: &mut [Arg]) -> i32 {
    let result = args[4].ptr() as *mut *mut c_void;
    if result.is_null() {
        return E_POINTER;
    }
    out(result, std::ptr::null_mut());
    if args[0].ptr().is_null() {
        return E_POINTER;
    }
    let (width, height, scale) = (args[1].i32(), args[2].i32(), args[3].f64());
    if !valid_size(width, height, scale) {
        return E_INVALIDARG;
    }
    if !STARTED.get() {
        crate::set_last_error("call StartOffscreen before CreateOffscreenView");
        return E_FAIL;
    }
    let Some(content) = node_of(args[0].ptr()) else {
        return E_INVALIDARG;
    };
    with_host_ui(|ui| take_from_parent(ui, content));
    let view = OffscreenView::new(content, width as u32, height as u32, scale);
    let view = View {
        view: RefCell::new(Some(view)),
        content,
    };
    out(
        result,
        new_obj("IAvnOffscreenView", Target::Other(Box::new(view))),
    );
    S_OK
}

fn valid_size(width: i32, height: i32, scale: f64) -> bool {
    width > 0 && height > 0 && scale > 0.0 && scale.is_finite()
}

/// Takes `content` from its parent, as the .NET host does: a content
/// control's or decorator's single child, or a panel's child.
fn take_from_parent(ui: &mut Ui, content: NodeId) {
    let Some(parent) = ui.try_node(content).and_then(|n| n.parent) else {
        return;
    };
    for prop in [p::CONTENT, p::CHILD] {
        if matches!(ui.get_local(parent, prop), Some(Value::Node(n)) if n == content) {
            ui.set(parent, prop, Value::Null);
        }
    }
    if ui.try_node(content).and_then(|n| n.parent) == Some(parent) {
        ui.detach(content);
        ui.raise(parent, "ChildrenChanged", EventArgs::None);
    }
}

/// Drops the core view, handing the content back detached.
fn close(view: &View) {
    let Some(core) = view.view.borrow_mut().take() else {
        return;
    };
    let window = core.window();
    if window != view.content {
        let _ = rustolonia_core::tree::try_with_ui(|ui| {
            if ui.exists(window) {
                ui.set(window, p::CONTENT, Value::Null);
            }
            if ui.exists(view.content) {
                ui.detach(view.content);
            }
        });
    }
    drop(core);
}

/// Dispatches an `IAvnOffscreenView` member.
pub fn dispatch(data: &dyn Any, member: &str, args: &mut [Arg]) -> i32 {
    let Some(view) = data.downcast_ref::<View>() else {
        return E_FAIL;
    };
    if member == "close" {
        close(view);
        return S_OK;
    }
    let mut slot = view.view.borrow_mut();
    let Some(core) = slot.as_mut() else {
        crate::set_last_error("the offscreen view is closed");
        return E_FAIL;
    };
    unsafe { member_of(core, member, args) }
}

unsafe fn member_of(view: &mut OffscreenView, member: &str, args: &mut [Arg]) -> i32 {
    match member {
        "resize" => {
            let (width, height, scale) = (args[0].i32(), args[1].i32(), args[2].f64());
            if !valid_size(width, height, scale) {
                return E_INVALIDARG;
            }
            view.resize(width as u32, height as u32, scale);
        }
        "get_pixel_size" => {
            let (width, height) = view.pixel_size();
            out(args[0].ptr() as *mut i32, width as i32);
            out(args[1].ptr() as *mut i32, height as i32);
        }
        "render" => {
            let count = args[5].ptr() as *mut i32;
            if count.is_null() {
                return E_POINTER;
            }
            out(count, 0);
            let Some(target) = target(view, &args[0], &args[1], &args[2]) else {
                return E_INVALIDARG;
            };
            let (rects, capacity) = (args[3].ptr() as *mut i32, args[4].i32());
            if capacity < 0 || (capacity > 0 && rects.is_null()) {
                return E_INVALIDARG;
            }
            // With more changes than room, the last rectangle covers the rest.
            view.set_max_damage_rects(capacity.max(1) as usize);
            let damage = view.render(target, args[2].i32() as usize);
            let written = damage.len().min(capacity as usize);
            for (i, r) in damage.iter().take(written).enumerate() {
                let at = rects.add(i * 4);
                *at = r.x as i32;
                *at.add(1) = r.y as i32;
                *at.add(2) = r.width as i32;
                *at.add(3) = r.height as i32;
            }
            out(count, written as i32);
        }
        "snapshot" => {
            let Some(target) = target(view, &args[0], &args[1], &args[2]) else {
                return E_INVALIDARG;
            };
            view.snapshot(target, args[2].i32() as usize);
        }
        "invalidate" => view.invalidate(),
        "pointer_move" => view.pointer_move(args[0].f64(), args[1].f64()),
        "pointer_button" => {
            let button = match args[2].i32() {
                0 => PointerButton::Left,
                1 => PointerButton::Right,
                2 => PointerButton::Middle,
                _ => return E_INVALIDARG,
            };
            view.pointer_button(args[0].f64(), args[1].f64(), button, args[3].i32() != 0);
        }
        "pointer_leave" => view.pointer_leave(),
        "hit_test" => {
            let hit = view.hit_test(args[0].f64(), args[1].f64());
            let name = hit.and_then(|n| with_host_ui(|ui| named_ancestor(ui, n)));
            out(
                args[2].ptr() as *mut *mut u16,
                name.map_or(std::ptr::null_mut(), |n| alloc_str(&n)),
            );
        }
        "find_control" => {
            let result = args[1].ptr() as *mut *mut c_void;
            out(result, std::ptr::null_mut());
            let Some(name) = read_str(args[0].str_ptr()).filter(|n| !n.is_empty()) else {
                return E_INVALIDARG;
            };
            let window = view.window();
            let found = with_host_ui(|ui| {
                ui.find_descendant(window, |ui, n| {
                    outside_templates(ui, n) && ui.name_of(n).as_deref() == Some(name.as_str())
                })
            });
            if let Some(n) = found {
                out(result, node_obj(n));
            }
        }
        "focus" => {
            let control = args[0].ptr();
            let node = if control.is_null() {
                None
            } else {
                match node_of(control) {
                    Some(n) => Some(n),
                    None => return E_INVALIDARG,
                }
            };
            view.focus(node, false);
        }
        "update" => {
            view.update();
        }
        _ => {
            crate::set_last_error(&format!(
                "IAvnOffscreenView::{member} is not supported by the Rust host"
            ));
            return E_NOTIMPL;
        }
    }
    S_OK
}

/// The caller's BGRA buffer, when it holds the view.
unsafe fn target<'a>(
    view: &OffscreenView,
    ptr: &Arg,
    length: &Arg,
    stride: &Arg,
) -> Option<&'a mut [u8]> {
    let (ptr, length, stride) = (ptr.ptr() as *mut u8, length.i32(), stride.i32());
    let (width, height) = view.pixel_size();
    let (width, height) = (width as i64 * 4, height as i64);
    if ptr.is_null()
        || (stride as i64) < width
        || (length as i64) < stride as i64 * (height - 1) + width
    {
        return None;
    }
    Some(std::slice::from_raw_parts_mut(ptr, length as usize))
}

/// The element itself, not a part of a control template.
fn outside_templates(ui: &Ui, n: NodeId) -> bool {
    ui.try_node(n)
        .is_some_and(|node| node.templated_parent.is_none())
}

/// The name of the innermost named element at or above `n`, skipping names
/// given inside control templates.
fn named_ancestor(ui: &Ui, mut n: NodeId) -> Option<String> {
    loop {
        if outside_templates(ui, n) {
            if let Some(name) = ui.name_of(n).filter(|s| !s.is_empty()) {
                return Some(name.to_string());
            }
        }
        n = ui.try_node(n)?.parent?;
    }
}
