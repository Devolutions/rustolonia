//! Selecting items controls: `SelectedValue`, `WrapSelection`, text search
//! and the editable combo box, as Avalonia behaves.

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
        rustolonia_theme_fluent::install(ui);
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

fn strings(items: &[&str]) -> Value {
    Value::List(VecList::from_vec(
        items.iter().map(|s| Value::from(s.to_string())).collect(),
    ))
}

fn named(w: NodeId, name: &str) -> NodeId {
    with_ui(|ui| ui.find_name(w, name).unwrap())
}

#[test]
fn selected_value_follows_and_drives_the_selection() {
    let w = load(r#"<ListBox Name="L"/>"#);
    let list = named(w, "L");
    with_ui(|ui| ui.set(list, p::ITEMS_SOURCE, strings(&["red", "green", "blue"])));
    settle(w);
    with_ui(|ui| ui.set(list, p::SELECTED_INDEX, Value::Int(1)));
    assert_eq!(
        with_ui(|ui| ui.get_string(list, p::SELECTED_VALUE)),
        "green"
    );
    with_ui(|ui| ui.set(list, p::SELECTED_VALUE, Value::str("blue")));
    assert_eq!(with_ui(|ui| ui.get_i64(list, p::SELECTED_INDEX)), 2);
    with_ui(|ui| ui.set(list, p::SELECTED_VALUE, Value::str("purple")));
    assert_eq!(
        with_ui(|ui| ui.get_i64(list, p::SELECTED_INDEX)),
        -1,
        "an unknown value clears the selection"
    );
}

#[test]
fn text_search_selects_by_prefix() {
    let w = load(r#"<ListBox Name="L"/>"#);
    let list = named(w, "L");
    with_ui(|ui| {
        ui.set(
            list,
            p::ITEMS_SOURCE,
            strings(&["Apple", "Banana", "Blueberry"]),
        )
    });
    settle(w);
    assert!(with_ui(|ui| items::text_search(ui, list, "bl")));
    assert_eq!(with_ui(|ui| ui.get_i64(list, p::SELECTED_INDEX)), 2);
    assert!(with_ui(|ui| items::text_search(ui, list, "a")));
    assert_eq!(with_ui(|ui| ui.get_i64(list, p::SELECTED_INDEX)), 0);
}

#[test]
fn editable_combo_box_text_and_selection_follow_each_other() {
    let w = load(r#"<ComboBox Name="C" IsEditable="True"/>"#);
    let combo = named(w, "C");
    with_ui(|ui| ui.set(combo, p::ITEMS_SOURCE, strings(&["One", "Two", "Three"])));
    settle(w);
    with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(2)));
    assert_eq!(with_ui(|ui| ui.get_string(combo, p::TEXT)), "Three");
    with_ui(|ui| ui.set(combo, p::TEXT, Value::str("two")));
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), 1);
    with_ui(|ui| ui.set(combo, p::TEXT, Value::str("Twelve")));
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), -1);
    settle(w);
    // The Fluent template edits in its PART_EditableTextBox.
    let editor = with_ui(|ui| {
        ui.find_descendant(combo, |ui, n| {
            ui.get_string(n, p::NAME) == "PART_EditableTextBox"
        })
        .unwrap()
    });
    assert_eq!(with_ui(|ui| ui.type_name(editor).to_string()), "TextBox");
    assert!(with_ui(|ui| ui.get_bool(editor, p::IS_VISIBLE)));
    assert_eq!(with_ui(|ui| ui.get_string(editor, p::TEXT)), "Twelve");
    // Typing there edits the combo box's Text (a two-way TemplateBinding),
    // which selects the matching item.
    with_ui(|ui| {
        rustolonia_core::input::set_focus(ui, Some(editor));
        rustolonia_core::input::text_box_command(ui, editor, "SelectAll");
        rustolonia_core::input::text_input(ui, w, "One");
    });
    settle(w);
    assert_eq!(with_ui(|ui| ui.get_string(combo, p::TEXT)), "One");
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), 0);
}

/// Control items stand for their `TextSearch.Text`, else the text of their
/// content, as Avalonia's `TextSearch.GetEffectiveText` reads them: the
/// editable combo box's text follows the selected item, typing an item's
/// text selects it, and type-ahead search matches by prefix.
#[test]
fn control_items_use_text_search_text_then_their_content_text() {
    let w = load(
        r#"<ComboBox Name="C" IsEditable="True" IsTextSearchEnabled="True">
            <ComboBoxItem><TextBlock Text="Alpha"/></ComboBoxItem>
            <ComboBoxItem TextSearch.Text="Bravo">
                <StackPanel><TextBlock Text="[icon]"/><TextBlock Text="Second item"/></StackPanel>
            </ComboBoxItem>
            <ComboBoxItem TextSearch.Text="Charlie"><TextBlock Text="Third item"/></ComboBoxItem>
        </ComboBox>"#,
    );
    let combo = named(w, "C");
    settle(w);

    with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(0)));
    assert_eq!(with_ui(|ui| ui.get_string(combo, p::TEXT)), "Alpha");
    with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(2)));
    assert_eq!(
        with_ui(|ui| ui.get_string(combo, p::TEXT)),
        "Charlie",
        "TextSearch.Text wins over the content text"
    );

    with_ui(|ui| ui.set(combo, p::TEXT, Value::str("bravo")));
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), 1);

    assert!(with_ui(|ui| items::text_search(ui, combo, "ch")));
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), 2);
    assert!(with_ui(|ui| items::text_search(ui, combo, "al")));
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), 0);
    assert!(
        !with_ui(|ui| items::text_search(ui, combo, "second")),
        "an item with TextSearch.Text is not found by its content text"
    );
}
