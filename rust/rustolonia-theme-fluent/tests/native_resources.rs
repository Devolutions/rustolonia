//! The Fluent theme defines every resource the core draws natively with, in
//! both variants, so nothing falls back to the core's defaults.

use rustolonia_core::resources::find_app_resource;
use rustolonia_core::theme::native;
use rustolonia_core::tree::with_ui;
use rustolonia_core::value::Value;

#[test]
fn fluent_defines_the_native_resources() {
    with_ui(|ui| {
        rustolonia_theme_fluent::install(ui);
        let mut missing = Vec::new();
        for variant in ["Light", "Dark"] {
            for c in native::COLORS {
                match find_app_resource(ui, c.key, variant) {
                    Some(Value::Color(_)) => {}
                    Some(v) if v.as_brush().is_some() => {}
                    _ => missing.push(format!("{variant} {}", c.key)),
                }
            }
            for l in native::LENGTHS {
                if find_app_resource(ui, l.key, variant)
                    .and_then(|v| v.as_f64())
                    .is_none()
                {
                    missing.push(format!("{variant} {}", l.key));
                }
            }
        }
        assert!(missing.is_empty(), "not defined by Fluent: {missing:?}");
    });
}
