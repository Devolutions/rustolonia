//! Conversions between ABI values and core [`Value`]s, and adapters that
//! wrap application callbacks (commands, data templates) as core objects.

use crate::com::{alloc_str, node_obj, obj_ref, read_str, Arg, Foreign, Target};
use rustolonia_core::data::Command;
use rustolonia_core::template::{Template, TemplateKind};
use rustolonia_core::tree::{NodeId, Ui};
use rustolonia_core::value::{Brush, Color, GradientStop};
use rustolonia_core::{CornerRadius, Point, Rect, Size, Thickness, Value};
use rustolonia_sys::*;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;

// ----- UI access --------------------------------------------------------------------

thread_local! {
    /// The UI arena lent to application callbacks that run while the core
    /// holds it (template builders).
    static LENT: Cell<*mut Ui> = const { Cell::new(ptr::null_mut()) };
}

/// Runs `f` with the UI arena, also while it is lent to a callback.
pub fn with_host_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    let lent = LENT.with(|l| l.replace(ptr::null_mut()));
    if !lent.is_null() {
        // SAFETY: `lend_ui` set this from a live `&mut Ui` that its caller does
        // not use until the callback returns; the slot is cleared while `f`
        // runs so the arena is never aliased.
        let r = f(unsafe { &mut *lent });
        LENT.with(|l| l.set(lent));
        r
    } else {
        rustolonia_core::with_ui(f)
    }
}

/// Runs the effects the core queued (raised events, deferred updates). Left
/// queued while the arena is lent or borrowed: the core runs them once it is
/// released.
pub fn flush_pending_effects() {
    if !LENT.with(Cell::get).is_null() {
        return;
    }
    while let Some(Some(effect)) = rustolonia_core::tree::try_with_ui(|ui| ui.effects.pop_front()) {
        effect();
    }
}

/// Like [`with_host_ui`], returning `None` instead of panicking when the arena is busy.
pub fn try_with_host_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let lent = LENT.with(|l| l.replace(ptr::null_mut()));
    if !lent.is_null() {
        let r = f(unsafe { &mut *lent });
        LENT.with(|l| l.set(lent));
        Some(r)
    } else {
        rustolonia_core::tree::try_with_ui(f)
    }
}

/// Runs `f` now when no UI borrow is active (or the arena is lent), else on
/// a later UI turn: application code may call back into the host.
pub fn outside_ui(f: impl FnOnce() + 'static) {
    let lent = LENT.with(|l| !l.get().is_null());
    if lent || rustolonia_core::tree::try_with_ui(|_| ()).is_some() {
        f();
    } else {
        rustolonia_core::platform::set_timer(std::time::Duration::ZERO, Box::new(f));
    }
}

/// Lends `ui` to application code called by `f`.
pub fn lend_ui<R>(ui: &mut Ui, f: impl FnOnce() -> R) -> R {
    let prev = LENT.with(|l| l.replace(ui as *mut Ui));
    let r = f();
    LENT.with(|l| l.set(prev));
    r
}

// ----- variants ------------------------------------------------------------------------

pub const TAG_NONE: i32 = 0;
pub const TAG_UTF16: i32 = 1;
pub const TAG_I32: i32 = 2;
pub const TAG_F64: i32 = 3;
pub const TAG_BOOL: i32 = 4;

pub fn variant_to_value(v: &AvnVariant) -> Value {
    match v.tag {
        TAG_UTF16 => unsafe { read_str(v.utf16 as *const u16) }
            .map(Value::from)
            .unwrap_or(Value::Null),
        TAG_I32 => Value::Int(v.i32 as i64),
        TAG_F64 => Value::Double(v.f64),
        TAG_BOOL => Value::Bool(v.i32 != 0),
        _ => Value::Null,
    }
}

/// A variant for `v`; strings are host-allocated and owned by the receiver.
pub fn value_to_variant(v: &Value) -> AvnVariant {
    let mut out = AvnVariant::default();
    match v {
        Value::Null => {}
        Value::Bool(b) => {
            out.tag = TAG_BOOL;
            out.i32 = *b as i32;
        }
        Value::Int(i) if *i >= i32::MIN as i64 && *i <= i32::MAX as i64 => {
            out.tag = TAG_I32;
            out.i32 = *i as i32;
        }
        Value::Int(i) => {
            out.tag = TAG_F64;
            out.f64 = *i as f64;
        }
        Value::Double(d) => {
            out.tag = TAG_F64;
            out.f64 = *d;
        }
        other => {
            out.tag = TAG_UTF16;
            out.utf16 = alloc_str(&other.display_string()) as _;
        }
    }
    out
}

pub fn thickness(t: AvnThickness) -> Thickness {
    Thickness::new(t.left, t.top, t.right, t.bottom)
}

pub fn avn_thickness(t: Thickness) -> AvnThickness {
    AvnThickness {
        left: t.left,
        top: t.top,
        right: t.right,
        bottom: t.bottom,
    }
}

pub fn color(c: AvnColor) -> Color {
    Color::from_u32(c.argb)
}

// ----- brushes ---------------------------------------------------------------------------

fn relative(p: AvnRelativePoint) -> Point {
    // Absolute points (unit 1) cannot be resolved without the target size;
    // they are used as relative coordinates.
    Point::new(p.x, p.y)
}

fn stops(count: i32, buffer: &AvnGradientStopBuffer) -> Rc<Vec<GradientStop>> {
    Rc::new(
        buffer.stops[..count.clamp(0, 8) as usize]
            .iter()
            .map(|s| GradientStop {
                offset: s.offset,
                color: Color::from_u32(s.color.argb),
            })
            .collect(),
    )
}

pub fn linear_brush(
    opacity: f64,
    count: i32,
    buffer: &AvnGradientStopBuffer,
    start: AvnRelativePoint,
    end: AvnRelativePoint,
) -> Brush {
    Brush::Linear {
        start: relative(start),
        end: relative(end),
        stops: stops(count, buffer),
        opacity,
    }
}

pub fn radial_brush(
    opacity: f64,
    count: i32,
    buffer: &AvnGradientStopBuffer,
    center: AvnRelativePoint,
    rx: AvnRelativeScalar,
    ry: AvnRelativeScalar,
) -> Brush {
    Brush::Radial {
        center: relative(center),
        radius_x: rx.scalar,
        radius_y: ry.scalar,
        stops: stops(count, buffer),
        opacity,
    }
}

/// A brush interface pointer handed in by the application.
///
/// # Safety
/// `p` must be null or a live COM object.
pub unsafe fn brush_of(p: *mut c_void) -> Option<Brush> {
    match obj_ref(p).map(|o| &o.target) {
        Some(Target::Brush(b)) => Some(b.borrow().clone()),
        _ => None,
    }
}

// ----- foreign commands ---------------------------------------------------------------

/// An `IAvnCommand` implemented by the application.
///
/// `CanExecute` answers are cached until the command raises
/// `CanExecuteChanged`, as Avalonia only asks again then; a command that
/// cannot report changes is asked every time.
pub struct ForeignCommand {
    command: Foreign,
    /// The `CanExecuteChanged` subscription and the cache it clears.
    subscription: Option<(i64, u64)>,
}

thread_local! {
    /// `CanExecute` answers by command and parameter.
    static CAN_EXECUTE: std::cell::RefCell<std::collections::HashMap<u64, Vec<(String, bool)>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

static NEXT_COMMAND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The data of the `IAvnCommandCanExecuteChangedHandler` the host hands a
/// command: which cache to clear.
pub struct CanExecuteChanged(pub u64);

/// `IAvnCommandCanExecuteChangedHandler::invoke`, from any thread. On the UI
/// thread the attached controls re-query `CanExecute` before it returns, as
/// Avalonia's controls do.
pub fn can_execute_changed(id: u64) {
    fn requery(id: u64) -> bool {
        CAN_EXECUTE.with(|c| c.borrow_mut().remove(&id));
        rustolonia_core::platform::request_update();
        try_with_host_ui(rustolonia_core::controls::requery_commands).is_some()
    }
    if rustolonia_core::platform::check_access() && requery(id) {
        return;
    }
    rustolonia_core::platform::post(Box::new(move || {
        requery(id);
    }));
}

/// A cache key for simple parameters; other values are not cached.
fn parameter_key(parameter: &Value) -> Option<String> {
    Some(match parameter {
        Value::Null => String::new(),
        Value::Bool(b) => format!("b{b}"),
        Value::Int(i) => format!("i{i}"),
        Value::Double(d) => format!("d{d}"),
        Value::Str(s) => format!("s{s}"),
        _ => return None,
    })
}

impl ForeignCommand {
    pub fn new(command: Foreign) -> ForeignCommand {
        let id = NEXT_COMMAND.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let handler = crate::com::new_obj(
            "IAvnCommandCanExecuteChangedHandler",
            Target::Other(Box::new(CanExecuteChanged(id))),
        );
        let mut token = 0i64;
        let hr = command.call(
            "advise_can_execute_changed",
            &[
                Arg::Iface(handler, "IAvnCommandCanExecuteChangedHandler"),
                Arg::OutI64(&mut token),
            ],
        );
        // The command keeps its own reference.
        unsafe { release_raw(handler) };
        ForeignCommand {
            command,
            subscription: (hr >= 0).then_some((token, id)),
        }
    }
}

impl Drop for ForeignCommand {
    fn drop(&mut self) {
        if let Some((token, id)) = self.subscription {
            self.command
                .call("unadvise_can_execute_changed", &[Arg::I64(token)]);
            let _ = CAN_EXECUTE.try_with(|c| c.borrow_mut().remove(&id));
        }
    }
}

impl Command for ForeignCommand {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn can_execute(&self, parameter: &Value) -> bool {
        let cached = self
            .subscription
            .zip(parameter_key(parameter))
            .map(|((_, id), key)| (id, key));
        if let Some((id, key)) = &cached {
            let hit = CAN_EXECUTE.with(|c| {
                c.borrow()
                    .get(id)
                    .and_then(|v| v.iter().find(|(k, _)| k == key).map(|(_, can)| *can))
            });
            if let Some(can) = hit {
                return can;
            }
        }
        let mut can = 1i32;
        // The command owns the variant's string, as with every call into an
        // application command.
        let variant = value_to_variant(parameter);
        self.command.call(
            "can_execute",
            &[Arg::Variant(variant), Arg::OutI32(&mut can)],
        );
        if let Some((id, key)) = cached {
            CAN_EXECUTE.with(|c| c.borrow_mut().entry(id).or_default().push((key, can != 0)));
        }
        can != 0
    }

    fn execute(&self, parameter: Value) {
        let variant = value_to_variant(&parameter);
        self.command.call("execute", &[Arg::Variant(variant)]);
    }
}

pub fn free_variant(v: AvnVariant) {
    if v.tag == TAG_UTF16 && !v.utf16.is_null() {
        unsafe { crate::com::host_free(v.utf16 as *mut c_void) };
    }
}

// ----- foreign data templates --------------------------------------------------------------

/// Wraps an application `IAvnDataTemplate` as a core template.
pub fn foreign_template(template: Foreign) -> Rc<Template> {
    let template = Rc::new(template);
    let matcher = template.clone();
    Rc::new(Template::Native {
        kind: TemplateKind::Data,
        data_type: None,
        build: Rc::new(move |ui: &mut Ui, _owner: Option<NodeId>, data: &Value| {
            let variant = value_to_variant(data);
            let mut matched = 1i32;
            let mut control: *mut c_void = ptr::null_mut();
            lend_ui(ui, || {
                matcher.call("match", &[Arg::Variant(variant), Arg::OutI32(&mut matched)]);
                if matched != 0 {
                    template.call("build", &[Arg::OutIface(&mut control, "IAvnControl")]);
                }
            });
            free_variant(variant);
            if control.is_null() {
                return None;
            }
            let node = unsafe { crate::com::node_of(control) };
            // The template's result is owned by the tree now.
            unsafe { release_raw(control) };
            if let Some(n) = node {
                if !data.is_null()
                    && ui
                        .get_local(n, rustolonia_core::props::prop("DataContext"))
                        .is_none()
                {
                    ui.set(n, rustolonia_core::props::prop("DataContext"), data.clone());
                }
            }
            node
        }),
        children: None,
    })
}

/// Releases a COM pointer.
///
/// # Safety
/// `p` must be a live COM object.
pub unsafe fn release_raw(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    let vt = *(p as *const *const usize);
    let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vt.add(2));
    release(p);
}

// ----- property values --------------------------------------------------------------------

/// The value an argument carries for a property setter.
///
/// # Safety
/// Pointer arguments must be valid.
pub unsafe fn arg_value(prop_name: &str, arg: &Arg) -> Value {
    match *arg {
        Arg::I32(v) => {
            if is_nullable_bool(prop_name) {
                match v {
                    -1 => Value::Null,
                    v => Value::Bool(v != 0),
                }
            } else {
                Value::Int(v as i64)
            }
        }
        Arg::I64(v) => Value::Int(v),
        Arg::F64(v) => Value::Double(v),
        Arg::Char(c) => {
            if c == 0 {
                Value::Null
            } else {
                Value::from(String::from_utf16_lossy(&[c]))
            }
        }
        Arg::Str(p) => read_str(p).map(Value::from).unwrap_or(Value::Null),
        Arg::Variant(v) => variant_to_value(&v),
        Arg::Thickness(t) => Value::Thickness(thickness(t)),
        Arg::CornerRadius(c) => Value::CornerRadius(CornerRadius::new(
            c.top_left,
            c.top_right,
            c.bottom_right,
            c.bottom_left,
        )),
        Arg::Size(s) => Value::Size(Size::new(s.width, s.height)),
        Arg::Point(p) => Value::Point(Point::new(p.x, p.y)),
        Arg::Vector(p) => Value::Point(Point::new(p.x, p.y)),
        Arg::Rect(r) => Value::Rect(Rect::new(r.x, r.y, r.width, r.height)),
        Arg::OptionalRect(r) => {
            if r.has_value != 0 {
                Value::Rect(Rect::new(
                    r.value.x,
                    r.value.y,
                    r.value.width,
                    r.value.height,
                ))
            } else {
                Value::Null
            }
        }
        Arg::OptionalSize(s) => {
            if s.has_value != 0 {
                Value::Size(Size::new(s.value.width, s.value.height))
            } else {
                Value::Null
            }
        }
        Arg::Color(c) => Value::Color(color(c)),
        Arg::PixelPoint(p) => Value::Point(Point::new(p.x as f64, p.y as f64)),
        Arg::Iface(p, iface) => iface_value(p, iface),
        _ => Value::Null,
    }
}

/// The core value for an interface pointer of type `iface`.
///
/// # Safety
/// `p` must be null or a live COM object.
pub unsafe fn iface_value(p: *mut c_void, iface: &'static str) -> Value {
    if p.is_null() {
        return Value::Null;
    }
    if let Some(o) = obj_ref(p) {
        return match &o.target {
            Target::Node(n) => Value::Node(*n),
            Target::Brush(b) => Value::Brush(b.borrow().clone()),
            Target::ValueList(list) => Value::List(list.clone()),
            // Another owner's inline list, shared as Avalonia shares the
            // collection object.
            Target::ControlList { node, prop } if *prop == "Inlines" => Value::List(
                crate::dispatch::list_of(*node, rustolonia_core::props::p::INLINES),
            ),
            Target::Other(data) => {
                crate::composite::host_value(data.as_ref()).unwrap_or(Value::Null)
            }
            _ => Value::Null,
        };
    }
    match iface {
        "IAvnCommand" => Foreign::add_ref(p, "IAvnCommand")
            .map(|f| Value::Command(Rc::new(ForeignCommand::new(f))))
            .unwrap_or(Value::Null),
        "IAvnDataTemplate" => Foreign::add_ref(p, "IAvnDataTemplate")
            .map(|f| Value::Template(foreign_template(f)))
            .unwrap_or(Value::Null),
        _ => crate::composite::iface_value(p, iface).unwrap_or(Value::Null),
    }
}

/// The name of enum value `i` of property `prop_name`, else the number.
fn enum_text(prop_name: &str, i: i64) -> String {
    use rustolonia_core::props::{self, PropType};
    if let Some(PropType::Enum(def)) = props::find_prop(prop_name).map(props::prop_type) {
        if let Some((name, _)) = def.values.iter().find(|(_, v)| *v == i) {
            return name.to_string();
        }
    }
    i.to_string()
}

pub(crate) fn is_nullable_bool(prop: &str) -> bool {
    matches!(
        prop,
        "IsChecked" | "CanUserResize" | "MaskCompleted" | "MaskFull"
    )
}

/// Writes `value` through an out argument.
///
/// # Safety
/// Out pointers must be valid.
pub unsafe fn write_value(prop_name: &str, arg: &Arg, value: &Value) -> bool {
    match *arg {
        Arg::OutI32(p) => {
            let v = match value {
                Value::Null if is_nullable_bool(prop_name) => -1,
                Value::Bool(b) => *b as i32,
                v => v
                    .as_i64()
                    .or_else(|| v.as_f64().map(|f| f as i64))
                    .unwrap_or(0) as i32,
            };
            crate::com::out(p, v);
        }
        Arg::OutI64(p) => crate::com::out(p, value.as_i64().unwrap_or(0)),
        Arg::OutF64(p) => crate::com::out(
            p,
            value.as_f64().unwrap_or(match prop_name {
                "Width" | "Height" | "MaxWidth" | "MaxHeight" => f64::NAN,
                _ => 0.0,
            }),
        ),
        Arg::OutChar(p) => crate::com::out(
            p,
            value
                .as_str()
                .and_then(|s| s.encode_utf16().next())
                .unwrap_or(0),
        ),
        Arg::OutStr(p) => crate::com::out(
            p,
            match value {
                // Collections Avalonia never leaves null read as empty.
                Value::Null
                    if matches!(prop_name, "ColumnDefinitions" | "RowDefinitions" | "Points") =>
                {
                    alloc_str("")
                }
                Value::Null => ptr::null_mut(),
                // An enum the ABI passes as text (`TextTrimming`): its name.
                Value::Int(i) => alloc_str(&enum_text(prop_name, *i)),
                // `decimal.MinValue` / `MaxValue`, exactly.
                Value::Double(d) if d.abs() == rustolonia_core::controls::DECIMAL_MAX => {
                    let sign = if *d < 0.0 { "-" } else { "" };
                    alloc_str(&format!(
                        "{sign}{}",
                        rustolonia_core::controls::DECIMAL_MAX_TEXT
                    ))
                }
                // Avalonia parses path data into a stream geometry.
                Value::Geometry(_) => alloc_str("Avalonia.Media.StreamGeometry"),
                v => alloc_str(&v.display_string()),
            },
        ),
        Arg::OutVariant(p) => crate::com::out(p, value_to_variant(value)),
        Arg::OutThickness(p) => {
            crate::com::out(p, avn_thickness(value.as_thickness().unwrap_or_default()))
        }
        Arg::OutCornerRadius(p) => {
            let c = value.as_corner_radius().unwrap_or_default();
            crate::com::out(
                p,
                AvnCornerRadius {
                    top_left: c.top_left,
                    top_right: c.top_right,
                    bottom_right: c.bottom_right,
                    bottom_left: c.bottom_left,
                },
            )
        }
        Arg::OutSize(p) => {
            let s = match value {
                Value::Size(s) => *s,
                _ => Size::default(),
            };
            crate::com::out(
                p,
                AvnSize {
                    width: s.width,
                    height: s.height,
                },
            )
        }
        Arg::OutPoint(p) => {
            let v = match value {
                Value::Point(v) => *v,
                _ => Point::default(),
            };
            crate::com::out(p, AvnPoint { x: v.x, y: v.y })
        }
        Arg::OutVector(p) => {
            let v = match value {
                Value::Point(v) => *v,
                _ => Point::default(),
            };
            crate::com::out(p, AvnVector { x: v.x, y: v.y })
        }
        Arg::OutRect(p) => {
            let r = match value {
                Value::Rect(r) => *r,
                _ => Rect::default(),
            };
            crate::com::out(
                p,
                AvnRect {
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                },
            )
        }
        Arg::OutOptionalRect(p) => {
            let mut o: AvnOptionalRect = std::mem::zeroed();
            if let Value::Rect(r) = value {
                o.has_value = 1;
                o.value = AvnRect {
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                };
            }
            crate::com::out(p, o)
        }
        Arg::OutOptionalSize(p) => {
            let mut o: AvnOptionalSize = std::mem::zeroed();
            if let Value::Size(s) = value {
                o.has_value = 1;
                o.value = AvnSize {
                    width: s.width,
                    height: s.height,
                };
            }
            crate::com::out(p, o)
        }
        Arg::OutColor(p) => {
            let c = value
                .as_color()
                .or_else(|| value.as_brush().map(|b| b.approx_color()))
                .unwrap_or_default();
            crate::com::out(p, AvnColor { argb: c.to_u32() })
        }
        Arg::OutPixelPoint(p) => {
            let v = match value {
                Value::Point(v) => *v,
                _ => Point::default(),
            };
            crate::com::out(
                p,
                AvnPixelPoint {
                    x: v.x as i32,
                    y: v.y as i32,
                },
            )
        }
        Arg::OutIface(p, iface) => {
            let obj = match value {
                Value::Node(n) => {
                    let actual = node_obj(*n);
                    // Hand out the interface the caller asked for.
                    if actual.is_null() || iface == "IAvnControl" {
                        actual
                    } else {
                        let mut want: *mut c_void = ptr::null_mut();
                        if let Some(desc) = crate::com::iface_by_name(iface) {
                            crate::com::query_raw(actual, &desc.iid, &mut want);
                        }
                        release_raw(actual);
                        want
                    }
                }
                Value::Brush(b) => crate::com::new_obj(
                    match b {
                        Brush::Solid { .. } => "IAvnBrush",
                        Brush::Linear { .. } => "IAvnLinearGradientBrush",
                        Brush::Radial { .. } => "IAvnRadialGradientBrush",
                    },
                    Target::Brush(std::cell::RefCell::new(b.clone())),
                ),
                // The applications own command, as Avalonia returns the
                // object it was given.
                Value::Command(c) if iface == "IAvnCommand" => c
                    .as_any()
                    .and_then(|a| a.downcast_ref::<ForeignCommand>())
                    .and_then(|f| Foreign::add_ref(f.command.as_ptr(), "IAvnCommand"))
                    .map_or(ptr::null_mut(), |f| {
                        let p = f.as_ptr();
                        std::mem::forget(f);
                        p
                    }),
                _ => ptr::null_mut(),
            };
            crate::com::out(p, obj);
        }
        _ => return false,
    }
    true
}
