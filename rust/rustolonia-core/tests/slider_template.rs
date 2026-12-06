//! The Fluent Slider template: Track layout, the hidden error row, and
//! pressing and dragging the track.

use rustolonia_core::geom::{Point, Rect, Size};
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, input, layout};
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

fn part(w: NodeId, owner: &str, name: &str) -> NodeId {
    with_ui(|ui| {
        let o = ui.find_name(w, owner).unwrap();
        ui.find_descendant(o, |ui, n| ui.get_string(n, p::NAME) == name)
            .unwrap_or_else(|| panic!("no {name}"))
    })
}

fn abs(n: NodeId) -> Rect {
    with_ui(|ui| layout::absolute_bounds(ui, n))
}

fn value(w: NodeId) -> f64 {
    with_ui(|ui| {
        let s = ui.find_name(w, "S").unwrap();
        ui.get_f64(s, p::VALUE)
    })
}

const SLIDER: &str = r#"<Slider Name="S" Width="220" Value="25" HorizontalAlignment="Left" VerticalAlignment="Top"/>"#;

#[test]
fn track_splits_by_value() {
    let w = load(SLIDER);
    settle(w);
    let (dec, thumb, inc) = (
        abs(part(w, "S", "PART_DecreaseButton")),
        abs(part(w, "S", "thumb")),
        abs(part(w, "S", "PART_IncreaseButton")),
    );
    assert_eq!(thumb.width, 20.0);
    // A quarter of the 200 px left beside the thumb.
    assert_eq!(dec.width, 50.0);
    assert_eq!(thumb.x, dec.right());
    assert_eq!(inc.x, thumb.right());
    assert_eq!(inc.right(), 220.0);
    // The track buttons draw Fluent's 2 px track.
    let track = abs(part(w, "S", "TrackBackground"));
    assert_eq!(track.height, 2.0);
    // No errors: the error row takes no room.
    let errors = part(w, "S", "InlineDataValidationContentControl");
    assert!(!with_ui(|ui| ui.get_bool(errors, p::IS_VISIBLE)));
    let s = with_ui(|ui| ui.find_name(w, "S").unwrap());
    assert_eq!(with_ui(|ui| ui.node(s).bounds.height), 50.0);
}

#[test]
fn pressing_the_track_moves_the_thumb_there() {
    let w = load(SLIDER);
    settle(w);
    // The thumb's centre goes under the pointer: 160 px along is
    // (160 - 10) / 200 of the range.
    let y = {
        let t = abs(part(w, "S", "thumb"));
        t.y + t.height / 2.0
    };
    with_ui(|ui| input::pointer_pressed(ui, w, Point::new(160.0, y), 0, 0, 1));
    assert_eq!(value(w), 75.0);
    with_ui(|ui| input::pointer_released(ui, w, Point::new(160.0, y), 0, 0));
    settle(w);
    assert_eq!(abs(part(w, "S", "thumb")).x, 150.0);
}

#[test]
fn dragging_the_thumb_moves_by_the_pointer_travel() {
    let w = load(SLIDER);
    settle(w);
    let t = abs(part(w, "S", "thumb"));
    let c = Point::new(t.x + t.width / 2.0, t.y + t.height / 2.0);
    // Grab the thumb off centre: the value must not jump.
    let grab = Point::new(c.x + 6.0, c.y);
    with_ui(|ui| input::pointer_pressed(ui, w, grab, 0, 0, 1));
    assert_eq!(value(w), 25.0);
    with_ui(|ui| input::pointer_moved(ui, w, Point::new(grab.x + 40.0, c.y), 0));
    assert_eq!(value(w), 45.0);
    with_ui(|ui| input::pointer_released(ui, w, Point::new(grab.x + 40.0, c.y), 0, 0));
}
