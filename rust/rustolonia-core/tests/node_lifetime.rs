//! Nodes the application references outlive their removal from the tree,
//! and collection frees them, with their subtree, once released.

use rustolonia_core::props::p;
use rustolonia_core::tree::with_ui;
use rustolonia_core::Value;

#[test]
fn destroy_keeps_a_referenced_node_usable() {
    rustolonia_theme_fluent::register();
    with_ui(|ui| {
        let border = ui.create("Border");
        let button = ui.create("Button");
        let label = ui.create("TextBlock");
        ui.add_child(border, button);
        ui.add_child(button, label);
        ui.node_mut(button).external_refs += 1;

        ui.destroy(button);
        assert!(ui.exists(button), "a referenced node survives destroy");
        assert_eq!(ui.parent(button), None);
        ui.set(button, p::CONTEXT_MENU, Value::Null);

        // Released: collection frees it and its unreferenced subtree.
        ui.node_mut(button).external_refs -= 1;
        ui.collect_garbage();
        assert!(!ui.exists(button));
        assert!(!ui.exists(label));
        ui.destroy(border);
    });
}

#[test]
fn destroy_frees_an_unreferenced_node() {
    rustolonia_theme_fluent::register();
    with_ui(|ui| {
        let button = ui.create("Button");
        ui.destroy(button);
        assert!(!ui.exists(button));
    });
}
