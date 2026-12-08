//! Property transitions and style keyframe animations, on a pinned clock.

use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout, Value};
use std::rc::Rc;

fn load(text: &str) -> NodeId {
    with_ui(|ui| {
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(ui, &ctx, text).unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        ui.mark_subtree_style_dirty(window);
        window
    })
}

fn settle(window: NodeId) {
    for _ in 0..4 {
        flush_effects();
        with_ui(|ui| {
            anim::tick(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(400.0, 300.0));
        });
    }
    flush_effects();
}

fn at(window: NodeId, t: f64) {
    anim::set_clock(Some(t));
    settle(window);
}

#[test]
fn opacity_transition_runs_and_finishes() {
    rustolonia_theme_fluent::register();
    anim::set_clock(Some(0.0));
    let window = load(
        r#"<Window xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
             <Border Name="B" Width="100" Height="50" Background="Red">
               <Border.Transitions>
                 <Transitions>
                   <DoubleTransition Property="Opacity" Duration="0:0:1"/>
                 </Transitions>
               </Border.Transitions>
             </Border>
           </Window>"#,
    );
    settle(window);
    let b = with_ui(|ui| ui.find_name(window, "B").unwrap());
    with_ui(|ui| ui.set(b, p::OPACITY, Value::Double(0.0)));
    at(window, 0.5);
    let mid = with_ui(|ui| ui.get_f64(b, p::OPACITY));
    assert!((mid - 0.5).abs() < 0.05, "half way: {mid}");
    at(window, 1.5);
    let end = with_ui(|ui| ui.get_f64(b, p::OPACITY));
    assert_eq!(end, 0.0);
    assert!(!anim::is_active());
}

#[test]
fn style_keyframes_loop_and_stop_with_the_style() {
    rustolonia_theme_fluent::register();
    anim::set_clock(Some(10.0));
    let window = load(
        r#"<Window xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
             <Window.Styles>
               <Style Selector="Border.spin">
                 <Style.Animations>
                   <Animation Duration="0:0:2" IterationCount="Infinite">
                     <KeyFrame Cue="0%"><Setter Property="Width" Value="10"/></KeyFrame>
                     <KeyFrame Cue="100%"><Setter Property="Width" Value="30"/></KeyFrame>
                   </Animation>
                 </Style.Animations>
               </Style>
             </Window.Styles>
             <Border Name="B" Classes="spin" Height="10" HorizontalAlignment="Left"/>
           </Window>"#,
    );
    settle(window);
    let b = with_ui(|ui| ui.find_name(window, "B").unwrap());
    at(window, 11.0);
    let w = with_ui(|ui| ui.get_f64(b, p::WIDTH));
    assert!((w - 20.0).abs() < 0.5, "mid-iteration width {w}");
    at(window, 12.5);
    let w = with_ui(|ui| ui.get_f64(b, p::WIDTH));
    assert!((w - 15.0).abs() < 0.5, "second iteration width {w}");
    with_ui(|ui| ui.remove_class(b, "spin"));
    settle(window);
    let w = with_ui(|ui| ui.get_f64(b, p::WIDTH));
    assert!(w.is_nan(), "animation cleared with its style: {w}");
}
