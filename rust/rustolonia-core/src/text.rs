//! Text shaping, layout and glyph rendering (cosmic-text).

use crate::geom::{Point, Rect, Size};
use crate::value::Color;
use cosmic_text::{
    Attrs, Buffer, Family, FeatureTag, FontFeatures, FontSystem, LayoutGlyph, Metrics, Shaping,
    Stretch, Style, SwashCache, SwashContent, Weight, Wrap,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static FONTS: RefCell<Option<FontSystem>> = const { RefCell::new(None) };
    static SWASH: RefCell<Option<SwashCache>> = const { RefCell::new(None) };
    static CACHE: RefCell<HashMap<TextKey, Rc<TextLayout>>> = RefCell::new(HashMap::new());
}

pub fn with_fonts<R>(f: impl FnOnce(&mut FontSystem) -> R) -> R {
    FONTS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let fs = guard.get_or_insert_with(|| {
            let mut fs = FontSystem::new();
            // The browser has no system fonts: Inter (fonts/OFL.txt) is
            // built in, as Avalonia's browser apps use it by default.
            #[cfg(target_os = "emscripten")]
            for data in [
                &include_bytes!("../fonts/Inter-Regular.ttf")[..],
                &include_bytes!("../fonts/Inter-SemiBold.ttf")[..],
                &include_bytes!("../fonts/Inter-Bold.ttf")[..],
            ] {
                fs.db_mut().load_font_data(data.to_vec());
            }
            let db = fs.db_mut();
            for family in default_family_names() {
                if db
                    .faces()
                    .any(|f| f.families.iter().any(|(n, _)| n == family))
                {
                    db.set_sans_serif_family(*family);
                    break;
                }
            }
            for mono in [
                "Cascadia Mono",
                "Consolas",
                "Menlo",
                "DejaVu Sans Mono",
                "Liberation Mono",
            ] {
                if db
                    .faces()
                    .any(|f| f.families.iter().any(|(n, _)| n == mono))
                {
                    db.set_monospace_family(mono);
                    break;
                }
            }
            fs
        });
        f(fs)
    })
}

fn default_family_names() -> &'static [&'static str] {
    &[
        "Segoe UI",
        "Inter",
        "SF Pro Text",
        "Helvetica Neue",
        "Cantarell",
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
        "Arial",
    ]
}

/// Registers font data (e.g. an embedded application font).
pub fn load_font_data(data: Vec<u8>) {
    with_fonts(|fs| fs.db_mut().load_font_data(data));
    CACHE.with(|c| c.borrow_mut().clear());
    FAMILIES.with(|f| f.borrow_mut().clear());
    WEIGHTS.with(|f| f.borrow_mut().clear());
}

#[derive(Clone, PartialEq, Debug)]
pub struct TextStyle {
    pub family: Rc<str>,
    pub size: f64,
    pub weight: u16,
    pub italic: bool,
    /// Avalonia's `FontStretch`, UltraCondensed (1) to UltraExpanded (9).
    pub stretch: u16,
    /// Avalonia's `FontFeatures` string ("+liga, -kern, ss01=2").
    pub features: Rc<str>,
    pub line_height: f64,
    pub letter_spacing: f64,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            family: Rc::from(""),
            size: 14.0,
            weight: 400,
            italic: false,
            stretch: 5,
            features: Rc::from(""),
            line_height: f64::NAN,
            letter_spacing: 0.0,
        }
    }
}

impl TextStyle {
    /// Applies a `FontVariations` string ("wght=700,wdth=85,slnt=-10"): the
    /// registered axes select the nearest installed face, as the font system
    /// has no variable-font instancing.
    pub fn apply_variations(&mut self, variations: &str) {
        for item in variations.split(',') {
            let Some((tag, value)) = item.split_once('=') else {
                continue;
            };
            let Ok(v) = value.trim().parse::<f64>() else {
                continue;
            };
            if !v.is_finite() {
                continue;
            }
            match tag.trim() {
                "wght" => self.weight = v.round().clamp(1.0, 1000.0) as u16,
                "wdth" => self.stretch = stretch_from_width(v),
                "slnt" => self.italic = v != 0.0,
                "ital" => self.italic = v >= 0.5,
                _ => {}
            }
        }
    }
}

/// The `FontStretch` (1 to 9) nearest a `wdth` axis percentage.
fn stretch_from_width(percent: f64) -> u16 {
    const WIDTHS: [f64; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];
    let mut best = 5;
    let mut gap = f64::INFINITY;
    for (i, w) in WIDTHS.iter().enumerate() {
        let d = (percent - w).abs();
        if d < gap {
            gap = d;
            best = i as u16 + 1;
        }
    }
    best
}

fn stretch_of(value: u16) -> Stretch {
    match value {
        1 => Stretch::UltraCondensed,
        2 => Stretch::ExtraCondensed,
        3 => Stretch::Condensed,
        4 => Stretch::SemiCondensed,
        6 => Stretch::SemiExpanded,
        7 => Stretch::Expanded,
        8 => Stretch::ExtraExpanded,
        9 => Stretch::UltraExpanded,
        _ => Stretch::Normal,
    }
}

/// Parses Avalonia's `FontFeatures` list: comma-separated items of
/// `[+|-]tag[[start:end]][=value]`, where the value is a number, `on` or
/// `off`. Ranges are ignored: the feature applies to the whole text.
pub fn parse_font_features(list: &str) -> Vec<([u8; 4], u32)> {
    let mut out = Vec::new();
    for item in list.split(',') {
        let mut s = item.trim();
        let mut value = 1u32;
        if let Some(rest) = s.strip_prefix('+') {
            s = rest.trim_start();
        } else if let Some(rest) = s.strip_prefix('-') {
            s = rest.trim_start();
            value = 0;
        }
        let (head, explicit) = match s.split_once('=') {
            Some((h, v)) => (h.trim(), Some(v.trim())),
            None => (s, None),
        };
        let head = match head.find('[') {
            Some(i) => head[..i].trim(),
            None => head,
        };
        let bytes = head.as_bytes();
        if bytes.len() != 4
            || !bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            continue;
        }
        if let Some(v) = explicit {
            value = match v {
                "on" => 1,
                "off" => 0,
                n => match n.parse() {
                    Ok(n) => n,
                    Err(_) => continue,
                },
            };
        }
        out.push(([bytes[0], bytes[1], bytes[2], bytes[3]], value));
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Trimming {
    None,
    Character,
    Word,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextKey {
    text: Rc<str>,
    family: Rc<str>,
    size: u64,
    weight: u16,
    italic: bool,
    stretch: u16,
    features: Rc<str>,
    line_height: u64,
    wrap: bool,
    trimming: Trimming,
    max_width: u64,
    max_lines: u32,
    letter_spacing: u64,
    /// Fingerprint of the rich-text runs; 0 for plain text.
    runs: u64,
}

/// `TextDecorationLocation` bits of a [`RunStyle`].
pub const DECORATION_UNDERLINE: u8 = 1;
pub const DECORATION_OVERLINE: u8 = 2;
pub const DECORATION_STRIKETHROUGH: u8 = 4;
pub const DECORATION_BASELINE: u8 = 8;

/// Avalonia's `BaselineAlignment.Baseline`, the default.
pub const BASELINE_ALIGNMENT_BASELINE: u8 = 3;

/// The formatting of one run of rich text, such as a `Run` in a
/// `TextBlock`'s `Inlines`: its resolved font plus what is drawn around
/// the glyphs.
#[derive(Clone, PartialEq, Debug)]
pub struct RunStyle {
    pub style: TextStyle,
    /// The run's own foreground; `None` draws in the block's.
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    /// `DECORATION_*` bits.
    pub decorations: u8,
    /// Avalonia's `BaselineAlignment` (Top 0 ... Superscript 7).
    pub baseline: u8,
    /// The size of an embedded control (`InlineUIContainer`): the run is
    /// a placeholder that keeps that much room in the line.
    pub object: Option<Size>,
}

impl RunStyle {
    pub fn new(style: TextStyle) -> Self {
        RunStyle {
            style,
            foreground: None,
            background: None,
            decorations: 0,
            baseline: BASELINE_ALIGNMENT_BASELINE,
            object: None,
        }
    }
}

/// The text an embedded control's placeholder lays out.
pub const OBJECT_PLACEHOLDER: &str = "\u{A0}";

pub struct Line {
    pub top: f64,
    pub baseline: f64,
    pub height: f64,
    pub width: f64,
    pub glyphs: Vec<LayoutGlyph>,
    /// Byte range of the source text covered by the line.
    pub start: usize,
    pub end: usize,
}

pub struct TextLayout {
    pub text: Rc<str>,
    /// Text actually laid out (trimmed text ends with an ellipsis).
    pub shown: Rc<str>,
    pub size: Size,
    pub lines: Vec<Line>,
    pub line_height: f64,
    /// The styles of rich text: a glyph's `metadata` is its run's index
    /// plus one, 0 for the block's own style. Empty for plain text.
    pub runs: Rc<[RunStyle]>,
}

impl TextLayout {
    /// The run style of `glyph`, `None` for the block's own style.
    pub fn run_of(&self, glyph: &LayoutGlyph) -> Option<&RunStyle> {
        glyph.metadata.checked_sub(1).and_then(|i| self.runs.get(i))
    }

    /// Spans of consecutive glyphs of one run on each line, as
    /// `(line, run index, x, width)`: where run backgrounds and
    /// decorations go.
    pub fn run_spans(&self) -> Vec<(usize, usize, f64, f64)> {
        let mut out = Vec::new();
        for (li, line) in self.lines.iter().enumerate() {
            let mut current: Option<(usize, f64, f64)> = None;
            for g in &line.glyphs {
                let (x0, x1) = (g.x as f64, (g.x + g.w) as f64);
                match &mut current {
                    Some((run, start, end)) if *run == g.metadata => {
                        *start = start.min(x0);
                        *end = end.max(x1);
                    }
                    _ => {
                        if let Some((run, start, end)) = current.take() {
                            if run > 0 {
                                out.push((li, run - 1, start, end - start));
                            }
                        }
                        current = Some((g.metadata, x0, x1));
                    }
                }
            }
            if let Some((run, start, end)) = current {
                if run > 0 {
                    out.push((li, run - 1, start, end - start));
                }
            }
        }
        out
    }

    /// Where each embedded control's placeholder is: `(run index, line,
    /// x)`, in layout coordinates.
    pub fn object_positions(&self) -> Vec<(usize, usize, f64)> {
        let mut out = Vec::new();
        for (li, line) in self.lines.iter().enumerate() {
            for g in &line.glyphs {
                if let Some(i) = g.metadata.checked_sub(1) {
                    if self.runs.get(i).is_some_and(|r| r.object.is_some())
                        && !out.iter().any(|(run, _, _)| *run == i)
                    {
                        out.push((i, li, g.x as f64));
                    }
                }
            }
        }
        out
    }

    /// X position (and line) of the caret before byte `index` of `shown`.
    pub fn caret_position(&self, index: usize) -> (usize, f64) {
        for (li, line) in self.lines.iter().enumerate() {
            let last_line = li + 1 == self.lines.len();
            if index < line.start || (index > line.end && !last_line) {
                continue;
            }
            if index == line.end && !last_line && index < self.lines[li + 1].start.max(line.end + 1)
            {
                // End of a wrapped line: prefer the next line start unless at hard break.
            }
            let mut x = 0.0;
            for g in &line.glyphs {
                if g.start >= index {
                    return (li, g.x as f64);
                }
                x = (g.x + g.w) as f64;
            }
            return (li, x);
        }
        let last = self.lines.len().saturating_sub(1);
        (last, self.lines.last().map(|l| l.width).unwrap_or(0.0))
    }

    /// Byte index nearest to `p` (layout coordinates).
    pub fn hit_test(&self, p: Point) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let line = self
            .lines
            .iter()
            .find(|l| p.y < l.top + l.height)
            .unwrap_or_else(|| self.lines.last().unwrap());
        for g in &line.glyphs {
            let mid = (g.x + g.w / 2.0) as f64;
            if p.x < mid {
                return g.start;
            }
        }
        line.glyphs
            .last()
            .map(|g| g.end)
            .unwrap_or(line.start)
            .max(line.start)
    }

    /// Rectangles covering bytes `start..end` (selection highlight).
    pub fn range_rects(&self, start: usize, end: usize) -> Vec<Rect> {
        let mut out = Vec::new();
        for line in &self.lines {
            let mut x0 = None;
            let mut x1 = 0.0;
            for g in &line.glyphs {
                if g.end > start && g.start < end {
                    if x0.is_none() {
                        x0 = Some(g.x as f64);
                    }
                    x1 = (g.x + g.w) as f64;
                }
            }
            if let Some(x0) = x0 {
                out.push(Rect::new(x0, line.top, x1 - x0, line.height));
            }
        }
        out
    }
}

/// A resolved font family: a generic family or an installed family name.
#[derive(Clone)]
enum FamilyChoice {
    SansSerif,
    Monospace,
    Serif,
    Named(String),
}

impl FamilyChoice {
    fn family(&self) -> Family<'_> {
        match self {
            FamilyChoice::SansSerif => Family::SansSerif,
            FamilyChoice::Monospace => Family::Monospace,
            FamilyChoice::Serif => Family::Serif,
            FamilyChoice::Named(n) => Family::Name(n),
        }
    }
}

thread_local! {
    static FAMILIES: RefCell<HashMap<String, FamilyChoice>> = RefCell::new(HashMap::new());
    static WEIGHTS: RefCell<HashMap<(String, u16, bool), u16>> = RefCell::new(HashMap::new());
}

/// The available weight CSS font matching picks for `desired`: for 400-500
/// first up to 500, then down, then up; below 400 down first; above 500 up
/// first. `desired` itself when nothing is available.
fn nearest_weight(available: &[u16], desired: u16) -> u16 {
    let d = desired as i32;
    let rank = |w: u16| {
        let w = w as i32;
        let group = if (400..=500).contains(&d) {
            if (d..=500).contains(&w) {
                0
            } else if w < d {
                1
            } else {
                2
            }
        } else if d < 400 {
            (w > d) as i32
        } else {
            (w < d) as i32
        };
        (group, (w - d).abs())
    };
    available
        .iter()
        .copied()
        .min_by_key(|w| rank(*w))
        .unwrap_or(desired)
}

/// The weight to ask for so `family` matches: the font system only matches
/// exact weights (falling back to any font of that weight), so the request
/// is snapped to the family's nearest weight by the CSS font-matching rules.
fn matched_weight(fs: &FontSystem, family: &FamilyChoice, weight: u16, italic: bool) -> u16 {
    let name = fs.db().family_name(&family.family()).to_string();
    let key = (name, weight, italic);
    if let Some(w) = WEIGHTS.with(|c| c.borrow().get(&key).copied()) {
        return w;
    }
    let style_ok =
        |s: cosmic_text::fontdb::Style| (s != cosmic_text::fontdb::Style::Normal) == italic;
    let mut weights: Vec<u16> = fs
        .db()
        .faces()
        .filter(|f| f.families.iter().any(|(n, _)| *n == key.0))
        .filter(|f| style_ok(f.style))
        .map(|f| f.weight.0)
        .collect();
    if weights.is_empty() {
        weights = fs
            .db()
            .faces()
            .filter(|f| f.families.iter().any(|(n, _)| *n == key.0))
            .map(|f| f.weight.0)
            .collect();
    }
    let w = nearest_weight(&weights, weight);
    WEIGHTS.with(|c| c.borrow_mut().insert(key, w));
    w
}

/// The installed width of `family` nearest `want` (the font system only
/// matches exact widths).
fn matched_stretch(fs: &FontSystem, family: &FamilyChoice, want: Stretch) -> Stretch {
    let name = fs.db().family_name(&family.family()).to_string();
    fs.db()
        .faces()
        .filter(|f| f.families.iter().any(|(n, _)| *n == name))
        .map(|f| f.stretch)
        .min_by_key(|s| (s.to_number() as i32 - want.to_number() as i32).abs())
        .unwrap_or(Stretch::Normal)
}

/// Resolves a `FontFamily` list ("Segoe UI Variable, Segoe UI") to the first
/// entry that is a generic family or installed, as Avalonia does; sans-serif
/// when none is.
fn family_of(fs: &FontSystem, list: &str) -> FamilyChoice {
    if let Some(c) = FAMILIES.with(|f| f.borrow().get(list).cloned()) {
        return c;
    }
    let mut choice = FamilyChoice::SansSerif;
    for entry in list.split(',') {
        let name = entry
            .rsplit('#')
            .next()
            .unwrap_or(entry)
            .trim()
            .trim_matches(|c| c == '\'' || c == '"');
        let generic = match name {
            "" => continue,
            "$Default" | "Default" | "Inter" | "sans-serif" | "SansSerif" => {
                Some(FamilyChoice::SansSerif)
            }
            "Monospace" | "monospace" => Some(FamilyChoice::Monospace),
            "Serif" | "serif" => Some(FamilyChoice::Serif),
            _ => None,
        };
        if let Some(g) = generic {
            choice = g;
            break;
        }
        let installed = fs
            .db()
            .faces()
            .flat_map(|f| f.families.iter())
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(n, _)| n.clone());
        if let Some(n) = installed {
            choice = FamilyChoice::Named(n);
            break;
        }
        if name == "Courier New" {
            choice = FamilyChoice::Monospace;
            break;
        }
    }
    FAMILIES.with(|f| f.borrow_mut().insert(list.to_string(), choice.clone()));
    choice
}

/// Lays out `text` (cached).
pub fn layout(
    text: &str,
    style: &TextStyle,
    max_width: f64,
    wrap: bool,
    trimming: Trimming,
    max_lines: u32,
) -> Rc<TextLayout> {
    let max_width = if max_width.is_finite() && max_width > 0.0 {
        max_width
    } else {
        f64::INFINITY
    };
    let key = TextKey {
        text: Rc::from(text),
        family: style.family.clone(),
        size: style.size.to_bits(),
        weight: style.weight,
        italic: style.italic,
        stretch: style.stretch,
        features: style.features.clone(),
        line_height: style.line_height.to_bits(),
        wrap,
        trimming,
        max_width: if wrap || trimming != Trimming::None {
            max_width.to_bits()
        } else {
            0
        },
        max_lines,
        letter_spacing: style.letter_spacing.to_bits(),
        runs: 0,
    };
    if let Some(l) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return l;
    }
    let layout = Rc::new(build(
        &key.text,
        style,
        &[],
        max_width,
        wrap,
        trimming,
        max_lines,
    ));
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 8000 {
            c.clear();
        }
        c.insert(key, layout.clone());
    });
    layout
}

/// Lays out rich text: `runs` are consecutive pieces of text, each in its
/// own style, over the block's `style` (cached).
pub fn layout_rich(
    runs: &[(String, RunStyle)],
    style: &TextStyle,
    max_width: f64,
    wrap: bool,
    trimming: Trimming,
    max_lines: u32,
) -> Rc<TextLayout> {
    use std::hash::{Hash, Hasher};
    if runs.is_empty() {
        return layout("", style, max_width, wrap, trimming, max_lines);
    }
    let max_width = if max_width.is_finite() && max_width > 0.0 {
        max_width
    } else {
        f64::INFINITY
    };
    let text: String = runs.iter().map(|(t, _)| t.as_str()).collect();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (t, r) in runs {
        t.hash(&mut hasher);
        format!("{r:?}").hash(&mut hasher);
    }
    let key = TextKey {
        text: Rc::from(text.as_str()),
        family: style.family.clone(),
        size: style.size.to_bits(),
        weight: style.weight,
        italic: style.italic,
        stretch: style.stretch,
        features: style.features.clone(),
        line_height: style.line_height.to_bits(),
        wrap,
        trimming,
        max_width: if wrap || trimming != Trimming::None {
            max_width.to_bits()
        } else {
            0
        },
        max_lines,
        letter_spacing: style.letter_spacing.to_bits(),
        runs: hasher.finish() | 1,
    };
    if let Some(l) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return l;
    }
    let layout = Rc::new(build(
        &key.text, style, runs, max_width, wrap, trimming, max_lines,
    ));
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 8000 {
            c.clear();
        }
        c.insert(key, layout.clone());
    });
    layout
}

pub fn clear_cache() {
    CACHE.with(|c| c.borrow_mut().clear());
}

fn line_height_for(style: &TextStyle) -> f64 {
    if style.line_height.is_finite() && style.line_height > 0.0 {
        style.line_height
    } else {
        // Segoe UI's line spacing (Avalonia's Fluent font falls back to it);
        // fractional, as layout rounds to device pixels once.
        style.size * 1.33
    }
}

/// The font attributes of `style`, its family resolved to `family`.
fn attrs_of<'a>(fs: &FontSystem, family: &'a FamilyChoice, style: &TextStyle) -> Attrs<'a> {
    let weight = matched_weight(fs, family, style.weight, style.italic);
    let mut attrs = Attrs::new().family(family.family()).weight(Weight(weight));
    if style.italic {
        attrs = attrs.style(Style::Italic);
    }
    if style.stretch != 5 {
        attrs = attrs.stretch(matched_stretch(fs, family, stretch_of(style.stretch)));
    }
    if !style.features.is_empty() {
        let mut features = FontFeatures::new();
        for (tag, value) in parse_font_features(&style.features) {
            features.set(FeatureTag::new(&tag), value);
        }
        attrs = attrs.font_features(features);
    }
    attrs
}

fn shape(
    fs: &mut FontSystem,
    text: &str,
    style: &TextStyle,
    width: Option<f32>,
    wrap: bool,
) -> Buffer {
    let lh = line_height_for(style) as f32;
    let mut buffer = Buffer::new(fs, Metrics::new(style.size as f32, lh));
    buffer.set_wrap(fs, if wrap { Wrap::WordOrGlyph } else { Wrap::None });
    buffer.set_size(fs, width, None);
    let family = family_of(fs, &style.family);
    let attrs = attrs_of(fs, &family, style);
    buffer.set_text(fs, text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fs, false);
    buffer
}

/// Shapes rich text: each run in its own font, size and spacing, tagged
/// with its index plus one in the glyphs' `metadata`.
fn shape_rich(
    fs: &mut FontSystem,
    runs: &[(String, RunStyle)],
    style: &TextStyle,
    width: Option<f32>,
    wrap: bool,
) -> Buffer {
    let lh = line_height_for(style) as f32;
    let mut buffer = Buffer::new(fs, Metrics::new(style.size as f32, lh));
    buffer.set_wrap(fs, if wrap { Wrap::WordOrGlyph } else { Wrap::None });
    buffer.set_size(fs, width, None);
    let base_family = family_of(fs, &style.family);
    let base = attrs_of(fs, &base_family, style);
    let families: Vec<FamilyChoice> = runs
        .iter()
        .map(|(_, r)| family_of(fs, &r.style.family))
        .collect();
    let spans: Vec<(&str, Attrs)> = runs
        .iter()
        .zip(&families)
        .enumerate()
        .map(|(i, ((text, run), family))| {
            let mut attrs = attrs_of(fs, family, &run.style).metadata(i + 1);
            let size = run.style.size as f32;
            if let Some(object) = run.object {
                // A tiny no-break space spaced out to the control's width,
                // in a line at least as tall as the control.
                attrs = attrs
                    .metrics(Metrics::new(1.0, (object.height as f32).max(1.0)))
                    .letter_spacing(object.width as f32);
            } else {
                // Sub- and superscript text is drawn smaller, as fonts'
                // own sub/sup glyphs are.
                let size = if matches!(run.baseline, 6 | 7) {
                    size * 0.75
                } else {
                    size
                };
                attrs = attrs.metrics(Metrics::new(size, line_height_for(&run.style) as f32));
                if run.style.letter_spacing != 0.0 && size > 0.0 {
                    attrs = attrs.letter_spacing(run.style.letter_spacing as f32 / size);
                }
            }
            (text.as_str(), attrs)
        })
        .collect();
    buffer.set_rich_text(fs, spans, &base, Shaping::Advanced, None);
    buffer.shape_until_scroll(fs, false);
    buffer
}

fn collect(
    buffer: &Buffer,
    text: &str,
    line_height: f64,
    letter_spacing: f64,
    runs: &[(String, RunStyle)],
) -> (Vec<Line>, Size) {
    let mut lines = Vec::new();
    let mut width: f64 = 0.0;
    // Byte offsets of each source paragraph line.
    let mut para_offsets = Vec::new();
    let mut off = 0;
    for l in text.split('\n') {
        para_offsets.push(off);
        off += l.len() + 1;
    }
    for run in buffer.layout_runs() {
        let base = para_offsets.get(run.line_i).copied().unwrap_or(0);
        let mut glyphs: Vec<LayoutGlyph> = run.glyphs.to_vec();
        for (i, g) in glyphs.iter_mut().enumerate() {
            g.start += base;
            g.end += base;
            if letter_spacing != 0.0 {
                g.x += (letter_spacing * i as f64) as f32;
            }
        }
        let start = glyphs.first().map(|g| g.start).unwrap_or(base);
        let end = glyphs
            .last()
            .map(|g| g.end)
            .unwrap_or(base + run.text.len().min(0));
        let w = run.line_w as f64 + letter_spacing * glyphs.len().saturating_sub(1) as f64;
        width = width.max(w);
        // Rich lines are as tall as their tallest run.
        let height = if runs.is_empty() {
            line_height
        } else {
            run.line_height as f64
        };
        if !runs.is_empty() {
            align_run_baselines(&mut glyphs, runs, run.line_top, run.line_y, run.line_height);
        }
        lines.push(Line {
            top: run.line_top as f64,
            baseline: run.line_y as f64,
            height,
            width: w,
            glyphs,
            start,
            end: end.max(start),
        });
    }
    let height = lines
        .last()
        .map(|l| l.top + l.height)
        .unwrap_or(line_height);
    // Exact: layout rounds up to device pixels, as Avalonia's does.
    (lines, Size::new(width, height))
}

/// Moves the glyphs of runs that are not on the baseline (Avalonia's
/// `BaselineAlignment`) within their line.
fn align_run_baselines(
    glyphs: &mut [LayoutGlyph],
    runs: &[(String, RunStyle)],
    line_top: f32,
    line_y: f32,
    line_height: f32,
) {
    for g in glyphs {
        let Some((_, run)) = g.metadata.checked_sub(1).and_then(|i| runs.get(i)) else {
            continue;
        };
        if run.object.is_some() {
            continue;
        }
        let size = g.font_size;
        let (ascent, descent) = (size * 0.8, size * 0.2);
        let line_bottom = line_top + line_height;
        // The baseline the run's glyphs sit on.
        let target = match run.baseline {
            // Top, TextTop, Superscript: the text's top at the line's.
            0 | 4 | 7 => line_top + ascent,
            // Center.
            1 => line_top + (line_height + ascent - descent) / 2.0,
            // Bottom, TextBottom, Subscript: the text's bottom at the line's.
            2 | 5 | 6 => line_bottom - descent,
            _ => continue,
        };
        g.y += target - line_y;
    }
}

fn build(
    text: &str,
    style: &TextStyle,
    runs: &[(String, RunStyle)],
    max_width: f64,
    wrap: bool,
    trimming: Trimming,
    max_lines: u32,
) -> TextLayout {
    with_fonts(|fs| {
        let lh = line_height_for(style);
        let width = if wrap && max_width.is_finite() {
            Some(max_width as f32 + 0.5)
        } else {
            None
        };
        let buffer = if runs.is_empty() {
            shape(fs, text, style, width, wrap)
        } else {
            shape_rich(fs, runs, style, width, wrap)
        };
        let letter_spacing = if runs.is_empty() {
            style.letter_spacing
        } else {
            0.0
        };
        let (mut lines, mut size) = collect(&buffer, text, lh, letter_spacing, runs);
        let mut shown: Rc<str> = Rc::from(text);
        if max_lines > 0 && lines.len() > max_lines as usize {
            lines.truncate(max_lines as usize);
            size.height = lines.last().map(|l| l.top + l.height).unwrap_or(lh);
        }
        let overflow = size.width > max_width + 0.5;
        if trimming != Trimming::None
            && max_width.is_finite()
            && (overflow || (wrap && max_lines > 0))
            && !lines.is_empty()
        {
            // Trim the last visible line with an ellipsis.
            let li = if wrap { lines.len() - 1 } else { 0 };
            let ellipsis = "\u{2026}";
            let ebuf = shape(fs, ellipsis, style, None, false);
            let ew = ebuf
                .layout_runs()
                .next()
                .map(|r| r.line_w as f64)
                .unwrap_or(style.size * 0.6);
            let line_start = lines[li].start;
            if lines[li].width > max_width - 0.5 || overflow {
                let mut cut = line_start;
                for g in &lines[li].glyphs {
                    if (g.x + g.w) as f64 + ew <= max_width {
                        cut = g.end;
                    } else {
                        break;
                    }
                }
                if trimming == Trimming::Word {
                    if let Some(sp) = text[line_start..cut].rfind(' ') {
                        cut = line_start + sp;
                    }
                }
                let mut s = String::with_capacity(cut + 3);
                s.push_str(&text[line_start..cut]);
                s.push_str(ellipsis);
                let tbuf = shape(fs, &s, style, None, false);
                let (mut tl, _) = collect(&tbuf, &s, lh, style.letter_spacing, &[]);
                if let Some(mut t) = tl.pop() {
                    let old = &lines[li];
                    let dy = old.top - t.top;
                    t.top = old.top;
                    t.baseline += dy;
                    for g in t.glyphs.iter_mut() {
                        g.start += line_start;
                        g.end += line_start;
                    }
                    t.start = line_start;
                    t.end = line_start + s.len();
                    lines[li] = t;
                }
                shown = Rc::from(format!("{}{}", &text[..line_start], s).as_str());
                size.width = lines
                    .iter()
                    .map(|l| l.width)
                    .fold(0.0, f64::max)
                    .min(max_width);
            }
        }
        TextLayout {
            text: Rc::from(text),
            shown,
            size,
            lines,
            line_height: lh,
            runs: runs.iter().map(|(_, r)| r.clone()).collect(),
        }
    })
}

/// A raster target: premultiplied RGBA8 pixels.
pub struct Target<'a> {
    pub data: &'a mut [u8],
    pub width: u32,
    pub height: u32,
    /// Device-pixel clip rectangle.
    pub clip: (i32, i32, i32, i32),
}

/// Draws `layout` with its origin at device position `origin` (physical px).
pub fn draw(
    target: &mut Target,
    layout: &TextLayout,
    origin: (f32, f32),
    scale: f32,
    color: Color,
    alpha: f32,
) {
    if color.a == 0 || alpha <= 0.0 {
        return;
    }
    with_fonts(|fs| {
        SWASH.with(|cell| {
            let mut guard = cell.borrow_mut();
            let cache = guard.get_or_insert_with(SwashCache::new);
            for line in &layout.lines {
                // Skia (Avalonia's renderer) positions horizontal text at
                // subpixel x but on a whole-pixel baseline.
                let line_y = (origin.1 + line.baseline as f32 * scale + 0.5).floor();
                for g in &line.glyphs {
                    let run = layout.run_of(g);
                    if run.is_some_and(|r| r.object.is_some()) {
                        continue;
                    }
                    let color = run.and_then(|r| r.foreground).unwrap_or(color);
                    if color.a == 0 {
                        continue;
                    }
                    let phys = g.physical((origin.0, line_y), scale);
                    let Some(image) = cache.get_image(fs, phys.cache_key) else {
                        continue;
                    };
                    let x0 = phys.x + image.placement.left;
                    let y0 = phys.y - image.placement.top;
                    let w = image.placement.width as i32;
                    let h = image.placement.height as i32;
                    match image.content {
                        SwashContent::Mask => {
                            blit_mask(target, &image.data, x0, y0, w, h, color, alpha)
                        }
                        SwashContent::Color => blit_color(target, &image.data, x0, y0, w, h, alpha),
                        SwashContent::SubpixelMask => {
                            blit_mask_subpixel(target, &image.data, x0, y0, w, h, color, alpha)
                        }
                    }
                }
            }
        })
    })
}

#[allow(clippy::too_many_arguments)]
fn blit_mask(
    t: &mut Target,
    mask: &[u8],
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    color: Color,
    alpha: f32,
) {
    let (cx0, cy0, cx1, cy1) = t.clip;
    let ca = color.a as f32 / 255.0 * alpha;
    let (cr, cg, cb) = (color.r as f32, color.g as f32, color.b as f32);
    for y in 0..h {
        let py = y0 + y;
        if py < cy0.max(0) || py >= cy1.min(t.height as i32) {
            continue;
        }
        for x in 0..w {
            let px = x0 + x;
            if px < cx0.max(0) || px >= cx1.min(t.width as i32) {
                continue;
            }
            let m = mask[(y * w + x) as usize] as f32 / 255.0;
            let a = m * ca;
            if a <= 0.0 {
                continue;
            }
            let i = ((py as u32 * t.width + px as u32) * 4) as usize;
            let d = &mut t.data[i..i + 4];
            let inv = 1.0 - a;
            d[0] = (cr * a + d[0] as f32 * inv + 0.5) as u8;
            d[1] = (cg * a + d[1] as f32 * inv + 0.5) as u8;
            d[2] = (cb * a + d[2] as f32 * inv + 0.5) as u8;
            d[3] = (255.0 * a + d[3] as f32 * inv + 0.5) as u8;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_mask_subpixel(
    t: &mut Target,
    mask: &[u8],
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    color: Color,
    alpha: f32,
) {
    // Collapse RGB coverage to grayscale.
    let gray: Vec<u8> = mask
        .chunks_exact(4)
        .map(|c| ((c[0] as u32 + c[1] as u32 + c[2] as u32) / 3) as u8)
        .collect();
    blit_mask(t, &gray, x0, y0, w, h, color, alpha);
}

fn blit_color(t: &mut Target, rgba: &[u8], x0: i32, y0: i32, w: i32, h: i32, alpha: f32) {
    let (cx0, cy0, cx1, cy1) = t.clip;
    for y in 0..h {
        let py = y0 + y;
        if py < cy0.max(0) || py >= cy1.min(t.height as i32) {
            continue;
        }
        for x in 0..w {
            let px = x0 + x;
            if px < cx0.max(0) || px >= cx1.min(t.width as i32) {
                continue;
            }
            let s = &rgba[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize];
            let a = s[3] as f32 / 255.0 * alpha;
            if a <= 0.0 {
                continue;
            }
            let i = ((py as u32 * t.width + px as u32) * 4) as usize;
            let d = &mut t.data[i..i + 4];
            let inv = 1.0 - a;
            d[0] = (s[0] as f32 * a + d[0] as f32 * inv + 0.5) as u8;
            d[1] = (s[1] as f32 * a + d[1] as f32 * inv + 0.5) as u8;
            d[2] = (s[2] as f32 * a + d[2] as f32 * inv + 0.5) as u8;
            d[3] = (255.0 * a + d[3] as f32 * inv + 0.5) as u8;
        }
    }
}

/// Byte offset of the char boundary at char index `ci`.
pub fn byte_of_char(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

pub fn char_of_byte(s: &str, bi: usize) -> usize {
    s[..bi.min(s.len())].chars().count()
}

#[cfg(test)]
mod tests {
    use super::nearest_weight;

    #[test]
    fn nearest_weight_follows_css_matching() {
        let segoe = [300, 350, 400, 600, 700, 900];
        assert_eq!(
            nearest_weight(&segoe, 500),
            400,
            "medium falls back to regular"
        );
        assert_eq!(nearest_weight(&segoe, 400), 400);
        assert_eq!(
            nearest_weight(&segoe, 650),
            700,
            "above 500 prefers heavier"
        );
        assert_eq!(
            nearest_weight(&segoe, 320),
            300,
            "below 400 prefers lighter"
        );
        assert_eq!(nearest_weight(&[400], 800), 400);
        assert_eq!(nearest_weight(&[], 500), 500);
        assert_eq!(
            nearest_weight(&[400, 500], 450),
            500,
            "400-500 looks up to 500 first"
        );
    }
}

/// Whether the first strongly directional character of `text` is right to
/// left (Hebrew, Arabic, Syriac, Thaana, N'Ko and their presentation forms).
pub fn starts_right_to_left(text: &str) -> bool {
    for c in text.chars() {
        let u = c as u32;
        if matches!(u, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
        {
            return true;
        }
        if c.is_alphabetic() {
            return false;
        }
    }
    false
}
