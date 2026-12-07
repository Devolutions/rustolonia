//! Touch input, as Avalonia's gesture recognizers handle it: a touch is
//! the primary pointer until it pans a `ScrollViewer` (with inertia unless
//! `IsScrollInertiaEnabled` is off) or swipes a `Carousel` with
//! `IsSwipeEnabled`; then the press is cancelled and the gesture takes over.

use crate::geom::Point;
use crate::props::p;
use crate::tree::{NodeId, Ui};
use crate::types::Kind;
use std::cell::RefCell;

/// The touch phases winit reports.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

/// Half the touch tap size: a move past it starts a pan
/// (`ScrollGestureRecognizer.ScrollStartDistance`).
pub const SCROLL_START_DISTANCE: f64 = 5.0;
/// Inertia decays to this fraction each second
/// (`ScrollGestureRecognizer.InertialResistance`).
pub const INERTIAL_RESISTANCE: f64 = 0.15;
/// Inertia stops below this speed, in pixels per second.
pub const INERTIAL_SPEED_END: f64 = 5.0;
/// A swipe commits past this fraction of the carousel's width, or past
/// `MIN_SWIPE_FOR_VELOCITY` when faster than `VELOCITY_COMMIT`.
const SWIPE_COMMIT: f64 = 0.25;
const VELOCITY_COMMIT: f64 = 800.0;
const MIN_SWIPE_FOR_VELOCITY: f64 = 0.05;

#[derive(Clone, Copy, Debug)]
enum Pan {
    Scroll(NodeId),
    Swipe(NodeId),
}

struct Gesture {
    id: u64,
    window: NodeId,
    target: NodeId,
    start: Point,
    last: Point,
    /// Recent (time, position) samples for the fling velocity.
    samples: Vec<(f64, Point)>,
    pan: Option<Pan>,
    /// The `HoldWaitDuration` timer, until it fires or the hold ends.
    hold_timer: Option<u64>,
    /// `Holding` started: the release completes it.
    holding: bool,
}

/// Avalonia's `IPlatformSettings.HoldWaitDuration`.
const HOLD_WAIT: std::time::Duration = std::time::Duration::from_millis(300);
/// A hold survives moves within this distance of the press (the 4-pixel
/// hold rectangle of Avalonia's `Gestures`).
const HOLD_SLOP: f64 = 4.0;

struct Inertia {
    viewer: NodeId,
    velocity: Point,
    started: f64,
    last: f64,
    token: u64,
}

thread_local! {
    static GESTURE: RefCell<Option<Gesture>> = const { RefCell::new(None) };
    static INERTIA: RefCell<Option<Inertia>> = const { RefCell::new(None) };
    static TOKEN: RefCell<u64> = const { RefCell::new(0) };
}

/// A touch event at `pos` (window coordinates) at `time` seconds.
pub fn touch(ui: &mut Ui, window: NodeId, id: u64, phase: Phase, pos: Point, time: f64) {
    match phase {
        Phase::Started => {
            if GESTURE.with(|g| g.borrow().is_some()) {
                // A second finger: only the first one drives.
                return;
            }
            stop_inertia();
            let Some(target) = crate::input::hit_test(ui, window, pos) else {
                return;
            };
            GESTURE.with(|g| {
                *g.borrow_mut() = Some(Gesture {
                    id,
                    window,
                    target,
                    start: pos,
                    last: pos,
                    samples: vec![(time, pos)],
                    pan: None,
                    hold_timer: None,
                    holding: false,
                })
            });
            crate::input::pointer_moved(ui, window, pos, 0);
            crate::input::pointer_pressed(ui, window, pos, 0, 0, 1);
            let timer = crate::platform::set_timer(HOLD_WAIT, Box::new(move || start_hold(id)));
            GESTURE.with(|g| {
                if let Some(g) = g.borrow_mut().as_mut().filter(|g| g.id == id) {
                    g.hold_timer = Some(timer);
                }
            });
        }
        Phase::Moved => {
            let Some((target, start, last, pan)) = GESTURE.with(|g| {
                let mut g = g.borrow_mut();
                let g = g.as_mut().filter(|g| g.id == id)?;
                let before = g.last;
                g.last = pos;
                g.samples.push((time, pos));
                g.samples.retain(|(t, _)| time - t <= 0.1);
                Some((g.target, g.start, before, g.pan))
            }) else {
                return;
            };
            let d = Point::new(pos.x - start.x, pos.y - start.y);
            if d.x.abs() > HOLD_SLOP || d.y.abs() > HOLD_SLOP {
                end_hold(ui, id, 2);
            }
            let pan = match pan {
                Some(pan) => Some(pan),
                None => {
                    let d = Point::new(pos.x - start.x, pos.y - start.y);
                    let pan =
                        if d.x.abs() > SCROLL_START_DISTANCE || d.y.abs() > SCROLL_START_DISTANCE {
                            find_pan(ui, target, d)
                        } else {
                            None
                        };
                    if let Some(pan) = pan {
                        crate::input::cancel_press(ui);
                        GESTURE.with(|g| {
                            if let Some(g) = g.borrow_mut().as_mut() {
                                g.pan = Some(pan);
                            }
                        });
                    }
                    pan
                }
            };
            match pan {
                Some(Pan::Scroll(sv)) => {
                    // The content follows the finger.
                    let delta = Point::new(last.x - pos.x, last.y - pos.y);
                    crate::layout::scroll_by(ui, sv, delta);
                }
                Some(Pan::Swipe(_)) => {}
                None => crate::input::pointer_moved(ui, window, pos, 0),
            }
        }
        Phase::Ended | Phase::Cancelled => {
            let completed = phase == Phase::Ended
                && GESTURE.with(|g| g.borrow().as_ref().is_some_and(|g| g.id == id && g.holding));
            end_hold(ui, id, if completed { 1 } else { 2 });
            let Some(g) = GESTURE.with(|g| {
                let mut slot = g.borrow_mut();
                if slot.as_ref().is_some_and(|g| g.id == id) {
                    slot.take()
                } else {
                    None
                }
            }) else {
                return;
            };
            let velocity = fling_velocity(&g.samples);
            match g.pan {
                Some(Pan::Scroll(sv)) => {
                    if phase == Phase::Ended
                        && ui.exists(sv)
                        && ui.get_bool(sv, p::IS_SCROLL_INERTIA_ENABLED)
                        && (velocity.x.abs() > INERTIAL_SPEED_END
                            || velocity.y.abs() > INERTIAL_SPEED_END)
                    {
                        start_inertia(sv, velocity, time);
                    }
                }
                Some(Pan::Swipe(carousel)) => {
                    if phase == Phase::Ended && ui.exists(carousel) {
                        let width = ui.node(carousel).bounds.width.max(1.0);
                        let dx = pos.x - g.start.x;
                        let progress = dx.abs() / width;
                        if progress >= SWIPE_COMMIT
                            || (velocity.x.abs() > VELOCITY_COMMIT
                                && progress >= MIN_SWIPE_FOR_VELOCITY)
                        {
                            let dir = if dx < 0.0 { 1 } else { -1 };
                            crate::controls::composite::carousel_step(ui, carousel, dir);
                        }
                    }
                }
                None if phase == Phase::Ended => {
                    if completed {
                        // A completed hold is a right tap, not a tap.
                        crate::input::suppress_next_tap();
                        ui.raise_bubbling(
                            g.target,
                            "RightTapped",
                            crate::tree::EventArgs::Pointer(Default::default()),
                        );
                    }
                    crate::input::pointer_released(ui, g.window, pos, 0, 0);
                }
                None => crate::input::cancel_press(ui),
            }
        }
    }
}

/// The hold timer fired: a touch still down and in place starts
/// `Holding`, as Avalonia's `Gestures` does.
fn start_hold(id: u64) {
    let Some(target) = GESTURE.with(|g| {
        let mut g = g.borrow_mut();
        let g = g.as_mut().filter(|g| g.id == id && g.pan.is_none())?;
        g.hold_timer = None;
        g.holding = true;
        Some(g.target)
    }) else {
        return;
    };
    crate::tree::with_ui(|ui| {
        if ui.exists(target) {
            ui.raise_bubbling(target, "Holding", crate::tree::EventArgs::Holding(0));
        }
    });
    crate::tree::flush_effects();
}

/// Ends touch `id`'s hold: a started hold raises `Holding` with `state`
/// (1 completed, 2 cancelled); a pending one stops waiting.
fn end_hold(ui: &mut Ui, id: u64, state: i32) {
    let Some((timer, holding, target)) = GESTURE.with(|g| {
        let mut g = g.borrow_mut();
        let g = g.as_mut().filter(|g| g.id == id)?;
        let out = (g.hold_timer.take(), g.holding, g.target);
        g.holding = false;
        Some(out)
    }) else {
        return;
    };
    if let Some(timer) = timer {
        crate::platform::cancel_timer(timer);
    }
    if holding && ui.exists(target) {
        ui.raise_bubbling(target, "Holding", crate::tree::EventArgs::Holding(state));
    }
}

/// The gesture a move of `d` from the press starts: the innermost
/// carousel that swipes horizontally, or scroll viewer that can scroll
/// along the move.
fn find_pan(ui: &Ui, target: NodeId, d: Point) -> Option<Pan> {
    let horizontal = d.x.abs() >= d.y.abs();
    std::iter::once(target)
        .chain(ui.ancestors(target))
        .find_map(|n| match ui.kind(n) {
            Kind::Carousel if horizontal && ui.get_bool(n, p::IS_SWIPE_ENABLED) => {
                Some(Pan::Swipe(n))
            }
            Kind::ScrollViewer => {
                let st = &ui.node(n).state;
                let can = if horizontal {
                    st.extent.width > st.viewport.width + 0.5
                } else {
                    st.extent.height > st.viewport.height + 0.5
                };
                can.then_some(Pan::Scroll(n))
            }
            _ => None,
        })
}

/// Pixels per second over the last samples.
fn fling_velocity(samples: &[(f64, Point)]) -> Point {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return Point::default();
    };
    let dt = last.0 - first.0;
    if dt <= 1e-6 {
        return Point::default();
    }
    Point::new((last.1.x - first.1.x) / dt, (last.1.y - first.1.y) / dt)
}

fn stop_inertia() {
    INERTIA.with(|i| i.borrow_mut().take());
}

fn start_inertia(viewer: NodeId, velocity: Point, time: f64) {
    let token = TOKEN.with(|t| {
        let mut t = t.borrow_mut();
        *t += 1;
        *t
    });
    INERTIA.with(|i| {
        *i.borrow_mut() = Some(Inertia {
            viewer,
            velocity,
            started: time,
            last: time,
            token,
        })
    });
    schedule(token);
}

fn schedule(token: u64) {
    crate::anim::after(
        1.0 / 60.0,
        Box::new(move |ui| {
            let now = crate::anim::now();
            if inertia_step(ui, token, now) {
                schedule(token);
            }
        }),
    );
}

/// Advances the inertia of gesture `token` to `now`; false once it ends.
pub fn inertia_step(ui: &mut Ui, token: u64, now: f64) -> bool {
    let Some((viewer, velocity, started, last)) = INERTIA.with(|i| {
        let mut i = i.borrow_mut();
        let i = i.as_mut().filter(|i| i.token == token)?;
        let before = i.last;
        i.last = now;
        Some((i.viewer, i.velocity, i.started, before))
    }) else {
        return false;
    };
    if !ui.exists(viewer) {
        stop_inertia();
        return false;
    }
    let decay = INERTIAL_RESISTANCE.powf((now - started).max(0.0));
    let speed = Point::new(velocity.x * decay, velocity.y * decay);
    let dt = (now - last).max(0.0);
    let moved = crate::layout::scroll_by(ui, viewer, Point::new(-speed.x * dt, -speed.y * dt));
    if !moved || (speed.x.abs() <= INERTIAL_SPEED_END && speed.y.abs() <= INERTIAL_SPEED_END) {
        stop_inertia();
        return false;
    }
    true
}

/// The token of the running inertia, if any (for tests).
pub fn inertia_token() -> Option<u64> {
    INERTIA.with(|i| i.borrow().as_ref().map(|i| i.token))
}
