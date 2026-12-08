//! Theming for `rustolonia-core`.
//!
//! The core applies one theme beneath an application's own styles (see
//! [`rustolonia_core::theme`], re-exported here). This crate builds themes
//! the way Avalonia writes them, from XAML:
//!
//! - [`XamlTheme`] assembles a theme from resource dictionaries, control
//!   themes and styles, in the order Avalonia layers them;
//! - [`accent`] reads the system accent color and derives the accent palette
//!   from it;
//! - [`fallback`] styles and templates the controls a theme leaves to the
//!   core, colored through a documented set of resources.
//!
//! Avalonia's Fluent theme is built this way in `rustolonia-theme-fluent`; an
//! application can extend it, or build a theme of its own:
//!
//! ```no_run
//! use rustolonia_theme::{accent, set_theme, Color, XamlTheme};
//! use std::sync::Arc;
//!
//! const PALETTE: &str = r#"<ResourceDictionary xmlns="https://github.com/avaloniaui"
//!     xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
//!   <SolidColorBrush x:Key="BrandBrush" Color="{DynamicResource SystemAccentColor}"/>
//! </ResourceDictionary>"#;
//! const STYLES: &str = r#"<Styles xmlns="https://github.com/avaloniaui">
//!   <Style Selector="Window">
//!     <Setter Property="Background" Value="{DynamicResource BrandBrush}"/>
//!   </Style>
//! </Styles>"#;
//!
//! let theme = XamlTheme::new("BrandTheme")
//!     .resources_fn(|| accent::accent_resources(Color::rgb(0xE0, 0x40, 0x10)))
//!     .xaml("Palette", PALETTE)
//!     .xaml("Styles", STYLES);
//! set_theme(Arc::new(theme));
//! ```

pub mod accent;
pub mod fallback;

pub use rustolonia_core::theme::{
    current, ensure_installed, register, registered, select, set_theme, Theme,
};
pub use rustolonia_core::value::Color;

use rustolonia_core::resources::ResourceDict;
use rustolonia_core::style::{Style, Styles};
use rustolonia_core::tree::Ui;
use rustolonia_core::value::Value;
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

type Text = Cow<'static, str>;

enum Part {
    /// A XAML document (`Styles` or `ResourceDictionary`).
    Xaml {
        name: Text,
        text: Text,
        /// The types whose keyed `ControlTheme` in the document becomes
        /// their implicit theme.
        control_themes: Vec<Text>,
        /// The fallback layer: its styles for the theme's templated types
        /// are left out.
        fallback: bool,
    },
    /// Resources computed when the theme is installed.
    Resources(Arc<dyn Fn() -> Rc<ResourceDict> + Send + Sync>),
}

/// A theme assembled from XAML documents and computed resources.
///
/// Parts load in the order they are added, each seeing the resources of the
/// parts before it, and layer as in Avalonia:
///
/// - every part's resources merge into the theme's resources, later parts
///   overriding earlier ones;
/// - implicit control themes apply beneath every style;
/// - styles apply in part order.
///
/// A part that fails to load is logged and skipped. Extending a theme (for
/// example the Fluent theme) with further parts overrides its resources and
/// adds styles.
pub struct XamlTheme {
    name: Text,
    parts: Vec<Part>,
}

impl XamlTheme {
    /// An empty theme. `name` is also the XAML element that selects it.
    pub fn new(name: impl Into<Text>) -> Self {
        Self {
            name: name.into(),
            parts: Vec::new(),
        }
    }

    /// Renames the theme, for example to register an extended copy of a
    /// theme next to the original.
    pub fn named(mut self, name: impl Into<Text>) -> Self {
        self.name = name.into();
        self
    }

    /// Adds a `Styles` or `ResourceDictionary` document: its resources and
    /// its styles. `name` identifies it in log messages.
    pub fn xaml(self, name: impl Into<Text>, text: impl Into<Text>) -> Self {
        self.control_themes(name, text, &[])
    }

    /// Adds a document as [`xaml`](Self::xaml) does, and makes the
    /// `ControlTheme` keyed by each of `types` in it (`x:Key="{x:Type
    /// Button}"`) the implicit theme of that type.
    pub fn control_themes(
        mut self,
        name: impl Into<Text>,
        text: impl Into<Text>,
        types: &[&'static str],
    ) -> Self {
        self.parts.push(Part::Xaml {
            name: name.into(),
            text: text.into(),
            control_themes: types.iter().map(|t| Cow::Borrowed(*t)).collect(),
            fallback: false,
        });
        self
    }

    /// Adds resources computed each time the theme is installed, such as
    /// the accent palette.
    pub fn resources_fn(
        mut self,
        resources: impl Fn() -> Rc<ResourceDict> + Send + Sync + 'static,
    ) -> Self {
        self.parts.push(Part::Resources(Arc::new(resources)));
        self
    }

    /// Adds the [`fallback`] styles and templates, for the controls this
    /// theme does not template itself: its styles for a type the theme
    /// gives a control theme (in any part), such as `ProgressBar`, are left
    /// out. The theme must define the resources they use
    /// ([`fallback::KEYS`]).
    pub fn fallback(mut self) -> Self {
        for (name, text) in [
            ("fallback controls", fallback::CONTROLS),
            ("fallback composite controls", fallback::COMPOSITE),
        ] {
            self.parts.push(Part::Xaml {
                name: name.into(),
                text: text.into(),
                control_themes: Vec::new(),
                fallback: true,
            });
        }
        self
    }

    /// The types this theme gives an implicit control theme.
    pub fn themed_types(&self) -> impl Iterator<Item = &str> {
        self.parts
            .iter()
            .flat_map(|p| match p {
                Part::Xaml { control_themes, .. } => control_themes.as_slice(),
                Part::Resources(_) => &[],
            })
            .map(|t| &**t)
    }
}

/// Whether `style` restyles one of `types` as a whole: a selector starts
/// with the bare type (`ProgressBar`, `TreeViewItem:selected`). Styles for
/// the parts the fallback layer builds carry a class (`Button.calendarItem`)
/// and stay.
fn targets_any(style: &Style, types: &[&str]) -> bool {
    style.selectors.iter().any(|sel| {
        sel.parts.first().is_some_and(|(_, part)| {
            part.classes.is_empty()
                && part.name.is_none()
                && part
                    .type_name
                    .as_deref()
                    .is_some_and(|t| types.contains(&t))
        })
    })
}

impl Theme for XamlTheme {
    fn name(&self) -> &str {
        &self.name
    }

    fn install(&self, ui: &mut Ui) {
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let root = ResourceDict::new();
        // Installed first: later parts refer to earlier ones' resources.
        ui.theme_resources = root.clone();
        let mut control_themes = Styles::default();
        let mut styles = Styles::default();
        let themed: Vec<&str> = self.themed_types().collect();
        for part in &self.parts {
            match part {
                Part::Resources(make) => root.merged.borrow_mut().push(make()),
                Part::Xaml {
                    name,
                    text,
                    control_themes: types,
                    fallback,
                } => {
                    let theme = &self.name;
                    match xaml::load_styles(ui, &ctx, text.trim_start_matches('\u{feff}')) {
                        Ok((mut loaded, dict)) => {
                            if *fallback {
                                loaded.items.retain(|s| !targets_any(s, &themed));
                            }
                            for ty in types {
                                match dict.map.borrow().get(&**ty) {
                                    Some(Value::Any(a)) => {
                                        match a.downcast_ref::<RefCell<Styles>>() {
                                            Some(s) => control_themes.extend(&s.borrow()),
                                            None => xaml::log_warn(&format!(
                                                "{theme} {name}: {ty} is not a control theme"
                                            )),
                                        }
                                    }
                                    _ => xaml::log_warn(&format!(
                                        "{theme} {name}: no control theme for {ty}"
                                    )),
                                }
                            }
                            styles.extend(&loaded);
                            root.merged.borrow_mut().push(dict);
                        }
                        Err(e) => xaml::log_warn(&format!("{theme} {name} failed to load: {e}")),
                    }
                }
            }
        }
        control_themes.extend(&styles);
        *ui.theme_styles.borrow_mut() = control_themes;
    }
}
