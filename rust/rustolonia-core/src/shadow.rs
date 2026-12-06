//! Avalonia's `BoxShadows`: parsing (`BoxShadow.Parse`) and the blurred
//! alpha masks the renderer draws them with.

use crate::value::Color;

/// One `BoxShadow`: `[inset] offsetX offsetY [blur [spread]] color`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f64,
    pub offset_y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: Color,
    pub inset: bool,
}

/// Parses a comma-separated `BoxShadows` list. `"none"` (or empty) is no
/// shadow; `None` when any shadow does not parse, where Avalonia throws.
pub fn parse(s: &str) -> Option<Vec<BoxShadow>> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") {
        return Some(Vec::new());
    }
    split_top_level(s).into_iter().map(parse_one).collect()
}

/// Splits on commas outside parentheses (`rgb(0,0,0)` keeps its commas).
fn split_top_level(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn parse_one(s: &str) -> Option<BoxShadow> {
    let mut tokens: Vec<&str> = s.split_whitespace().collect();
    let inset = tokens.first() == Some(&"inset");
    if inset {
        tokens.remove(0);
    }
    // Two to four lengths, then the color.
    if !(3..=5).contains(&tokens.len()) {
        return None;
    }
    let color = Color::parse(tokens.pop()?)?;
    let n: Vec<f64> = tokens
        .iter()
        .map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect::<Option<_>>()?;
    Some(BoxShadow {
        offset_x: n[0],
        offset_y: n[1],
        blur: n.get(2).copied().unwrap_or(0.0).max(0.0),
        spread: n.get(3).copied().unwrap_or(0.0),
        color,
        inset,
    })
}

/// Skia's `ConvertRadiusToSigma`, which Avalonia's shadows use.
pub fn blur_sigma(radius: f64) -> f64 {
    if radius > 0.0 {
        0.577_35 * radius + 0.5
    } else {
        0.0
    }
}

/// Blurs an 8-bit alpha buffer in place with three box passes that
/// approximate a Gaussian of `sigma` pixels; pixels outside are clear.
pub fn blur_alpha(data: &mut [u8], width: usize, height: usize, sigma: f64) {
    if sigma <= 0.0 || width == 0 || height == 0 {
        return;
    }
    let mut tmp = vec![0u8; data.len()];
    for radius in box_radii(sigma) {
        if radius == 0 {
            continue;
        }
        box_pass(data, &mut tmp, width, height, radius, true);
        box_pass(&tmp, data, width, height, radius, false);
    }
}

/// The radii of three boxes whose succession approximates a Gaussian.
fn box_radii(sigma: f64) -> [usize; 3] {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i64;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let wlf = wl as f64;
    let m = ((12.0 * sigma * sigma - n * wlf * wlf - 4.0 * n * wlf - 3.0 * n) / (-4.0 * wlf - 4.0))
        .round() as i64;
    let mut out = [0usize; 3];
    for (i, r) in out.iter_mut().enumerate() {
        let w = if (i as i64) < m { wl } else { wu };
        *r = ((w - 1) / 2) as usize;
    }
    out
}

/// One box blur pass of `radius` along rows (`horizontal`) or columns.
fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize, horizontal: bool) {
    let (lines, len) = if horizontal { (h, w) } else { (w, h) };
    let at = |line: usize, i: usize| {
        if horizontal {
            line * w + i
        } else {
            i * w + line
        }
    };
    let window = (2 * radius + 1) as u32;
    for line in 0..lines {
        let mut sum: u32 = (0..=radius.min(len - 1))
            .map(|i| src[at(line, i)] as u32)
            .sum();
        for i in 0..len {
            dst[at(line, i)] = ((sum + window / 2) / window) as u8;
            if i + radius + 1 < len {
                sum += src[at(line, i + radius + 1)] as u32;
            }
            if i >= radius {
                sum -= src[at(line, i - radius)] as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_avalonia_forms() {
        assert_eq!(parse("none"), Some(vec![]));
        let s = parse("5 5 10 2 #80000000, inset 0 1 Red").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].offset_x, s[0].blur, s[0].spread), (5.0, 10.0, 2.0));
        assert!(!s[0].inset && s[1].inset);
        assert_eq!(s[1].blur, 0.0);
        assert!(parse("Probe text").is_none());
        assert!(parse("1 Red").is_none());
    }

    #[test]
    fn blur_keeps_mass_and_spreads() {
        let (w, h) = (21, 21);
        let mut a = vec![0u8; w * h];
        for y in 5..16 {
            for x in 5..16 {
                a[y * w + x] = 255;
            }
        }
        blur_alpha(&mut a, w, h, 2.0);
        assert!(a[10 * w + 10] > 200);
        assert!(a[10 * w + 3] > 0);
        assert!(a[10 * w + 5] < 255);
    }
}
