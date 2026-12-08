# Theming the Rust core

Applications render with Avalonia's Fluent theme unless they choose another.
On either core, `AppContext::set_theme`, which the `AppScope` passed to
`App::run` derefs to, switches between `FluentTheme` and `SimpleTheme`
(`AppContext::theme` reports the current one):

```rust
App::load_from_env()?.run(|scope| {
    scope.set_theme("SimpleTheme")?;
    // ...
})
```

The .NET core replaces the theme in `Application.Styles`. The Rust core
(`rust-core` feature) has no built-in theme: it selects a theme from its theme
registry, and themes live in their own crates:

| Crate | Contents |
| --- | --- |
| `rustolonia-core` | The `theme` module: the `Theme` trait, the theme registry, and installing the current theme into the UI. |
| `rustolonia-theme` | `XamlTheme`, which builds a theme from XAML resource dictionaries, control themes and styles; the system accent palette (`accent`); and the shared fallback layer (`fallback`) for the controls a theme does not template. |
| `rustolonia-theme-fluent` | Avalonia's Fluent theme, loaded from Avalonia's own XAML, vendored under `fluent/` by `sync-fluent-theme.ps1`. |
| `rustolonia-theme-simple` | Avalonia's Simple theme, loaded from Avalonia's own XAML, vendored under `simple/` by `sync-simple-theme.ps1`. |

`rustolonia-host` registers the Fluent theme first, so it is current and an
application on the Rust core looks the same as it does on the .NET core, and
then the Simple theme. Applications get the API as `rustolonia::theming` (the
`rustolonia-theme` items, with the theme crates as `theming::fluent` and
`theming::simple`).

## Which theme is current

1. The first theme registered (`register`). With the host, that is Fluent.
2. A theme that application XAML names, such as
   `<Application.Styles><SimpleTheme/></Application.Styles>`. The element name
   is the theme's `name()`. Names that are not registered are ignored.
3. A theme chosen in code with `theming::set_theme`, `theming::select` or
   `AppContext::set_theme`. After that, XAML theme elements no longer change the
   current theme.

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

## What a theme provides

The core runs a theme's control templates only where it supports what they
use. A theme built on `XamlTheme` therefore has:

- its own resources, loaded whole;
- the control themes the core runs, as `control_themes(file, xaml, types)`,
  for the controls listed in each theme crate's `CONTROLS`;
- the shared fallback layer, added with `.fallback()`, which styles and
  templates everything else: menus, tabs, trees, tables, pickers, the
  calendar and the other composite controls, whose `PART_` elements the core
  wires up;
- a palette for the fallback layer and the core's own drawing.

A theme that runs its own control theme for a control the fallback layer
also styles keeps its own look: `.fallback()` leaves out the fallback styles
whose selector starts with a bare type the theme gives a control theme (the
Simple theme's `Slider` and `ProgressBar`, for example). Fallback styles for
the parts it builds, which carry a class (`Button.calendarItem`), stay.

Controls whose look Avalonia sets in code, not in a theme (the
`ContentControl` template), are defined by the core beneath every theme.

### The palette

The fallback layer is colored through the resources in
`rustolonia_theme::fallback::KEYS`. The visuals the core draws itself (window
backgrounds, focus rectangles, scroll bars, slider and progress tracks,
untemplated controls) read the resources in `rustolonia_core::theme::native`,
and a theme that does not define one gets the core's neutral default for it.
Both lists use Avalonia's Fluent resource names, such as `SystemAccentColor`
and `SystemControlFocusVisualPrimaryBrush`.

A theme defines all of them in each variant, under those names or as aliases
of its own resources. The Simple theme does this in
`rustolonia-theme-simple/src/palette.xaml`:

```xml
<StaticResource x:Key="SystemControlForegroundBaseHighBrush" ResourceKey="ThemeForegroundBrush" />
```

Each theme crate tests that it leaves none undefined, in light and dark, with
`rustolonia_theme::fallback::missing_resources`.

## Updating the themes

After updating `avalonia-src`, run `pwsh ./rust/sync-fluent-theme.ps1` and
`pwsh ./rust/sync-simple-theme.ps1`. To use one of a theme's control themes in
place of the fallback layer, run the sync script with `-Add <Control>`, add
the control to `CONTROLS` in the theme crate's `src/lib.rs`, and check it with
`pwsh ./rust/parity-scenes.ps1` (with `-Theme SimpleTheme` for Simple), which
compares the Rust core with the .NET core.
