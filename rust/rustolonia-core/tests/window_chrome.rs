//! `ExtendClientAreaToDecorationsHint`: the core draws Avalonia's title bar
//! (drag area, title and caption buttons) and reports
//! `WindowDecorationMargin` and `IsExtendedIntoWindowDecorations`.

use rustolonia_core::controls;
use rustolonia_core::geom::{Point, Size, Thickness};
use rustolonia_core::input;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, layout, Value};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn load(attrs: &str, body: &str) -> NodeId {
    let text = format!("<Window {NS} Width=\"800\" Height=\"600\" {attrs}>{body}</Window>");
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

fn click(w: NodeId, at: Point) {
    with_ui(|ui| input::pointer_pressed(ui, w, at, 0, 0, 1));
    flush_effects();
    with_ui(|ui| input::pointer_released(ui, w, at, 0, 0));
    settle(w);
}

#[test]
fn extended_windows_draw_their_title_bar() {
    let w = load(
        r#"Title="Hello" ExtendClientAreaToDecorationsHint="True""#,
        r#"<StackPanel Name="C"/>"#,
    );
    settle(w);
    with_ui(|ui| {
        assert!(ui.get_bool(w, p::IS_EXTENDED_INTO_WINDOW_DECORATIONS));
        assert_eq!(
            ui.get_thickness(w, p::WINDOW_DECORATION_MARGIN),
            Thickness::new(0.0, 30.0, 0.0, 0.0)
        );
        let children = ui.children(w).to_vec();
        assert!(controls::chrome::is_chrome(children[0]), "underlay first");
        assert_eq!(Some(children[1]), ui.find_name(w, "C"));
        // The title bar background under transparent content.
        let bar = input::hit_test(ui, w, Point::new(300.0, 10.0)).unwrap();
        assert_eq!(ui.get_string(bar, p::NAME), "PART_TitleBar");
        assert_eq!(ui.node(bar).bounds.height, 30.0);
    });
    // Caption buttons, right to left: close, maximize, minimize.
    click(w, Point::new(800.0 - 45.0 - 2.0 - 20.0, 15.0));
    with_ui(|ui| assert_eq!(ui.get_i64(w, p::WINDOW_STATE), 2));
    click(w, Point::new(800.0 - 45.0 - 2.0 - 20.0, 15.0));
    with_ui(|ui| assert_eq!(ui.get_i64(w, p::WINDOW_STATE), 0));
    click(w, Point::new(800.0 - 2.0 * 47.0 - 20.0, 15.0));
    with_ui(|ui| assert_eq!(ui.get_i64(w, p::WINDOW_STATE), 1));
    // The hint sizes the title bar; clearing the hint removes it.
    with_ui(|ui| {
        ui.set(w, p::WINDOW_STATE, Value::Int(0));
        ui.set(
            w,
            p::EXTEND_CLIENT_AREA_TITLE_BAR_HEIGHT_HINT,
            Value::Double(44.0),
        );
    });
    settle(w);
    with_ui(|ui| {
        assert_eq!(
            ui.get_thickness(w, p::WINDOW_DECORATION_MARGIN),
            Thickness::new(0.0, 44.0, 0.0, 0.0)
        );
        ui.set(
            w,
            p::EXTEND_CLIENT_AREA_TO_DECORATIONS_HINT,
            Value::Bool(false),
        );
    });
    settle(w);
    with_ui(|ui| {
        assert!(!ui.get_bool(w, p::IS_EXTENDED_INTO_WINDOW_DECORATIONS));
        assert_eq!(
            ui.get_thickness(w, p::WINDOW_DECORATION_MARGIN),
            Thickness::new(0.0, 0.0, 0.0, 0.0)
        );
        assert!(!ui
            .children(w)
            .iter()
            .any(|c| controls::chrome::is_chrome(*c)));
    });
}
