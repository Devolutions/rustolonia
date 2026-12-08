//! Avalonia's popup positioner: anchor and gravity, offsets, and the
//! flip, slide and resize constraint adjustments.

use rustolonia_core::geom::{Point, Rect, Size};
use rustolonia_core::layout::{anchor::*, position_popup};

const AREA: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 400.0,
    height: 300.0,
};

fn target() -> Rect {
    Rect::new(100.0, 100.0, 50.0, 20.0)
}

#[test]
fn bottom_centres_below_the_target() {
    rustolonia_theme_fluent::register();
    let r = position_popup(
        target(),
        Size::new(30.0, 10.0),
        BOTTOM,
        BOTTOM,
        Point::default(),
        63,
        AREA,
    );
    assert_eq!((r.x, r.y), (110.0, 120.0));
}

#[test]
fn edge_aligned_placement_and_offsets() {
    rustolonia_theme_fluent::register();
    // BottomEdgeAlignedLeft: below, left edges aligned.
    let r = position_popup(
        target(),
        Size::new(80.0, 10.0),
        BOTTOM | LEFT,
        BOTTOM | RIGHT,
        Point::new(5.0, 3.0),
        0,
        AREA,
    );
    assert_eq!((r.x, r.y), (105.0, 123.0));
}

#[test]
fn flips_above_when_there_is_no_room_below() {
    rustolonia_theme_fluent::register();
    let t = Rect::new(100.0, 280.0, 50.0, 10.0);
    let r = position_popup(
        t,
        Size::new(30.0, 40.0),
        BOTTOM,
        BOTTOM,
        Point::default(),
        63,
        AREA,
    );
    assert_eq!(r.y, 240.0, "flipped to the top edge");
}

#[test]
fn slides_and_resizes_into_the_area() {
    rustolonia_theme_fluent::register();
    let t = Rect::new(380.0, 10.0, 10.0, 10.0);
    let r = position_popup(
        t,
        Size::new(60.0, 20.0),
        BOTTOM | LEFT,
        BOTTOM | RIGHT,
        Point::default(),
        1,
        AREA,
    );
    assert_eq!(r.right(), 400.0, "slid left");
    let r = position_popup(
        t,
        Size::new(60.0, 20.0),
        BOTTOM | LEFT,
        BOTTOM | RIGHT,
        Point::default(),
        16,
        AREA,
    );
    assert_eq!((r.x, r.width), (380.0, 20.0), "resized to fit");
    let r = position_popup(
        t,
        Size::new(60.0, 20.0),
        BOTTOM | LEFT,
        BOTTOM | RIGHT,
        Point::default(),
        0,
        AREA,
    );
    assert_eq!(r.x, 380.0, "left alone without adjustments");
}
