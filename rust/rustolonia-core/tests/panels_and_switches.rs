//! RelativePanel placement and the ToggleSwitch header and state content.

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

#[test]
fn relative_panel_places_by_panel_and_siblings() {
    let w = load(
        r#"<RelativePanel Width="400" Height="300" HorizontalAlignment="Left" VerticalAlignment="Top">
  <Border Name="A" Width="100" Height="50" RelativePanel.AlignRightWithPanel="True"/>
  <Border Name="B" Width="60" Height="40" RelativePanel.LeftOf="A" RelativePanel.Below="A"/>
  <Border Name="C" Width="20" Height="20" RelativePanel.AlignHorizontalCenterWithPanel="True"
          RelativePanel.AlignBottomWithPanel="True"/>
</RelativePanel>"#,
    );
    settle(w);
    let a = bounds(w, "A");
    assert_eq!((a.x, a.y), (300.0, 0.0));
    let b = bounds(w, "B");
    assert_eq!((b.x, b.y), (240.0, 50.0));
    let c = bounds(w, "C");
    assert_eq!((c.x, c.y), (190.0, 280.0));
}

#[test]
fn toggle_switch_shows_its_state_content() {
    let w = load(
        r#"<ToggleSwitch Name="T" Content="Wi-Fi" OnContent="Yes" OffContent="No"
            HorizontalAlignment="Left" VerticalAlignment="Top"/>"#,
    );
    settle(w);
    let t = with_ui(|ui| ui.find_name(w, "T").unwrap());
    // The Fluent template's parts, by name.
    let part = |name: &str| {
        with_ui(|ui| {
            ui.find_descendant(t, |ui, n| ui.get_string(n, p::NAME) == name)
                .unwrap_or_else(|| panic!("no {name}"))
        })
    };
    let (on, off, header, knobs) = (
        part("PART_OnContentPresenter"),
        part("PART_OffContentPresenter"),
        part("PART_ContentPresenter"),
        part("PART_MovingKnobs"),
    );
    let shown = |presenter: NodeId| {
        with_ui(|ui| {
            let c = ui.node(presenter).state.content_child.unwrap();
            (ui.get_string(c, p::TEXT), ui.get_f64(presenter, p::OPACITY))
        })
    };
    assert_eq!(shown(off), ("No".to_string(), 1.0));
    assert_eq!(shown(on), ("Yes".to_string(), 0.0));
    assert_eq!(with_ui(|ui| ui.get_f64(knobs, p::CANVAS_LEFT)), 0.0);
    with_ui(|ui| ui.set(t, p::IS_CHECKED, Value::Bool(true)));
    settle(w);
    assert_eq!(shown(on), ("Yes".to_string(), 1.0));
    assert_eq!(shown(off).1, 0.0);
    // The knob slides to the far end of its track.
    let left = with_ui(|ui| ui.get_f64(knobs, p::CANVAS_LEFT));
    assert!(left > 0.0, "the knob moved: {left}");
    let (hb, sb) = with_ui(|ui| {
        (
            layout::absolute_bounds(ui, header),
            layout::absolute_bounds(ui, on),
        )
    });
    assert!(sb.y >= hb.bottom(), "the header sits above the switch");
    assert!(sb.x > 40.0, "state content beside the knob: {}", sb.x);
}
