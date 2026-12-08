//! Animations: property transitions (`Control.Transitions`), keyframe
//! animations (`Style.Animations`) and page transitions (`CrossFade`,
//! `PageSlide`). Animated values sit in the property system's animation
//! layer, above local values, and are cleared when an animation ends unless
//! it fills forward.

use crate::geom::{CornerRadius, Matrix, Point, Rect, Size, Thickness};
use crate::props::{self, p, Prop};
use crate::style::SetterValue;
use crate::tree::{Layer, NodeId, Ui};
use crate::value::{Brush, Color, Transform, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ----- easing -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub enum Easing {
    Linear,
    Named(fn(f64) -> f64),
    /// A cubic Bézier from (0,0) to (1,1) through two control points.
    Spline(f64, f64, f64, f64),
}

impl Default for Easing {
    fn default() -> Self {
        Easing::Linear
    }
}

fn ease_out(f: fn(f64) -> f64, t: f64) -> f64 {
    1.0 - f(1.0 - t)
}

fn ease_in_out(f: fn(f64) -> f64, t: f64) -> f64 {
    if t < 0.5 {
        f(t * 2.0) / 2.0
    } else {
        1.0 - f((1.0 - t) * 2.0) / 2.0
    }
}

fn quad(t: f64) -> f64 {
    t * t
}
fn cubic(t: f64) -> f64 {
    t * t * t
}
fn quartic(t: f64) -> f64 {
    t * t * t * t
}
fn quintic(t: f64) -> f64 {
    t * t * t * t * t
}
fn sine(t: f64) -> f64 {
    1.0 - (t * std::f64::consts::FRAC_PI_2).cos()
}
fn circular(t: f64) -> f64 {
    1.0 - (1.0 - t * t).max(0.0).sqrt()
}
fn exponential(t: f64) -> f64 {
    if t <= 0.0 {
        0.0
    } else {
        2f64.powf(10.0 * (t - 1.0))
    }
}
fn back(t: f64) -> f64 {
    t * t * t - t * (t * std::f64::consts::PI).sin()
}
fn elastic(t: f64) -> f64 {
    (13.0 * std::f64::consts::FRAC_PI_2 * t).sin() * 2f64.powf(10.0 * (t - 1.0))
}
fn bounce_out(t: f64) -> f64 {
    if t < 4.0 / 11.0 {
        121.0 * t * t / 16.0
    } else if t < 8.0 / 11.0 {
        363.0 / 40.0 * t * t - 99.0 / 10.0 * t + 17.0 / 5.0
    } else if t < 9.0 / 10.0 {
        4356.0 / 361.0 * t * t - 35442.0 / 1805.0 * t + 16061.0 / 1805.0
    } else {
        54.0 / 5.0 * t * t - 513.0 / 25.0 * t + 268.0 / 25.0
    }
}
fn bounce_in(t: f64) -> f64 {
    1.0 - bounce_out(1.0 - t)
}

macro_rules! easings {
    ($($base:ident => $f:expr),* $(,)?) => {
        fn named_easing(name: &str) -> Option<Easing> {
            $(
                {
                    fn ein(t: f64) -> f64 { $f(t) }
                    fn eout(t: f64) -> f64 { ease_out($f, t) }
                    fn einout(t: f64) -> f64 { ease_in_out($f, t) }
                    let base = stringify!($base);
                    if let Some(rest) = name.strip_prefix(base) {
                        return match rest {
                            "EaseIn" => Some(Easing::Named(ein)),
                            "EaseOut" => Some(Easing::Named(eout)),
                            "EaseInOut" => Some(Easing::Named(einout)),
                            _ => None,
                        };
                    }
                }
            )*
            None
        }
    };
}

easings! {
    Quadratic => quad,
    Cubic => cubic,
    Quartic => quartic,
    Quintic => quintic,
    Sine => sine,
    Circular => circular,
    Exponential => exponential,
    Back => back,
    Elastic => elastic,
}

impl Easing {
    /// Parses an Avalonia easing: a type name (`CubicEaseOut`, `LinearEasing`)
    /// or spline control points (`0.25,0.1,0.25,1`).
    pub fn parse(s: &str) -> Easing {
        let s = s.trim();
        let nums: Vec<f64> = s
            .split([',', ' '])
            .filter(|x| !x.is_empty())
            .filter_map(|x| x.parse().ok())
            .collect();
        if nums.len() == 4 {
            return Easing::Spline(nums[0], nums[1], nums[2], nums[3]);
        }
        let name = s.rsplit(':').next().unwrap_or(s);
        match name {
            "BounceEaseIn" => Easing::Named(bounce_in),
            "BounceEaseOut" => Easing::Named(bounce_out),
            "BounceEaseInOut" => Easing::Named(|t| {
                if t < 0.5 {
                    bounce_in(t * 2.0) / 2.0
                } else {
                    bounce_out(t * 2.0 - 1.0) / 2.0 + 0.5
                }
            }),
            "LinearEasing" | "Linear" | "" => Easing::Linear,
            other => named_easing(other).unwrap_or(Easing::Linear),
        }
    }

    pub fn ease(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::Named(f) => f(t),
            Easing::Spline(x1, y1, x2, y2) => spline(x1, y1, x2, y2, t),
        }
    }
}

fn spline(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let bez = |a: f64, b: f64, t: f64| {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * a + 3.0 * mt * t * t * b + t * t * t
    };
    // Solve x(t) = x by bisection: robust for any monotonic spline.
    let (mut lo, mut hi) = (0.0, 1.0);
    let mut t = x;
    for _ in 0..40 {
        let cx = bez(x1, x2, t);
        if (cx - x).abs() < 1e-6 {
            break;
        }
        if cx < x {
            lo = t;
        } else {
            hi = t;
        }
        t = (lo + hi) / 2.0;
    }
    bez(y1, y2, t)
}

/// Parses a `TimeSpan` (`0:0:0.25`, `00:00:01`, `250ms`, `0.3s`, or seconds).
pub fn parse_duration(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some(ms) = s.strip_suffix("ms") {
        return ms.trim().parse::<f64>().ok().map(|v| v / 1000.0);
    }
    if let Some(sec) = s.strip_suffix('s') {
        return sec.trim().parse().ok();
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.as_slice() {
        [h, m, sec] => {
            let (days, h) = match h.split_once('.') {
                Some((d, h)) => (d.parse::<f64>().ok()?, h),
                None => (0.0, *h),
            };
            Some(
                days * 86_400.0
                    + h.parse::<f64>().ok()? * 3600.0
                    + m.parse::<f64>().ok()? * 60.0
                    + sec.parse::<f64>().ok()?,
            )
        }
        [m, sec] => Some(m.parse::<f64>().ok()? * 60.0 + sec.parse::<f64>().ok()?),
        [sec] => sec.parse().ok(),
        _ => None,
    }
}

// ----- interpolation --------------------------------------------------------------------------

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_color(a: Color, b: Color, t: f64) -> Color {
    let c = |x: u8, y: u8| lerp(x as f64, y as f64, t).round().clamp(0.0, 255.0) as u8;
    Color {
        a: c(a.a, b.a),
        r: c(a.r, b.r),
        g: c(a.g, b.g),
        b: c(a.b, b.b),
    }
}

fn lerp_thickness(a: Thickness, b: Thickness, t: f64) -> Thickness {
    Thickness {
        left: lerp(a.left, b.left, t),
        top: lerp(a.top, b.top, t),
        right: lerp(a.right, b.right, t),
        bottom: lerp(a.bottom, b.bottom, t),
    }
}

fn lerp_matrix(a: &Matrix, b: &Matrix, t: f64) -> Matrix {
    Matrix {
        m11: lerp(a.m11, b.m11, t),
        m12: lerp(a.m12, b.m12, t),
        m21: lerp(a.m21, b.m21, t),
        m22: lerp(a.m22, b.m22, t),
        dx: lerp(a.dx, b.dx, t),
        dy: lerp(a.dy, b.dy, t),
    }
}

fn lerp_transform(a: &Transform, b: &Transform, t: f64) -> Transform {
    match (a, b) {
        (Transform::Rotate { angle: x }, Transform::Rotate { angle: y }) => Transform::Rotate {
            angle: lerp(*x, *y, t),
        },
        (Transform::Scale { x: ax, y: ay }, Transform::Scale { x: bx, y: by }) => {
            Transform::Scale {
                x: lerp(*ax, *bx, t),
                y: lerp(*ay, *by, t),
            }
        }
        (Transform::Translate { x: ax, y: ay }, Transform::Translate { x: bx, y: by }) => {
            Transform::Translate {
                x: lerp(*ax, *bx, t),
                y: lerp(*ay, *by, t),
            }
        }
        (Transform::Group(xs), Transform::Group(ys)) if xs.len() == ys.len() => Transform::Group(
            xs.iter()
                .zip(ys.iter())
                .map(|(x, y)| lerp_transform(x, y, t))
                .collect(),
        ),
        _ => Transform::Matrix(lerp_matrix(&a.matrix(), &b.matrix(), t)),
    }
}

/// An identity transform shaped like `t`, so a transform animates from or
/// to "none".
fn identity_like(t: &Transform) -> Transform {
    match t {
        Transform::Rotate { .. } => Transform::Rotate { angle: 0.0 },
        Transform::Scale { .. } => Transform::Scale { x: 1.0, y: 1.0 },
        Transform::Translate { .. } => Transform::Translate { x: 0.0, y: 0.0 },
        Transform::Group(items) => Transform::Group(items.iter().map(identity_like).collect()),
        Transform::Matrix(_) => Transform::Matrix(Matrix::IDENTITY),
    }
}

/// Interpolates between two values; values that cannot be interpolated switch
/// at the end (`t >= 1`).
pub fn interpolate(a: &Value, b: &Value, t: f64) -> Value {
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    match (a, b) {
        (Value::Double(x), Value::Double(y)) => Value::Double(lerp(*x, *y, t)),
        (Value::Int(x), Value::Int(y)) => Value::Int(lerp(*x as f64, *y as f64, t).round() as i64),
        (Value::Double(x), Value::Int(y)) => Value::Double(lerp(*x, *y as f64, t)),
        (Value::Int(x), Value::Double(y)) => Value::Double(lerp(*x as f64, *y, t)),
        (Value::Color(x), Value::Color(y)) => Value::Color(lerp_color(*x, *y, t)),
        (Value::Brush(x), Value::Brush(y)) => match (x, y) {
            (
                Brush::Solid {
                    color: c1,
                    opacity: o1,
                },
                Brush::Solid {
                    color: c2,
                    opacity: o2,
                },
            ) => Value::Brush(Brush::Solid {
                color: lerp_color(*c1, *c2, t),
                opacity: lerp(*o1, *o2, t),
            }),
            _ => {
                if t < 0.5 {
                    a.clone()
                } else {
                    b.clone()
                }
            }
        },
        (Value::Null, Value::Brush(Brush::Solid { color, opacity })) => {
            let from = Color { a: 0, ..*color };
            Value::Brush(Brush::Solid {
                color: lerp_color(from, *color, t),
                opacity: *opacity,
            })
        }
        (Value::Brush(Brush::Solid { color, opacity }), Value::Null) => {
            let to = Color { a: 0, ..*color };
            Value::Brush(Brush::Solid {
                color: lerp_color(*color, to, t),
                opacity: *opacity,
            })
        }
        (Value::Thickness(x), Value::Thickness(y)) => Value::Thickness(lerp_thickness(*x, *y, t)),
        (Value::CornerRadius(x), Value::CornerRadius(y)) => Value::CornerRadius(CornerRadius {
            top_left: lerp(x.top_left, y.top_left, t),
            top_right: lerp(x.top_right, y.top_right, t),
            bottom_right: lerp(x.bottom_right, y.bottom_right, t),
            bottom_left: lerp(x.bottom_left, y.bottom_left, t),
        }),
        (Value::Point(x), Value::Point(y)) => {
            Value::Point(Point::new(lerp(x.x, y.x, t), lerp(x.y, y.y, t)))
        }
        (Value::Size(x), Value::Size(y)) => Value::Size(Size::new(
            lerp(x.width, y.width, t),
            lerp(x.height, y.height, t),
        )),
        (Value::Rect(x), Value::Rect(y)) => Value::Rect(Rect::new(
            lerp(x.x, y.x, t),
            lerp(x.y, y.y, t),
            lerp(x.width, y.width, t),
            lerp(x.height, y.height, t),
        )),
        (Value::Transform(x), Value::Transform(y)) => {
            Value::Transform(Rc::new(lerp_transform(x, y, t)))
        }
        (Value::Null, Value::Transform(y)) => {
            Value::Transform(Rc::new(lerp_transform(&identity_like(y), y, t)))
        }
        (Value::Transform(x), Value::Null) => {
            Value::Transform(Rc::new(lerp_transform(x, &identity_like(x), t)))
        }
        _ => a.clone(),
    }
}

/// Whether `a` and `b` can be interpolated (otherwise a transition is not run).
pub fn interpolable(a: &Value, b: &Value) -> bool {
    use Value as V;
    matches!(
        (a, b),
        (V::Double(_) | V::Int(_), V::Double(_) | V::Int(_))
            | (V::Color(_), V::Color(_))
            | (V::Brush(_), V::Brush(_))
            | (V::Null, V::Brush(Brush::Solid { .. }))
            | (V::Brush(Brush::Solid { .. }), V::Null)
            | (V::Thickness(_), V::Thickness(_))
            | (V::CornerRadius(_), V::CornerRadius(_))
            | (V::Point(_), V::Point(_))
            | (V::Size(_), V::Size(_))
            | (V::Rect(_), V::Rect(_))
            | (V::Transform(_) | V::Null, V::Transform(_))
            | (V::Transform(_), V::Null)
    )
}

// ----- transitions --------------------------------------------------------------------------

/// One `*Transition` of a control's `Transitions`.
#[derive(Clone, Debug)]
pub struct Transition {
    pub prop: Prop,
    pub duration: f64,
    pub delay: f64,
    pub easing: Easing,
}

/// The value of `Control.Transitions`.
#[derive(Clone, Debug, Default)]
pub struct Transitions(pub Vec<Transition>);

impl Transitions {
    pub fn find(&self, prop: Prop) -> Option<&Transition> {
        self.0.iter().find(|t| t.prop == prop)
    }
}

/// Builds a transition from its element attributes.
pub fn transition_from(attr: &dyn Fn(&str) -> Option<String>) -> Option<Transition> {
    let name = attr("Property")?;
    let name = name.trim_matches(|c| c == '(' || c == ')');
    let name = name.rsplit(':').next().unwrap_or(name);
    let name = match name.split_once('.') {
        Some((owner, member)) if crate::types::lookup(owner).is_some() => member,
        _ => name,
    };
    Some(Transition {
        prop: props::prop(name),
        duration: attr("Duration")
            .and_then(|d| parse_duration(&d))
            .unwrap_or(0.0),
        delay: attr("Delay")
            .and_then(|d| parse_duration(&d))
            .unwrap_or(0.0),
        easing: attr("Easing").map_or(Easing::Linear, |e| Easing::parse(&e)),
    })
}

pub fn transitions_of(ui: &Ui, id: NodeId) -> Option<Rc<Transitions>> {
    let node = ui.try_node(id)?;
    let slot = node.slots.get(&p::TRANSITIONS)?;
    let v = slot.values.iter().flatten().next()?;
    match v {
        Value::Any(a) => a.clone().downcast::<Transitions>().ok(),
        _ => None,
    }
}

// ----- keyframe animations ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    None,
    Forward,
    Backward,
    Both,
}

#[derive(Clone)]
pub struct KeyFrame {
    /// 0..=1.
    pub cue: f64,
    pub setters: Vec<(Prop, SetterValue)>,
}

/// An `Animation` (in `Style.Animations` or started from code).
#[derive(Clone)]
pub struct Animation {
    pub duration: f64,
    pub delay: f64,
    /// `None` repeats forever.
    pub iterations: Option<u64>,
    pub direction: Direction,
    pub fill: Fill,
    pub easing: Easing,
    pub speed: f64,
    pub keyframes: Vec<KeyFrame>,
}

impl Default for Animation {
    fn default() -> Self {
        Animation {
            duration: 0.0,
            delay: 0.0,
            iterations: Some(1),
            direction: Direction::Normal,
            fill: Fill::None,
            easing: Easing::Linear,
            speed: 1.0,
            keyframes: Vec::new(),
        }
    }
}

impl Animation {
    /// Applies `Animation` element attributes.
    pub fn from_attrs(attr: &dyn Fn(&str) -> Option<String>) -> Animation {
        let mut a = Animation {
            duration: attr("Duration")
                .and_then(|d| parse_duration(&d))
                .unwrap_or(0.0),
            delay: attr("Delay")
                .and_then(|d| parse_duration(&d))
                .unwrap_or(0.0),
            easing: attr("Easing").map_or(Easing::Linear, |e| Easing::parse(&e)),
            speed: attr("SpeedRatio")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1.0),
            ..Animation::default()
        };
        if let Some(n) = attr("IterationCount") {
            a.iterations = if n.eq_ignore_ascii_case("Infinite") {
                None
            } else {
                n.trim().parse().ok().or(Some(1))
            };
        }
        if let Some(d) = attr("PlaybackDirection") {
            a.direction = match d.as_str() {
                "Reverse" => Direction::Reverse,
                "Alternate" => Direction::Alternate,
                "AlternateReverse" => Direction::AlternateReverse,
                _ => Direction::Normal,
            };
        }
        if let Some(f) = attr("FillMode") {
            a.fill = match f.as_str() {
                "Forward" => Fill::Forward,
                "Backward" => Fill::Backward,
                "Both" => Fill::Both,
                _ => Fill::None,
            };
        }
        a
    }

    /// Parses a cue (`50%`, `0.5`).
    pub fn parse_cue(s: &str) -> f64 {
        let s = s.trim();
        let v = match s.strip_suffix('%') {
            Some(p) => p.trim().parse::<f64>().unwrap_or(0.0) / 100.0,
            None => s.parse::<f64>().unwrap_or(0.0),
        };
        v.clamp(0.0, 1.0)
    }
}

// ----- page transitions ----------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum PageTransition {
    CrossFade {
        duration: f64,
        easing: Easing,
    },
    PageSlide {
        duration: f64,
        vertical: bool,
        easing: Easing,
    },
    /// `Rotate3DTransition`, drawn as a horizontal (or vertical) squeeze.
    Rotate3D {
        duration: f64,
        vertical: bool,
        easing: Easing,
    },
    Composite(Vec<PageTransition>),
}

impl PageTransition {
    pub fn from_element(name: &str, attr: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        let duration = attr("Duration")
            .and_then(|d| parse_duration(&d))
            .unwrap_or(0.25);
        let vertical = attr("Orientation").is_some_and(|o| o.eq_ignore_ascii_case("Vertical"));
        Some(match name {
            "CrossFade" => PageTransition::CrossFade {
                duration,
                easing: attr("FadeInEasing")
                    .or_else(|| attr("Easing"))
                    .map_or(Easing::Linear, |e| Easing::parse(&e)),
            },
            "PageSlide" => PageTransition::PageSlide {
                duration,
                vertical,
                easing: attr("SlideInEasing")
                    .or_else(|| attr("Easing"))
                    .map_or(Easing::Linear, |e| Easing::parse(&e)),
            },
            "Rotate3DTransition" => PageTransition::Rotate3D {
                duration,
                vertical,
                easing: Easing::Linear,
            },
            _ => return None,
        })
    }

    pub fn duration(&self) -> f64 {
        match self {
            PageTransition::CrossFade { duration, .. }
            | PageTransition::PageSlide { duration, .. }
            | PageTransition::Rotate3D { duration, .. } => *duration,
            PageTransition::Composite(items) => {
                items.iter().map(|t| t.duration()).fold(0.0, f64::max)
            }
        }
    }
}

pub fn page_transition_of(v: &Value) -> Option<Rc<PageTransition>> {
    match v {
        Value::Any(a) => a.clone().downcast::<PageTransition>().ok(),
        _ => None,
    }
}

/// Animates `from` (old page, may be `None`) out and `to` (new page) in
/// inside a container of size `extent`; `forward` sets the slide direction.
/// `done` runs when it finishes (or at once without a transition).
pub fn run_page_transition(
    ui: &mut Ui,
    transition: &PageTransition,
    from: Option<NodeId>,
    to: Option<NodeId>,
    extent: Size,
    forward: bool,
    done: Box<dyn FnOnce(&mut Ui)>,
) {
    let mut parts: Vec<(NodeId, Prop, Value, Value, f64, Easing)> = Vec::new();
    collect_page_parts(transition, from, to, extent, forward, &mut parts);
    if parts.is_empty() {
        done(ui);
        return;
    }
    let total = transition.duration();
    let group = next_id();
    for (node, prop, a, b, duration, easing) in parts {
        ui.set_layer(node, prop, Layer::Animation, Some(a.clone()));
        start(
            ui,
            Running {
                id: next_id(),
                group,
                node,
                started: now(),
                delay: 0.0,
                kind: Kind::Tween {
                    prop,
                    from: a,
                    to: b,
                    duration,
                    easing,
                    hold: true,
                },
            },
        );
    }
    let ids: Vec<NodeId> = from.into_iter().chain(to).collect();
    after(
        total,
        Box::new(move |ui| {
            stop_group(ui, group);
            for n in ids {
                if ui.exists(n) {
                    ui.set_layer(n, p::OPACITY, Layer::Animation, None);
                    ui.set_layer(n, p::RENDER_TRANSFORM, Layer::Animation, None);
                }
            }
            done(ui);
        }),
    );
}

fn collect_page_parts(
    t: &PageTransition,
    from: Option<NodeId>,
    to: Option<NodeId>,
    extent: Size,
    forward: bool,
    out: &mut Vec<(NodeId, Prop, Value, Value, f64, Easing)>,
) {
    let translate = |x: f64, y: f64| Value::Transform(Rc::new(Transform::Translate { x, y }));
    let scale = |x: f64, y: f64| Value::Transform(Rc::new(Transform::Scale { x, y }));
    match t {
        PageTransition::CrossFade { duration, easing } => {
            if let Some(f) = from {
                out.push((
                    f,
                    p::OPACITY,
                    Value::Double(1.0),
                    Value::Double(0.0),
                    *duration,
                    *easing,
                ));
            }
            if let Some(n) = to {
                out.push((
                    n,
                    p::OPACITY,
                    Value::Double(0.0),
                    Value::Double(1.0),
                    *duration,
                    *easing,
                ));
            }
        }
        PageTransition::PageSlide {
            duration,
            vertical,
            easing,
        } => {
            let sign = if forward { 1.0 } else { -1.0 };
            let (dx, dy) = if *vertical {
                (0.0, extent.height * sign)
            } else {
                (extent.width * sign, 0.0)
            };
            if let Some(f) = from {
                out.push((
                    f,
                    p::RENDER_TRANSFORM,
                    translate(0.0, 0.0),
                    translate(-dx, -dy),
                    *duration,
                    *easing,
                ));
            }
            if let Some(n) = to {
                out.push((
                    n,
                    p::RENDER_TRANSFORM,
                    translate(dx, dy),
                    translate(0.0, 0.0),
                    *duration,
                    *easing,
                ));
            }
        }
        PageTransition::Rotate3D {
            duration,
            vertical,
            easing,
        } => {
            let (sx, sy) = if *vertical { (1.0, 0.0) } else { (0.0, 1.0) };
            let half = duration / 2.0;
            if let Some(f) = from {
                out.push((
                    f,
                    p::RENDER_TRANSFORM,
                    scale(1.0, 1.0),
                    scale(sx, sy),
                    half,
                    *easing,
                ));
            }
            if let Some(n) = to {
                out.push((
                    n,
                    p::OPACITY,
                    Value::Double(0.0),
                    Value::Double(1.0),
                    0.0001 + half,
                    Easing::Named(|t| if t < 0.999 { 0.0 } else { 1.0 }),
                ));
                out.push((
                    n,
                    p::RENDER_TRANSFORM,
                    scale(sx, sy),
                    scale(1.0, 1.0),
                    *duration,
                    Easing::Named(|t| ((t - 0.5) * 2.0).max(0.0)),
                ));
            }
        }
        PageTransition::Composite(items) => {
            for i in items {
                collect_page_parts(i, from, to, extent, forward, out);
            }
        }
    }
}

// ----- the animation clock ------------------------------------------------------------------

enum Kind {
    Tween {
        prop: Prop,
        from: Value,
        to: Value,
        duration: f64,
        easing: Easing,
        /// Keep the final value in the animation layer (cleared by the owner).
        hold: bool,
    },
    KeyFrames {
        anim: Rc<Animation>,
        /// Per animated property, its (cue, value) stops.
        tracks: Vec<(Prop, Vec<(f64, Value)>)>,
    },
    Callback(Option<Box<dyn FnOnce(&mut Ui)>>, f64),
}

struct Running {
    id: u64,
    group: u64,
    node: NodeId,
    started: f64,
    delay: f64,
    kind: Kind,
}

thread_local! {
    static RUNNING: RefCell<Vec<Running>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static APPLYING: Cell<bool> = const { Cell::new(false) };
    static CLOCK: Cell<Option<f64>> = const { Cell::new(None) };
    /// Keyframe animations started by styles: (node, animation ptr, run id).
    static STYLE_RUNS: RefCell<Vec<(NodeId, usize, u64)>> = const { RefCell::new(Vec::new()) };
}

fn next_id() -> u64 {
    NEXT.with(|n| {
        let v = n.get();
        n.set(v + 1);
        v
    })
}

/// The animation clock in seconds (overridable for deterministic tests).
pub fn now() -> f64 {
    CLOCK
        .with(|c| c.get())
        .unwrap_or_else(crate::platform::animation_time)
}

/// Pins the animation clock (tests and offscreen rendering); `None` follows
/// the platform clock again.
pub fn set_clock(t: Option<f64>) {
    CLOCK.with(|c| c.set(t));
}

/// Whether the animation layer is being written by an animation (so
/// transitions are not triggered by it).
pub fn applying() -> bool {
    APPLYING.with(|a| a.get())
}

fn start(ui: &mut Ui, run: Running) -> u64 {
    let id = run.id;
    RUNNING.with(|r| r.borrow_mut().push(run));
    ui.render_dirty = true;
    crate::platform::request_animation_frame();
    id
}

/// Runs `f` after `seconds` on the animation clock.
pub fn after(seconds: f64, f: Box<dyn FnOnce(&mut Ui)>) -> u64 {
    let run = Running {
        id: next_id(),
        group: 0,
        node: NodeId {
            index: u32::MAX,
            generation: 0,
        },
        started: now(),
        delay: 0.0,
        kind: Kind::Callback(Some(f), seconds),
    };
    let id = run.id;
    RUNNING.with(|r| r.borrow_mut().push(run));
    crate::platform::request_animation_frame();
    id
}

/// Animates `prop` of `node` from `from` to `to`.
pub fn tween(
    ui: &mut Ui,
    node: NodeId,
    prop: Prop,
    from: Value,
    to: Value,
    duration: f64,
    easing: Easing,
) -> u64 {
    set_animated(ui, node, prop, Some(from.clone()));
    start(
        ui,
        Running {
            id: next_id(),
            group: 0,
            node,
            started: now(),
            delay: 0.0,
            kind: Kind::Tween {
                prop,
                from,
                to,
                duration,
                easing,
                hold: false,
            },
        },
    )
}

fn set_animated(ui: &mut Ui, node: NodeId, prop: Prop, v: Option<Value>) {
    APPLYING.with(|a| a.set(true));
    ui.set_layer(node, prop, Layer::Animation, v);
    APPLYING.with(|a| a.set(false));
}

/// Starts a keyframe animation on `node`; returns its id.
pub fn run_animation(ui: &mut Ui, node: NodeId, anim: Rc<Animation>) -> u64 {
    let mut props_in_order: Vec<Prop> = Vec::new();
    for kf in &anim.keyframes {
        for (prop, _) in &kf.setters {
            if !props_in_order.contains(prop) {
                props_in_order.push(*prop);
            }
        }
    }
    let mut tracks = Vec::new();
    for prop in props_in_order {
        let base = ui.get_base(node, prop);
        let mut stops: Vec<(f64, Value)> = Vec::new();
        for kf in &anim.keyframes {
            for (sp, sv) in &kf.setters {
                if *sp == prop {
                    let v = resolve(ui, node, prop, sv);
                    stops.push((kf.cue, v));
                }
            }
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.first().is_none_or(|s| s.0 > 0.0) {
            stops.insert(0, (0.0, base.clone()));
        }
        if stops.last().is_none_or(|s| s.0 < 1.0) {
            stops.push((1.0, base));
        }
        tracks.push((prop, stops));
    }
    let run = Running {
        id: next_id(),
        group: 0,
        node,
        started: now(),
        delay: anim.delay,
        kind: Kind::KeyFrames { anim, tracks },
    };
    apply(ui, &run, now());
    start(ui, run)
}

fn resolve(ui: &mut Ui, node: NodeId, prop: Prop, sv: &SetterValue) -> Value {
    match sv {
        SetterValue::Value(v) => v.clone(),
        SetterValue::Raw(s) => props::coerce(prop, Value::str(&**s)),
        SetterValue::Resource { key } => {
            crate::resources::find_resource(ui, node, key).unwrap_or_default()
        }
        SetterValue::Binding(b) => {
            crate::binding::evaluate_detached(ui, node, prop, b).unwrap_or_default()
        }
        SetterValue::TemplateBinding { source, .. } => ui
            .node(node)
            .templated_parent
            .map(|tp| ui.get(tp, *source))
            .unwrap_or_default(),
    }
}

/// Stops an animation; its animated values are removed unless it filled
/// forward and finished.
pub fn stop(ui: &mut Ui, id: u64) {
    let removed: Vec<Running> = RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        let (gone, keep): (Vec<Running>, Vec<Running>) = r.drain(..).partition(|x| x.id == id);
        *r = keep;
        gone
    });
    for run in removed {
        clear_run(ui, &run);
    }
}

fn stop_group(ui: &mut Ui, group: u64) {
    let removed: Vec<Running> = RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        let (gone, keep): (Vec<Running>, Vec<Running>) =
            r.drain(..).partition(|x| x.group == group && group != 0);
        *r = keep;
        gone
    });
    for run in removed {
        clear_run(ui, &run);
    }
}

fn clear_run(ui: &mut Ui, run: &Running) {
    if !ui.exists(run.node) {
        return;
    }
    match &run.kind {
        Kind::Tween { prop, hold, .. } if !hold => set_animated(ui, run.node, *prop, None),
        Kind::KeyFrames { tracks, .. } => {
            for (prop, _) in tracks {
                set_animated(ui, run.node, *prop, None);
            }
        }
        _ => {}
    }
}

/// Stops every animation of `node` (when it is destroyed).
pub fn forget(node: NodeId) {
    RUNNING.with(|r| {
        if let Ok(mut r) = r.try_borrow_mut() {
            r.retain(|x| x.node != node || matches!(x.kind, Kind::Callback(..)));
        }
    });
    STYLE_RUNS.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.retain(|x| x.0 != node);
        }
    });
}

/// Whether any animation is running.
pub fn is_active() -> bool {
    RUNNING.with(|r| !r.borrow().is_empty())
}

/// Advances all animations to the current clock; returns whether any is
/// still running (the caller schedules another frame).
pub fn tick(ui: &mut Ui) -> bool {
    let t = now();
    let runs: Vec<Running> = RUNNING.with(|r| std::mem::take(&mut *r.borrow_mut()));
    if runs.is_empty() {
        return false;
    }
    let mut keep = Vec::new();
    let mut callbacks: Vec<Box<dyn FnOnce(&mut Ui)>> = Vec::new();
    for mut run in runs {
        if let Kind::Callback(f, delay) = &mut run.kind {
            if t - run.started >= *delay {
                if let Some(f) = f.take() {
                    callbacks.push(f);
                }
            } else {
                keep.push(run);
            }
            continue;
        }
        if !ui.exists(run.node) {
            continue;
        }
        let finished = apply(ui, &run, t);
        if finished {
            match &run.kind {
                Kind::Tween {
                    hold: false, prop, ..
                } => {
                    set_animated(ui, run.node, *prop, None);
                }
                Kind::KeyFrames { anim, tracks } => {
                    if matches!(anim.fill, Fill::None | Fill::Backward) {
                        for (prop, _) in tracks {
                            set_animated(ui, run.node, *prop, None);
                        }
                    }
                }
                _ => {}
            }
        } else {
            keep.push(run);
        }
    }
    RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        // Animations started while ticking were pushed meanwhile.
        keep.append(&mut r);
        *r = keep;
    });
    for f in callbacks {
        f(ui);
    }
    ui.render_dirty = true;
    let active = is_active();
    if active {
        crate::platform::request_animation_frame();
    }
    active
}

/// Writes the animated values of `run` at time `t`; returns whether it has
/// finished.
fn apply(ui: &mut Ui, run: &Running, t: f64) -> bool {
    let elapsed = t - run.started - run.delay;
    match &run.kind {
        Kind::Tween {
            prop,
            from,
            to,
            duration,
            easing,
            ..
        } => {
            let progress = if *duration <= 0.0 {
                1.0
            } else {
                (elapsed / duration).clamp(0.0, 1.0)
            };
            if elapsed < 0.0 {
                return false;
            }
            let v = interpolate(from, to, easing.ease(progress));
            set_animated(ui, run.node, *prop, Some(v));
            progress >= 1.0
        }
        Kind::KeyFrames { anim, tracks } => {
            if elapsed < 0.0 {
                if matches!(anim.fill, Fill::Backward | Fill::Both) {
                    write_tracks(ui, run.node, tracks, 0.0);
                }
                return false;
            }
            let duration = (anim.duration / anim.speed.max(1e-6)).max(1e-6);
            let iteration = (elapsed / duration).floor();
            let finished = anim.iterations.is_some_and(|n| iteration >= n as f64);
            let mut local = if finished {
                1.0
            } else {
                (elapsed / duration).fract()
            };
            let odd = (if finished {
                anim.iterations.unwrap_or(1).saturating_sub(1) as f64
            } else {
                iteration
            }) as u64
                % 2
                == 1;
            local = match anim.direction {
                Direction::Normal => local,
                Direction::Reverse => 1.0 - local,
                Direction::Alternate => {
                    if odd {
                        1.0 - local
                    } else {
                        local
                    }
                }
                Direction::AlternateReverse => {
                    if odd {
                        local
                    } else {
                        1.0 - local
                    }
                }
            };
            write_tracks(ui, run.node, tracks, anim.easing.ease(local));
            finished
        }
        Kind::Callback(..) => false,
    }
}

fn write_tracks(ui: &mut Ui, node: NodeId, tracks: &[(Prop, Vec<(f64, Value)>)], t: f64) {
    for (prop, stops) in tracks {
        let v = sample(stops, t);
        set_animated(ui, node, *prop, Some(v));
    }
}

fn sample(stops: &[(f64, Value)], t: f64) -> Value {
    let Some(i) = stops.iter().position(|s| s.0 >= t) else {
        return stops.last().map(|s| s.1.clone()).unwrap_or_default();
    };
    if i == 0 {
        return stops[0].1.clone();
    }
    let (c0, v0) = &stops[i - 1];
    let (c1, v1) = &stops[i];
    let span = (c1 - c0).max(1e-9);
    let local = (t - c0) / span;
    // Values that cannot be interpolated step at the next keyframe.
    let v = interpolate(v0, v1, local);
    if v.same(v0) && !v0.same(v1) && local < 1.0 {
        v0.clone()
    } else {
        v
    }
}

// ----- hooks for the property system and styles --------------------------------------------

/// Called by [`Ui::set_layer`] before a non-animation layer changes: when
/// the control has a transition for `prop`, starts it from the current
/// (possibly animated) value `old` toward the new base value.
pub fn on_base_value_changed(ui: &mut Ui, id: NodeId, prop: Prop, old: &Value) {
    if applying() {
        return;
    }
    let Some(transitions) = transitions_of(ui, id) else {
        return;
    };
    let Some(tr) = transitions.find(prop).cloned() else {
        return;
    };
    // Only animate controls that are on screen and laid out: the first
    // style application is not a transition.
    let laid_out = ui
        .try_node(id)
        .is_some_and(|n| n.bounds.width > 0.0 || n.bounds.height > 0.0);
    if !laid_out || ui.window_of(id).is_none() || tr.duration <= 0.0 {
        return;
    }
    let target = ui.get_base(id, prop);
    if old.same(&target) || !interpolable(old, &target) {
        return;
    }
    // Retarget a running transition of the same property.
    RUNNING.with(|r| {
        r.borrow_mut().retain(|x| {
            !(x.node == id && matches!(&x.kind, Kind::Tween { prop: q, .. } if *q == prop))
        })
    });
    set_animated(ui, id, prop, Some(old.clone()));
    start(
        ui,
        Running {
            id: next_id(),
            group: 0,
            node: id,
            started: now(),
            delay: tr.delay,
            kind: Kind::Tween {
                prop,
                from: old.clone(),
                to: target,
                duration: tr.duration,
                easing: tr.easing,
                hold: false,
            },
        },
    );
}

/// Starts or stops the style animations of `id` to match the styles that
/// currently apply to it.
pub fn sync_style_animations(ui: &mut Ui, id: NodeId, wanted: &[Rc<Animation>]) {
    let current: Vec<(usize, u64)> = STYLE_RUNS.with(|s| {
        s.borrow()
            .iter()
            .filter(|x| x.0 == id)
            .map(|x| (x.1, x.2))
            .collect()
    });
    if current.is_empty() && wanted.is_empty() {
        return;
    }
    let key = |a: &Rc<Animation>| Rc::as_ptr(a) as usize;
    for (ptr, run) in &current {
        if !wanted.iter().any(|w| key(w) == *ptr) {
            stop(ui, *run);
            STYLE_RUNS.with(|s| s.borrow_mut().retain(|x| x.2 != *run));
        }
    }
    for w in wanted {
        if !current.iter().any(|(ptr, _)| *ptr == key(w)) {
            let run = run_animation(ui, id, w.clone());
            STYLE_RUNS.with(|s| s.borrow_mut().push((id, key(w), run)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_and_durations() {
        assert_eq!(parse_duration("0:0:0.25"), Some(0.25));
        assert_eq!(parse_duration("00:00:01"), Some(1.0));
        assert_eq!(parse_duration("150ms"), Some(0.15));
        for name in [
            "CubicEaseOut",
            "QuadraticEaseInOut",
            "SineEaseIn",
            "BounceEaseOut",
            "ElasticEaseIn",
            "0.25,0.1,0.25,1",
        ] {
            let e = Easing::parse(name);
            assert!((e.ease(0.0)).abs() < 1e-3, "{name} starts at 0");
            assert!((e.ease(1.0) - 1.0).abs() < 1e-3, "{name} ends at 1");
        }
        assert!(Easing::parse("CubicEaseOut").ease(0.5) > 0.5);
    }

    #[test]
    fn interpolates_values() {
        let v = interpolate(&Value::Double(0.0), &Value::Double(10.0), 0.25);
        assert_eq!(v.as_f64(), Some(2.5));
        let a = Value::Brush(Brush::solid(Color::from_u32(0xFF000000)));
        let b = Value::Brush(Brush::solid(Color::from_u32(0xFFFFFFFF)));
        let m = interpolate(&a, &b, 0.5).as_brush().unwrap().approx_color();
        assert!((126..=129).contains(&m.r));
        assert!(interpolable(&a, &b));
        assert!(!interpolable(&Value::str("a"), &Value::str("b")));
    }
}
