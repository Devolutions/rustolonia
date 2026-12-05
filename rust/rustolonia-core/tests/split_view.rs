//! `SplitView`: the pane beside or over the content by `DisplayMode` and
//! `PanePlacement`, its lengths, background and light dismiss.

use rustolonia_core::geom::{Rect, Size};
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

fn bounds(w: NodeId, name: &str) -> Rect {
    with_ui(|ui| {
        let n = ui.find_name(w, name).unwrap();
        layout::absolute_bounds(ui, n)
    })
}

const BODY: &str = r#"
<SplitView Name="S" OpenPaneLength="200" CompactPaneLength="40" DisplayMode="Inline">
  <SplitView.Pane><Border Name="P"/></SplitView.Pane>
  <Border Name="C"/>
</SplitView>"#;

#[test]
fn inline_pane_pushes_the_content() {
    let w = load(BODY);
    settle(w);
    assert_eq!(
        bounds(w, "P").width,
        0.0,
        "a closed inline pane takes no room"
    );
    assert_eq!(bounds(w, "C").x, 0.0);
    let s = with_ui(|ui| ui.find_name(w, "S").unwrap());
    with_ui(|ui| ui.set(s, p::IS_PANE_OPEN, Value::Bool(true)));
    settle(w);
    assert_eq!(bounds(w, "P").width, 200.0);
    assert_eq!(bounds(w, "C").x, 200.0);
    assert_eq!(bounds(w, "C").width, 600.0);
}

#[test]
fn compact_overlay_and_right_placement() {
    let w = load(BODY);
    let s = with_ui(|ui| ui.find_name(w, "S").unwrap());
    with_ui(|ui| {
        ui.set(s, p::DISPLAY_MODE, Value::Int(3));
        ui.set(s, p::PANE_PLACEMENT, Value::Int(1));
    });
    settle(w);
    assert_eq!(bounds(w, "P").width, 40.0, "compact when closed");
    assert_eq!(bounds(w, "P").x, 760.0, "on the right");
    assert_eq!(bounds(w, "C").width, 760.0);
    with_ui(|ui| ui.set(s, p::IS_PANE_OPEN, Value::Bool(true)));
    settle(w);
    assert_eq!(bounds(w, "P").width, 200.0);
    assert_eq!(
        bounds(w, "C").width,
        760.0,
        "an overlay pane covers the content"
    );
    // A press outside the pane closes it.
    let c = with_ui(|ui| ui.find_name(w, "C").unwrap());
    with_ui(|ui| controls::split_view_light_dismiss(ui, c));
    assert!(!with_ui(|ui| ui.get_bool(s, p::IS_PANE_OPEN)));
}
