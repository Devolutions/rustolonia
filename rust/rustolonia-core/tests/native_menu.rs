//! The window's native menu (`NativeMenu.Menu`) renders through
//! `NativeMenuBar`, and clicking a top-level item opens its submenu as an
//! overlay popup.

use rustolonia_core::controls::menu::native_menu_prop;
use rustolonia_core::data::VecList;
use rustolonia_core::geom::{Point, Rect, Size};
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{controls, input, layout, Value};
use std::rc::Rc;

fn settle(window: NodeId) {
    for _ in 0..6 {
        flush_effects();
        with_ui(|ui| {
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(800.0, 600.0));
        });
    }
    flush_effects();
}

fn bounds(node: NodeId) -> Rect {
    with_ui(|ui| layout::absolute_bounds(ui, node))
}

#[test]
fn native_menu_submenu_opens_as_popup() {
    rustolonia_theme_fluent::register();
    let (window, file, open) = with_ui(|ui| {
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(
            ui,
            &ctx,
            r#"<Window xmlns="https://github.com/avaloniaui"><DockPanel><NativeMenuBar DockPanel.Dock="Top"/><Border/></DockPanel></Window>"#,
        )
        .unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        let item = |ui: &mut rustolonia_core::Ui, header: &str| {
            let n = ui.create("MenuItem");
            ui.set(n, p::HEADER, Value::from(header));
            n
        };
        let file = item(ui, "_File");
        let open = item(ui, "_Open");
        let exit = item(ui, "E_xit");
        ui.set(
            file,
            p::ITEMS,
            Value::List(VecList::from_vec(vec![
                Value::Node(open),
                Value::Node(exit),
            ])),
        );
        ui.set(
            window,
            native_menu_prop(),
            Value::List(VecList::from_vec(vec![Value::Node(file)])),
        );
        ui.mark_subtree_style_dirty(window);
        (window, file, open)
    });
    settle(window);
    let b = bounds(file);
    assert!(
        b.width > 0.0 && b.height > 0.0,
        "top-level item laid out: {b:?}"
    );
    assert!(with_ui(|ui| !ui.get_bool(file, p::IS_SUB_MENU_OPEN)));

    let pos = Point::new(b.x + b.width / 2.0, b.y + b.height / 2.0);
    with_ui(|ui| input::pointer_pressed(ui, window, pos, 0, 0, 1));
    flush_effects();
    with_ui(|ui| input::pointer_released(ui, window, pos, 0, 0));
    settle(window);

    assert!(with_ui(|ui| ui.get_bool(file, p::IS_SUB_MENU_OPEN)));
    let o = bounds(open);
    assert!(
        o.width > 0.0 && o.height > 0.0,
        "submenu item laid out: {o:?}"
    );
    assert!(
        o.y >= b.y + b.height - 1.0,
        "submenu opens below its item: {o:?} vs {b:?}"
    );
}
