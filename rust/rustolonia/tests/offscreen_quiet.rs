//! Offscreen views report damage only where pixels change: nothing while
//! settled, nothing for a change that shows nothing, and only the hovered
//! button for a hover. Runs on the compiled core: the Rust core in process,
//! or the .NET core from a desktop host (`RUSTOLONIA_HOST_LIB`); without a
//! .NET host it reports that it skipped.
//!
//! It runs without the test harness: the UI thread is the main thread, which
//! must outlive the host, so the process exits instead of returning.

use rustolonia::offscreen::{OffscreenRect, PointerButton};
use rustolonia::{color, App, Border, Button, StackPanel, TextBox};
use std::time::{Duration, Instant};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 120;
const STRIDE: usize = WIDTH as usize * 4;

fn main() {
    let Ok(app) = App::load_from_env() else {
        println!("offscreen_quiet: skipped, no host (set RUSTOLONIA_HOST_LIB)");
        std::process::exit(0);
    };
    let code = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(app))) {
        Ok(()) => {
            println!("offscreen_quiet: ok");
            0
        }
        Err(_) => 101,
    };
    std::process::exit(code);
}

fn area(rects: &[OffscreenRect]) -> u64 {
    rects
        .iter()
        .map(|r| (i64::from(r.width) * i64::from(r.height)) as u64)
        .sum()
}

fn run(app: App) {
    let session = app.start_offscreen().expect("start offscreen");
    let button = Button::new().unwrap();
    button.set_name("Go").unwrap();
    button.set_content_text("Go").unwrap();
    button.set_width(80.0).unwrap();
    button.set_height(32.0).unwrap();
    let text = TextBox::new().unwrap();
    text.set_name("Text").unwrap();
    text.set_width(200.0).unwrap();
    text.set_caret_blink_interval(Duration::ZERO).unwrap();
    let swatch = Border::new().unwrap();
    swatch.set_width(20.0).unwrap();
    swatch.set_height(20.0).unwrap();
    swatch.set_background(color!("#00FF00")).unwrap();
    let panel = StackPanel::new().unwrap();
    panel.set_spacing(8.0).unwrap();
    panel.children().unwrap().add(&button).unwrap();
    panel.children().unwrap().add(&text).unwrap();
    panel.children().unwrap().add(&swatch).unwrap();
    let root = Border::new().unwrap();
    root.set_background(color!("#FFFFFF")).unwrap();
    root.set_child(&panel).unwrap();

    let view = session.create_view(&root, WIDTH, HEIGHT, 1.0).unwrap();
    let mut frame = vec![0_u8; STRIDE * HEIGHT as usize];
    assert_eq!(
        area(&view.render(&mut frame, STRIDE).unwrap()),
        u64::from(WIDTH * HEIGHT)
    );

    // Settled: renders over time report nothing and leave the target alone.
    let mut untouched = vec![0xAB_u8; frame.len()];
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(100));
        view.update().unwrap();
        assert!(view.render(&mut untouched, STRIDE).unwrap().is_empty());
    }
    assert!(
        untouched.iter().all(|b| *b == 0xAB),
        "a quiet render wrote pixels"
    );

    // A change undone before the next render shows nothing.
    swatch.set_background(color!("#FF0000")).unwrap();
    swatch.set_background(color!("#00FF00")).unwrap();
    assert!(view.render(&mut frame, STRIDE).unwrap().is_empty());

    // A focused text box whose caret does not blink stays quiet.
    view.focus(Some(&text)).unwrap();
    view.render(&mut frame, STRIDE).unwrap();
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            view.render(&mut frame, STRIDE).unwrap().is_empty(),
            "focused box kept changing"
        );
    }
    view.focus(None::<&Button>).unwrap();
    view.render(&mut frame, STRIDE).unwrap();

    // A hover damages the button (on the .NET core, to the 16-pixel tiles it compares) and then settles.
    view.pointer_move(40.0, 16.0).unwrap();
    let damage = view.render(&mut frame, STRIDE).unwrap();
    println!("hover: {damage:?}");
    assert!(!damage.is_empty(), "the hover shows");
    assert!(
        damage
            .iter()
            .all(|r| r.x + r.width <= 96 && r.y + r.height <= 48),
        "hover damage {damage:?} reaches past the button"
    );
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            view.render(&mut frame, STRIDE).unwrap().is_empty(),
            "the hover kept changing"
        );
    }
    // A click animates (the Fluent theme eases a pressed button's scale back
    // over about a tenth of a second), so the view settles some renders later:
    // the damage stays on the button, and then renders stay quiet.
    view.pointer_button(40.0, 16.0, PointerButton::Left, true)
        .unwrap();
    view.pointer_button(40.0, 16.0, PointerButton::Left, false)
        .unwrap();
    view.pointer_leave().unwrap();
    let start = Instant::now();
    let mut quiet_since = None;
    loop {
        let damage = view.render(&mut frame, STRIDE).unwrap();
        assert!(
            damage
                .iter()
                .all(|r| r.x + r.width <= 96 && r.y + r.height <= 48),
            "click damage {damage:?} reaches past the button"
        );
        if !damage.is_empty() {
            quiet_since = None;
        } else if quiet_since.get_or_insert_with(Instant::now).elapsed()
            >= Duration::from_millis(300)
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "the click kept changing: {damage:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
