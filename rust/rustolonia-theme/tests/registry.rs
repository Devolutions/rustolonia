//! Registering, selecting and switching themes. One test: the registry is
//! process-wide.

use rustolonia_core::resources::find_app_resource;
use rustolonia_core::tree::with_ui;
use rustolonia_core::value::Value;
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_theme::{current, ensure_installed, register, select, set_theme, Theme, XamlTheme};
use std::rc::Rc;
use std::sync::Arc;

fn probe_theme(name: &'static str, value: f64) -> Arc<dyn Theme> {
    Arc::new(XamlTheme::new(name).xaml(
        "probe",
        format!(
            r#"<Styles xmlns="https://github.com/avaloniaui"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
  <Styles.Resources>
    <ResourceDictionary>
      <x:Double x:Key="Probe">{value}</x:Double>
    </ResourceDictionary>
  </Styles.Resources>
  <Style Selector="Border"><Setter Property="Width" Value="{{DynamicResource Probe}}"/></Style>
</Styles>"#
        ),
    ))
}

fn installed_probe() -> Option<f64> {
    with_ui(|ui| {
        ensure_installed(ui);
        match find_app_resource(ui, "Probe", "Light") {
            Some(Value::Double(v)) => Some(v),
            _ => None,
        }
    })
}

fn load_app_styles(theme_element: &str) {
    let text =
        format!(r#"<Styles xmlns="https://github.com/avaloniaui"><{theme_element}/></Styles>"#);
    with_ui(|ui| {
        let ctx = XamlContext::new(Rc::new(NoHooks));
        xaml::load_styles(ui, &ctx, &text).expect("app styles");
    });
}

#[test]
fn themes_are_registered_selected_and_switched() {
    assert!(current().is_none());
    assert_eq!(installed_probe(), None, "no theme: nothing installed");

    // The first theme registered becomes current.
    register(probe_theme("FirstTheme", 1.0));
    register(probe_theme("SecondTheme", 2.0));
    assert_eq!(current().unwrap().name(), "FirstTheme");
    assert_eq!(installed_probe(), Some(1.0));
    assert!(
        with_ui(|ui| ui
            .theme_styles
            .borrow()
            .items
            .iter()
            .any(|s| !s.setters.is_empty())),
        "the theme's styles are installed"
    );

    // XAML names a registered theme: it becomes current and replaces the
    // installed one.
    load_app_styles("SecondTheme");
    assert_eq!(installed_probe(), Some(2.0));
    load_app_styles("UnknownTheme");
    assert_eq!(current().unwrap().name(), "SecondTheme");

    // A theme chosen in code is not overridden by XAML.
    assert!(select("FirstTheme"));
    assert!(!select("UnknownTheme"));
    load_app_styles("SecondTheme");
    assert_eq!(installed_probe(), Some(1.0));

    // Registering under a current theme's name replaces it.
    register(probe_theme("FirstTheme", 3.0));
    assert_eq!(installed_probe(), Some(3.0));

    set_theme(probe_theme("ThirdTheme", 4.0));
    assert_eq!(installed_probe(), Some(4.0));
}

/// The fallback layer leaves out its styles for the types the theme gives a
/// control theme, and keeps those for the parts it builds.
#[test]
fn the_fallback_steps_aside_for_themed_types() {
    const PROGRESS: &str = r#"<ResourceDictionary xmlns="https://github.com/avaloniaui"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
      <ControlTheme x:Key="{x:Type ProgressBar}" TargetType="ProgressBar"/>
    </ResourceDictionary>"#;
    let starts_with = |theme: &XamlTheme, ty: &str| {
        with_ui(|ui| {
            theme.install(ui);
            let styles = ui.theme_styles.borrow();
            styles.items.iter().any(|s| {
                !s.is_theme
                    && s.selectors.iter().any(|sel| {
                        sel.parts.first().is_some_and(|(_, part)| {
                            part.type_name.as_deref() == Some(ty) && part.classes.is_empty()
                        })
                    })
            })
        })
    };
    let plain = XamlTheme::new("Plain").fallback();
    assert!(starts_with(&plain, "ProgressBar"));
    let themed = XamlTheme::new("Themed")
        .control_themes("ProgressBar", PROGRESS, &["ProgressBar"])
        .fallback();
    assert!(!starts_with(&themed, "ProgressBar"));
    assert!(starts_with(&themed, "Expander"));
}
