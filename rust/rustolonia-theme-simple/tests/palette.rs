//! The Simple theme defines every resource the core and the fallback layer
//! draw with, in both variants, so nothing falls back to the core's defaults.

use rustolonia_core::tree::with_ui;
use rustolonia_theme::fallback::missing_resources;

#[test]
fn simple_defines_the_palette() {
    with_ui(|ui| {
        rustolonia_theme_simple::install(ui);
        let missing = missing_resources(ui, &["Light", "Dark"]);
        assert!(missing.is_empty(), "not defined by Simple: {missing:?}");
    });
}
