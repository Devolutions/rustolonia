//! `SelectionMode`: Multiple (Ctrl toggles, Shift selects a range),
//! Toggle, AlwaysSelected, the shared `SelectedItems` list, `SelectAll`
//! and the added / removed items of `SelectionChanged`.

use rustolonia_core::controls::items;
use rustolonia_core::data::ListSource;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, modifiers, with_ui, EventArgs, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout, Value};
use std::cell::RefCell;
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn list(mode: &str) -> (NodeId, NodeId) {
    let text = format!(
        r#"<Window {NS} Width="400" Height="400"><ListBox Name="L" SelectionMode="{mode}">
  <ListBoxItem>a</ListBoxItem><ListBoxItem>b</ListBoxItem><ListBoxItem>c</ListBoxItem><ListBoxItem>d</ListBoxItem>
</ListBox></Window>"#
    );
    let w = with_ui(|ui| {
        rustolonia_core::theme::ensure_installed(ui);
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(ui, &ctx, &text).unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        ui.mark_subtree_style_dirty(window);
        window
    });
    settle(w);
    (w, with_ui(|ui| ui.find_name(w, "L").unwrap()))
}

fn settle(window: NodeId) {
    for _ in 0..4 {
        flush_effects();
        with_ui(|ui| {
            anim::tick(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, rustolonia_core::geom::Size::new(400.0, 400.0));
        });
    }
    flush_effects();
}

fn click(l: NodeId, i: usize, mods: u32) {
    with_ui(|ui| {
        let c = items::container_at(ui, l, i).unwrap();
        items::click_select(ui, l, c, mods);
    });
}

fn selected(l: NodeId) -> Vec<bool> {
    with_ui(|ui| {
        items::containers(ui, l)
            .into_iter()
            .map(|c| ui.get_bool(c, p::IS_SELECTED))
            .collect()
    })
}

#[test]
fn multiple_ctrl_and_shift() {
    let (_, l) = list("Multiple");
    click(l, 1, 0);
    click(l, 3, modifiers::CONTROL);
    assert_eq!(selected(l), [false, true, false, true]);
    assert_eq!(with_ui(|ui| ui.get_i64(l, p::SELECTED_INDEX)), 1);
    let count = with_ui(|ui| items::selected_items(ui, l).len());
    assert_eq!(count, 2);
    click(l, 1, modifiers::CONTROL);
    assert_eq!(selected(l), [false, false, false, true]);
    assert_eq!(with_ui(|ui| ui.get_i64(l, p::SELECTED_INDEX)), 3);
    // Ctrl+click moved the anchor to item 1.
    click(l, 0, modifiers::SHIFT);
    assert_eq!(selected(l), [true, true, false, false]);
    click(l, 3, modifiers::SHIFT);
    assert_eq!(selected(l), [false, true, true, true]);
    click(l, 2, 0);
    assert_eq!(
        selected(l),
        [false, false, true, false],
        "a plain click selects one"
    );
}

#[test]
fn single_mode_ctrl_click_deselects() {
    let (_, l) = list("Single");
    click(l, 2, 0);
    click(l, 0, modifiers::SHIFT | modifiers::CONTROL);
    assert_eq!(selected(l), [true, false, false, false], "one at a time");
    click(l, 0, modifiers::CONTROL);
    assert_eq!(with_ui(|ui| ui.get_i64(l, p::SELECTED_INDEX)), -1);
}

#[test]
fn toggle_and_always_selected() {
    let (_, l) = list("Multiple,Toggle");
    click(l, 0, 0);
    click(l, 2, 0);
    assert_eq!(selected(l), [true, false, true, false]);
    let (w, l) = list("AlwaysSelected");
    assert_eq!(
        with_ui(|ui| ui.get_i64(l, p::SELECTED_INDEX)),
        0,
        "first selected"
    );
    click(l, 0, modifiers::CONTROL);
    settle(w);
    assert_eq!(
        with_ui(|ui| ui.get_i64(l, p::SELECTED_INDEX)),
        0,
        "cannot deselect"
    );
}

#[test]
fn the_selected_items_list_drives_the_selection() {
    let (w, l) = list("Multiple");
    let events: Rc<RefCell<Vec<(usize, usize)>>> = Rc::default();
    let e = events.clone();
    with_ui(|ui| {
        ui.add_handler(
            l,
            "SelectionChanged",
            Rc::new(move |ev: &mut rustolonia_core::tree::RoutedEvent| {
                if let EventArgs::Selection { added, removed } = &ev.args {
                    e.borrow_mut().push((added.len(), removed.len()));
                }
            }),
        )
    });
    let (a, c) = with_ui(|ui| {
        let all = items::containers(ui, l);
        (Value::Node(all[0]), Value::Node(all[2]))
    });
    let list = with_ui(|ui| items::selected_items(ui, l));
    list.push(a);
    list.push(c);
    settle(w);
    assert_eq!(selected(l), [true, false, true, false]);
    assert_eq!(with_ui(|ui| ui.get_i64(l, p::SELECTED_INDEX)), 0);
    with_ui(|ui| items::select_all(ui, l));
    assert_eq!(selected(l), [true; 4]);
    assert_eq!(list.len(), 4);
    with_ui(|ui| items::unselect_all(ui, l));
    assert_eq!(selected(l), [false; 4]);
    with_ui(|ui| ui.set(l, p::SELECTED_INDEX, Value::Int(1)));
    assert_eq!(list.len(), 1, "a direct SelectedIndex selects one");
    flush_effects();
    assert_eq!(events.borrow().as_slice(), [(2, 0), (2, 0), (0, 4), (1, 0)]);
}
