//! A text box's caret, selection and selected text are one model: setting
//! any of the properties moves the caret or selection (coerced to the text,
//! as Avalonia does), and edits keep the properties in step.

use rustolonia_core::input;
use rustolonia_core::props::{self, p};
use rustolonia_core::tree::{with_ui, NodeId};
use rustolonia_core::Value;

fn text_box(text: &str) -> NodeId {
    with_ui(|ui| {
        let tb = ui.create("TextBox");
        ui.set(tb, p::TEXT, Value::from(text.to_string()));
        tb
    })
}

fn int(tb: NodeId, prop: props::Prop) -> i64 {
    with_ui(|ui| ui.get_i64(tb, prop))
}

fn string(tb: NodeId, prop: props::Prop) -> String {
    with_ui(|ui| ui.get_string(tb, prop))
}

#[test]
fn caret_index_is_coerced_to_the_text() {
    rustolonia_theme_fluent::register();
    let tb = text_box("abc");
    with_ui(|ui| ui.set(tb, p::CARET_INDEX, Value::Int(10)));
    assert_eq!(int(tb, p::CARET_INDEX), 3);
    assert_eq!(int(tb, p::SELECTION_START), 3);
    assert_eq!(int(tb, p::SELECTION_END), 3);
    with_ui(|ui| ui.set(tb, p::CARET_INDEX, Value::Int(-4)));
    assert_eq!(int(tb, p::CARET_INDEX), 0);
}

#[test]
fn caret_index_skips_into_a_line_break() {
    rustolonia_theme_fluent::register();
    let tb = text_box("a\r\nb");
    with_ui(|ui| ui.set(tb, p::CARET_INDEX, Value::Int(2)));
    assert_eq!(int(tb, p::CARET_INDEX), 3, "not between \\r and \\n");
}

#[test]
fn selection_properties_select_text() {
    rustolonia_theme_fluent::register();
    let tb = text_box("hello world");
    with_ui(|ui| {
        ui.set(tb, p::SELECTION_START, Value::Int(6));
        ui.set(tb, p::SELECTION_END, Value::Int(11));
    });
    assert_eq!(string(tb, p::SELECTED_TEXT), "world");
    assert_eq!(int(tb, p::CARET_INDEX), 11);
}

#[test]
fn setting_selected_text_replaces_the_selection() {
    rustolonia_theme_fluent::register();
    let tb = text_box("hello world");
    with_ui(|ui| {
        ui.set(tb, p::SELECTION_START, Value::Int(0));
        ui.set(tb, p::SELECTION_END, Value::Int(5));
        ui.set(tb, p::SELECTED_TEXT, Value::str("goodbye"));
    });
    assert_eq!(string(tb, p::TEXT), "goodbye world");
    assert_eq!(int(tb, p::CARET_INDEX), 7);
    assert_eq!(string(tb, p::SELECTED_TEXT), "");
}

#[test]
fn undo_keeps_at_most_the_undo_limit() {
    rustolonia_theme_fluent::register();
    let tb = text_box("");
    with_ui(|ui| {
        ui.set(tb, p::UNDO_LIMIT, Value::Int(2));
        for s in ["a", "b", "c", "d"] {
            input::insert_text(ui, tb, s);
        }
        for _ in 0..5 {
            input::text_box_command(ui, tb, "Undo");
        }
    });
    assert_eq!(string(tb, p::TEXT), "ab", "only two edits can be undone");
    with_ui(|ui| input::text_box_command(ui, tb, "Redo"));
    assert_eq!(string(tb, p::TEXT), "abc");
}

#[test]
fn disabled_undo_records_nothing() {
    rustolonia_theme_fluent::register();
    let tb = text_box("");
    with_ui(|ui| {
        ui.set(tb, p::IS_UNDO_ENABLED, Value::Bool(false));
        input::insert_text(ui, tb, "x");
        input::text_box_command(ui, tb, "Undo");
    });
    assert_eq!(string(tb, p::TEXT), "x");
}
