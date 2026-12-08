# Theming the Rust core

The .NET core always renders with Avalonia's `FluentTheme`. The Rust core
(`rust-core` feature) has no built-in theme. Themes live in their own crates:

| Crate | Contents |
| --- | --- |
| `rustolonia-core` | The `theme` module: the `Theme` trait, the theme registry, and installing the current theme into the UI. |
| `rustolonia-theme` | `XamlTheme`, which builds a theme from XAML resource dictionaries, control themes and styles, plus the system accent palette (`accent`). |
| `rustolonia-theme-fluent` | Avalonia's Fluent theme. It loads Avalonia's own XAML, vendored under `fluent/` by `sync-fluent-theme.ps1`, and adds hand-written styles for the controls whose Fluent templates the core cannot run yet. |

`rustolonia-host` registers the Fluent theme, so an application on the Rust
core looks the same as it does on the .NET core unless it picks another theme.
Applications get the API as `rustolonia::theming` (the `rustolonia-theme`
items, with the Fluent crate as `theming::fluent`).

## Which theme is current

1. The first theme registered (`register`). With the host, that is Fluent.
2. A theme that application XAML names, such as
   `<Application.Styles><FluentTheme/></Application.Styles>`. The element name
   is the theme's `name()`. Names that are not registered are ignored.
3. A theme chosen in code with `set_theme` or `select`. After that, XAML
   theme elements no longer change the current theme.

When the current theme changes, the core installs it the next time the UI
reconciles: it replaces the theme resources and styles and refreshes dynamic
resources, so themes can be switched while the application runs. The light
and dark variants are not separate themes. They are theme dictionaries inside
one theme, chosen with `RequestedThemeVariant` as before.

## Changing or replacing the theme

```rust
use rustolonia::theming::{self, fluent, Color, XamlTheme};
use std::sync::Arc;

// Fluent with a fixed accent color, plus application overrides layered on top.
let theme = fluent::with_accent(Color::rgb(0x10, 0x7C, 0x10))
    .xaml("BrandOverrides", include_str!("brand-overrides.axaml"));
theming::set_theme(Arc::new(theme));

// A theme of your own: parts load in order and layer as in Avalonia.
// Resources merge with later parts taking precedence, implicit control
// themes apply beneath every style, and styles apply in the order added.
let custom = XamlTheme::new("BrandTheme")
    .resources_fn(|| theming::accent::accent_resources(theming::accent::accent_color()))
    .xaml("Palette", include_str!("palette.axaml"))
    .control_themes("Button", include_str!("button.axaml"), &["Button"]);
theming::set_theme(Arc::new(custom));
```

Anything that implements `Theme` can be registered. `install` fills
`Ui::theme_resources` and `Ui::theme_styles`.

## Controls the core draws itself

Some visuals are drawn by the core itself, not by a template: window
backgrounds, focus rectangles, scroll bars, and controls that the theme leaves
untemplated. For these, the core reads the resources listed in
`rustolonia_core::theme::native`. These are Avalonia resource names such as
`SystemAccentColor` and `SystemControlFocusVisualPrimaryBrush`. A theme that
does not define one gets the core's neutral default for it. Define them in
your theme to restyle those visuals. The Fluent crate's tests check that
Fluent defines every one of them in both the light and the dark variant.

## Updating the Fluent theme

After updating `avalonia-src`, run `pwsh ./rust/sync-fluent-theme.ps1`. To
use a Fluent control theme in place of a hand-written one, run
`pwsh ./rust/sync-fluent-theme.ps1 -Add <Control>`, add it to `CONTROLS` in
`rustolonia-theme-fluent/src/lib.rs`, and remove its hand-written style from
`base.rs` or `composite.rs`.
