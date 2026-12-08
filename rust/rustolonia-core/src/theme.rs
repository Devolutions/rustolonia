//! Themes: the resources and the styles that apply beneath an application's
//! own, as Avalonia's `FluentTheme` or `SimpleTheme`.
//!
//! The core ships no theme. A theme is a [`Theme`] implementation, usually
//! built from XAML with the `rustolonia-theme` crate (Avalonia's Fluent
//! theme is `rustolonia-theme-fluent`), and becomes available once
//! [`register`]ed. One theme is current at a time:
//!
//! - the first theme registered, until another is chosen;
//! - the theme an application's XAML names, as
//!   `<Application.Styles><FluentTheme/></Application.Styles>`;
//! - the theme chosen in code with [`set_theme`] or [`select`], which XAML
//!   then no longer overrides.
//!
//! [`ensure_installed`] loads the current theme into a [`Ui`], and loads it
//! again whenever another theme becomes current, so themes can be switched
//! at run time. Without a theme, templated controls have no template, as in
//! Avalonia.

use crate::resources::ResourceDict;
use crate::style::Styles;
use crate::tree::Ui;
use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard};

/// A theme that can be installed into a [`Ui`].
pub trait Theme: Send + Sync {
    /// The theme's name, which is also the XAML element that selects it
    /// (`FluentTheme`).
    fn name(&self) -> &str;

    /// Loads the theme into `ui`: fills [`Ui::theme_resources`] (which may
    /// be replaced) and [`Ui::theme_styles`]. Both are empty when this is
    /// called. Problems are logged, not returned: a theme that loads in
    /// part still applies that part.
    fn install(&self, ui: &mut Ui);
}

struct Registry {
    themes: Vec<Arc<dyn Theme>>,
    current: Option<Arc<dyn Theme>>,
    /// The application chose the current theme in code.
    chosen: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    themes: Vec::new(),
    current: None,
    chosen: false,
});

thread_local! {
    /// The theme installed into this thread's [`Ui`]: `None` before the
    /// first installation, `Some(None)` when it ran without a theme.
    static INSTALLED: RefCell<Option<Option<Arc<dyn Theme>>>> = const { RefCell::new(None) };
}

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

fn same(a: &Arc<dyn Theme>, b: &Arc<dyn Theme>) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

impl Registry {
    fn add(&mut self, theme: &Arc<dyn Theme>) {
        if let Some(slot) = self.themes.iter_mut().find(|t| t.name() == theme.name()) {
            if !same(slot, theme) {
                let was_current = self.current.as_ref().is_some_and(|c| same(c, slot));
                *slot = theme.clone();
                if was_current {
                    self.current = Some(theme.clone());
                }
            }
        } else {
            self.themes.push(theme.clone());
        }
        if self.current.is_none() {
            self.current = Some(theme.clone());
        }
    }
}

/// Makes `theme` available by its name, replacing a theme of the same name.
/// The first theme registered is current until another is chosen.
pub fn register(theme: Arc<dyn Theme>) {
    registry().add(&theme);
}

/// Registers `theme` and makes it current: XAML theme elements no longer
/// change the current theme.
pub fn set_theme(theme: Arc<dyn Theme>) {
    let mut reg = registry();
    reg.add(&theme);
    reg.current = Some(theme);
    reg.chosen = true;
}

/// Makes the registered theme named `name` current, as [`set_theme`].
/// Returns `false`, and changes nothing, when no such theme is registered.
pub fn select(name: &str) -> bool {
    let mut reg = registry();
    let Some(theme) = reg.themes.iter().find(|t| t.name() == name).cloned() else {
        return false;
    };
    reg.current = Some(theme);
    reg.chosen = true;
    true
}

/// A theme element in XAML (`<FluentTheme/>`): makes the registered theme of
/// that name current, unless the application chose one in code. Returns
/// whether a theme of that name is registered.
pub(crate) fn request_from_xaml(name: &str) -> bool {
    let mut reg = registry();
    let Some(theme) = reg.themes.iter().find(|t| t.name() == name).cloned() else {
        return false;
    };
    if !reg.chosen {
        reg.current = Some(theme);
    }
    true
}

/// The current theme.
pub fn current() -> Option<Arc<dyn Theme>> {
    registry().current.clone()
}

/// The registered themes, in registration order.
pub fn registered() -> Vec<Arc<dyn Theme>> {
    registry().themes.clone()
}

/// Loads the current theme into `ui` unless it is already installed,
/// replacing the theme installed before.
pub fn ensure_installed(ui: &mut Ui) {
    let current = current();
    let previous = INSTALLED.with(|i| i.borrow().clone());
    match (&previous, &current) {
        (Some(Some(a)), Some(b)) if same(a, b) => return,
        (Some(None), None) => return,
        _ => {}
    }
    // Recorded first: installing loads XAML, which may come back here.
    INSTALLED.with(|i| *i.borrow_mut() = Some(current.clone()));
    ui.theme_resources = ResourceDict::new();
    *ui.theme_styles.borrow_mut() = Styles::default();
    if let Some(theme) = current {
        theme.install(ui);
    }
    // Beneath the theme: what Avalonia's controls set in code.
    let theme = std::mem::take(&mut *ui.theme_styles.borrow_mut());
    let mut styles = code_defaults(ui);
    styles.extend(&theme);
    *ui.theme_styles.borrow_mut() = styles;
    ui.mark_all_style_dirty();
    if previous.is_some() {
        ui.render_dirty = true;
        crate::controls::invalidate_dynamic_resources();
    }
}

/// Defaults Avalonia's controls set in code rather than in a theme, which
/// apply under every theme and without one.
const CODE_DEFAULTS: &str = r##"<Styles xmlns="https://github.com/avaloniaui">
  <!-- ContentControl's default template. -->
  <Style Selector="ContentControl">
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter"
                          Background="{TemplateBinding Background}"
                          BackgroundSizing="{TemplateBinding BackgroundSizing}"
                          BorderBrush="{TemplateBinding BorderBrush}"
                          BorderThickness="{TemplateBinding BorderThickness}"
                          CornerRadius="{TemplateBinding CornerRadius}"
                          ContentTemplate="{TemplateBinding ContentTemplate}"
                          Content="{TemplateBinding Content}"
                          Padding="{TemplateBinding Padding}"
                          VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"
                          HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"/>
      </ControlTemplate>
    </Setter>
  </Style>
</Styles>
"##;

fn code_defaults(ui: &mut Ui) -> Styles {
    let ctx = crate::xaml::XamlContext::new(std::rc::Rc::new(crate::xaml::NoHooks));
    match crate::xaml::load_styles(ui, &ctx, CODE_DEFAULTS) {
        Ok((styles, _)) => styles,
        Err(e) => {
            crate::xaml::log_warn(&format!("control defaults failed to load: {e}"));
            Styles::default()
        }
    }
}

/// The theme resources the core reads when it draws a control natively,
/// without a template (window backgrounds, focus visuals, scroll bars and
/// the controls a theme leaves untemplated), with the value used when the
/// current theme does not define one.
///
/// The keys are Avalonia's resource names. A theme that templates every
/// control needs none of them; a theme that leaves controls to the core's
/// drawing should define these to color them.
pub mod native {
    use crate::value::Color;

    /// A color the core draws with: a `Color` or brush resource.
    #[derive(Clone, Copy, Debug)]
    pub struct NativeColor {
        pub key: &'static str,
        pub fallback: Color,
    }

    /// A length the core draws with: a `Double` resource.
    #[derive(Clone, Copy, Debug)]
    pub struct NativeLength {
        pub key: &'static str,
        pub fallback: f64,
    }

    const fn color(key: &'static str, fallback: Color) -> NativeColor {
        NativeColor { key, fallback }
    }

    /// The platform's default accent color.
    pub const ACCENT: NativeColor = color("SystemAccentColor", Color::rgb(0, 0x78, 0xD4));
    /// A window without a `Background`.
    pub const WINDOW_BACKGROUND: NativeColor =
        color("SystemControlBackgroundAltHighBrush", Color::WHITE);
    /// Text and glyphs of a control without a `Foreground`.
    pub const FOREGROUND: NativeColor = color("SystemControlForegroundBaseHighBrush", Color::BLACK);
    /// The keyboard focus rectangle.
    pub const FOCUS_VISUAL: NativeColor = color(
        "SystemControlFocusVisualPrimaryBrush",
        Color::rgba(0, 0, 0, 0xCC),
    );
    /// A `Separator` without a `Background`.
    pub const SEPARATOR: NativeColor = color(
        "SystemControlForegroundBaseLowBrush",
        Color::rgba(0, 0, 0, 0x33),
    );
    /// The overlay a light-dismiss `SplitView` pane casts on its content.
    pub const LIGHT_DISMISS_OVERLAY: NativeColor = color(
        "SplitViewLightDismissOverlayBackground",
        Color::argb(0x99, 0xFF, 0xFF, 0xFF),
    );
    /// The drop-down chevron of a `ComboBox` (else its foreground).
    pub const COMBO_BOX_GLYPH: NativeColor = color("ComboBoxDropDownGlyphForeground", Color::BLACK);
    /// The chevron of a disabled `ComboBox` (else its foreground).
    pub const COMBO_BOX_GLYPH_DISABLED: NativeColor =
        color("ComboBoxDropDownGlyphForegroundDisabled", Color::BLACK);
    /// Placeholder text of a text box without `PlaceholderForeground`.
    pub const PLACEHOLDER: NativeColor = color(
        "SystemControlPageTextBaseMediumBrush",
        Color::rgba(0, 0, 0, 0x99),
    );
    /// The track of a `ProgressBar` without a `Background`.
    pub const PROGRESS_TRACK: NativeColor = color(
        "SystemControlBackgroundBaseLowBrush",
        Color::rgba(0, 0, 0, 0x33),
    );
    /// Slider ticks, and the track and thumb of a disabled slider.
    pub const SLIDER_TICK: NativeColor = color(
        "SystemControlForegroundBaseMediumLowBrush",
        Color::rgba(0, 0, 0, 0x66),
    );
    /// The filled part of a slider's track without a `Foreground`.
    pub const SLIDER_VALUE_FILL: NativeColor = color("SliderTrackValueFill", Color::BLACK);
    /// The rest of a slider's track without a `Background`.
    pub const SLIDER_TRACK_FILL: NativeColor = color("SliderTrackFill", Color::BLACK);
    /// A slider's thumb (else the accent color).
    pub const SLIDER_THUMB: NativeColor = color("SliderThumbBackground", ACCENT.fallback);
    /// A disabled slider's thumb (else the accent color).
    pub const SLIDER_THUMB_DISABLED: NativeColor =
        color("SliderThumbBackgroundDisabled", ACCENT.fallback);
    /// Scroll bar thumbs.
    pub const SCROLL_BAR_THUMB: NativeColor = color(
        "SystemControlForegroundBaseMediumBrush",
        Color::rgba(0, 0, 0, 0x99),
    );
    /// The thickness of a slider's track.
    pub const SLIDER_TRACK_HEIGHT: NativeLength = NativeLength {
        key: "SliderTrackThemeHeight",
        fallback: 2.0,
    };

    /// Every color above.
    pub const COLORS: &[NativeColor] = &[
        ACCENT,
        WINDOW_BACKGROUND,
        FOREGROUND,
        FOCUS_VISUAL,
        SEPARATOR,
        LIGHT_DISMISS_OVERLAY,
        COMBO_BOX_GLYPH,
        COMBO_BOX_GLYPH_DISABLED,
        PLACEHOLDER,
        PROGRESS_TRACK,
        SLIDER_TICK,
        SLIDER_VALUE_FILL,
        SLIDER_TRACK_FILL,
        SLIDER_THUMB,
        SLIDER_THUMB_DISABLED,
        SCROLL_BAR_THUMB,
    ];

    /// Every length above.
    pub const LENGTHS: &[NativeLength] = &[SLIDER_TRACK_HEIGHT];
}
