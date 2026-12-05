//! `IAvnPixelSurface`: a core `PixelSurface` control showing Rust-owned
//! bitmap layers, with its pointer and keyboard input forwarded to an
//! `IAvnPixelSurfaceHandler` (the managed host's `AvnPixelSurface`).

use crate::com::{new_obj, out, utf16z, Arg, Foreign, Target};
use crate::convert::with_host_ui;
use rustolonia_core::geom::Rect;
use rustolonia_core::pixel::{self, PixelFormat, MAX_LAYERS};
use rustolonia_core::props::p;
use rustolonia_core::tree::{EventArgs, NodeId, PointerArgs, RoutedEvent};
use rustolonia_core::value::Color;
use rustolonia_core::{input, layout, platform, Value};
use rustolonia_sys::*;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

pub struct Surface {
    node: NodeId,
    handler: RefCell<Option<Foreign>>,
    /// Buttons held down, as the ABI's bit mask.
    buttons: Cell<i32>,
}

impl Drop for Surface {
    fn drop(&mut self) {
        let node = self.node;
        let _ = crate::convert::try_with_host_ui(|ui| {
            if let Some(n) = ui.try_node_mut(node) {
                n.external_refs = n.external_refs.saturating_sub(1);
            }
        });
    }
}

// Pointer event kinds of `IAvnPixelSurfaceHandler::on_pointer`.
const PRESSED: i32 = 0;
const MOVED: i32 = 1;
const RELEASED: i32 = 2;
const WHEEL: i32 = 3;
const ENTERED: i32 = 4;
const EXITED: i32 = 5;
const CAPTURE_LOST: i32 = 6;

/// `IAvnApplication::create_pixel_surface`.
pub fn create(handler: *mut c_void, result: *mut *mut c_void) -> i32 {
    let handler = unsafe { Foreign::add_ref(handler, "IAvnPixelSurfaceHandler") };
    let node = with_host_ui(|ui| {
        let n = ui.create("PixelSurface");
        ui.set(n, p::CLIP_TO_BOUNDS, Value::Bool(true));
        ui.set(n, p::FOCUSABLE, Value::Bool(true));
        ui.node_mut(n).external_refs += 1;
        n
    });
    let surface = Rc::new(Surface {
        node,
        handler: RefCell::new(handler),
        buttons: Cell::new(0),
    });
    subscribe(&surface);
    unsafe {
        out(
            result,
            new_obj("IAvnPixelSurface", Target::Other(Box::new(surface))),
        )
    };
    S_OK
}

fn subscribe(surface: &Rc<Surface>) {
    let node = surface.node;
    let on = |event: &str, f: fn(&Surface, &mut RoutedEvent)| {
        let weak = Rc::downgrade(surface);
        with_host_ui(|ui| {
            ui.add_handler(
                node,
                event,
                Rc::new(move |e| {
                    if let Some(s) = weak.upgrade() {
                        f(&s, e);
                    }
                }),
            )
        });
    };
    on("PointerPressed", |s, e| {
        let Some(args) = pointer_args(e) else { return };
        let button = abi_button(args.button);
        s.buttons.set(s.buttons.get() | button_bit(button));
        with_host_ui(|ui| {
            input::set_focus(ui, Some(s.node));
            ui.captured = Some(s.node);
        });
        let handled = s.send(PRESSED, &args, button, args.click_count as i32);
        e.handled |= handled;
    });
    on("PointerMoved", |s, e| {
        let Some(args) = pointer_args(e) else { return };
        e.handled |= s.send(MOVED, &args, 0, 0);
    });
    on("PointerReleased", |s, e| {
        let Some(args) = pointer_args(e) else { return };
        let button = abi_button(args.button);
        s.buttons.set(s.buttons.get() & !button_bit(button));
        e.handled |= s.send(RELEASED, &args, button, 0);
    });
    on("PointerWheelChanged", |s, e| {
        let Some(args) = pointer_args(e) else { return };
        e.handled |= s.send(WHEEL, &args, 0, 0);
    });
    on("PointerEntered", |s, _| {
        s.send(ENTERED, &pointer_now(), 0, 0);
    });
    on("PointerExited", |s, _| {
        s.send(EXITED, &pointer_now(), 0, 0);
        if s.buttons.get() != 0 && with_host_ui(|ui| ui.captured != Some(s.node)) {
            s.buttons.set(0);
            s.call_pointer(CAPTURE_LOST, 0.0, 0.0, 0, 0, 0, 0, 0.0, 0.0);
        }
    });
    on("KeyDown", |s, e| e.handled |= s.key(0, e));
    on("KeyUp", |s, e| e.handled |= s.key(1, e));
    on("TextInput", |s, e| {
        let EventArgs::Text(text) = &e.args else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let Some(h) = s.handler() else { return };
        let text = utf16z(text);
        let mut handled = 0;
        let hr = h.call(
            "on_text_input",
            &[Arg::Str(text.as_ptr()), Arg::OutI32(&mut handled)],
        );
        e.handled |= hr >= 0 && handled != 0;
    });
    on("SizeChanged", |s, _| s.report_size());
}

fn pointer_args(e: &RoutedEvent) -> Option<PointerArgs> {
    match &e.args {
        EventArgs::Pointer(a) => Some(a.clone()),
        _ => None,
    }
}

fn pointer_now() -> PointerArgs {
    PointerArgs::default()
}

/// Core buttons (0 left, 1 right, 2 middle) to the ABI's (1 left, 2 right,
/// 3 middle).
fn abi_button(button: i32) -> i32 {
    match button {
        0 => 1,
        1 => 2,
        2 => 3,
        3 => 4,
        4 => 5,
        _ => 0,
    }
}

fn button_bit(button: i32) -> i32 {
    if button == 0 {
        0
    } else {
        1 << (button - 1)
    }
}

impl Surface {
    fn handler(&self) -> Option<Foreign> {
        self.handler.borrow().clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn call_pointer(
        &self,
        kind: i32,
        x: f64,
        y: f64,
        button: i32,
        buttons: i32,
        mods: i32,
        clicks: i32,
        dx: f64,
        dy: f64,
    ) -> bool {
        let Some(h) = self.handler() else {
            return false;
        };
        let mut handled = 0;
        let hr = h.call(
            "on_pointer",
            &[
                Arg::I32(kind),
                Arg::F64(x),
                Arg::F64(y),
                Arg::I32(button),
                Arg::I32(buttons),
                Arg::I32(mods),
                Arg::I32(clicks),
                Arg::F64(dx),
                Arg::F64(dy),
                Arg::OutI32(&mut handled),
            ],
        );
        hr >= 0 && handled != 0
    }

    /// Sends a pointer event at the window position in `args`, made relative
    /// to the surface.
    fn send(&self, kind: i32, args: &PointerArgs, button: i32, clicks: i32) -> bool {
        let origin = with_host_ui(|ui| {
            ui.exists(self.node)
                .then(|| layout::absolute_bounds(ui, self.node))
        });
        let Some(origin) = origin else { return false };
        let (x, y) = if kind == ENTERED || kind == EXITED {
            let pos = input::pointer_position();
            (pos.x - origin.x, pos.y - origin.y)
        } else {
            (args.position.x - origin.x, args.position.y - origin.y)
        };
        self.call_pointer(
            kind,
            x,
            y,
            button,
            self.buttons.get(),
            args.modifiers as i32,
            clicks,
            args.delta.x,
            args.delta.y,
        )
    }

    fn key(&self, kind: i32, e: &RoutedEvent) -> bool {
        let EventArgs::Key(k) = &e.args else {
            return false;
        };
        let Some(h) = self.handler() else {
            return false;
        };
        let symbol = k.key_symbol.as_deref().map(utf16z);
        let mut handled = 0;
        let hr = h.call(
            "on_key",
            &[
                Arg::I32(kind),
                Arg::I32(k.key),
                Arg::I32(k.physical_key),
                Arg::I32(k.modifiers as i32),
                Arg::Str(symbol.as_ref().map_or(std::ptr::null(), |s| s.as_ptr())),
                Arg::OutI32(&mut handled),
            ],
        );
        hr >= 0 && handled != 0
    }

    fn metrics(&self) -> (f64, f64, f64) {
        with_host_ui(|ui| {
            let Some(n) = ui.try_node(self.node) else {
                return (0.0, 0.0, 1.0);
            };
            let size = n.bounds.size();
            let scale = ui
                .window_of(self.node)
                .map(platform::window_scale)
                .unwrap_or(1.0);
            (size.width, size.height, scale)
        })
    }

    fn report_size(&self) {
        let Some(h) = self.handler() else { return };
        let (w, hgt, scale) = self.metrics();
        h.call("on_resize", &[Arg::F64(w), Arg::F64(hgt), Arg::F64(scale)]);
    }
}

fn layer_index(arg: &Arg) -> Option<usize> {
    usize::try_from(arg.i32()).ok().filter(|i| *i < MAX_LAYERS)
}

/// Dispatches an `IAvnPixelSurface` member.
pub fn dispatch(data: &dyn Any, member: &str, args: &mut [Arg]) -> i32 {
    let Some(s) = data.downcast_ref::<Rc<Surface>>() else {
        return E_FAIL;
    };
    let node = s.node;
    let hr = unsafe { member_of(s, node, member, args) };
    platform::request_update();
    hr
}

unsafe fn member_of(s: &Rc<Surface>, node: NodeId, member: &str, args: &mut [Arg]) -> i32 {
    let invalidate = || {
        with_host_ui(|ui| {
            if ui.exists(node) {
                ui.render_dirty = true;
            }
        })
    };
    match member {
        "get_control" => out(
            args[0].ptr() as *mut *mut c_void,
            crate::com::node_obj(node),
        ),
        "set_layer" => {
            let (Some(layer), w, h, format) = (
                layer_index(&args[0]),
                args[1].i32(),
                args[2].i32(),
                args[3].i32(),
            ) else {
                return E_INVALIDARG;
            };
            if w < 0 || h < 0 || !(0..=1).contains(&format) {
                return E_INVALIDARG;
            }
            let format = if format == 0 {
                PixelFormat::Rgba8888
            } else {
                PixelFormat::Bgra8888
            };
            pixel::set_layer(node, layer, w as u32, h as u32, format);
            invalidate();
        }
        "write_layer" => {
            let Some(layer) = layer_index(&args[0]) else {
                return E_INVALIDARG;
            };
            let (x, y, w, h) = (args[1].i32(), args[2].i32(), args[3].i32(), args[4].i32());
            let pixels = args[5].ptr() as *const u8;
            let stride = args[6].i32();
            if w < 0 || h < 0 || stride < w * 4 {
                return E_INVALIDARG;
            }
            if w == 0 || h == 0 {
                return S_OK;
            }
            if pixels.is_null() {
                return E_POINTER;
            }
            let len = (h as usize - 1) * stride as usize + w as usize * 4;
            let data = std::slice::from_raw_parts(pixels, len);
            if let Err(e) = pixel::write_layer(node, layer, x, y, w, h, data, stride as usize) {
                crate::set_last_error(&e);
                return E_FAIL;
            }
            invalidate();
        }
        "place_layer" => {
            let Some(layer) = layer_index(&args[0]) else {
                return E_INVALIDARG;
            };
            let interpolation = args[6].i32();
            if !(0..=4).contains(&interpolation) {
                return E_INVALIDARG;
            }
            let rect = Rect::new(
                args[1].f64(),
                args[2].f64(),
                args[3].f64().max(0.0),
                args[4].f64().max(0.0),
            );
            pixel::place_layer(
                node,
                layer,
                rect,
                args[5].i32() != 0,
                interpolation,
                args[7].f64(),
            );
            invalidate();
        }
        "set_background" => {
            let argb = args[0].i64() as u32;
            pixel::with_surface(node, |s| {
                s.backdrop = (argb != 0).then(|| Color::from_u32(argb))
            });
            invalidate();
        }
        "set_cursor" => {
            let cursor = args[0].i32();
            let value = match pixel::cursor_name(cursor) {
                Some(name) => Value::from(name.to_string()),
                None if cursor == -1 => Value::Null,
                None => return E_INVALIDARG,
            };
            with_host_ui(|ui| ui.set(node, p::CURSOR, value));
        }
        "set_desired_size" => {
            let size = rustolonia_core::Size::new(args[0].f64().max(0.0), args[1].f64().max(0.0));
            pixel::with_surface(node, |s| s.desired = size);
            with_host_ui(|ui| {
                if ui.exists(node) {
                    ui.invalidate_measure(node);
                }
            });
        }
        "focus" => with_host_ui(|ui| {
            if ui.exists(node) {
                input::set_focus(ui, Some(node));
            }
        }),
        "get_metrics" => {
            let (w, h, scale) = s.metrics();
            out(args[0].ptr() as *mut f64, w);
            out(args[1].ptr() as *mut f64, h);
            out(args[2].ptr() as *mut f64, scale);
        }
        "detach" => {
            s.handler.borrow_mut().take();
        }
        _ => return E_NOTIMPL,
    }
    S_OK
}
