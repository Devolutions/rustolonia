//! A CheckBox whose `IsChecked` is bound shows its checked state, both when
//! the bound value is already true at creation and after it changes.

use rustolonia_core::data::{MapObject, VecList};
use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, pseudo, with_ui, NodeId, Ui};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{binding, controls, layout, Value};
use std::rc::Rc;

fn settle(window: NodeId) {
    for _ in 0..6 {
        flush_effects();
        with_ui(|ui| {
            // As the platform pump does: data changes re-evaluate bindings.
            binding::update_bindings(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(800.0, 600.0));
        });
    }
    flush_effects();
}

fn find_all(ui: &Ui, root: NodeId, ty: &str, out: &mut Vec<NodeId>) {
    if ui.node(root).ty.name == ty {
        out.push(root);
    }
    for c in ui.children(root).to_vec() {
        find_all(ui, c, ty, out);
    }
}

/// Fluent's check glyph is always there; its opacity shows the state.
fn glyph_visible(ui: &Ui, check: NodeId) -> bool {
    let mut paths = Vec::new();
    find_all(ui, check, "Path", &mut paths);
    paths.iter().any(|p| {
        ui.get_bool(*p, p::IS_VISIBLE) && ui.get(*p, p::OPACITY).as_f64().unwrap_or(1.0) > 0.0
    })
}

#[test]
fn bound_checkbox_shows_checked_state() {
    rustolonia_theme_fluent::register();
    let rows: Vec<Rc<MapObject>> = (0..2)
        .map(|i| {
            let row = MapObject::new("Row");
            row.insert("IsSelected", Value::Bool(i == 0));
            row
        })
        .collect();
    let window = with_ui(|ui| {
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(
            ui,
            &ctx,
            r#"<Window xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
                 <ItemsControl Name="List">
                   <ItemsControl.ItemTemplate>
                     <DataTemplate><CheckBox IsChecked="{Binding IsSelected, Mode=TwoWay}"/></DataTemplate>
                   </ItemsControl.ItemTemplate>
                 </ItemsControl>
               </Window>"#,
        )
        .unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        let list = ui.find_name(window, "List").unwrap();
        let items = rows.iter().map(|r| Value::Object(r.clone())).collect();
        ui.set(list, p::ITEMS_SOURCE, Value::List(VecList::from_vec(items)));
        ui.mark_subtree_style_dirty(window);
        window
    });
    settle(window);
    let checks = with_ui(|ui| {
        let mut v = Vec::new();
        find_all(ui, window, "CheckBox", &mut v);
        v
    });
    assert_eq!(checks.len(), 2);
    with_ui(|ui| {
        assert!(
            ui.has_pseudo(checks[0], pseudo::CHECKED),
            "initially true is :checked"
        );
        assert!(
            glyph_visible(ui, checks[0]),
            "initially true shows the glyph"
        );
        assert!(!glyph_visible(ui, checks[1]));
    });
    rows[1].insert("IsSelected", Value::Bool(true));
    settle(window);
    with_ui(|ui| {
        assert!(
            ui.has_pseudo(checks[1], pseudo::CHECKED),
            "changed to true is :checked"
        );
        assert!(
            glyph_visible(ui, checks[1]),
            "changed to true shows the glyph"
        );
    });
}
