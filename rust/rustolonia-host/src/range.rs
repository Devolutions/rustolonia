//! Range-backed (windowed) collections: a Rust-owned dataset whose `Count`
//! is its total size while only the pages the view reads are realized, at
//! most `page_size * max_live_pages` elements at a time (the managed host's
//! `RustWindowedCollection` and `RustRangeCoordinator`).

use crate::com::{query_raw, Arg, Foreign};
use crate::vm::{adapter_by_id, Adapter};
use rustolonia_core::data::{notify_data_changed, ListSource};
use rustolonia_core::{platform, Value};
use rustolonia_sys::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::ptr;
use std::rc::Weak;
use std::result::Result;

/// Batch kinds of `IAvnRustVmRangeBatch::get_kind`.
const RANGE_RESET: i32 = 0;
const RANGE_FILL: i32 = 1;
const RANGE_INVALIDATE: i32 = 2;

/// `RustVmBatchOutcome` values reported through `complete`.
#[derive(Clone, Copy)]
enum Outcome {
    Applied = 0,
    Stale = 1,
    Cancelled = 2,
    Error = 3,
}

#[derive(Default)]
struct WindowState {
    pages: HashMap<usize, Vec<Value>>,
    /// Realized pages, least recently used first.
    recent: VecDeque<usize>,
    pending: HashSet<usize>,
    generation: i64,
    total: usize,
    live: usize,
    detached: usize,
    requests: usize,
    viewport_start: i64,
    disposed: bool,
}

pub struct WindowedList {
    pub collection_id: i32,
    page_size: usize,
    max_live_pages: usize,
    element_model: Option<String>,
    adapter: Weak<Adapter>,
    source: RefCell<Option<Foreign>>,
    state: RefCell<WindowState>,
    version: Cell<u64>,
}

impl WindowedList {
    pub fn new(
        collection_id: i32,
        page_size: usize,
        max_live_pages: usize,
        element_model: Option<String>,
        adapter: Weak<Adapter>,
    ) -> Self {
        WindowedList {
            collection_id,
            page_size: page_size.max(1),
            max_live_pages: max_live_pages.max(1),
            element_model,
            adapter,
            source: RefCell::new(None),
            state: RefCell::new(WindowState {
                viewport_start: -1,
                ..Default::default()
            }),
            version: Cell::new(0),
        }
    }

    pub fn set_source(&self, source: Option<Foreign>) {
        *self.source.borrow_mut() = source;
    }

    pub fn generation(&self) -> i64 {
        self.state.borrow().generation
    }

    fn changed(&self) {
        self.version.set(self.version.get() + 1);
        notify_data_changed();
        platform::request_update();
    }

    /// Republishes the dataset identity; a new generation drops every page.
    pub fn reset_to(&self, generation: i64, total: i64) {
        let dropped = {
            let mut s = self.state.borrow_mut();
            let total = clamp_total(total);
            if s.disposed || (generation == s.generation && total == s.total) {
                return;
            }
            s.generation = generation;
            s.total = total;
            s.pending.clear();
            s.viewport_start = -1;
            drop_all(&mut s)
        };
        drop(dropped);
        self.changed();
    }

    /// Applies one realized page; false when it is stale.
    fn apply_range(
        &self,
        generation: i64,
        total: i64,
        offset: i64,
        elements: Vec<Value>,
    ) -> Result<(), Vec<Value>> {
        let released = {
            let mut s = self.state.borrow_mut();
            if s.disposed || generation != s.generation {
                return Err(elements);
            }
            self.abandon(&mut s, generation, offset);
            let total = clamp_total(total);
            if total != s.total
                || offset < 0
                || offset as usize % self.page_size != 0
                || offset as usize >= s.total
            {
                return Err(elements);
            }
            let page = offset as usize / self.page_size;
            let expected = self.page_size.min(s.total - page * self.page_size);
            if elements.len() != expected {
                return Err(elements);
            }
            let mut released = Vec::new();
            if let Some(previous) = s.pages.remove(&page) {
                s.live = s.live.saturating_sub(previous.len());
                s.detached += previous.len();
                released.push(previous);
            } else {
                s.recent.push_back(page);
            }
            s.pages.insert(page, elements);
            s.live += expected;
            s.viewport_start = (page * self.page_size) as i64;
            touch(&mut s, page);
            while s.pages.len() > self.max_live_pages {
                let Some(oldest) = s.recent.pop_front() else {
                    break;
                };
                if let Some(items) = s.pages.remove(&oldest) {
                    s.live = s.live.saturating_sub(items.len());
                    s.detached += items.len();
                    released.push(items);
                }
            }
            released
        };
        // Evicted element adapters detach from their models here, outside
        // the state borrow.
        drop(released);
        self.changed();
        Ok(())
    }

    /// Re-requests every realized page at the current generation.
    fn refresh_realized(&self) {
        let pages: Vec<usize> = {
            let mut s = self.state.borrow_mut();
            if s.disposed {
                return;
            }
            let pages: Vec<usize> = s.pages.keys().copied().collect();
            for p in &pages {
                s.pending.remove(p);
            }
            pages
        };
        for p in pages {
            self.request_page(p);
        }
    }

    fn abandon(&self, s: &mut WindowState, generation: i64, offset: i64) {
        if generation == s.generation && offset >= 0 && offset as usize % self.page_size == 0 {
            s.pending.remove(&(offset as usize / self.page_size));
        }
    }

    pub fn abandon_page(&self, generation: i64, offset: i64) {
        let mut s = self.state.borrow_mut();
        self.abandon(&mut s, generation, offset);
    }

    fn abandon_offset(&self, offset: i64) {
        let g = self.generation();
        self.abandon_page(g, offset);
    }

    /// Posts one range request for `page` unless it is already outstanding.
    fn request_page(&self, page: usize) {
        let (offset, length, generation) = {
            let mut s = self.state.borrow_mut();
            if s.disposed || self.source.borrow().is_none() || !s.pending.insert(page) {
                return;
            }
            let offset = page * self.page_size;
            if offset >= s.total {
                s.pending.remove(&page);
                return;
            }
            s.requests += 1;
            (
                offset as i64,
                self.page_size.min(s.total - offset) as i32,
                s.generation,
            )
        };
        // Requests leave the current (layout) turn: the model is never
        // entered from inside the view's item lookup.
        let Some(adapter_id) = self.adapter.upgrade().map(|a| a.id()) else {
            return;
        };
        let id = self.collection_id;
        platform::post(Box::new(move || {
            let Some(a) = adapter_by_id(adapter_id) else {
                return;
            };
            let Some(window) = a.window(id) else { return };
            let Some(source) = window.source.borrow().clone() else {
                window.abandon_page(generation, offset);
                return;
            };
            let (mut dropped_collection, mut dropped) = (0i32, -1i64);
            let hr = source.call(
                "request_range",
                &[
                    Arg::I32(id),
                    Arg::I64(offset),
                    Arg::I32(length),
                    Arg::I64(generation),
                    Arg::OutI32(&mut dropped_collection),
                    Arg::OutI64(&mut dropped),
                ],
            );
            if hr < 0 {
                window.abandon_page(generation, offset);
            } else if dropped >= 0 {
                // The bounded request queue evicted an older request.
                match a.window(dropped_collection) {
                    Some(w) => w.abandon_offset(dropped),
                    None => {}
                }
            }
        }));
    }

    /// Releases every element and stops realizing.
    pub fn dispose(&self) {
        let dropped = {
            let mut s = self.state.borrow_mut();
            if s.disposed {
                return;
            }
            s.disposed = true;
            s.pending.clear();
            s.total = 0;
            drop_all(&mut s)
        };
        self.source.borrow_mut().take();
        drop(dropped);
    }
}

fn touch(s: &mut WindowState, page: usize) {
    if let Some(i) = s.recent.iter().position(|p| *p == page) {
        s.recent.remove(i);
        s.recent.push_back(page);
    }
}

fn drop_all(s: &mut WindowState) -> Vec<Vec<Value>> {
    let pages: Vec<Vec<Value>> = s.pages.drain().map(|(_, v)| v).collect();
    s.detached += pages.iter().map(Vec::len).sum::<usize>();
    s.live = 0;
    s.recent.clear();
    pages
}

fn clamp_total(total: i64) -> usize {
    total.clamp(0, i32::MAX as i64) as usize
}

impl ListSource for WindowedList {
    fn len(&self) -> usize {
        self.state.borrow().total
    }

    /// The realized element, or null while its page is fetched (a miss
    /// requests the page).
    fn get(&self, index: usize) -> Value {
        let page = index / self.page_size;
        {
            let mut s = self.state.borrow_mut();
            if index >= s.total {
                return Value::Null;
            }
            if let Some(items) = s.pages.get(&page) {
                let v = items
                    .get(index - page * self.page_size)
                    .cloned()
                    .unwrap_or(Value::Null);
                touch(&mut s, page);
                return v;
            }
        }
        self.request_page(page);
        Value::Null
    }

    fn version(&self) -> u64 {
        self.version.get()
    }

    fn member(&self, name: &str) -> Option<Value> {
        let s = self.state.borrow();
        Some(Value::Int(match name {
            "TotalCount" => s.total as i64,
            "LiveElementCount" => s.live as i64,
            "DetachedElementCount" => s.detached as i64,
            "RangeRequestCount" => s.requests as i64,
            "ViewportStart" => s.viewport_start,
            "Generation" => s.generation,
            "PageSize" => self.page_size as i64,
            "MaxLivePages" => self.max_live_pages as i64,
            "CollectionId" => self.collection_id as i64,
            _ => return None,
        }))
    }
}

/// The model's `IAvnRustRangeSource`, if it implements one.
pub fn range_source(model: &Foreign) -> Option<Foreign> {
    let mut p: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        query_raw(
            model.as_ptr(),
            &<IAvnRustRangeSource as ComInterface>::IID,
            &mut p,
        )
    };
    if hr < 0 || p.is_null() {
        return None;
    }
    let source = unsafe { Foreign::add_ref(p, "IAvnRustRangeSource") };
    unsafe { crate::convert::release_raw(p) };
    source
}

/// Reads each window's dataset identity once, so the first frame already
/// shows the real total count.
pub fn prime(source: &Foreign, window: &WindowedList) {
    let (mut generation, mut total) = (0i64, 0i64);
    if source.call(
        "get_range_state",
        &[
            Arg::I32(window.collection_id),
            Arg::OutI64(&mut generation),
            Arg::OutI64(&mut total),
        ],
    ) >= 0
    {
        window.reset_to(generation, total);
    }
}

/// `IAvnRustVmSink::publish_range`: queues the batch for a later UI turn; it
/// is never read on the publishing stack.
pub fn publish(adapter_id: u64, batch: *mut c_void) -> i32 {
    let Some(batch) = (unsafe { Foreign::add_ref(batch, "IAvnRustVmRangeBatch") }) else {
        return E_INVALIDARG;
    };
    platform::post(Box::new(move || {
        let (outcome, error) = match adapter_by_id(adapter_id) {
            Some(a) => apply(&a, &batch),
            None => (Outcome::Cancelled, 0),
        };
        batch.call("complete", &[Arg::I32(outcome as i32), Arg::I32(error)]);
    }));
    S_OK
}

fn apply(a: &Adapter, batch: &Foreign) -> (Outcome, i32) {
    macro_rules! get {
        ($member:literal, $ty:ty, $arg:path) => {{
            let mut v: $ty = Default::default();
            let hr = batch.call($member, &[$arg(&mut v)]);
            if hr < 0 {
                return (Outcome::Error, hr);
            }
            v
        }};
    }
    let collection = get!("get_collection_id", i32, Arg::OutI32);
    let generation = get!("get_generation", i64, Arg::OutI64);
    let Some(window) = a.window(collection) else {
        return (Outcome::Error, E_INVALIDARG);
    };
    let kind = get!("get_kind", i32, Arg::OutI32);
    let total = get!("get_total_count", i64, Arg::OutI64);
    let offset = get!("get_offset", i64, Arg::OutI64);
    let mut count = 0i32;
    let hr = batch.call("get_item_count", &[Arg::OutI32(&mut count)]);
    if hr < 0 {
        window.abandon_page(generation, offset);
        return (Outcome::Error, hr);
    }
    if count < 0 || total < 0 || offset < 0 {
        window.abandon_page(generation, offset);
        return (Outcome::Error, E_INVALIDARG);
    }
    match kind {
        RANGE_RESET => {
            window.reset_to(generation, total);
            return (Outcome::Applied, 0);
        }
        RANGE_INVALIDATE => {
            if generation != window.generation() {
                return (Outcome::Stale, 0);
            }
            window.refresh_realized();
            return (Outcome::Applied, 0);
        }
        RANGE_FILL => {}
        _ => {
            window.abandon_page(generation, offset);
            return (Outcome::Error, E_INVALIDARG);
        }
    }
    // A stale page creates no element adapters at all.
    if generation != window.generation() {
        window.abandon_page(generation, offset);
        return (Outcome::Stale, 0);
    }
    let mut staged = Vec::with_capacity(count as usize);
    for index in 0..count {
        let mut model: *mut c_void = ptr::null_mut();
        let hr = batch.call(
            "get_item_model",
            &[Arg::I32(index), Arg::OutPtr(&mut model)],
        );
        if hr < 0 {
            window.abandon_page(generation, offset);
            return (Outcome::Error, hr);
        }
        if !model.is_null() {
            let element = a.child(window.element_model.as_deref(), model);
            // `get_item_model` handed over a reference; the element took its own.
            unsafe { crate::convert::release_raw(model) };
            staged.push(element);
            continue;
        }
        match read_text(batch, index) {
            Ok(text) => staged.push(Value::from(text)),
            Err(hr) => {
                window.abandon_page(generation, offset);
                return (Outcome::Error, hr);
            }
        }
    }
    match window.apply_range(generation, total, offset, staged) {
        Ok(()) => (Outcome::Applied, 0),
        Err(_) => (Outcome::Stale, 0),
    }
}

fn read_text(batch: &Foreign, index: i32) -> Result<String, i32> {
    let mut length = 0i32;
    let hr = batch.call(
        "get_item_string_length",
        &[Arg::I32(index), Arg::OutI32(&mut length)],
    );
    if hr < 0 {
        return Err(hr);
    }
    if length < 0 {
        return Err(E_INVALIDARG);
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let hr = batch.call(
        "copy_item_string",
        &[
            Arg::I32(index),
            Arg::OutChar(buffer.as_mut_ptr()),
            Arg::I32(buffer.len() as i32),
        ],
    );
    if hr < 0 {
        return Err(hr);
    }
    Ok(String::from_utf16_lossy(&buffer[..length as usize]))
}
