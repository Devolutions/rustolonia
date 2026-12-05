//! Path geometry: the SVG/XAML path mini-language and shape helpers.

use crate::geom::{Point, Rect};

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Quad(Point, Point),
    Close,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub cmds: Vec<Cmd>,
    pub even_odd: bool,
}

impl Geometry {
    pub fn bounds(&self) -> Rect {
        let mut min = Point::new(f64::INFINITY, f64::INFINITY);
        let mut max = Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut add = |p: &Point| {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        };
        for c in &self.cmds {
            match c {
                Cmd::Move(p) | Cmd::Line(p) => add(p),
                Cmd::Cubic(a, b, p) => {
                    add(a);
                    add(b);
                    add(p)
                }
                Cmd::Quad(a, p) => {
                    add(a);
                    add(p)
                }
                Cmd::Close => {}
            }
        }
        if min.x > max.x {
            return Rect::default();
        }
        Rect::new(min.x, min.y, max.x - min.x, max.y - min.y)
    }

    pub fn to_skia(&self, transform: impl Fn(Point) -> Point) -> Option<tiny_skia::Path> {
        let mut pb = tiny_skia::PathBuilder::new();
        for c in &self.cmds {
            match c {
                Cmd::Move(p) => {
                    let p = transform(*p);
                    pb.move_to(p.x as f32, p.y as f32)
                }
                Cmd::Line(p) => {
                    let p = transform(*p);
                    pb.line_to(p.x as f32, p.y as f32)
                }
                Cmd::Cubic(a, b, p) => {
                    let (a, b, p) = (transform(*a), transform(*b), transform(*p));
                    pb.cubic_to(
                        a.x as f32, a.y as f32, b.x as f32, b.y as f32, p.x as f32, p.y as f32,
                    )
                }
                Cmd::Quad(a, p) => {
                    let (a, p) = (transform(*a), transform(*p));
                    pb.quad_to(a.x as f32, a.y as f32, p.x as f32, p.y as f32)
                }
                Cmd::Close => pb.close(),
            }
        }
        pb.finish()
    }

    pub fn ellipse(center: Point, rx: f64, ry: f64) -> Geometry {
        const K: f64 = 0.552_284_749_8;
        let (cx, cy) = (center.x, center.y);
        Geometry {
            cmds: vec![
                Cmd::Move(Point::new(cx + rx, cy)),
                Cmd::Cubic(
                    Point::new(cx + rx, cy + ry * K),
                    Point::new(cx + rx * K, cy + ry),
                    Point::new(cx, cy + ry),
                ),
                Cmd::Cubic(
                    Point::new(cx - rx * K, cy + ry),
                    Point::new(cx - rx, cy + ry * K),
                    Point::new(cx - rx, cy),
                ),
                Cmd::Cubic(
                    Point::new(cx - rx, cy - ry * K),
                    Point::new(cx - rx * K, cy - ry),
                    Point::new(cx, cy - ry),
                ),
                Cmd::Cubic(
                    Point::new(cx + rx * K, cy - ry),
                    Point::new(cx + rx, cy - ry * K),
                    Point::new(cx + rx, cy),
                ),
                Cmd::Close,
            ],
            even_odd: false,
        }
    }

    /// An elliptical arc from `start` sweeping `sweep` degrees (0 is east,
    /// positive is clockwise), as `Arc` draws it; `sector` closes it through
    /// the center as `Sector` does.
    pub fn arc(center: Point, rx: f64, ry: f64, start: f64, sweep: f64, sector: bool) -> Geometry {
        let sweep = sweep.clamp(-360.0, 360.0);
        let at = |deg: f64| {
            let r = deg.to_radians();
            Point::new(center.x + rx * r.cos(), center.y + ry * r.sin())
        };
        let mut cmds = Vec::new();
        if sector && sweep.abs() < 360.0 {
            cmds.push(Cmd::Move(center));
            cmds.push(Cmd::Line(at(start)));
        } else {
            cmds.push(Cmd::Move(at(start)));
        }
        let segments = ((sweep.abs() / 90.0).ceil() as usize).max(1);
        let step = sweep / segments as f64;
        // Cubic approximation of each <= 90 degree piece.
        let k = 4.0 / 3.0 * (step.to_radians() / 4.0).tan();
        for i in 0..segments {
            let a0 = (start + step * i as f64).to_radians();
            let a1 = (start + step * (i + 1) as f64).to_radians();
            let p0 = Point::new(center.x + rx * a0.cos(), center.y + ry * a0.sin());
            let p1 = Point::new(center.x + rx * a1.cos(), center.y + ry * a1.sin());
            let c0 = Point::new(p0.x - k * rx * a0.sin(), p0.y + k * ry * a0.cos());
            let c1 = Point::new(p1.x + k * rx * a1.sin(), p1.y - k * ry * a1.cos());
            cmds.push(Cmd::Cubic(c0, c1, p1));
        }
        if sector || sweep.abs() >= 360.0 {
            cmds.push(Cmd::Close);
        }
        Geometry {
            cmds,
            even_odd: false,
        }
    }

    /// Parses the path mini-language (`M 0,0 L 10,10 Z`, arcs included).
    pub fn parse(s: &str) -> Option<Geometry> {
        let mut g = Geometry::default();
        let tokens = tokenize(s)?;
        let mut i = 0;
        let mut cmd = 'M';
        let mut cur = Point::default();
        let mut start = Point::default();
        let mut last_ctrl: Option<Point> = None;
        let num = |i: &mut usize| -> Option<f64> {
            match tokens.get(*i)? {
                Tok::Num(n) => {
                    *i += 1;
                    Some(*n)
                }
                _ => None,
            }
        };
        while i < tokens.len() {
            if let Tok::Cmd(c) = tokens[i] {
                cmd = c;
                i += 1;
                if c == 'F' {
                    let v = num(&mut i)?;
                    g.even_odd = v == 0.0;
                    continue;
                }
                if c == 'Z' || c == 'z' {
                    g.cmds.push(Cmd::Close);
                    cur = start;
                    last_ctrl = None;
                    continue;
                }
            }
            let rel = cmd.is_ascii_lowercase();
            let base = if rel { cur } else { Point::default() };
            let pt = |i: &mut usize| -> Option<Point> {
                let x = num(i)?;
                let y = num(i)?;
                Some(Point::new(base.x + x, base.y + y))
            };
            match cmd.to_ascii_uppercase() {
                'M' => {
                    let p = pt(&mut i)?;
                    g.cmds.push(Cmd::Move(p));
                    cur = p;
                    start = p;
                    cmd = if rel { 'l' } else { 'L' };
                    last_ctrl = None;
                }
                'L' => {
                    let p = pt(&mut i)?;
                    g.cmds.push(Cmd::Line(p));
                    cur = p;
                    last_ctrl = None;
                }
                'H' => {
                    let x = num(&mut i)?;
                    let p = Point::new(if rel { cur.x + x } else { x }, cur.y);
                    g.cmds.push(Cmd::Line(p));
                    cur = p;
                    last_ctrl = None;
                }
                'V' => {
                    let y = num(&mut i)?;
                    let p = Point::new(cur.x, if rel { cur.y + y } else { y });
                    g.cmds.push(Cmd::Line(p));
                    cur = p;
                    last_ctrl = None;
                }
                'C' => {
                    let a = pt(&mut i)?;
                    let b = pt(&mut i)?;
                    let p = pt(&mut i)?;
                    g.cmds.push(Cmd::Cubic(a, b, p));
                    last_ctrl = Some(b);
                    cur = p;
                }
                'S' => {
                    let a = match last_ctrl {
                        Some(c) => Point::new(2.0 * cur.x - c.x, 2.0 * cur.y - c.y),
                        None => cur,
                    };
                    let b = pt(&mut i)?;
                    let p = pt(&mut i)?;
                    g.cmds.push(Cmd::Cubic(a, b, p));
                    last_ctrl = Some(b);
                    cur = p;
                }
                'Q' => {
                    let a = pt(&mut i)?;
                    let p = pt(&mut i)?;
                    g.cmds.push(Cmd::Quad(a, p));
                    last_ctrl = Some(a);
                    cur = p;
                }
                'T' => {
                    let a = match last_ctrl {
                        Some(c) => Point::new(2.0 * cur.x - c.x, 2.0 * cur.y - c.y),
                        None => cur,
                    };
                    let p = pt(&mut i)?;
                    g.cmds.push(Cmd::Quad(a, p));
                    last_ctrl = Some(a);
                    cur = p;
                }
                'A' => {
                    let rx = num(&mut i)?;
                    let ry = num(&mut i)?;
                    let rot = num(&mut i)?;
                    let large = num(&mut i)? != 0.0;
                    let sweep = num(&mut i)? != 0.0;
                    let p = pt(&mut i)?;
                    arc_to(&mut g.cmds, cur, p, rx, ry, rot, large, sweep);
                    cur = p;
                    last_ctrl = None;
                }
                _ => return None,
            }
        }
        Some(g)
    }
}

#[derive(Clone, Copy, Debug)]
enum Tok {
    Cmd(char),
    Num(f64),
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == ',' {
            i += 1;
        } else if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            out.push(Tok::Cmd(c));
            i += 1;
        } else {
            let start = i;
            if chars[i] == '-' || chars[i] == '+' {
                i += 1;
            }
            let mut seen_dot = false;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == '.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else if (d == 'e' || d == 'E') && i + 1 < chars.len() {
                    i += 1;
                    if chars[i] == '-' || chars[i] == '+' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if start == i {
                return None;
            }
            let text: String = chars[start..i].iter().collect();
            out.push(Tok::Num(text.parse().ok()?));
        }
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn arc_to(
    cmds: &mut Vec<Cmd>,
    p0: Point,
    p1: Point,
    rx: f64,
    ry: f64,
    rotation_deg: f64,
    large: bool,
    sweep: bool,
) {
    if rx == 0.0 || ry == 0.0 {
        cmds.push(Cmd::Line(p1));
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    let phi = rotation_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx = (p0.x - p1.x) / 2.0;
    let dy = (p0.y - p1.y) / 2.0;
    let x1p = cos_phi * dx + sin_phi * dy;
    let y1p = -sin_phi * dx + cos_phi * dy;
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = if den == 0.0 {
        0.0
    } else {
        (num / den).max(0.0).sqrt()
    };
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cos_phi * cxp - sin_phi * cyp + (p0.x + p1.x) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (p0.y + p1.y) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let dot = ux * vx + uy * vy;
        let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            a = -a;
        }
        a
    };
    let theta1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dtheta = angle(
        (x1p - cxp) / rx,
        (y1p - cyp) / ry,
        (-x1p - cxp) / rx,
        (-y1p - cyp) / ry,
    );
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f64::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f64::consts::TAU;
    }
    let segments = (dtheta.abs() / (std::f64::consts::FRAC_PI_2))
        .ceil()
        .max(1.0) as usize;
    let delta = dtheta / segments as f64;
    let t = 4.0 / 3.0 * (delta / 4.0).tan();
    let mut theta = theta1;
    let point = |th: f64| {
        let (s, c) = th.sin_cos();
        Point::new(
            cx + rx * c * cos_phi - ry * s * sin_phi,
            cy + rx * c * sin_phi + ry * s * cos_phi,
        )
    };
    let deriv = |th: f64| {
        let (s, c) = th.sin_cos();
        Point::new(
            -rx * s * cos_phi - ry * c * sin_phi,
            -rx * s * sin_phi + ry * c * cos_phi,
        )
    };
    for _ in 0..segments {
        let a = point(theta);
        let b = point(theta + delta);
        let da = deriv(theta);
        let db = deriv(theta + delta);
        cmds.push(Cmd::Cubic(
            Point::new(a.x + t * da.x, a.y + t * da.y),
            Point::new(b.x - t * db.x, b.y - t * db.y),
            b,
        ));
        theta += delta;
    }
}
