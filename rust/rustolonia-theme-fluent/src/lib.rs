//! Avalonia's Fluent theme for `rustolonia-core`, loaded from its own XAML
//! (vendored under `fluent/` by `rust/sync-fluent-theme.ps1`), so the Rust
//! core styles, templates and lays out controls the way the .NET core does.
//!
//! The resource dictionaries (palette, brushes, sizes, strings) all load.
//! Control themes load for the controls in [`CONTROLS`]; the others keep the
//! hand-written styles and templates of `base.rs` and `composite.rs` until
//! the core supports what their Fluent templates need.
//!
//! [`register`] makes the theme available (the Rust host does so, as the
//! .NET host always adds `FluentTheme`); [`theme`] builds it, to extend or
//! to give another accent color:
//!
//! ```no_run
//! use rustolonia_theme::{set_theme, Color};
//! use std::sync::Arc;
//!
//! set_theme(Arc::new(rustolonia_theme_fluent::with_accent(Color::rgb(0x10, 0x7C, 0x10))));
//! ```

mod base;
mod composite;

use rustolonia_core::tree::Ui;
use rustolonia_theme::{accent, Color, Theme, XamlTheme};
use std::sync::{Arc, OnceLock};

/// The theme's name, and the XAML element that selects it.
pub const NAME: &str = "FluentTheme";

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
pub const CONTROLS: &[(&str, &str, &[&str])] = &[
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

/// The Fluent theme, with the system accent color.
pub fn theme() -> XamlTheme {
    build(None)
}

/// The Fluent theme with `accent` in place of the system accent color.
pub fn with_accent(accent: Color) -> XamlTheme {
    build(Some(accent))
}

fn build(accent_override: Option<Color>) -> XamlTheme {
    // The hand-written resources lie beneath Fluent's, and its styles above
    // Fluent's control themes (which apply beneath every style).
    let mut theme = XamlTheme::new(NAME)
        .xaml("base", base::THEME)
        .resources_fn(move || {
            accent::accent_resources(accent_override.unwrap_or_else(accent::accent_color))
        });
    for (name, text) in RESOURCES {
        theme = theme.xaml(*name, *text);
    }
    for (name, text, types) in CONTROLS {
        theme = theme.control_themes(*name, *text, types);
    }
    theme.xaml("composite", composite::CONTROLS)
}

/// The shared Fluent theme instance [`register`] registers.
pub fn shared() -> Arc<dyn Theme> {
    static THEME: OnceLock<Arc<dyn Theme>> = OnceLock::new();
    THEME.get_or_init(|| Arc::new(theme())).clone()
}

/// Makes the Fluent theme available to `<FluentTheme/>` and, when no other
/// theme is current, current. Calling it again changes nothing.
pub fn register() {
    rustolonia_theme::register(shared());
}

/// Registers the Fluent theme and installs the current theme (Fluent,
/// unless another was chosen) into `ui`.
pub fn install(ui: &mut Ui) {
    register();
    rustolonia_theme::ensure_installed(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themed_types_match_the_theme() {
        let theme = theme();
        assert!(theme.themed_types().eq(themed_types()));
        assert_eq!(Theme::name(&theme), NAME);
    }
}
