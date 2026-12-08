//! Styles and templates for the controls a theme does not template itself.
//!
//! The core runs a theme's control templates only where it supports what
//! they use. A theme loads its own control themes for the controls the core
//! runs ([`XamlTheme::control_themes`](crate::XamlTheme::control_themes)),
//! and adds this layer ([`XamlTheme::fallback`](crate::XamlTheme::fallback))
//! for the rest: menus, tabs, trees, tables, pickers, the calendar and the
//! other composite controls, whose `PART_` elements the core wires up.
//!
//! The layer is colored through the resources in [`KEYS`], plus the
//! resources the core draws with ([`rustolonia_core::theme::native`]). They
//! carry Avalonia's Fluent names. A theme defines all of them in each
//! variant, under those names or as aliases of its own resources (see
//! [`missing_resources`]).

mod composite;
mod controls;

use rustolonia_core::resources::find_app_resource;
use rustolonia_core::theme::native;
use rustolonia_core::tree::Ui;

/// Standard controls: native text input, lists, tables, tabs, split views,
/// expanders, range controls, menus, popups and splitters.
pub const CONTROLS: &str = controls::STYLES;

/// Composite controls: pickers, calendar, auto-complete, split and drop-down
/// buttons, command bar, pager, notifications, refresh container,
/// transitioning content and drawn window decorations.
pub const COMPOSITE: &str = composite::STYLES;

/// The resources the layer's styles refer to.
pub const KEYS: &[&str] = &[
    "AccentButtonForeground",
    "ButtonBackground",
    "ButtonBackgroundPointerOver",
    "ButtonBackgroundPressed",
    "ButtonBorderBrush",
    "CaptionButtonBackground",
    "CaptionButtonBorderBrush",
    "CaptionButtonForeground",
    "MenuBarBackground",
    "PopupBackground",
    "PopupBorderBrush",
    "SystemAccentColorDark1",
    "SystemControlBackgroundBaseLowBrush",
    "SystemControlBackgroundChromeMediumLowBrush",
    "SystemControlDisabledBaseMediumLowBrush",
    "SystemControlForegroundBaseHighBrush",
    "SystemControlForegroundBaseLowBrush",
    "SystemControlForegroundBaseMediumBrush",
    "SystemControlForegroundBaseMediumLowBrush",
    "SystemControlHighlightAccentBrush",
    "SystemControlHighlightListAccentLowBrush",
    "SystemControlHighlightListLowBrush",
    "SystemControlHighlightListMediumBrush",
    "SystemControlPageBackgroundChromeLowBrush",
    "TextControlBackground",
    "TextControlBackgroundDisabled",
    "TextControlBackgroundFocused",
    "TextControlBackgroundPointerOver",
    "TextControlBorderBrush",
    "TextControlBorderBrushDisabled",
    "TextControlForegroundDisabled",
    "TextControlSelectionHighlightColor",
    "TextControlThemePadding",
];

/// The resources of [`KEYS`] and of [`native`] that the theme installed in
/// `ui` does not define, as `variant key` for each of `variants`. A theme
/// built on this layer should leave none.
pub fn missing_resources(ui: &Ui, variants: &[&str]) -> Vec<String> {
    let keys = KEYS
        .iter()
        .copied()
        .chain(native::COLORS.iter().map(|c| c.key))
        .chain(native::LENGTHS.iter().map(|l| l.key));
    let mut keys: Vec<&str> = keys.collect();
    keys.sort_unstable();
    keys.dedup();
    let mut missing = Vec::new();
    for variant in variants {
        for key in &keys {
            if find_app_resource(ui, key, variant).is_none() {
                missing.push(format!("{variant} {key}"));
            }
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`KEYS`] lists exactly the resources the styles refer to.
    #[test]
    fn keys_match_the_styles() {
        let mut used: Vec<String> = Vec::new();
        for text in [CONTROLS, COMPOSITE] {
            for marker in ["DynamicResource ", "StaticResource "] {
                for (i, _) in text.match_indices(marker) {
                    let rest = &text[i + marker.len()..];
                    let end = rest
                        .find(|c: char| !c.is_ascii_alphanumeric())
                        .unwrap_or(rest.len());
                    used.push(rest[..end].to_string());
                }
            }
        }
        used.sort();
        used.dedup();
        let mut keys: Vec<String> = KEYS.iter().map(|k| k.to_string()).collect();
        keys.sort();
        assert_eq!(keys, used);
    }
}
