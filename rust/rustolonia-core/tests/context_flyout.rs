//! `ContextFlyout`: a context request opens it at the pointer, whatever its
//! `Placement`, and `ContextMenu` wins when both are set.

use rustolonia_core::controls::menu;
use rustolonia_core::geom::{Point, Size};
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout};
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

#[test]
fn context_flyout_opens_at_the_pointer() {
    let w = load(
        r#"<Border Name="B" Background="White">
  <Border.ContextFlyout>
    <Flyout Placement="Top"><Border Name="F" Width="50" Height="20"/></Flyout>
  </Border.ContextFlyout>
</Border>"#,
    );
    settle(w);
    let (b, flyout) = with_ui(|ui| {
        let b = ui.find_name(w, "B").unwrap();
        (b, ui.get(b, p::CONTEXT_FLYOUT).as_node().unwrap())
    });
    assert!(with_ui(|ui| menu::open_context_menu(
        ui,
        b,
        Point::new(300.0, 200.0)
    )));
    settle(w);
    with_ui(|ui| {
        assert!(ui.get_bool(flyout, p::IS_OPEN));
        let popup = ui.node(flyout).state.popup.expect("popup root");
        let r = layout::absolute_bounds(ui, popup);
        assert!(
            (r.x - 300.0).abs() <= 1.0 && (r.y - 200.0).abs() <= 1.0,
            "below and right of the pointer, not on top of the target: {r:?}"
        );
    });
}

#[test]
fn context_menu_wins_over_context_flyout() {
    let w = load(
        r#"<Border Name="B" Background="White">
  <Border.ContextMenu><ContextMenu><MenuItem Header="A"/></ContextMenu></Border.ContextMenu>
  <Border.ContextFlyout><Flyout><Border Width="50" Height="20"/></Flyout></Border.ContextFlyout>
</Border>"#,
    );
    settle(w);
    with_ui(|ui| {
        let b = ui.find_name(w, "B").unwrap();
        let flyout = ui.get(b, p::CONTEXT_FLYOUT).as_node().unwrap();
        let cm = ui.get(b, p::CONTEXT_MENU).as_node().unwrap();
        assert!(menu::open_context_menu(ui, b, Point::new(10.0, 10.0)));
        assert!(ui.get_bool(cm, p::IS_OPEN));
        assert!(!ui.get_bool(flyout, p::IS_OPEN));
    });
}
