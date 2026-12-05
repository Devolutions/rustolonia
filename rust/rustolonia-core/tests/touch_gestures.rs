//! Touch: panning a scroll viewer (with inertia unless
//! `IsScrollInertiaEnabled` is off), swiping a carousel with
//! `IsSwipeEnabled`, and `Carousel.ViewportFraction` layout.

use rustolonia_core::geom::{Point, Size};
use rustolonia_core::props::p;
use rustolonia_core::touch::{self, Phase};
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn load(body: &str) -> NodeId {
    let text = format!("<Window {NS} Width=\"400\" Height=\"300\">{body}</Window>");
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
            layout::update_layout(ui, window, Size::new(400.0, 300.0));
        });
    }
    flush_effects();
}

fn find(w: NodeId, name: &str) -> NodeId {
    with_ui(|ui| ui.find_name(w, name).unwrap())
}

fn drag(w: NodeId, from: Point, to: Point, steps: usize, seconds: f64) {
    with_ui(|ui| touch::touch(ui, w, 1, Phase::Started, from, 0.0));
    for i in 1..=steps {
        let f = i as f64 / steps as f64;
        let at = Point::new(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        with_ui(|ui| touch::touch(ui, w, 1, Phase::Moved, at, seconds * f));
    }
    with_ui(|ui| touch::touch(ui, w, 1, Phase::Ended, to, seconds));
}

const SCROLLER: &str = r#"<ScrollViewer Name="S" Height="300">
  <StackPanel><Border Height="2000" Background="White"/></StackPanel>
</ScrollViewer>"#;

#[test]
fn a_pan_scrolls_with_the_finger_then_coasts() {
    let w = load(SCROLLER);
    settle(w);
    let s = find(w, "S");
    drag(
        w,
        Point::new(100.0, 250.0),
        Point::new(100.0, 150.0),
        10,
        0.1,
    );
    let after_pan = with_ui(|ui| ui.node(s).state.offset.y);
    assert!(
        (after_pan - 100.0).abs() < 1.0,
        "the content follows the finger: {after_pan}"
    );
    let token = touch::inertia_token().expect("a fast fling coasts");
    with_ui(|ui| assert!(touch::inertia_step(ui, token, 0.2)));
    let coasted = with_ui(|ui| ui.node(s).state.offset.y);
    assert!(
        coasted > after_pan + 10.0,
        "inertia keeps scrolling: {coasted}"
    );
}

#[test]
fn without_inertia_the_pan_stops_with_the_finger() {
    let w = load(SCROLLER);
    settle(w);
    let s = find(w, "S");
    with_ui(|ui| {
        ui.set(
            s,
            p::IS_SCROLL_INERTIA_ENABLED,
            rustolonia_core::Value::Bool(false),
        )
    });
    drag(
        w,
        Point::new(100.0, 250.0),
        Point::new(100.0, 150.0),
        10,
        0.1,
    );
    assert!(touch::inertia_token().is_none());
}

const CAROUSEL: &str = r#"<Carousel Name="C" Width="400" Height="200" IsSwipeEnabled="True" SelectedIndex="0">
  <Border Background="Red"/><Border Background="Green"/><Border Background="Blue"/>
</Carousel>"#;

#[test]
fn a_swipe_past_a_quarter_turns_the_page() {
    let w = load(CAROUSEL);
    settle(w);
    let c = find(w, "C");
    drag(
        w,
        Point::new(300.0, 100.0),
        Point::new(250.0, 100.0),
        5,
        1.0,
    );
    assert_eq!(
        with_ui(|ui| ui.get_i64(c, p::SELECTED_INDEX)),
        0,
        "too short"
    );
    drag(
        w,
        Point::new(300.0, 100.0),
        Point::new(150.0, 100.0),
        5,
        1.0,
    );
    assert_eq!(with_ui(|ui| ui.get_i64(c, p::SELECTED_INDEX)), 1);
    with_ui(|ui| ui.set(c, p::IS_SWIPE_ENABLED, rustolonia_core::Value::Bool(false)));
    drag(
        w,
        Point::new(300.0, 100.0),
        Point::new(150.0, 100.0),
        5,
        1.0,
    );
    assert_eq!(
        with_ui(|ui| ui.get_i64(c, p::SELECTED_INDEX)),
        1,
        "swipe off"
    );
}

#[test]
fn viewport_fraction_shows_the_neighbours() {
    let w = load(
        r#"<Carousel Name="C" Width="400" Height="200" ViewportFraction="0.5" SelectedIndex="1">
  <Border Name="A" Background="Red"/><Border Name="B" Background="Green"/><Border Name="D" Background="Blue"/>
</Carousel>"#,
    );
    settle(w);
    let x = |n: &str| {
        with_ui(|ui| {
            let id = ui.find_name(w, n).unwrap();
            (
                layout::absolute_bounds(ui, id),
                ui.get_bool(id, p::IS_VISIBLE),
            )
        })
    };
    let (a, av) = x("A");
    let (b, _) = x("B");
    let (d, dv) = x("D");
    assert!(av && dv, "neighbours are shown");
    assert_eq!(b.width, 200.0);
    assert_eq!(b.x - a.x, 200.0);
    assert_eq!(d.x - b.x, 200.0);
    let c = with_ui(|ui| layout::absolute_bounds(ui, ui.find_name(w, "C").unwrap()));
    assert_eq!(b.x - c.x, 100.0, "the selected page is centred");
}
