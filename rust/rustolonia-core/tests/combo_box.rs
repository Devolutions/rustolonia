//! The combo box selection box shows the selected item, also when the items
//! are `ComboBoxItem` controls whose content is itself a control.

use rustolonia_core::controls::items;
use rustolonia_core::data::VecList;
use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout, Value};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn load(body: &str) -> NodeId {
    let text = format!("<Window {NS} Width=\"800\" Height=\"600\">{body}</Window>");
    with_ui(|ui| {
        rustolonia_core::theme::ensure_installed(ui);
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(ui, &ctx, &text).unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        ui.mark_subtree_style_dirty(window);
        window
    })
}

fn settle(window: NodeId) {
    for _ in 0..6 {
        flush_effects();
        with_ui(|ui| {
            anim::tick(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(800.0, 600.0));
        });
    }
    flush_effects();
}

fn shown(combo: NodeId) -> String {
    with_ui(|ui| {
        let header = ui.node(combo).state.header_child.expect("selection box");
        items::text_of(ui, header)
    })
}

/// A `ComboBoxItem` whose content is a `TextBlock`, as an app builds it.
fn item(label: &str) -> Value {
    with_ui(|ui| {
        let tb = ui.create("TextBlock");
        ui.set(tb, p::TEXT, Value::from(label.to_string()));
        let it = ui.create("ComboBoxItem");
        ui.set(it, p::CONTENT, Value::Node(tb));
        Value::Node(it)
    })
}

#[test]
fn selection_box_shows_control_content_of_a_refilled_list() {
    let w = load(r#"<ComboBox Name="C" Width="160"/>"#);
    let combo = with_ui(|ui| ui.find_name(w, "C").unwrap());
    let list = VecList::from_vec(Vec::new());
    with_ui(|ui| ui.set(combo, p::ITEMS, Value::List(list.clone())));
    settle(w);
    for round in 0..2 {
        with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(-1)));
        list.clear();
        for label in ["One", "Two", "Three"] {
            list.push(item(&format!("{label}{round}")));
        }
        rustolonia_core::data::notify_data_changed();
        with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(1)));
        settle(w);
        assert_eq!(shown(combo), format!("Two{round}"));
    }
}
