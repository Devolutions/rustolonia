//! `CommandBar`: dynamic overflow by item width and
//! `DynamicOverflowOrder`, the label position and compact state it gives
//! its commands, and `IsSticky`.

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
    for _ in 0..8 {
        flush_effects();
        with_ui(|ui| {
            anim::tick(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(800.0, 600.0));
        });
    }
    flush_effects();
}

const BAR: &str = r#"<StackPanel>
<CommandBar Name="B" IsDynamicOverflowEnabled="True" Width="300" HorizontalAlignment="Left">
  <CommandBar.PrimaryCommands>
    <CommandBarButton Name="A" Label="A"/>
    <CommandBarButton Name="C" Label="C"/>
    <CommandBarSeparator Name="S"/>
    <CommandBarButton Name="D" Label="D"/>
    <CommandBarButton Name="E" Label="E" DynamicOverflowOrder="-1"/>
    <CommandBarToggleButton Name="F" Label="F"/>
  </CommandBar.PrimaryCommands>
</CommandBar></StackPanel>"#;

fn in_overflow(w: NodeId, name: &str) -> bool {
    with_ui(|ui| {
        let n = ui.find_name(w, name).unwrap();
        ui.get_bool(n, p::IS_IN_OVERFLOW)
    })
}

#[test]
fn overflow_keeps_the_lowest_order_first() {
    let w = load(BAR);
    settle(w);
    // 300 - 8 padding - 48 overflow button = 244: three 70px items.
    let flags: Vec<bool> = ["A", "C", "D", "E", "F"]
        .iter()
        .map(|n| in_overflow(w, n))
        .collect();
    assert_eq!(flags, [false, false, true, false, true]);
    with_ui(|ui| {
        let f = ui.find_name(w, "F").unwrap();
        assert_eq!(ui.get_i64(f, p::LABEL_POSITION), 1, "Right in the overflow");
        let a = ui.find_name(w, "A").unwrap();
        assert_eq!(ui.get_i64(a, p::LABEL_POSITION), 0);
    });
}

#[test]
fn collapsed_labels_are_compact_and_narrow() {
    let w = load(BAR);
    let b = with_ui(|ui| ui.find_name(w, "B").unwrap());
    with_ui(|ui| ui.set(b, p::DEFAULT_LABEL_POSITION, Value::Int(2)));
    settle(w);
    // 244 / 42 = 5: everything fits.
    for n in ["A", "C", "D", "E", "F"] {
        assert!(!in_overflow(w, n), "{n}");
    }
    with_ui(|ui| {
        let a = ui.find_name(w, "A").unwrap();
        assert!(ui.get_bool(a, p::IS_COMPACT));
    });
}

#[test]
fn sticky_overflow_ignores_outside_presses() {
    let w = load(BAR);
    settle(w);
    let b = with_ui(|ui| ui.find_name(w, "B").unwrap());
    let popup_dismisses = || {
        with_ui(|ui| {
            let popup = ui
                .find_descendant(b, |ui, n| ui.kind(n) == rustolonia_core::types::Kind::Popup)
                .unwrap();
            ui.get_bool(popup, p::IS_LIGHT_DISMISS_ENABLED)
        })
    };
    assert!(popup_dismisses());
    with_ui(|ui| ui.set(b, p::IS_STICKY, Value::Bool(true)));
    assert!(!popup_dismisses());
}
