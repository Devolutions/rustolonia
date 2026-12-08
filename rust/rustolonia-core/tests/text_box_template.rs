//! The Fluent TextBox template: the text presenter takes the text's size,
//! the placeholder follows the text and IME composition, and the theme's
//! context flyout reaches the box's methods.

use rustolonia_core::controls::menu;
use rustolonia_core::geom::{Point, Size};
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::value::Value;
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, input, layout};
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

const BOX: &str = r#"<TextBox Name="T" Text="hello" Width="200" HorizontalAlignment="Left" VerticalAlignment="Top"/>"#;

#[test]
fn the_presenter_holds_the_text() {
    let w = load(BOX);
    settle(w);
    let (presenter, tb) = with_ui(|ui| {
        let tb = ui.find_name(w, "T").unwrap();
        (
            layout::text_presenter_of(ui, tb).expect("no PART_TextPresenter"),
            tb,
        )
    });
    let (bounds, box_height) = with_ui(|ui| (ui.node(presenter).bounds, ui.node(tb).bounds.height));
    assert!(bounds.width > 0.0 && bounds.height > 0.0, "{bounds:?}");
    // Fluent's 32 px minimum height.
    assert_eq!(box_height, 32.0);
    // Typing still edits the box.
    with_ui(|ui| {
        input::set_focus(ui, Some(tb));
        input::text_box_command(ui, tb, "SelectAll");
        input::text_input(ui, w, "bye");
    });
    settle(w);
    assert_eq!(with_ui(|ui| ui.get_string(tb, p::TEXT)), "bye");
}

#[test]
fn the_context_flyout_binds_to_the_box() {
    let w = load(BOX);
    settle(w);
    let tb = with_ui(|ui| ui.find_name(w, "T").unwrap());
    assert!(with_ui(|ui| menu::open_context_menu(
        ui,
        tb,
        Point::new(20.0, 10.0)
    )));
    settle(w);
    let item = |header: &str| {
        with_ui(|ui| {
            ui.all_ids()
                .into_iter()
                .find(|&n| ui.type_name(n) == "MenuItem" && ui.get_string(n, p::HEADER) == header)
                .unwrap_or_else(|| panic!("no {header} item"))
        })
    };
    let (cut, paste) = (item("Cut"), item("Paste"));
    let gesture = with_ui(|ui| ui.get_string(cut, p::INPUT_GESTURE));
    assert!(gesture.ends_with("+X"), "{gesture}");
    assert!(matches!(
        with_ui(|ui| ui.get(cut, p::COMMAND)),
        Value::Command(_)
    ));
    // Nothing selected: nothing to cut, but the box takes a paste.
    assert!(!with_ui(|ui| ui.get_bool(cut, p::IS_ENABLED)));
    assert!(with_ui(|ui| ui.get_bool(paste, p::IS_ENABLED)));
    // With a selection, the reopened flyout offers to cut it.
    with_ui(|ui| {
        input::text_box_command(ui, tb, "SelectAll");
        menu::open_context_menu(ui, tb, Point::new(20.0, 10.0));
    });
    settle(w);
    assert!(with_ui(|ui| ui.get_bool(cut, p::IS_ENABLED)));
}

/// The template's placeholder shows while the box is empty and has no IME
/// composition: its `MultiBinding` reads `PART_TextPresenter.PreeditText`.
#[test]
fn the_placeholder_shows_while_empty() {
    let w = load(
        r#"<TextBox Name="T" PlaceholderText="Search" Width="200" HorizontalAlignment="Left" VerticalAlignment="Top"/>"#,
    );
    settle(w);
    let (tb, placeholder) = with_ui(|ui| {
        let tb = ui.find_name(w, "T").unwrap();
        let mut stack = vec![tb];
        let mut placeholder = None;
        while let Some(n) = stack.pop() {
            if ui.get(n, p::NAME).as_str() == Some("PART_Placeholder") {
                placeholder = Some(n);
                break;
            }
            stack.extend(ui.children(n).iter().copied());
        }
        let placeholder = placeholder.expect("no PART_Placeholder");
        (tb, placeholder)
    });
    let visible = || with_ui(|ui| ui.get_bool(placeholder, p::IS_VISIBLE));
    assert!(visible());
    with_ui(|ui| {
        input::set_focus(ui, Some(tb));
        input::set_preedit(ui, "ka", None);
    });
    settle(w);
    assert!(!visible(), "hidden while composing");
    with_ui(|ui| input::set_preedit(ui, "", None));
    settle(w);
    assert!(visible());
    with_ui(|ui| input::text_input(ui, w, "x"));
    settle(w);
    assert_eq!(with_ui(|ui| ui.get_string(tb, p::TEXT)), "x");
    assert!(!visible(), "hidden with text");
}
