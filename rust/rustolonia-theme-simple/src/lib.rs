//! Avalonia's Simple theme for `rustolonia-core`, loaded from its own XAML
//! (vendored under `simple/` by `rust/sync-simple-theme.ps1`).
//!
//! The palette and the strings load whole. Control themes load for the
//! controls in [`CONTROLS`]; the others take [`rustolonia_theme::fallback`],
//! colored by Simple's palette through the aliases in `src/palette.xaml`.
//!
//! [`register`] makes the theme available to `<SimpleTheme/>` and to
//! [`rustolonia_theme::select`]:
//!
//! ```no_run
//! rustolonia_theme_simple::register();
//! rustolonia_theme::select(rustolonia_theme_simple::NAME);
//! ```

use rustolonia_core::tree::Ui;
use rustolonia_theme::{Theme, XamlTheme};
use std::sync::{Arc, OnceLock};

/// The theme's name, and the XAML element that selects it.
pub const NAME: &str = "SimpleTheme";

/// Palette and strings, in Avalonia's order, then the aliases the shared
/// fallback layer and the core's native drawing are colored through.
const RESOURCES: &[(&str, &str)] = &[
    ("Base", include_str!("../simple/Accents/Base.xaml")),
    (
        "InvariantResources",
        include_str!("../simple/Strings/InvariantResources.xaml"),
    ),
    ("palette", include_str!("palette.xaml")),
];

/// Control theme files, and the types whose implicit theme each provides.
pub const CONTROLS: &[(&str, &str, &[&str])] = &[
    (
        "Button",
        include_str!("../simple/Controls/Button.xaml"),
        &["Button"],
    ),
    (
        "ToggleButton",
        include_str!("../simple/Controls/ToggleButton.xaml"),
        &["ToggleButton"],
    ),
    (
        "RepeatButton",
        include_str!("../simple/Controls/RepeatButton.xaml"),
        &["RepeatButton"],
    ),
    (
        "CheckBox",
        include_str!("../simple/Controls/CheckBox.xaml"),
        &["CheckBox"],
    ),
    (
        "RadioButton",
        include_str!("../simple/Controls/RadioButton.xaml"),
        &["RadioButton"],
    ),
    (
        "Separator",
        include_str!("../simple/Controls/Separator.xaml"),
        &["Separator"],
    ),
    (
        "ListBox",
        include_str!("../simple/Controls/ListBox.xaml"),
        &["ListBox"],
    ),
    (
        "ListBoxItem",
        include_str!("../simple/Controls/ListBoxItem.xaml"),
        &["ListBoxItem"],
    ),
    (
        "ToggleSwitch",
        include_str!("../simple/Controls/ToggleSwitch.xaml"),
        &["ToggleSwitch"],
    ),
    (
        "DataValidationErrors",
        include_str!("../simple/Controls/DataValidationErrors.xaml"),
        &["DataValidationErrors"],
    ),
    (
        "TextBox",
        include_str!("../simple/Controls/TextBox.xaml"),
        &["TextBox"],
    ),
    (
        "PathIcon",
        include_str!("../simple/Controls/PathIcon.xaml"),
        &["PathIcon"],
    ),
    (
        "ComboBox",
        include_str!("../simple/Controls/ComboBox.xaml"),
        &["ComboBox"],
    ),
    (
        "ComboBoxItem",
        include_str!("../simple/Controls/ComboBoxItem.xaml"),
        &["ComboBoxItem"],
    ),
    (
        "Slider",
        include_str!("../simple/Controls/Slider.xaml"),
        &["Slider"],
    ),
    (
        "ProgressBar",
        include_str!("../simple/Controls/ProgressBar.xaml"),
        &["ProgressBar"],
    ),
];

/// The types whose Simple control theme is in use.
pub fn themed_types() -> impl Iterator<Item = &'static str> {
    CONTROLS
        .iter()
        .flat_map(|(_, _, types)| types.iter().copied())
}

/// The Simple theme.
pub fn theme() -> XamlTheme {
    let mut theme = XamlTheme::new(NAME);
    for (name, text) in RESOURCES {
        theme = theme.xaml(*name, *text);
    }
    theme = theme.xaml("window", include_str!("window.xaml"));
    for (name, text, types) in CONTROLS {
        theme = theme.control_themes(*name, *text, types);
    }
    theme.fallback()
}

/// The shared Simple theme instance [`register`] registers.
pub fn shared() -> Arc<dyn Theme> {
    static THEME: OnceLock<Arc<dyn Theme>> = OnceLock::new();
    THEME.get_or_init(|| Arc::new(theme())).clone()
}

/// Makes the Simple theme available to `<SimpleTheme/>` and
/// [`rustolonia_theme::select`]; current only when no theme was registered
/// before it. Calling it again changes nothing.
pub fn register() {
    rustolonia_theme::register(shared());
}

/// Registers the Simple theme, makes it current and installs it into `ui`.
pub fn install(ui: &mut Ui) {
    register();
    rustolonia_theme::select(NAME);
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
