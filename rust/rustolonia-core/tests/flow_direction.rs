//! `FlowDirection`: right-to-left controls are drawn and hit tested
//! mirrored (Avalonia's `HasMirrorTransform`), text blocks bypass the
//! mirror, and `TextAlignment` Start/End follow the direction.

use rustolonia_core::controls;
use rustolonia_core::geom::{Point, Size};
use rustolonia_core::input;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, layout};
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
fn right_to_left_panels_are_mirrored() {
    let w = load(
        r#"<StackPanel>
  <Border Name="P" Width="200" Height="40" HorizontalAlignment="Left" FlowDirection="RightToLeft">
    <Border Name="C" Width="50" HorizontalAlignment="Left" Background="Red">
      <Border Name="N" Width="10" HorizontalAlignment="Left" Background="Blue" FlowDirection="LeftToRight"/>
    </Border>
  </Border>
  <TextBlock Name="T" Width="300" Text="abc" FlowDirection="RightToLeft"/>
  <TextBlock Name="E" Width="300" Text="abc" TextAlignment="End" FlowDirection="RightToLeft"/>
  <TextBlock Name="D" Width="300" Text="שלום" TextAlignment="DetectFromContent"/>
</StackPanel>"#,
    );
    settle(w);
    let (p, c, n) = (named(w, "P"), named(w, "C"), named(w, "N"));
    let (t, e, d) = (named(w, "T"), named(w, "E"), named(w, "D"));
    with_ui(|ui| {
        assert!(layout::has_mirror_transform(ui, p));
        assert!(!layout::has_mirror_transform(ui, c));
        assert!(layout::has_mirror_transform(ui, n));
        // Left aligned in a mirrored panel: drawn at its right end.
        assert_eq!(input::hit_test(ui, w, Point::new(185.0, 20.0)), Some(c));
        assert_ne!(input::hit_test(ui, w, Point::new(20.0, 20.0)), Some(c));
        // Mirrored back: left to right again, at the start (right end) of
        // its right-to-left parent.
        assert_eq!(input::hit_test(ui, w, Point::new(195.0, 20.0)), Some(n));
        assert_eq!(input::hit_test(ui, w, Point::new(152.0, 20.0)), Some(c));
        let local = input::to_local(ui, n, Point::new(198.0, 20.0));
        assert!((local.x - 8.0).abs() < 1e-6, "{local:?}");
        let local = input::to_local(ui, c, Point::new(190.0, 20.0));
        assert!((local.x - 10.0).abs() < 1e-6, "{local:?}");
        // Text blocks bypass the mirror and align by direction.
        assert!(!layout::has_mirror_transform(ui, t));
        assert_eq!(layout::text_alignment(ui, t, "abc"), 2);
        assert_eq!(layout::text_alignment(ui, e, "abc"), 0);
        assert_eq!(layout::text_alignment(ui, d, "שלום"), 2);
    });
}
