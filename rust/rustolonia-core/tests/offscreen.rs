//! `offscreen::OffscreenView`: rendering into a caller's BGRA buffer, the
//! damage it reports, resizing and scaling, and injected pointer and
//! keyboard input.

use rustolonia_core::layout::absolute_bounds;
use rustolonia_core::offscreen::{key, modifiers, OffscreenView, PixelRect, PointerButton};
use rustolonia_core::props::p;
use rustolonia_core::tree::{with_ui, NodeId};
use rustolonia_core::Value;
use std::cell::Cell;
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

/// The background, as BGRA.
const BACKGROUND: [u8; 4] = [0x40, 0x30, 0x20, 0xFF];

fn view(width: u32, height: u32, scale: f64) -> OffscreenView {
    with_ui(rustolonia_theme_fluent::install);
    let xaml = format!(
        r##"<Window {NS} Background="#FF203040">
  <Canvas>
    <Button Name="B" Canvas.Left="10" Canvas.Top="10" Width="80" Height="30" Content="Go"/>
    <TextBox Name="T" Canvas.Left="100" Canvas.Top="10" Width="150" Height="32"/>
    <TextBlock Name="L" Canvas.Left="10" Canvas.Top="60" Text="hello" Foreground="White"/>
    <Border Name="R" Canvas.Left="200" Canvas.Top="60" Width="20" Height="20" Background="#FF00FF00"/>
  </Canvas>
</Window>"##
    );
    OffscreenView::from_xaml(&xaml, width, height, scale).unwrap()
}

struct Target {
    pixels: Vec<u8>,
    stride: usize,
}

impl Target {
    fn new(view: &OffscreenView, padding: usize) -> Self {
        let (w, h) = view.pixel_size();
        let stride = w as usize * 4 + padding;
        Target {
            pixels: vec![0xAB; stride * h as usize],
            stride,
        }
    }

    fn render(&mut self, view: &mut OffscreenView) -> Vec<PixelRect> {
        view.render(&mut self.pixels, self.stride)
    }

    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = y as usize * self.stride + x as usize * 4;
        self.pixels[i..i + 4].try_into().unwrap()
    }
}

/// `node`'s bounds in device pixels at `scale`, rounded outwards.
fn device_bounds(node: NodeId, scale: f64) -> PixelRect {
    let b = with_ui(|ui| absolute_bounds(ui, node));
    let x0 = (b.x * scale).floor() as u32;
    let y0 = (b.y * scale).floor() as u32;
    let x1 = ((b.x + b.width) * scale).ceil() as u32;
    let y1 = ((b.y + b.height) * scale).ceil() as u32;
    PixelRect::new(x0, y0, x1 - x0, y1 - y0)
}

fn inside(r: &PixelRect, outer: &PixelRect) -> bool {
    r.x >= outer.x && r.y >= outer.y && r.right() <= outer.right() && r.bottom() <= outer.bottom()
}

#[test]
fn first_render_delivers_the_whole_view_as_bgra() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    assert!(v.needs_render());
    assert_eq!(t.render(&mut v), vec![PixelRect::new(0, 0, 300, 100)]);
    assert_eq!(t.at(295, 95), BACKGROUND);
    // The green square, as BGRA.
    assert_eq!(t.at(210, 70), [0x00, 0xFF, 0x00, 0xFF]);
}

#[test]
fn an_unchanged_view_neither_draws_nor_reports_damage() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    assert!(!v.update(), "settled after the first render");
    t.pixels.fill(0);
    assert!(t.render(&mut v).is_empty());
    assert_eq!(t.at(295, 95), [0, 0, 0, 0], "nothing written");
}

#[test]
fn invalidate_delivers_the_whole_view_again_without_redrawing() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    v.invalidate();
    t.pixels.fill(0);
    assert_eq!(t.render(&mut v), vec![PixelRect::new(0, 0, 300, 100)]);
    assert_eq!(t.at(295, 95), BACKGROUND);
}

#[test]
fn padding_past_each_row_is_left_alone() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 12);
    t.render(&mut v);
    for y in 0..100 {
        let row = y * t.stride;
        assert!(t.pixels[row + 1200..row + t.stride]
            .iter()
            .all(|b| *b == 0xAB));
    }
}

#[test]
fn a_changed_property_damages_only_where_it_shows() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let r = v.find("R").unwrap();
    with_ui(|ui| {
        ui.set(
            r,
            p::BACKGROUND,
            Value::Brush(rustolonia_core::value::Brush::parse("#FFFF0000").unwrap()),
        )
    });
    assert!(v.update());
    let damage = t.render(&mut v);
    assert_eq!(damage, vec![PixelRect::new(200, 60, 20, 20)]);
    assert_eq!(t.at(210, 70), [0x00, 0x00, 0xFF, 0xFF]);
}

#[test]
fn a_change_that_shows_nothing_reports_no_damage() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let r = v.find("R").unwrap();
    let brush = |color| Value::Brush(rustolonia_core::value::Brush::parse(color).unwrap());
    // Changed and changed back before the next render: the view draws again and finds no pixel changed.
    with_ui(|ui| {
        ui.set(r, p::BACKGROUND, brush("#FFFF0000"));
        ui.set(r, p::BACKGROUND, brush("#FF00FF00"));
    });
    v.update();
    t.pixels.fill(0);
    assert!(t.render(&mut v).is_empty());
    assert_eq!(t.at(295, 95), [0, 0, 0, 0], "nothing written");
    // A layout pass that moves nothing.
    with_ui(|ui| ui.set(r, p::WIDTH, Value::Double(20.0)));
    v.update();
    assert!(t.render(&mut v).is_empty());
}

#[test]
fn a_settled_view_stays_quiet_over_time() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    let tb = v.find("T").unwrap();
    // A focused text box whose caret does not blink, and the pointer resting on the button.
    with_ui(|ui| ui.set(tb, p::CARET_BLINK_INTERVAL, Value::Int(0)));
    v.focus(Some(tb), false);
    v.pointer_move(40.0, 25.0);
    t.render(&mut v);
    v.update();
    t.render(&mut v);
    assert_eq!(
        rustolonia_core::offscreen::next_wakeup(),
        None,
        "nothing scheduled"
    );
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!v.update(), "nothing to draw");
        assert!(t.render(&mut v).is_empty());
    }
}

#[test]
fn a_blinking_caret_damages_only_the_caret() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    let tb = v.find("T").unwrap();
    // 200 ms, in 100 ns ticks.
    with_ui(|ui| ui.set(tb, p::CARET_BLINK_INTERVAL, Value::Int(2_000_000)));
    v.focus(Some(tb), false);
    t.render(&mut v);
    let area = device_bounds(tb, 1.0);
    let mut blinks = 0;
    for _ in 0..6 {
        std::thread::sleep(rustolonia_core::offscreen::next_wakeup().expect("the caret blinks"));
        v.update();
        let damage = t.render(&mut v);
        assert!(
            damage.iter().all(|r| inside(r, &area) && r.width <= 4),
            "{damage:?}"
        );
        blinks += usize::from(!damage.is_empty());
    }
    assert!(blinks >= 3, "the caret blinked {blinks} times");
    // Once the box loses focus the caret stops.
    v.focus(None, false);
    v.update();
    t.render(&mut v);
    assert_eq!(rustolonia_core::offscreen::next_wakeup(), None);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!v.update());
    assert!(t.render(&mut v).is_empty());
}

#[test]
fn bound_text_updates_inside_the_text_block() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let label = v.find("L").unwrap();
    with_ui(|ui| ui.set(label, p::TEXT, Value::from("hello, world")));
    let damage = t.render(&mut v);
    assert!(!damage.is_empty());
    let area = device_bounds(label, 1.0);
    for r in &damage {
        assert!(inside(r, &area), "{r:?} outside the label {area:?}");
    }
}

#[test]
fn hover_and_press_show_and_damage_only_the_button() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let b = v.find("B").unwrap();
    let area = device_bounds(b, 1.0);

    v.pointer_move(40.0, 25.0);
    assert!(v.is_pointer_over(b));
    let damage = t.render(&mut v);
    assert!(!damage.is_empty(), "hover shows");
    assert!(
        damage.iter().all(|r| inside(r, &area)),
        "{damage:?} outside {area:?}"
    );

    v.pointer_button(40.0, 25.0, PointerButton::Left, true);
    assert!(v.is_pressed(b));
    let damage = t.render(&mut v);
    assert!(!damage.is_empty(), "press shows");
    assert!(damage.iter().all(|r| inside(r, &area)));

    // Captured by the press, the button keeps hover until released.
    v.pointer_leave();
    assert!(v.is_pointer_over(b));
    v.pointer_button(40.0, 25.0, PointerButton::Left, false);
    v.pointer_leave();
    assert!(!v.is_pointer_over(b));
    assert!(!v.is_pressed(b));
}

#[test]
fn a_click_runs_the_handler_once() {
    let mut v = view(300, 100, 1.0);
    let b = v.find("B").unwrap();
    let clicks = Rc::new(Cell::new(0));
    let seen = clicks.clone();
    v.on_click(b, move || seen.set(seen.get() + 1));
    v.update();
    v.pointer_button(40.0, 25.0, PointerButton::Left, true);
    assert_eq!(clicks.get(), 0, "a press is not a click");
    v.pointer_button(40.0, 25.0, PointerButton::Left, false);
    assert_eq!(clicks.get(), 1);
    // Released away from the button: no click.
    v.pointer_button(40.0, 25.0, PointerButton::Left, true);
    v.pointer_button(280.0, 90.0, PointerButton::Left, false);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn the_cursor_follows_what_is_under_the_pointer() {
    let mut v = view(300, 100, 1.0);
    v.update();
    v.pointer_move(150.0, 25.0);
    assert_eq!(v.cursor(), "Ibeam");
    v.pointer_move(280.0, 90.0);
    assert_eq!(v.cursor(), "Arrow");
}

#[test]
fn typing_goes_into_the_focused_text_box() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let tb = v.find("T").unwrap();
    assert!(!v.key_down(key::A, Some("a")), "nothing focused");
    v.pointer_button(150.0, 25.0, PointerButton::Left, true);
    v.pointer_button(150.0, 25.0, PointerButton::Left, false);
    assert!(v.is_focused(tb));
    assert_eq!(v.focused(), Some(tb));
    for c in ["h", "i", "!"] {
        assert!(v.key_down(key::from_name(c).unwrap_or(0), Some(c)));
        v.key_up(key::from_name(c).unwrap_or(0));
    }
    assert!(v.key_down(key::BACK, None));
    assert!(v.text_input("?"));
    assert_eq!(with_ui(|ui| ui.get_string(tb, p::TEXT)), "hi?");
    let damage = t.render(&mut v);
    let area = device_bounds(tb, 1.0);
    assert!(!damage.is_empty());
    assert!(
        damage.iter().all(|r| inside(r, &area)),
        "{damage:?} outside {area:?}"
    );

    // Ctrl+A selects instead of typing "a".
    v.set_modifiers(modifiers::CONTROL);
    assert!(v.key_down(key::A, Some("a")));
    v.set_modifiers(0);
    assert_eq!(with_ui(|ui| ui.get_i64(tb, p::SELECTION_END)), 3);
    assert_eq!(with_ui(|ui| ui.get_string(tb, p::TEXT)), "hi?");
}

#[test]
fn focus_moves_with_tab_and_shows_a_focus_ring() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let b = v.find("B").unwrap();
    v.focus(Some(b), true);
    assert!(v.is_focused(b));
    let damage = t.render(&mut v);
    assert!(!damage.is_empty(), "the focus ring shows");
    assert!(v.key_down(key::TAB, None));
    assert_eq!(v.focused(), v.find("T"));
}

#[test]
fn resizing_redelivers_and_relays_out() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    v.resize(400, 120, 1.0);
    let mut t = Target::new(&v, 0);
    assert_eq!(t.render(&mut v), vec![PixelRect::new(0, 0, 400, 120)]);
    assert_eq!(t.at(395, 115), BACKGROUND);
    assert!(t.render(&mut v).is_empty());
}

#[test]
fn scale_maps_layout_and_input_to_device_pixels() {
    let mut v = view(600, 200, 2.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    assert_eq!(v.size(), rustolonia_core::Size::new(300.0, 100.0));
    // The green square at (200, 60) is at (400, 120) in device pixels.
    assert_eq!(t.at(401, 121), [0x00, 0xFF, 0x00, 0xFF]);
    assert_eq!(t.at(439, 159), [0x00, 0xFF, 0x00, 0xFF]);
    assert_eq!(t.at(441, 161), BACKGROUND);
    let b = v.find("B").unwrap();
    v.pointer_move(80.0, 50.0);
    assert!(v.is_pointer_over(b), "input is in device pixels");

    v.resize(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    assert_eq!(t.at(210, 70), [0x00, 0xFF, 0x00, 0xFF]);
}

#[test]
fn views_are_independent() {
    let mut a = view(300, 100, 1.0);
    let mut b = view(300, 100, 1.0);
    let (mut ta, mut tb) = (Target::new(&a, 0), Target::new(&b, 0));
    ta.render(&mut a);
    tb.render(&mut b);
    let r = b.find("R").unwrap();
    with_ui(|ui| {
        ui.set(
            r,
            p::BACKGROUND,
            Value::Brush(rustolonia_core::value::Brush::parse("#FFFF0000").unwrap()),
        )
    });
    assert!(
        ta.render(&mut a).is_empty(),
        "the other view did not change"
    );
    assert!(!tb.render(&mut b).is_empty());
    drop(b);
    assert!(ta.render(&mut a).is_empty());
}

#[test]
fn work_posted_from_another_thread_runs_in_update() {
    let mut v = view(300, 100, 1.0);
    let woke = Rc::new(Cell::new(false));
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = ran.clone();
    std::thread::spawn(move || {
        rustolonia_core::platform::post(Box::new(move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }));
    })
    .join()
    .unwrap();
    assert_eq!(
        rustolonia_core::offscreen::next_wakeup(),
        Some(std::time::Duration::ZERO)
    );
    v.update();
    woke.set(ran.load(std::sync::atomic::Ordering::SeqCst));
    assert!(woke.get());
}

#[test]
fn a_snapshot_matches_render_and_leaves_its_damage_alone() {
    let mut v = view(300, 100, 1.0);
    let mut t = Target::new(&v, 0);
    t.render(&mut v);
    let mut shot = Target::new(&v, 4);
    v.snapshot(&mut shot.pixels, shot.stride);
    for (y, x) in [(5, 5), (25, 40), (70, 210), (95, 295)] {
        assert_eq!(shot.at(x, y), t.at(x, y));
    }
    // A change seen first by a snapshot still reaches the rendered buffer.
    let r = v.find("R").unwrap();
    with_ui(|ui| {
        ui.set(
            r,
            p::BACKGROUND,
            Value::Brush(rustolonia_core::value::Brush::parse("#FFFF0000").unwrap()),
        )
    });
    v.snapshot(&mut shot.pixels, shot.stride);
    assert_eq!(shot.at(210, 70), [0x00, 0x00, 0xFF, 0xFF]);
    assert_eq!(t.render(&mut v), vec![PixelRect::new(200, 60, 20, 20)]);
    assert_eq!(t.at(210, 70), [0x00, 0x00, 0xFF, 0xFF]);
}
