//! The dynamic value carried by every Avalonia property, plus colors, brushes
//! and the enum tables shared with the projected ABI (numeric values match
//! Avalonia so ABI integers need no translation).

use crate::data::{Command, Converter, DataObject, ListSource};
use crate::geom::*;
use crate::template::Template;
use crate::tree::NodeId;
use std::any::Any;
use std::fmt;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color::argb(0, 0, 0, 0);
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self { a, r, g, b }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { a: 255, r, g, b }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { a, r, g, b }
    }

    pub const fn from_u32(argb: u32) -> Self {
        Self::argb(
            (argb >> 24) as u8,
            (argb >> 16) as u8,
            (argb >> 8) as u8,
            argb as u8,
        )
    }

    pub fn to_u32(self) -> u32 {
        (self.a as u32) << 24 | (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }

    pub fn with_alpha_factor(self, factor: f64) -> Self {
        Self {
            a: (self.a as f64 * factor.clamp(0.0, 1.0)).round() as u8,
            ..self
        }
    }

    pub fn lerp(self, o: Color, t: f64) -> Color {
        let l = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
        Color::argb(
            l(self.a, o.a),
            l(self.r, o.r),
            l(self.g, o.g),
            l(self.b, o.b),
        )
    }

    pub fn parse(s: &str) -> Option<Color> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix('#') {
            let d = |i: usize, n: usize| u8::from_str_radix(hex.get(i..i + n)?, 16).ok();
            return match hex.len() {
                3 => Some(Color::rgb(d(0, 1)? * 17, d(1, 1)? * 17, d(2, 1)? * 17)),
                4 => Some(Color::argb(
                    d(0, 1)? * 17,
                    d(1, 1)? * 17,
                    d(2, 1)? * 17,
                    d(3, 1)? * 17,
                )),
                6 => Some(Color::rgb(d(0, 2)?, d(2, 2)?, d(4, 2)?)),
                8 => Some(Color::argb(d(0, 2)?, d(2, 2)?, d(4, 2)?, d(6, 2)?)),
                _ => None,
            };
        }
        if let Some(inner) = s
            .strip_prefix("rgb(")
            .or_else(|| s.strip_prefix("rgba("))
            .and_then(|r| r.strip_suffix(')'))
        {
            let n = parse_numbers(inner)?;
            let a = n
                .get(3)
                .map(|a| if *a <= 1.0 { a * 255.0 } else { *a })
                .unwrap_or(255.0);
            return Some(Color::argb(
                a.round() as u8,
                *n.first()? as u8,
                *n.get(1)? as u8,
                *n.get(2)? as u8,
            ));
        }
        named_color(s)
    }
}

pub fn named_color(name: &str) -> Option<Color> {
    let v: u32 = match name.to_ascii_lowercase().as_str() {
        "transparent" => return Some(Color::TRANSPARENT),
        "aliceblue" => 0xF0F8FF,
        "antiquewhite" => 0xFAEBD7,
        "aqua" | "cyan" => 0x00FFFF,
        "aquamarine" => 0x7FFFD4,
        "azure" => 0xF0FFFF,
        "beige" => 0xF5F5DC,
        "bisque" => 0xFFE4C4,
        "black" => 0x000000,
        "blanchedalmond" => 0xFFEBCD,
        "blue" => 0x0000FF,
        "blueviolet" => 0x8A2BE2,
        "brown" => 0xA52A2A,
        "burlywood" => 0xDEB887,
        "cadetblue" => 0x5F9EA0,
        "chartreuse" => 0x7FFF00,
        "chocolate" => 0xD2691E,
        "coral" => 0xFF7F50,
        "cornflowerblue" => 0x6495ED,
        "cornsilk" => 0xFFF8DC,
        "crimson" => 0xDC143C,
        "darkblue" => 0x00008B,
        "darkcyan" => 0x008B8B,
        "darkgoldenrod" => 0xB8860B,
        "darkgray" | "darkgrey" => 0xA9A9A9,
        "darkgreen" => 0x006400,
        "darkkhaki" => 0xBDB76B,
        "darkmagenta" => 0x8B008B,
        "darkolivegreen" => 0x556B2F,
        "darkorange" => 0xFF8C00,
        "darkorchid" => 0x9932CC,
        "darkred" => 0x8B0000,
        "darksalmon" => 0xE9967A,
        "darkseagreen" => 0x8FBC8F,
        "darkslateblue" => 0x483D8B,
        "darkslategray" | "darkslategrey" => 0x2F4F4F,
        "darkturquoise" => 0x00CED1,
        "darkviolet" => 0x9400D3,
        "deeppink" => 0xFF1493,
        "deepskyblue" => 0x00BFFF,
        "dimgray" | "dimgrey" => 0x696969,
        "dodgerblue" => 0x1E90FF,
        "firebrick" => 0xB22222,
        "floralwhite" => 0xFFFAF0,
        "forestgreen" => 0x228B22,
        "fuchsia" | "magenta" => 0xFF00FF,
        "gainsboro" => 0xDCDCDC,
        "ghostwhite" => 0xF8F8FF,
        "gold" => 0xFFD700,
        "goldenrod" => 0xDAA520,
        "gray" | "grey" => 0x808080,
        "green" => 0x008000,
        "greenyellow" => 0xADFF2F,
        "honeydew" => 0xF0FFF0,
        "hotpink" => 0xFF69B4,
        "indianred" => 0xCD5C5C,
        "indigo" => 0x4B0082,
        "ivory" => 0xFFFFF0,
        "khaki" => 0xF0E68C,
        "lavender" => 0xE6E6FA,
        "lavenderblush" => 0xFFF0F5,
        "lawngreen" => 0x7CFC00,
        "lemonchiffon" => 0xFFFACD,
        "lightblue" => 0xADD8E6,
        "lightcoral" => 0xF08080,
        "lightcyan" => 0xE0FFFF,
        "lightgoldenrodyellow" => 0xFAFAD2,
        "lightgray" | "lightgrey" => 0xD3D3D3,
        "lightgreen" => 0x90EE90,
        "lightpink" => 0xFFB6C1,
        "lightsalmon" => 0xFFA07A,
        "lightseagreen" => 0x20B2AA,
        "lightskyblue" => 0x87CEFA,
        "lightslategray" | "lightslategrey" => 0x778899,
        "lightsteelblue" => 0xB0C4DE,
        "lightyellow" => 0xFFFFE0,
        "lime" => 0x00FF00,
        "limegreen" => 0x32CD32,
        "linen" => 0xFAF0E6,
        "maroon" => 0x800000,
        "mediumaquamarine" => 0x66CDAA,
        "mediumblue" => 0x0000CD,
        "mediumorchid" => 0xBA55D3,
        "mediumpurple" => 0x9370DB,
        "mediumseagreen" => 0x3CB371,
        "mediumslateblue" => 0x7B68EE,
        "mediumspringgreen" => 0x00FA9A,
        "mediumturquoise" => 0x48D1CC,
        "mediumvioletred" => 0xC71585,
        "midnightblue" => 0x191970,
        "mintcream" => 0xF5FFFA,
        "mistyrose" => 0xFFE4E1,
        "moccasin" => 0xFFE4B5,
        "navajowhite" => 0xFFDEAD,
        "navy" => 0x000080,
        "oldlace" => 0xFDF5E6,
        "olive" => 0x808000,
        "olivedrab" => 0x6B8E23,
        "orange" => 0xFFA500,
        "orangered" => 0xFF4500,
        "orchid" => 0xDA70D6,
        "palegoldenrod" => 0xEEE8AA,
        "palegreen" => 0x98FB98,
        "paleturquoise" => 0xAFEEEE,
        "palevioletred" => 0xDB7093,
        "papayawhip" => 0xFFEFD5,
        "peachpuff" => 0xFFDAB9,
        "peru" => 0xCD853F,
        "pink" => 0xFFC0CB,
        "plum" => 0xDDA0DD,
        "powderblue" => 0xB0E0E6,
        "purple" => 0x800080,
        "red" => 0xFF0000,
        "rosybrown" => 0xBC8F8F,
        "royalblue" => 0x4169E1,
        "saddlebrown" => 0x8B4513,
        "salmon" => 0xFA8072,
        "sandybrown" => 0xF4A460,
        "seagreen" => 0x2E8B57,
        "seashell" => 0xFFF5EE,
        "sienna" => 0xA0522D,
        "silver" => 0xC0C0C0,
        "skyblue" => 0x87CEEB,
        "slateblue" => 0x6A5ACD,
        "slategray" | "slategrey" => 0x708090,
        "snow" => 0xFFFAFA,
        "springgreen" => 0x00FF7F,
        "steelblue" => 0x4682B4,
        "tan" => 0xD2B48C,
        "teal" => 0x008080,
        "thistle" => 0xD8BFD8,
        "tomato" => 0xFF6347,
        "turquoise" => 0x40E0D0,
        "violet" => 0xEE82EE,
        "wheat" => 0xF5DEB3,
        "white" => 0xFFFFFF,
        "whitesmoke" => 0xF5F5F5,
        "yellow" => 0xFFFF00,
        "yellowgreen" => 0x9ACD32,
        _ => return None,
    };
    Some(Color::from_u32(0xFF00_0000 | v))
}

#[derive(Clone, Debug, PartialEq)]
pub struct GradientStop {
    pub offset: f64,
    pub color: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    Solid {
        color: Color,
        opacity: f64,
    },
    Linear {
        start: Point,
        end: Point,
        stops: Rc<Vec<GradientStop>>,
        opacity: f64,
    },
    Radial {
        center: Point,
        radius_x: f64,
        radius_y: f64,
        stops: Rc<Vec<GradientStop>>,
        opacity: f64,
    },
}

impl Brush {
    pub fn solid(color: Color) -> Self {
        Brush::Solid {
            color,
            opacity: 1.0,
        }
    }

    pub fn parse(s: &str) -> Option<Brush> {
        Color::parse(s).map(Brush::solid)
    }

    pub fn is_transparent(&self) -> bool {
        match self {
            Brush::Solid { color, opacity } => color.a == 0 || *opacity <= 0.0,
            Brush::Linear { stops, opacity, .. } | Brush::Radial { stops, opacity, .. } => {
                *opacity <= 0.0 || stops.iter().all(|s| s.color.a == 0)
            }
        }
    }

    pub fn solid_color(&self) -> Option<Color> {
        match self {
            Brush::Solid { color, opacity } => Some(color.with_alpha_factor(*opacity)),
            _ => None,
        }
    }

    /// A representative color, used where only a flat color can be applied (text).
    pub fn approx_color(&self) -> Color {
        match self {
            Brush::Solid { color, opacity } => color.with_alpha_factor(*opacity),
            Brush::Linear { stops, opacity, .. } | Brush::Radial { stops, opacity, .. } => stops
                .first()
                .map(|s| s.color.with_alpha_factor(*opacity))
                .unwrap_or(Color::TRANSPARENT),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridUnit {
    Auto,
    Pixel,
    Star,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLength {
    pub value: f64,
    pub unit: GridUnit,
    pub min: f64,
    pub max: f64,
    /// The definition's `SharedSizeGroup`, interned (0 for none; see
    /// [`shared_size_group`]).
    pub group: u32,
}

thread_local! {
    static SHARED_GROUPS: std::cell::RefCell<Vec<Rc<str>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Interns a `SharedSizeGroup` name (empty for none).
pub fn shared_size_group(name: &str) -> u32 {
    let name = name.trim();
    if name.is_empty() {
        return 0;
    }
    SHARED_GROUPS.with(|g| {
        let mut g = g.borrow_mut();
        if let Some(i) = g.iter().position(|n| &**n == name) {
            return i as u32 + 1;
        }
        g.push(name.into());
        g.len() as u32
    })
}

/// The name of an interned `SharedSizeGroup`.
pub fn shared_size_group_name(group: u32) -> Option<Rc<str>> {
    (group > 0).then(|| SHARED_GROUPS.with(|g| g.borrow().get(group as usize - 1).cloned()))?
}

impl GridLength {
    /// Avalonia's text form: `Auto`, `2*` (`*` for one star) or pixels.
    pub fn to_avalonia_string(&self) -> String {
        match self.unit {
            GridUnit::Auto => "Auto".into(),
            // `GridLength.ToString` writes the factor, 1 included.
            GridUnit::Star => format!("{}*", format_double(self.value)),
            GridUnit::Pixel => format_double(self.value),
        }
    }

    /// The ABI's track form: the length, then `@SharedSizeGroup` if any.
    pub fn to_track_string(&self) -> String {
        match shared_size_group_name(self.group) {
            Some(g) => format!("{}@{g}", self.to_avalonia_string()),
            None => self.to_avalonia_string(),
        }
    }
}

impl GridLength {
    pub const AUTO: GridLength = GridLength {
        value: 1.0,
        unit: GridUnit::Auto,
        min: 0.0,
        max: f64::INFINITY,
        group: 0,
    };

    pub fn star(v: f64) -> Self {
        GridLength {
            value: v,
            unit: GridUnit::Star,
            ..Self::AUTO
        }
    }

    pub fn pixel(v: f64) -> Self {
        GridLength {
            value: v,
            unit: GridUnit::Pixel,
            ..Self::AUTO
        }
    }

    pub fn parse(s: &str) -> Option<GridLength> {
        if let Some((length, group)) = s.split_once('@') {
            let mut gl = Self::parse(length)?;
            gl.group = shared_size_group(group);
            return Some(gl);
        }
        let s = s.trim();
        if s.eq_ignore_ascii_case("auto") {
            return Some(Self::AUTO);
        }
        if let Some(n) = s.strip_suffix('*') {
            let v = if n.trim().is_empty() {
                1.0
            } else {
                n.trim().parse().ok()?
            };
            return Some(Self::star(v));
        }
        s.parse().ok().map(Self::pixel)
    }

    /// Parses `"Auto,*,2*,100"` (comma or whitespace separated).
    pub fn parse_list(s: &str) -> Option<Vec<GridLength>> {
        s.split(|c: char| c == ',' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .map(GridLength::parse)
            .collect()
    }
}

/// Decoded RGBA8 premultiplied bitmap.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub pixmap: tiny_skia::Pixmap,
}

impl fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bitmap({}x{})", self.width, self.height)
    }
}

impl Bitmap {
    pub fn decode(bytes: &[u8]) -> Option<Rc<Bitmap>> {
        let image = image::load_from_memory(bytes).ok()?.to_rgba8();
        Self::from_rgba(image.width(), image.height(), image.as_raw())
    }

    /// From straight (non-premultiplied) RGBA8.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Rc<Bitmap>> {
        let mut pixmap = tiny_skia::Pixmap::new(width.max(1), height.max(1))?;
        for (dst, src) in pixmap.pixels_mut().iter_mut().zip(rgba.chunks_exact(4)) {
            *dst = tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
        }
        Some(Rc::new(Bitmap {
            width,
            height,
            pixmap,
        }))
    }

    pub fn load_path(path: &str) -> Option<Rc<Bitmap>> {
        let bytes = std::fs::read(path).ok()?;
        Self::decode(&bytes)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Transform {
    Rotate { angle: f64 },
    Scale { x: f64, y: f64 },
    Translate { x: f64, y: f64 },
    Matrix(Matrix),
    Group(Vec<Transform>),
}

impl Transform {
    pub fn matrix(&self) -> Matrix {
        match self {
            Transform::Rotate { angle } => Matrix::rotation(angle.to_radians()),
            Transform::Scale { x, y } => Matrix::scale(*x, *y),
            Transform::Translate { x, y } => Matrix::translation(*x, *y),
            Transform::Matrix(m) => *m,
            Transform::Group(items) => items
                .iter()
                .fold(Matrix::IDENTITY, |acc, t| acc.then(&t.matrix())),
        }
    }

    /// Parses a transform as Avalonia's `TransformOperations.Parse` does:
    /// `none`, or functions such as `rotate(45deg) scale(2)
    /// translate(10px, 5px) skew(10deg, 0) matrix(1, 0, 0, 1, 5, 5)`. A
    /// length needs `px` and an angle `deg`, `rad`, `grad` or `turn`,
    /// unless it is zero. `None` where Avalonia throws a `FormatException`.
    pub fn parse(s: &str) -> Option<Transform> {
        let mut rest = s.trim();
        if rest.eq_ignore_ascii_case("none") {
            return Some(Transform::Matrix(Matrix::IDENTITY));
        }
        let mut items = Vec::new();
        loop {
            let (open, close) = (rest.find('(')?, rest.find(')')?);
            if close < open {
                return None;
            }
            let name = rest[..open].trim();
            items.push(parse_transform_function(
                name,
                rest[open + 1..close].trim(),
            )?);
            rest = &rest[close + 1..];
            if rest.trim().is_empty() {
                break;
            }
        }
        Some(if items.len() == 1 {
            items.pop()?
        } else {
            Transform::Group(items)
        })
    }

    /// The matrix as the ABI prints a transform: `matrix(m11, m12, m21,
    /// m22, dx, dy)`, each value rounded to six decimals so both hosts
    /// print the same text.
    pub fn to_abi_string(&self) -> String {
        let m = self.matrix();
        let n = |v: f64| {
            let r = (v * 1e6).round() / 1e6;
            let r = if r == 0.0 { 0.0 } else { r };
            let mut t = format!("{r:.6}");
            while t.ends_with('0') {
                t.pop();
            }
            if t.ends_with('.') {
                t.pop();
            }
            t
        };
        format!(
            "matrix({}, {}, {}, {}, {}, {})",
            n(m.m11),
            n(m.m12),
            n(m.m21),
            n(m.m22),
            n(m.dx),
            n(m.dy)
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum TransformUnit {
    None,
    Pixel,
    Angle(f64),
}

/// A number and its unit, as Avalonia's transform parser reads one: the
/// leading digits, `-` and `.`, then a unit name.
fn transform_value(part: &str) -> Option<(f64, TransformUnit)> {
    let split = part
        .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.'))
        .unwrap_or(part.len());
    let value = part[..split].parse::<f64>().ok()?;
    let unit = match part[split..].to_ascii_lowercase().as_str() {
        "" => TransformUnit::None,
        "px" => TransformUnit::Pixel,
        "deg" => TransformUnit::Angle(std::f64::consts::PI / 180.0),
        "rad" => TransformUnit::Angle(1.0),
        "grad" => TransformUnit::Angle(std::f64::consts::PI / 200.0),
        "turn" => TransformUnit::Angle(std::f64::consts::TAU),
        _ => return None,
    };
    Some((value, unit))
}

fn parse_transform_function(name: &str, args: &str) -> Option<Transform> {
    // One value, or two separated by the first comma.
    let pair = || -> Option<(Vec<(f64, TransformUnit)>, usize)> {
        match args.split_once(',') {
            Some((a, b)) => Some((
                vec![transform_value(a.trim())?, transform_value(b.trim())?],
                2,
            )),
            None => Some((vec![transform_value(args)?], 1)),
        }
    };
    let number = |(v, u): (f64, TransformUnit)| (u == TransformUnit::None).then_some(v);
    let length = |(v, u): (f64, TransformUnit)| match u {
        TransformUnit::Pixel => Some(v),
        TransformUnit::None if v == 0.0 => Some(0.0),
        _ => None,
    };
    let angle = |(v, u): (f64, TransformUnit)| match u {
        TransformUnit::Angle(k) => Some(v * k),
        TransformUnit::None if v == 0.0 => Some(0.0),
        _ => None,
    };
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "scale" | "scalex" | "scaley" => {
            let (v, count) = pair()?;
            let x = number(v[0])?;
            let y = v.get(1).map_or(Some(1.0), |v| number(*v))?;
            match (name.as_str(), count) {
                ("scale", 1) => Some(Transform::Scale { x, y: x }),
                ("scale", _) => Some(Transform::Scale { x, y }),
                ("scalex", 1) => Some(Transform::Scale { x, y: 1.0 }),
                ("scaley", 1) => Some(Transform::Scale { x: 1.0, y: x }),
                _ => None,
            }
        }
        "translate" | "translatex" | "translatey" => {
            let (v, count) = pair()?;
            let x = length(v[0])?;
            let y = v.get(1).map_or(Some(0.0), |v| length(*v))?;
            match (name.as_str(), count) {
                ("translate", _) => Some(Transform::Translate { x, y }),
                ("translatex", 1) => Some(Transform::Translate { x, y: 0.0 }),
                ("translatey", 1) => Some(Transform::Translate { x: 0.0, y: x }),
                _ => None,
            }
        }
        "skew" | "skewx" | "skewy" => {
            let (v, count) = pair()?;
            let x = angle(v[0])?;
            let y = v.get(1).map_or(Some(0.0), |v| angle(*v))?;
            let (x, y) = match (name.as_str(), count) {
                ("skew", _) => (x, y),
                ("skewx", 1) => (x, 0.0),
                ("skewy", 1) => (0.0, x),
                _ => return None,
            };
            Some(Transform::Matrix(Matrix {
                m12: y.tan(),
                m21: x.tan(),
                ..Matrix::IDENTITY
            }))
        }
        "rotate" => match pair()? {
            (v, 1) => Some(Transform::Rotate {
                angle: angle(v[0])?.to_degrees(),
            }),
            _ => None,
        },
        "matrix" => {
            let mut values = Vec::new();
            let mut rest = args;
            loop {
                if values.len() >= 6 {
                    return None;
                }
                match rest.split_once(',') {
                    Some((a, b)) => {
                        values.push(number(transform_value(a.trim())?)?);
                        rest = b;
                    }
                    None => {
                        if !rest.trim().is_empty() {
                            values.push(number(transform_value(rest.trim())?)?);
                        }
                        break;
                    }
                }
            }
            match values[..] {
                [m11, m12, m21, m22, dx, dy] => Some(Transform::Matrix(Matrix {
                    m11,
                    m12,
                    m21,
                    m22,
                    dx,
                    dy,
                })),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A dynamic property value.
#[derive(Clone, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    Str(Rc<str>),
    Color(Color),
    Brush(Brush),
    Thickness(Thickness),
    CornerRadius(CornerRadius),
    Size(Size),
    Point(Point),
    Rect(Rect),
    GridLengths(Rc<Vec<GridLength>>),
    Node(NodeId),
    Template(Rc<Template>),
    Command(Rc<dyn Command>),
    Object(Rc<dyn DataObject>),
    List(Rc<dyn ListSource>),
    Image(Rc<Bitmap>),
    Geometry(Rc<crate::geometry::Geometry>),
    Transform(Rc<Transform>),
    Converter(Rc<dyn Converter>),
    Strings(Rc<Vec<String>>),
    Any(Rc<dyn Any>),
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => f.write_str("Null"),
            Value::Bool(v) => write!(f, "Bool({v})"),
            Value::Int(v) => write!(f, "Int({v})"),
            Value::Double(v) => write!(f, "Double({v})"),
            Value::Str(v) => write!(f, "Str({v:?})"),
            Value::Color(v) => write!(f, "{v:?}"),
            Value::Brush(v) => write!(f, "{v:?}"),
            Value::Thickness(v) => write!(f, "{v:?}"),
            Value::CornerRadius(v) => write!(f, "{v:?}"),
            Value::Size(v) => write!(f, "{v:?}"),
            Value::Point(v) => write!(f, "{v:?}"),
            Value::Rect(v) => write!(f, "{v:?}"),
            Value::GridLengths(v) => write!(f, "{v:?}"),
            Value::Node(v) => write!(f, "{v:?}"),
            Value::Template(_) => f.write_str("Template"),
            Value::Command(_) => f.write_str("Command"),
            Value::Object(o) => write!(f, "Object({})", o.type_name()),
            Value::List(_) => f.write_str("List"),
            Value::Image(i) => write!(f, "{i:?}"),
            Value::Geometry(_) => f.write_str("Geometry"),
            Value::Transform(t) => write!(f, "{t:?}"),
            Value::Converter(_) => f.write_str("Converter"),
            Value::Strings(s) => write!(f, "{s:?}"),
            Value::Any(_) => f.write_str("Any"),
        }
    }
}

impl Value {
    pub fn str(s: impl AsRef<str>) -> Value {
        Value::Str(Rc::from(s.as_ref()))
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Identity-or-value equality used for change detection.
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Double(a), Value::Double(b)) => a == b || (a.is_nan() && b.is_nan()),
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Color(a), Value::Color(b)) => a == b,
            (Value::Brush(a), Value::Brush(b)) => a == b,
            (Value::Thickness(a), Value::Thickness(b)) => a == b,
            (Value::CornerRadius(a), Value::CornerRadius(b)) => a == b,
            (Value::Size(a), Value::Size(b)) => a == b,
            (Value::Point(a), Value::Point(b)) => a == b,
            (Value::Rect(a), Value::Rect(b)) => a == b,
            (Value::GridLengths(a), Value::GridLengths(b)) => a == b,
            (Value::Node(a), Value::Node(b)) => a == b,
            (Value::Template(a), Value::Template(b)) => Rc::ptr_eq(a, b),
            (Value::Command(a), Value::Command(b)) => Rc::ptr_eq(a, b),
            (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
            (Value::List(a), Value::List(b)) => Rc::ptr_eq(a, b),
            (Value::Image(a), Value::Image(b)) => Rc::ptr_eq(a, b),
            (Value::Geometry(a), Value::Geometry(b)) => Rc::ptr_eq(a, b),
            (Value::Transform(a), Value::Transform(b)) => a == b,
            (Value::Converter(a), Value::Converter(b)) => Rc::ptr_eq(a, b),
            (Value::Strings(a), Value::Strings(b)) => a == b,
            (Value::Any(a), Value::Any(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
            Value::Int(i) => Some(*i != 0),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Double(d) => Some(*d),
            Value::Int(i) => Some(*i as f64),
            Value::Str(s) => parse_f64(s),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Double(d) => Some(*d as i64),
            Value::Bool(b) => Some(*b as i64),
            Value::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_node(&self) -> Option<NodeId> {
        match self {
            Value::Node(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_brush(&self) -> Option<Brush> {
        match self {
            Value::Brush(b) => Some(b.clone()),
            Value::Color(c) => Some(Brush::solid(*c)),
            Value::Str(s) => Brush::parse(s),
            _ => None,
        }
    }

    pub fn as_color(&self) -> Option<Color> {
        match self {
            Value::Color(c) => Some(*c),
            Value::Brush(b) => b.solid_color(),
            Value::Str(s) => Color::parse(s),
            _ => None,
        }
    }

    pub fn as_thickness(&self) -> Option<Thickness> {
        match self {
            Value::Thickness(t) => Some(*t),
            Value::Double(d) => Some(Thickness::uniform(*d)),
            Value::Int(i) => Some(Thickness::uniform(*i as f64)),
            Value::Str(s) => Thickness::parse(s),
            _ => None,
        }
    }

    pub fn as_corner_radius(&self) -> Option<CornerRadius> {
        match self {
            Value::CornerRadius(c) => Some(*c),
            Value::Double(d) => Some(CornerRadius::uniform(*d)),
            Value::Int(i) => Some(CornerRadius::uniform(*i as f64)),
            Value::Str(s) => CornerRadius::parse(s),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<Rc<dyn DataObject>> {
        match self {
            Value::Object(o) => Some(o.clone()),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<Rc<dyn ListSource>> {
        match self {
            Value::List(l) => Some(l.clone()),
            _ => None,
        }
    }

    /// The text a `ContentPresenter`/`TextBlock` shows for this value.
    pub fn display_string(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Double(d) => format_double(*d),
            Value::Str(s) => s.to_string(),
            Value::Color(c) => format!("#{:08X}", c.to_u32()),
            Value::Object(o) => o.display_string(),
            Value::GridLengths(v) => v
                .iter()
                .map(GridLength::to_track_string)
                .collect::<Vec<_>>()
                .join(","),
            Value::Thickness(t) => format!(
                "{},{},{},{}",
                format_double(t.left),
                format_double(t.top),
                format_double(t.right),
                format_double(t.bottom)
            ),
            other => format!("{other:?}"),
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Double(d) => *d != 0.0,
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }
    }
}

pub fn format_double(d: f64) -> String {
    if d.is_nan() {
        return "NaN".into();
    }
    if d.fract() == 0.0 && d.abs() < 1e15 {
        format!("{}", d as i64)
    } else {
        let s = format!("{d:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Double(v)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::str(v)
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Str(Rc::from(v))
    }
}
impl From<Brush> for Value {
    fn from(v: Brush) -> Self {
        Value::Brush(v)
    }
}
impl From<Color> for Value {
    fn from(v: Color) -> Self {
        Value::Color(v)
    }
}
impl From<Thickness> for Value {
    fn from(v: Thickness) -> Self {
        Value::Thickness(v)
    }
}
impl From<CornerRadius> for Value {
    fn from(v: CornerRadius) -> Self {
        Value::CornerRadius(v)
    }
}
impl From<NodeId> for Value {
    fn from(v: NodeId) -> Self {
        Value::Node(v)
    }
}

/// An enum table: Avalonia names and their numeric values.
#[derive(Debug)]
pub struct EnumDef {
    pub name: &'static str,
    pub values: &'static [(&'static str, i64)],
    pub flags: bool,
}

impl EnumDef {
    pub fn parse(&self, s: &str) -> Option<i64> {
        let s = s.trim();
        if let Ok(v) = s.parse::<i64>() {
            return Some(v);
        }
        if self.flags && s.contains(',') {
            let mut acc = 0;
            for part in s.split(',') {
                acc |= self.parse(part)?;
            }
            return Some(acc);
        }
        self.values
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(s))
            .map(|(_, v)| *v)
    }

    pub fn name_of(&self, v: i64) -> Option<&'static str> {
        self.values.iter().find(|(_, x)| *x == v).map(|(n, _)| *n)
    }
}

macro_rules! enum_def {
    ($id:ident, $name:literal, [$(($n:literal, $v:expr)),* $(,)?]) => {
        pub static $id: EnumDef = EnumDef { name: $name, values: &[$(($n, $v)),*], flags: false };
    };
    ($id:ident, $name:literal, flags, [$(($n:literal, $v:expr)),* $(,)?]) => {
        pub static $id: EnumDef = EnumDef { name: $name, values: &[$(($n, $v)),*], flags: true };
    };
}

enum_def!(
    HALIGN,
    "HorizontalAlignment",
    [("Stretch", 0), ("Left", 1), ("Center", 2), ("Right", 3)]
);
enum_def!(
    VALIGN,
    "VerticalAlignment",
    [("Stretch", 0), ("Top", 1), ("Center", 2), ("Bottom", 3)]
);
enum_def!(
    ORIENTATION,
    "Orientation",
    [("Horizontal", 0), ("Vertical", 1)]
);
enum_def!(
    DOCK,
    "Dock",
    [("Left", 0), ("Bottom", 1), ("Right", 2), ("Top", 3)]
);
enum_def!(
    TEXT_WRAPPING,
    "TextWrapping",
    [("NoWrap", 0), ("Wrap", 1), ("WrapWithOverflow", 2)]
);
enum_def!(
    TEXT_TRIMMING,
    "TextTrimming",
    [
        ("None", 0),
        ("CharacterEllipsis", 1),
        ("WordEllipsis", 2),
        ("PrefixCharacterEllipsis", 3),
        ("LeadingCharacterEllipsis", 4)
    ]
);
enum_def!(
    TEXT_ALIGNMENT,
    "TextAlignment",
    [
        ("Left", 0),
        ("Center", 1),
        ("Right", 2),
        ("Start", 3),
        ("End", 4),
        ("DetectFromContent", 5),
        ("Justify", 6)
    ]
);
enum_def!(
    FONT_WEIGHT,
    "FontWeight",
    [
        ("Thin", 100),
        ("ExtraLight", 200),
        ("UltraLight", 200),
        ("Light", 300),
        ("SemiLight", 350),
        ("Normal", 400),
        ("Regular", 400),
        ("Medium", 500),
        ("DemiBold", 600),
        ("SemiBold", 600),
        ("Bold", 700),
        ("ExtraBold", 800),
        ("UltraBold", 800),
        ("Black", 900),
        ("Heavy", 900),
        ("ExtraBlack", 950),
        ("UltraBlack", 950)
    ]
);
enum_def!(
    FONT_STYLE,
    "FontStyle",
    [("Normal", 0), ("Italic", 1), ("Oblique", 2)]
);
enum_def!(
    SCROLLBAR_VISIBILITY,
    "ScrollBarVisibility",
    [("Disabled", 0), ("Auto", 1), ("Hidden", 2), ("Visible", 3)]
);
enum_def!(
    STRETCH,
    "Stretch",
    [
        ("None", 0),
        ("Fill", 1),
        ("Uniform", 2),
        ("UniformToFill", 3)
    ]
);
enum_def!(
    STRETCH_DIRECTION,
    "StretchDirection",
    [("UpOnly", 0), ("DownOnly", 1), ("Both", 2)]
);
enum_def!(
    SELECTION_MODE,
    "SelectionMode",
    flags,
    [
        ("Single", 0),
        ("Multiple", 1),
        ("Toggle", 2),
        ("AlwaysSelected", 4),
        ("SingleDate", 0),
        ("SingleRange", 1),
        ("MultipleRange", 2),
        ("None", 3)
    ]
);
enum_def!(CLICK_MODE, "ClickMode", [("Release", 0), ("Press", 1)]);
enum_def!(
    WINDOW_STARTUP_LOCATION,
    "WindowStartupLocation",
    [("Manual", 0), ("CenterScreen", 1), ("CenterOwner", 2)]
);
enum_def!(
    SIZE_TO_CONTENT,
    "SizeToContent",
    flags,
    [
        ("Manual", 0),
        ("Width", 1),
        ("Height", 2),
        ("WidthAndHeight", 3)
    ]
);
enum_def!(
    WINDOW_STATE,
    "WindowState",
    [
        ("Normal", 0),
        ("Minimized", 1),
        ("Maximized", 2),
        ("FullScreen", 3)
    ]
);
enum_def!(
    FLOW_DIRECTION,
    "FlowDirection",
    [("LeftToRight", 0), ("RightToLeft", 1)]
);
enum_def!(
    EXPAND_DIRECTION,
    "ExpandDirection",
    [("Down", 0), ("Up", 1), ("Left", 2), ("Right", 3)]
);
enum_def!(
    PLACEMENT_MODE,
    "PlacementMode",
    [
        ("Pointer", 0),
        ("Bottom", 1),
        ("Right", 2),
        ("Left", 3),
        ("Top", 4),
        ("Center", 5),
        ("AnchorAndGravity", 6),
        ("TopEdgeAlignedLeft", 7),
        ("TopEdgeAlignedRight", 8),
        ("BottomEdgeAlignedLeft", 9),
        ("BottomEdgeAlignedRight", 10),
        ("LeftEdgeAlignedTop", 11),
        ("LeftEdgeAlignedBottom", 12),
        ("RightEdgeAlignedTop", 13),
        ("RightEdgeAlignedBottom", 14)
    ]
);
enum_def!(
    TICK_PLACEMENT,
    "TickPlacement",
    [
        ("None", 0),
        ("TopLeft", 1),
        ("BottomRight", 2),
        ("Outside", 3)
    ]
);
enum_def!(
    MENU_TOGGLE_TYPE,
    "MenuItemToggleType",
    [("None", 0), ("CheckBox", 1), ("Radio", 2)]
);
enum_def!(
    GRID_RESIZE_DIRECTION,
    "GridResizeDirection",
    [("Auto", 0), ("Columns", 1), ("Rows", 2)]
);
enum_def!(
    SPLIT_VIEW_DISPLAY_MODE,
    "SplitViewDisplayMode",
    [
        ("Inline", 0),
        ("CompactInline", 1),
        ("Overlay", 2),
        ("CompactOverlay", 3),
        ("Month", 0),
        ("Year", 1),
        ("Decade", 2)
    ]
);
enum_def!(
    PEN_LINE_CAP,
    "PenLineCap",
    [("Flat", 0), ("Round", 1), ("Square", 2)]
);
enum_def!(
    PEN_LINE_JOIN,
    "PenLineJoin",
    [("Bevel", 0), ("Miter", 1), ("Round", 2)]
);
enum_def!(
    WRAP_ITEMS_ALIGNMENT,
    "WrapPanelItemsAlignment",
    [
        ("Start", 0),
        ("Center", 1),
        ("End", 2),
        ("Justify", 3),
        ("Stretch", 4),
        ("StretchAll", 5)
    ]
);
enum_def!(
    BASELINE_ALIGNMENT,
    "BaselineAlignment",
    [
        ("Top", 0),
        ("Center", 1),
        ("Bottom", 2),
        ("Baseline", 3),
        ("TextTop", 4),
        ("TextBottom", 5),
        ("Subscript", 6),
        ("Superscript", 7)
    ]
);
enum_def!(
    TEXT_DECORATION,
    "TextDecorations",
    [
        ("None", 0),
        ("Underline", 1),
        ("Strikethrough", 2),
        ("Overline", 3),
        ("Baseline", 4)
    ]
);
enum_def!(
    DAY_OF_WEEK,
    "DayOfWeek",
    [
        ("Sunday", 0),
        ("Monday", 1),
        ("Tuesday", 2),
        ("Wednesday", 3),
        ("Thursday", 4),
        ("Friday", 5),
        ("Saturday", 6)
    ]
);
enum_def!(
    CALENDAR_WEEK_RULE,
    "CalendarWeekRule",
    [
        ("FirstDay", 0),
        ("FirstFullWeek", 1),
        ("FirstFourDayWeek", 2)
    ]
);
enum_def!(
    DATE_PICKER_FORMAT,
    "CalendarDatePickerFormat",
    [("Long", 0), ("Short", 1), ("Custom", 2)]
);
enum_def!(
    FILTER_MODE,
    "AutoCompleteFilterMode",
    [
        ("None", 0),
        ("StartsWith", 1),
        ("StartsWithCaseSensitive", 2),
        ("StartsWithOrdinal", 3),
        ("StartsWithOrdinalCaseSensitive", 4),
        ("Contains", 5),
        ("ContainsCaseSensitive", 6),
        ("ContainsOrdinal", 7),
        ("ContainsOrdinalCaseSensitive", 8),
        ("Equals", 9),
        ("EqualsCaseSensitive", 10),
        ("EqualsOrdinal", 11),
        ("EqualsOrdinalCaseSensitive", 12),
        ("Custom", 13)
    ]
);
enum_def!(
    LABEL_POSITION,
    "CommandBarDefaultLabelPosition",
    [
        ("Bottom", 0),
        ("Right", 1),
        ("Collapsed", 2),
        ("Default", 0)
    ]
);
enum_def!(
    OVERFLOW_VISIBILITY,
    "CommandBarOverflowButtonVisibility",
    [("Auto", 0), ("Visible", 1), ("Collapsed", 2)]
);
enum_def!(
    PULL_DIRECTION,
    "PullDirection",
    [
        ("TopToBottom", 0),
        ("BottomToTop", 1),
        ("LeftToRight", 2),
        ("RightToLeft", 3)
    ]
);
enum_def!(
    NOTIFICATION_TYPE,
    "NotificationType",
    [
        ("Information", 0),
        ("Success", 1),
        ("Warning", 2),
        ("Error", 3)
    ]
);
enum_def!(
    NOTIFICATION_POSITION,
    "NotificationPosition",
    [
        ("TopLeft", 0),
        ("TopRight", 1),
        ("BottomLeft", 2),
        ("BottomRight", 3),
        ("TopCenter", 4),
        ("BottomCenter", 5)
    ]
);
enum_def!(
    FLEX_DIRECTION,
    "FlexDirection",
    [
        ("Row", 0),
        ("RowReverse", 1),
        ("Column", 2),
        ("ColumnReverse", 3)
    ]
);
enum_def!(
    FLEX_WRAP,
    "FlexWrap",
    [("NoWrap", 0), ("Wrap", 1), ("WrapReverse", 2)]
);
enum_def!(
    JUSTIFY_CONTENT,
    "JustifyContent",
    [
        ("FlexStart", 0),
        ("FlexEnd", 1),
        ("Center", 2),
        ("SpaceBetween", 3),
        ("SpaceAround", 4),
        ("SpaceEvenly", 5)
    ]
);
enum_def!(
    FLEX_ALIGN_ITEMS,
    "AlignItems",
    [
        ("FlexStart", 0),
        ("FlexEnd", 1),
        ("Center", 2),
        ("Stretch", 3),
        ("Auto", -1)
    ]
);
enum_def!(
    FLEX_ALIGN_CONTENT,
    "AlignContent",
    [
        ("FlexStart", 0),
        ("FlexEnd", 1),
        ("Center", 2),
        ("Stretch", 3),
        ("SpaceBetween", 4),
        ("SpaceAround", 5),
        ("SpaceEvenly", 6)
    ]
);
enum_def!(SPINNER_LOCATION, "Location", [("Left", 0), ("Right", 1)]);
enum_def!(
    VALID_SPIN_DIRECTIONS,
    "ValidSpinDirections",
    flags,
    [("None", 0), ("Increase", 1), ("Decrease", 2)]
);
enum_def!(BOX_SIZING_DUMMY, "Unused", [("None", 0)]);

pub mod halign {
    pub const STRETCH: i64 = 0;
    pub const LEFT: i64 = 1;
    pub const CENTER: i64 = 2;
    pub const RIGHT: i64 = 3;
}
pub mod valign {
    pub const STRETCH: i64 = 0;
    pub const TOP: i64 = 1;
    pub const CENTER: i64 = 2;
    pub const BOTTOM: i64 = 3;
}

// Enums of the members the parity probe found missing.
enum_def!(FILL_RULE, "FillRule", [("EvenOdd", 0), ("NonZero", 1)]);
enum_def!(
    BACKGROUND_SIZING,
    "BackgroundSizing",
    [
        ("InnerBorderEdge", 0),
        ("OuterBorderEdge", 1),
        ("CenterBorder", 2)
    ]
);
enum_def!(
    BITMAP_BLENDING_MODE,
    "BitmapBlendingMode",
    [
        ("Unspecified", 0),
        ("SourceOver", 1),
        ("Source", 2),
        ("Destination", 3),
        ("DestinationOver", 4),
        ("SourceIn", 5),
        ("DestinationIn", 6),
        ("SourceOut", 7),
        ("DestinationOut", 8),
        ("SourceAtop", 9),
        ("DestinationAtop", 10),
        ("Xor", 11),
        ("Plus", 12),
        ("Screen", 13),
        ("Overlay", 14),
        ("Darken", 15),
        ("Lighten", 16),
        ("ColorDodge", 17),
        ("ColorBurn", 18),
        ("HardLight", 19),
        ("SoftLight", 20),
        ("Difference", 21),
        ("Exclusion", 22),
        ("Multiply", 23),
        ("Hue", 24),
        ("Saturation", 25),
        ("Color", 26),
        ("Luminosity", 27)
    ]
);
enum_def!(
    FLYOUT_SHOW_MODE,
    "FlyoutShowMode",
    [
        ("Standard", 0),
        ("Transient", 1),
        ("TransientWithDismissOnPointerMoveAway", 2)
    ]
);
enum_def!(
    GRID_RESIZE_BEHAVIOR,
    "GridResizeBehavior",
    [
        ("BasedOnAlignment", 0),
        ("CurrentAndNext", 1),
        ("PreviousAndCurrent", 2),
        ("PreviousAndNext", 3)
    ]
);
enum_def!(
    SNAP_POINTS_TYPE,
    "SnapPointsType",
    [("None", 0), ("Mandatory", 1), ("MandatorySingle", 2)]
);
enum_def!(
    SNAP_POINTS_ALIGNMENT,
    "SnapPointsAlignment",
    [("Near", 0), ("Center", 1), ("Far", 2)]
);
enum_def!(
    SPLIT_VIEW_PANE_PLACEMENT,
    "SplitViewPanePlacement",
    [("Left", 0), ("Right", 1), ("Top", 2), ("Bottom", 3)]
);
enum_def!(
    WINDOW_CLOSING_BEHAVIOR,
    "WindowClosingBehavior",
    [("OwnerAndChildWindows", 0), ("OwnerWindowOnly", 1)]
);
enum_def!(
    ACCESSIBILITY_VIEW,
    "AccessibilityView",
    [("Default", 0), ("Raw", 1), ("Control", 2), ("Content", 3)]
);
enum_def!(
    IS_OFFSCREEN_BEHAVIOR,
    "IsOffscreenBehavior",
    [
        ("Default", 0),
        ("Onscreen", 1),
        ("Offscreen", 2),
        ("FromClip", 3)
    ]
);
enum_def!(
    AUTOMATION_LIVE_SETTING,
    "AutomationLiveSetting",
    [("Off", 0), ("Polite", 1), ("Assertive", 2)]
);
enum_def!(
    POPUP_ANCHOR,
    "PopupAnchor",
    flags,
    [
        ("None", 0),
        ("Top", 1),
        ("Bottom", 2),
        ("VerticalMask", 3),
        ("Left", 4),
        ("TopLeft", 5),
        ("BottomLeft", 6),
        ("Right", 8),
        ("TopRight", 9),
        ("BottomRight", 10),
        ("HorizontalMask", 12),
        ("AllMask", 15)
    ]
);
enum_def!(
    POPUP_GRAVITY,
    "PopupGravity",
    flags,
    [
        ("None", 0),
        ("Top", 1),
        ("Bottom", 2),
        ("Left", 4),
        ("TopLeft", 5),
        ("BottomLeft", 6),
        ("Right", 8),
        ("TopRight", 9),
        ("BottomRight", 10)
    ]
);
enum_def!(
    POPUP_CONSTRAINT_ADJUSTMENT,
    "PopupPositionerConstraintAdjustment",
    flags,
    [
        ("None", 0),
        ("SlideX", 1),
        ("SlideY", 2),
        ("FlipX", 4),
        ("FlipY", 8),
        ("ResizeX", 16),
        ("ResizeY", 32),
        ("All", 63)
    ]
);
