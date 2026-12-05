//! Hit testing through `RenderTransform` and `LayoutTransformControl`, and
//! popup behaviours: `OverlayInputPassThroughElement`, `InheritsTransform`,
//! `ShouldUseOverlayLayer` and flyout `ShowMode`.

use rustolonia_core::controls;
use rustolonia_core::geom::{Point, Size};
use rustolonia_core::input;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, layout, Value};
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

fn named(w: NodeId, n: &str) -> NodeId {
    with_ui(|ui| ui.find_name(w, n).unwrap())
}

#[test]
fn hit_testing_follows_render_and_layout_transforms() {
    let w = load(
        r#"<Canvas>
  <Border Name="R" Canvas.Left="100" Canvas.Top="100" Width="50" Height="50" Background="Red"
          RenderTransformOrigin="0,0">
    <Border.RenderTransform><ScaleTransform ScaleX="2" ScaleY="2"/></Border.RenderTransform>
  </Border>
  <LayoutTransformControl Canvas.Left="400" Canvas.Top="100">
    <LayoutTransformControl.LayoutTransform><RotateTransform Angle="90"/></LayoutTransformControl.LayoutTransform>
    <Border Name="L" Width="100" Height="20" Background="Blue"/>
  </LayoutTransformControl>
</Canvas>"#,
    );
    settle(w);
    let r = named(w, "R");
    let l = named(w, "L");
    with_ui(|ui| {
        // Scaled 2x from its top-left corner: (180, 180) is inside.
        assert_eq!(input::hit_test(ui, w, Point::new(180.0, 180.0)), Some(r));
        let local = input::to_local(ui, r, Point::new(180.0, 180.0));
        assert!((local.x - 40.0).abs() < 1e-6 && (local.y - 40.0).abs() < 1e-6);
        // Turned a quarter: 20 wide and 100 tall at (400, 100).
        assert_eq!(input::hit_test(ui, w, Point::new(410.0, 180.0)), Some(l));
        assert_ne!(input::hit_test(ui, w, Point::new(480.0, 110.0)), Some(l));
    });
}

#[test]
fn pass_through_element_gets_the_dismissing_press() {
    let w = load(
        r#"<StackPanel>
  <Button Name="B" Content="target"/>
  <Popup Name="P" IsLightDismissEnabled="True" PlacementTarget="{Binding #B}">
    <Border Width="40" Height="40" Background="White"/>
  </Popup>
</StackPanel>"#,
    );
    settle(w);
    let (b, popup) = (named(w, "B"), named(w, "P"));
    with_ui(|ui| ui.set(popup, p::IS_OPEN, Value::Bool(true)));
    settle(w);
    assert!(
        with_ui(|ui| controls::close_popups(ui, w, Some(b))),
        "consumed"
    );
    with_ui(|ui| {
        ui.set(popup, p::OVERLAY_INPUT_PASS_THROUGH_ELEMENT, Value::Node(b));
        ui.set(popup, p::IS_OPEN, Value::Bool(true));
    });
    settle(w);
    assert!(
        !with_ui(|ui| controls::close_popups(ui, w, Some(b))),
        "passed through"
    );
    assert!(
        !with_ui(|ui| ui.get_bool(popup, p::IS_OPEN)),
        "still closed"
    );
}

#[test]
fn inherits_transform_scales_the_popup() {
    let w = load(
        r#"<Canvas>
  <Border Name="T" Canvas.Left="10" Canvas.Top="10" Width="40" Height="20" RenderTransformOrigin="0,0">
    <Border.RenderTransform><ScaleTransform ScaleX="2" ScaleY="2"/></Border.RenderTransform>
  </Border>
  <Popup Name="P" InheritsTransform="True" PlacementTarget="{Binding #T}" Placement="Bottom">
    <Border Width="40" Height="40" Background="White"/>
  </Popup>
</Canvas>"#,
    );
    settle(w);
    let popup = named(w, "P");
    with_ui(|ui| ui.set(popup, p::IS_OPEN, Value::Bool(true)));
    settle(w);
    with_ui(|ui| {
        let root = ui.node(popup).state.popup.unwrap();
        match ui.get(root, p::RENDER_TRANSFORM) {
            Value::Transform(t) => assert_eq!(t.matrix().m11, 2.0),
            other => panic!("no scale: {other:?}"),
        }
    });
}

#[test]
fn standard_flyouts_take_focus() {
    let w = load(
        r#"<StackPanel>
  <Button Name="B" Content="open">
    <Button.Flyout>
      <Flyout><TextBox Name="T" Width="100"/></Flyout>
    </Button.Flyout>
  </Button>
</StackPanel>"#,
    );
    settle(w);
    let b = named(w, "B");
    with_ui(|ui| controls::composite::toggle_flyout(ui, b));
    settle(w);
    with_ui(|ui| {
        let focused = ui.focus.expect("focus moved into the flyout");
        assert_eq!(ui.kind(focused), rustolonia_core::types::Kind::TextBox);
    });
}
