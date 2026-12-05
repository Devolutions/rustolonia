//! Records how the Rust host served each COM call, so parity tooling can tell
//! a member the core implements from one it only accepts.
//!
//! The generic dispatcher answers any `get_X`/`set_X` by storing a property
//! named `X`. When the core declares no such property, the call succeeds but
//! nothing reads the value: the member is a silent no-op. [`Route`] makes that
//! visible.
//!
//! * [`last_route`] gives the route of the most recent call on this thread
//!   (used by `rustolonia-parity probe`).
//! * With `RUSTOLONIA_HOST_COVERAGE=<file>`, every distinct
//!   `(interface, member, route)` an application uses is appended to `<file>`
//!   as one JSON object per line, so a real application run reports which
//!   members it relies on that the core does not implement.

use std::cell::Cell;
use std::collections::HashSet;
use std::io::Write as _;
use std::sync::{Mutex, OnceLock};

/// How the host served a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    /// Code written for this member (or a family of members).
    Explicit,
    /// A hand-written (non-projected) interface.
    Hand,
    /// A property the core declares.
    PropDeclared,
    /// A property name the core does not know: stored, never acted on.
    PropDynamic,
    /// A collection object over a property.
    List,
    /// An event subscription; whether the core raises it is not known here.
    Advise,
    /// The host returned `E_NOTIMPL`.
    NotImplemented,
    /// The host returned another failure.
    Failed,
}

impl Route {
    pub fn as_str(self) -> &'static str {
        match self {
            Route::Explicit => "explicit",
            Route::Hand => "hand",
            Route::PropDeclared => "prop-declared",
            Route::PropDynamic => "prop-dynamic",
            Route::List => "list",
            Route::Advise => "advise",
            Route::NotImplemented => "not-implemented",
            Route::Failed => "failed",
        }
    }
}

thread_local! {
    static CURRENT: Cell<Option<Route>> = const { Cell::new(None) };
    static LAST: Cell<Option<Route>> = const { Cell::new(None) };
}

/// The route of the most recent completed call on this thread.
pub fn last_route() -> Option<Route> {
    LAST.with(Cell::get)
}

/// Starts recording a call; returns the enclosing call's state, which
/// [`finish`] restores (handlers can call back into the host).
pub(crate) fn begin() -> Option<Route> {
    CURRENT.with(|c| c.replace(None))
}

/// Notes how the call in progress is being served (the first mark wins).
pub(crate) fn mark(route: Route) {
    CURRENT.with(|c| {
        if c.get().is_none() {
            c.set(Some(route));
        }
    });
}

/// Marks a property access by name as declared or dynamic. Call it before
/// the name is resolved with `props::prop`, which registers unknown names.
pub(crate) fn mark_prop(name: &str) {
    let declared =
        rustolonia_core::props::find_prop(name).is_some_and(rustolonia_core::props::is_builtin);
    mark(if declared {
        Route::PropDeclared
    } else {
        Route::PropDynamic
    });
}

pub(crate) fn finish(outer: Option<Route>, iface: &str, member: &str, hr: i32) {
    let current = CURRENT.with(|c| c.replace(outer));
    let route = if hr == rustolonia_sys::E_NOTIMPL {
        Route::NotImplemented
    } else if hr < 0 {
        Route::Failed
    } else {
        current.unwrap_or(Route::Explicit)
    };
    LAST.with(|c| c.set(Some(route)));
    if let Some(log) = log() {
        let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
        let (file, seen) = &mut *log;
        if seen.insert((iface.to_string(), member.to_string(), route)) {
            let line = serde_json::json!({
                "iface": iface,
                "member": member,
                "route": route.as_str(),
                "hr": hr,
            });
            let _ = writeln!(file, "{line}");
        }
    }
}

type Log = Mutex<(std::fs::File, HashSet<(String, String, Route)>)>;

fn log() -> Option<&'static Log> {
    static LOG: OnceLock<Option<Log>> = OnceLock::new();
    LOG.get_or_init(|| {
        let path = std::env::var_os("RUSTOLONIA_HOST_COVERAGE").filter(|p| !p.is_empty())?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        Some(Mutex::new((file, HashSet::new())))
    })
    .as_ref()
}
