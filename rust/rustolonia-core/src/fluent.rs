//! Avalonia's Fluent theme, loaded from its own XAML (vendored under
//! `fluent/` by `rust/sync-fluent-theme.ps1`), so the Rust core styles,
//! templates and lays out controls the way the .NET core does.
//!
//! The resource dictionaries (palette, brushes, sizes, strings) all load. Control
//! themes load for the controls in [`CONTROLS`]; the others keep the
//! hand-written templates of `theme.rs` and `theme_controls.rs` until the
//! core supports what their Fluent templates need.

use crate::resources::ResourceDict;
use crate::style::Styles;
use crate::tree::Ui;
use crate::value::{Color, Value};
use crate::xaml::{self, XamlContext};
use std::cell::RefCell;
use std::rc::Rc;

/// Palette, shared resources, control resources and strings, in Avalonia's
/// order.
const RESOURCES: &[(&str, &str)] = &[
    (
        "InvariantResources",
        include_str!("../fluent/Strings/InvariantResources.xaml"),
    ),
    (
        "BaseColorsPalette",
        include_str!("../fluent/Accents/BaseColorsPalette.xaml"),
    ),
    (
        "BaseResources",
        include_str!("../fluent/Accents/BaseResources.xaml"),
    ),
    (
        "FluentControlResources",
        include_str!("../fluent/Accents/FluentControlResources.xaml"),
    ),
];

/// Control theme files, and the types whose implicit theme each provides.
const CONTROLS: &[(&str, &str, &[&str])] = &[
    (
        "Button",
        include_str!("../fluent/Controls/Button.xaml"),
        &["Button"],
    ),
    (
        "ToggleButton",
        include_str!("../fluent/Controls/ToggleButton.xaml"),
        &["ToggleButton"],
    ),
    (
        "RepeatButton",
        include_str!("../fluent/Controls/RepeatButton.xaml"),
        &["RepeatButton"],
    ),
    (
        "CheckBox",
        include_str!("../fluent/Controls/CheckBox.xaml"),
        &["CheckBox"],
    ),
    (
        "RadioButton",
        include_str!("../fluent/Controls/RadioButton.xaml"),
        &["RadioButton"],
    ),
    (
        "Separator",
        include_str!("../fluent/Controls/Separator.xaml"),
        &["Separator"],
    ),
    (
        "ListBox",
        include_str!("../fluent/Controls/ListBox.xaml"),
        &["ListBox"],
    ),
    (
        "ListBoxItem",
        include_str!("../fluent/Controls/ListBoxItem.xaml"),
        &["ListBoxItem"],
    ),
    (
        "ToggleSwitch",
        include_str!("../fluent/Controls/ToggleSwitch.xaml"),
        &["ToggleSwitch"],
    ),
    (
        "DataValidationErrors",
        include_str!("../fluent/Controls/DataValidationErrors.xaml"),
        &["DataValidationErrors"],
    ),
    (
        "Slider",
        include_str!("../fluent/Controls/Slider.xaml"),
        &["Slider"],
    ),
    (
        "TextBox",
        include_str!("../fluent/Controls/TextBox.xaml"),
        &["TextBox"],
    ),
    (
        "PathIcon",
        include_str!("../fluent/Controls/PathIcon.xaml"),
        &["PathIcon"],
    ),
    (
        "ComboBox",
        include_str!("../fluent/Controls/ComboBox.xaml"),
        &["ComboBox"],
    ),
    (
        "ComboBoxItem",
        include_str!("../fluent/Controls/ComboBoxItem.xaml"),
        &["ComboBoxItem"],
    ),
];

/// The types whose Fluent control theme is in use.
pub fn themed_types() -> impl Iterator<Item = &'static str> {
    CONTROLS
        .iter()
        .flat_map(|(_, _, types)| types.iter().copied())
}

/// Loads the Fluent resources on top of `fallback` (the hand-written theme's
/// resources) as the theme resources of `ui`, and returns the implicit
/// control themes, to apply before every other style.
pub fn install(ui: &mut Ui, ctx: &Rc<XamlContext>, fallback: Rc<ResourceDict>) -> Styles {
    let root = ResourceDict::new();
    root.merged.borrow_mut().push(fallback);
    root.merged
        .borrow_mut()
        .push(accent_resources(accent_color()));
    // Installed first: later files refer to earlier ones' resources.
    ui.theme_resources = root.clone();

    let mut themes = Styles::default();
    let files = RESOURCES
        .iter()
        .map(|(name, text)| (*name, *text, &[][..]))
        .chain(CONTROLS.iter().copied());
    for (name, text, types) in files {
        match xaml::load_styles(ui, ctx, text.trim_start_matches('\u{feff}')) {
            Ok((_, dict)) => {
                for ty in types {
                    match dict.map.borrow().get(*ty) {
                        Some(Value::Any(a)) => match a.downcast_ref::<RefCell<Styles>>() {
                            Some(styles) => themes.extend(&styles.borrow()),
                            None => xaml::log_warn(&format!(
                                "Fluent {name}: {ty} is not a control theme"
                            )),
                        },
                        _ => xaml::log_warn(&format!("Fluent {name}: no control theme for {ty}")),
                    }
                }
                root.merged.borrow_mut().push(dict);
            }
            Err(e) => xaml::log_warn(&format!("Fluent {name} failed to load: {e}")),
        }
    }
    themes
}

/// Avalonia's default when the platform reports no accent color.
const DEFAULT_ACCENT: Color = Color::rgb(0, 120, 215);

/// The system accent color, as Avalonia's platform settings report it.
pub fn accent_color() -> Color {
    #[cfg(windows)]
    if let Some(c) = windows_accent() {
        return c;
    }
    DEFAULT_ACCENT
}

/// `UISettings.GetColorValue(Accent)`: the fourth entry of the Explorer
/// accent palette.
#[cfg(windows)]
fn windows_accent() -> Option<Color> {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY,
    };
    let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent\0"
        .encode_utf16()
        .collect();
    let value: Vec<u16> = "AccentPalette\0".encode_utf16().collect();
    let mut palette = [0u8; 32];
    let mut size = palette.len() as u32;
    // SAFETY: the strings are NUL-terminated and `size` is the buffer's length.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            palette.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (status == 0 && size >= 16).then(|| Color::rgb(palette[12], palette[13], palette[14]))
}

/// `SystemAccentColor` and its six shades, computed like Avalonia's
/// `SystemAccentColors.CalculateAccentShades`.
pub fn accent_resources(accent: Color) -> Rc<ResourceDict> {
    let dict = ResourceDict::new();
    let (h, s, l) = to_hsl(accent);
    let shade = |delta: f64| Value::Color(from_hsl(accent.a, h, s, l + delta / 255.0));
    dict.insert("SystemAccentColor", Value::Color(accent));
    dict.insert("SystemAccentColorDark1", shade(-28.5));
    dict.insert("SystemAccentColorDark2", shade(-49.0));
    dict.insert("SystemAccentColorDark3", shade(-74.5));
    dict.insert("SystemAccentColorLight1", shade(39.0));
    dict.insert("SystemAccentColorLight2", shade(70.0));
    dict.insert("SystemAccentColorLight3", shade(103.0));
    dict
}

/// `Color.ToHsl`: hue in degrees, saturation and lightness in 0..1.
fn to_hsl(c: Color) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(c.r) / 255.0,
        f64::from(c.g) / 255.0,
        f64::from(c.b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let h1 = if chroma == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / chroma + 6.0) % 6.0
    } else if max == g {
        2.0 + (b - r) / chroma
    } else {
        4.0 + (r - g) / chroma
    };
    let l = 0.5 * (max + min);
    let s = if chroma == 0.0 {
        0.0
    } else {
        chroma / (1.0 - (2.0 * l - 1.0).abs())
    };
    (60.0 * h1, s, l)
}

/// `HslColor.ToRgb`, with .NET's round-half-to-even.
fn from_hsl(a: u8, hue: f64, s: f64, l: f64) -> Color {
    let hue = hue.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h1 = hue / 60.0;
    let x = chroma * (1.0 - ((h1 % 2.0) - 1.0).abs());
    let m = l - 0.5 * chroma;
    let (r, g, b) = match h1 {
        h if h < 1.0 => (chroma, x, 0.0),
        h if h < 2.0 => (x, chroma, 0.0),
        h if h < 3.0 => (0.0, chroma, x),
        h if h < 4.0 => (0.0, x, chroma),
        h if h < 5.0 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let byte = |v: f64| (255.0 * v).round_ties_even().clamp(0.0, 255.0) as u8;
    Color {
        a,
        r: byte(r + m),
        g: byte(g + m),
        b: byte(b + m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_shades_match_avalonia() {
        // Avalonia's CalculateAccentShades for its default accent #0078D7:
        // H 206.5, L 0.4216; Dark1 lowers L by 28.5/255, Light1 raises it by 39/255.
        let d = accent_resources(DEFAULT_ACCENT);
        let get = |k: &str| match d.get(k, "Light") {
            Some(Value::Color(c)) => (c.r, c.g, c.b),
            other => panic!("{k}: {other:?}"),
        };
        assert_eq!(get("SystemAccentColor"), (0, 120, 215));
        assert_eq!(get("SystemAccentColorDark1"), (0, 88, 158));
        assert_eq!(get("SystemAccentColorLight1"), (38, 159, 255));
    }
}
