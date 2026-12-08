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
    /// The theme installed into this thread's [`Ui`].
    static INSTALLED: RefCell<Option<Arc<dyn Theme>>> = const { RefCell::new(None) };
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
        (Some(a), Some(b)) if same(a, b) => return,
        (None, None) => return,
        _ => {}
    }
    // Recorded first: installing loads XAML, which may come back here.
    INSTALLED.with(|i| *i.borrow_mut() = current.clone());
    ui.theme_resources = ResourceDict::new();
    *ui.theme_styles.borrow_mut() = Styles::default();
    if let Some(theme) = current {
        theme.install(ui);
    }
    ui.mark_all_style_dirty();
    if previous.is_some() {
        ui.render_dirty = true;
        crate::controls::invalidate_dynamic_resources();
    }
}
