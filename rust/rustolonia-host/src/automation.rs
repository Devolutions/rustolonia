//! Diagnostics: scripted input for smoke-testing apps on the Rust host.
//!
//! `RUSTOLONIA_SCRIPT` holds `;`-separated steps run one after another once
//! the app started:
//!
//! - `click:NAME` clicks the center of the control whose `Name` or
//!   `AutomationProperties.Name` is `NAME` (`click:NAME@x,y` at an offset);
//! - `clickat:X,Y` clicks window coordinates; `dclick:NAME` / `dclickat:`
//!   double-click and `rclick:NAME` / `rclickat:` right-click;
//! - `key:GESTURE` presses a key gesture (`Ctrl+O`, `Enter`);
//! - `type:TEXT` types text into the focused control;
//! - `wheel:NAME,DY` scrolls over a control (`wheelat:X,Y,DY` at a point);
//! - `drag:X1,Y1,X2,Y2` drags with the left button between window points
//!   (`rdrag:` with the right button);
//! - `wait:MS` waits; `snap:PATH` renders the first window to a PNG;
//! - `exit` shuts the app down.

use crate::convert::with_host_ui;
use rustolonia_core::geom::Point;
use rustolonia_core::props::p;
use rustolonia_core::tree::{KeyArgs, NodeId, Ui};
use rustolonia_core::{input, layout, platform, tree};
use std::collections::VecDeque;
use std::time::Duration;

pub fn start(script: &str) {
    let steps: VecDeque<String> = script
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    schedule(steps, 1000);
}

fn schedule(mut steps: VecDeque<String>, delay: u64) {
    platform::set_timer(
        Duration::from_millis(delay),
        Box::new(move || {
            let Some(step) = steps.pop_front() else {
                return;
            };
            let next = run(&step);
            tree::flush_effects();
            platform::request_update();
            schedule(steps, next);
        }),
    );
}

fn window() -> Option<NodeId> {
    with_host_ui(|ui| ui.windows.iter().copied().find(|w| ui.exists(*w)))
}

fn find(ui: &Ui, root: NodeId, name: &str) -> Option<NodeId> {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let named = |prop| ui.get(n, prop).as_str().is_some_and(|s| s == name);
        if named(p::NAME) || named(p::AUTOMATION_NAME) {
            if ui.get_bool(n, p::IS_VISIBLE) {
                return Some(n);
            }
        }
        stack.extend(ui.children(n).iter().rev().copied());
    }
    None
}

fn center(name: &str) -> Option<(NodeId, Point)> {
    let w = window()?;
    let (name, offset) = match name.split_once('@') {
        Some((n, o)) => {
            let (x, y) = o.split_once(',')?;
            (n, Some(Point::new(x.parse().ok()?, y.parse().ok()?)))
        }
        None => (name, None),
    };
    with_host_ui(|ui| {
        let n = find(ui, w, name)?;
        let b = layout::absolute_bounds(ui, n);
        Some((
            w,
            match offset {
                Some(o) => Point::new(b.x + o.x, b.y + o.y),
                None => Point::new(b.x + b.width / 2.0, b.y + b.height / 2.0),
            },
        ))
    })
}

/// Clicks at `pos`: each press and release on its own loop turn, as real
/// input arrives, so work posted by a press runs before the release.
fn click_at(w: NodeId, pos: Point, count: u32, button: i32) {
    with_host_ui(|ui| input::pointer_moved(ui, w, pos, 0));
    tree::flush_effects();
    click_phase(w, pos, button, 1, count, true);
}

fn click_phase(w: NodeId, pos: Point, button: i32, click: u32, count: u32, press: bool) {
    if press {
        with_host_ui(|ui| input::pointer_pressed(ui, w, pos, button, 0, click));
    } else {
        with_host_ui(|ui| input::pointer_released(ui, w, pos, button, 0));
    }
    tree::flush_effects();
    platform::request_update();
    let next = match (press, click < count) {
        (true, _) => Some((click, false)),
        (false, true) => Some((click + 1, true)),
        (false, false) => None,
    };
    if let Some((click, press)) = next {
        platform::set_timer(
            Duration::from_millis(20),
            Box::new(move || click_phase(w, pos, button, click, count, press)),
        );
    }
}

/// Drags from `from` to `to` in ten moves, each on its own loop turn.
fn drag(w: NodeId, from: Point, to: Point, button: i32) {
    with_host_ui(|ui| input::pointer_moved(ui, w, from, 0));
    with_host_ui(|ui| input::pointer_pressed(ui, w, from, button, 0, 1));
    tree::flush_effects();
    drag_step(w, from, to, button, 1);
}

fn drag_step(w: NodeId, from: Point, to: Point, button: i32, step: u32) {
    const STEPS: u32 = 10;
    let t = step as f64 / STEPS as f64;
    let pos = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
    with_host_ui(|ui| input::pointer_moved(ui, w, pos, 0));
    if step == STEPS {
        with_host_ui(|ui| input::pointer_released(ui, w, pos, button, 0));
    }
    tree::flush_effects();
    platform::request_update();
    if step < STEPS {
        platform::set_timer(
            Duration::from_millis(15),
            Box::new(move || drag_step(w, from, to, button, step + 1)),
        );
    }
}

/// Runs one step; returns the delay before the next one.
fn run(step: &str) -> u64 {
    let (verb, arg) = step.split_once(':').unwrap_or((step, ""));
    match verb {
        "click" | "dclick" | "rclick" => match center(arg) {
            Some((w, pos)) => click_at(
                w,
                pos,
                if verb == "dclick" { 2 } else { 1 },
                (verb == "rclick") as i32,
            ),
            None => eprintln!("[script] no control named {arg}"),
        },
        "clickat" | "dclickat" | "rclickat" => {
            if let (Some(w), Some((x, y))) = (window(), arg.split_once(',')) {
                let pos = Point::new(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                click_at(
                    w,
                    pos,
                    if verb == "dclickat" { 2 } else { 1 },
                    (verb == "rclickat") as i32,
                );
            }
        }
        "drag" | "rdrag" => {
            let n: Vec<f64> = arg
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            if let (Some(w), [x1, y1, x2, y2]) = (window(), n.as_slice()) {
                drag(
                    w,
                    Point::new(*x1, *y1),
                    Point::new(*x2, *y2),
                    (verb == "rdrag") as i32,
                );
            }
        }
        "key" => {
            if let (Some(w), Some((key, mods))) = (window(), input::parse_gesture(arg)) {
                let args = KeyArgs {
                    key,
                    modifiers: mods,
                    ..Default::default()
                };
                with_host_ui(|ui| input::key_down(ui, w, args.clone()));
                tree::flush_effects();
                with_host_ui(|ui| input::key_up(ui, w, args));
            }
        }
        "type" => {
            if let Some(w) = window() {
                with_host_ui(|ui| input::text_input(ui, w, arg));
            }
        }
        "wheelat" => {
            let n: Vec<f64> = arg
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            if let (Some(w), [x, y, dy]) = (window(), n.as_slice()) {
                with_host_ui(|ui| input::wheel(ui, w, Point::new(*x, *y), Point::new(0.0, *dy), 0));
            }
        }
        "wheel" => {
            if let Some((name, dy)) = arg.split_once(',') {
                if let Some((w, pos)) = center(name) {
                    let dy: f64 = dy.parse().unwrap_or(-1.0);
                    with_host_ui(|ui| input::wheel(ui, w, pos, Point::new(0.0, dy), 0));
                }
            }
        }
        "wait" => return arg.parse().unwrap_or(500),
        "snap" => crate::app::snapshot_windows(std::path::Path::new(arg)),
        "exit" => platform::shutdown(0),
        other => eprintln!("[script] unknown step {other}"),
    }
    eprintln!("[script] {step}");
    300
}
