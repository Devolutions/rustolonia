//! The element tree: nodes with priority-layered property values, classes,
//! pseudo-classes, visual/logical parents, events and layout state.
//!
//! All nodes live in one arena owned by the UI thread. External callbacks
//! (event handlers, commands, view-model writes) never run while the arena is
//! borrowed: they are either dispatched between borrows or queued as effects.

use crate::binding::Binding;
use crate::geom::*;
use crate::props::{self, p, Prop};
use crate::resources::ResourceDict;
use crate::style::Styles;
use crate::types::{self, Kind, TypeInfo};
use crate::value::*;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    pub index: u32,
    pub generation: u32,
}

impl std::fmt::Debug for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}.{}", self.index, self.generation)
    }
}

impl NodeId {
    /// A stable 64-bit identity for the ABI.
    pub fn to_u64(self) -> u64 {
        (self.generation as u64) << 32 | self.index as u64
    }

    pub fn from_u64(v: u64) -> Self {
        NodeId {
            index: v as u32,
            generation: (v >> 32) as u32,
        }
    }
}

/// Value priority layers, highest first (Avalonia `BindingPriority`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Animation = 0,
    Local = 1,
    StyleTrigger = 2,
    Template = 3,
    Style = 4,
}

pub const LAYERS: usize = 5;

#[derive(Default, Clone)]
pub struct Slot {
    pub values: [Option<Value>; LAYERS],
    /// Local binding expression feeding the `Local` layer.
    pub binding: Option<Rc<Binding>>,
    /// Template binding: the templated parent's property feeding the `Template` layer.
    pub template_binding: Option<Prop>,
    /// `{TemplateBinding ..., Mode=TwoWay}`: a UI-side change goes to the
    /// templated parent's property instead of overriding it here.
    pub template_two_way: bool,
    /// Value last written by the binding (to detect UI-side edits).
    pub binding_value: Option<Value>,
}

impl Slot {
    fn is_empty(&self) -> bool {
        self.values.iter().all(Option::is_none)
            && self.binding.is_none()
            && self.template_binding.is_none()
    }
}

pub type Handler = Rc<dyn Fn(&mut RoutedEvent)>;

#[derive(Clone, Debug, Default)]
pub enum EventArgs {
    #[default]
    None,
    Pointer(PointerArgs),
    Key(KeyArgs),
    Text(String),
    Changed {
        prop: Prop,
        old: Value,
        new: Value,
    },
    Selection {
        added: Vec<Value>,
        removed: Vec<Value>,
    },
    Scroll {
        offset: Point,
        extent: Size,
        viewport: Size,
    },
    Close {
        result: Value,
    },
    /// `Holding`: Avalonia's `HoldingState` (0 started, 1 completed, 2
    /// cancelled).
    Holding(i32),
    /// A window's `Resized`: its new client size and Avalonia's
    /// `WindowResizeReason` (0 unspecified, 1 user).
    Resized {
        client_size: Size,
        reason: i32,
    },
    /// `DragEnter`, `DragOver`, `DragLeave`, `Drop` of a drag between
    /// controls.
    Drag(crate::dnd::DragArgs),
}

#[derive(Clone, Debug, Default)]
pub struct PointerArgs {
    /// Position relative to the window client area.
    pub position: Point,
    pub button: i32,
    pub modifiers: u32,
    pub delta: Point,
    pub click_count: u32,
    pub pointer_id: i64,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

#[derive(Clone, Debug, Default)]
pub struct KeyArgs {
    /// Avalonia `Key` value.
    pub key: i32,
    pub modifiers: u32,
    pub text: Option<String>,
    pub physical_key: i32,
    pub key_symbol: Option<String>,
}

pub mod modifiers {
    pub const ALT: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const SHIFT: u32 = 4;
    pub const META: u32 = 8;
}

pub struct RoutedEvent {
    pub name: Rc<str>,
    pub source: NodeId,
    pub current: NodeId,
    pub handled: bool,
    pub args: EventArgs,
}

/// The realized window of a virtualizing stack panel: its children are items
/// `first..first + children`, of `total`, laid out as if every item were
/// `item_extent` tall where none is realized.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtLayout {
    pub first: usize,
    pub total: usize,
    pub item_extent: f64,
}

/// Per-control runtime state not expressible as properties.
#[derive(Default)]
pub struct ControlState {
    // text editing
    pub caret: usize,
    pub selection_anchor: Option<usize>,
    /// IME composition shown at the caret, not yet committed: its text and
    /// the composition cursor (a byte range in that text).
    pub preedit: Option<(String, Option<(usize, usize)>)>,
    /// A popup root shown in an operating-system window of its own (it
    /// does not fit its window); its owner window does not draw it.
    pub os_popup: bool,
    /// A flyout shown as a `ContextFlyout`: placed at the pointer
    /// (`offset`) whatever its `Placement`.
    pub at_pointer: bool,
    pub scroll_x: f64,
    pub undo: Vec<(String, usize)>,
    pub redo: Vec<(String, usize)>,
    pub caret_visible: bool,
    // scrolling
    pub offset: Point,
    pub extent: Size,
    pub viewport: Size,
    /// Scroll anchoring: registered candidates, and the chosen anchor with
    /// its position in the content at the last arrange.
    pub anchor_candidates: Vec<NodeId>,
    pub anchor: Option<(NodeId, Point)>,
    // items
    pub items_version: u64,
    pub items_source_ptr: usize,
    pub containers: Vec<(Value, NodeId)>,
    pub panel: Option<NodeId>,
    /// Index of the item of `containers[0]` (virtualized items controls).
    pub virt_first: usize,
    /// On a virtualizing panel: which items its children are.
    pub virt: Option<VirtLayout>,
    // content
    pub content_key: Option<Value>,
    pub content_child: Option<NodeId>,
    pub content_generated: bool,
    pub content_template_key: usize,
    pub header_key: Option<Value>,
    pub header_child: Option<NodeId>,
    // template
    pub template_root: Option<NodeId>,
    pub template_key: usize,
    pub parts: HashMap<String, NodeId>,
    /// A page transition is running (carousel).
    pub transitioning: bool,
    /// A pull-to-refresh gesture and where it started.
    pub pulling: bool,
    pub pull_start: Point,
    // dragging
    pub drag_origin: Option<Point>,
    pub drag_start_value: f64,
    // popup
    pub popup: Option<NodeId>,
    // grid splitter / table
    pub column_widths: Vec<f64>,
    pub grid_cols: Vec<f64>,
    pub grid_rows: Vec<f64>,
    /// Arranged offsets of a grid's columns and rows (for `ShowGridLines`).
    pub grid_offsets: (Vec<f64>, Vec<f64>),
    /// A scroll viewer's thumb position while `IsDeferredScrollingEnabled`
    /// holds the content back until the drag ends.
    pub deferred_offset: Option<Point>,
    // generic
    pub flag: bool,
    pub timer: Option<u64>,
}

pub struct Node {
    pub ty: &'static TypeInfo,
    pub kind: Kind,
    pub generation: u32,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub logical_parent: Option<NodeId>,
    pub templated_parent: Option<NodeId>,
    /// Overrides the visual parent for property inheritance and resource lookup
    /// (popups and overlays).
    pub inheritance_parent: Option<NodeId>,
    pub slots: HashMap<Prop, Slot>,
    pub classes: Vec<Rc<str>>,
    pub pseudo: u64,
    pub styles: Option<Rc<RefCell<Styles>>>,
    pub resources: Option<Rc<ResourceDict>>,
    pub name_scope: Option<Rc<RefCell<HashMap<String, NodeId>>>>,
    pub handlers: Vec<(Rc<str>, u64, Handler)>,
    pub state: ControlState,
    // layout
    pub desired: Size,
    pub bounds: Rect,
    pub measure_valid: bool,
    pub arrange_valid: bool,
    pub last_available: Size,
    pub last_final: Rect,
    // bookkeeping
    pub style_dirty: bool,
    pub style_applied: Vec<Prop>,
    /// The properties a style setter's `{TemplateBinding}` binds.
    pub style_template_bound: Vec<Prop>,
    pub external_refs: u32,
    pub window: Option<NodeId>,
    pub is_root: bool,
    pub mark: bool,
}

impl Node {
    fn new(ty: &'static TypeInfo, generation: u32) -> Self {
        Node {
            ty,
            kind: ty.kind,
            generation,
            parent: None,
            children: Vec::new(),
            logical_parent: None,
            templated_parent: None,
            inheritance_parent: None,
            slots: HashMap::new(),
            classes: Vec::new(),
            pseudo: 0,
            styles: None,
            resources: None,
            name_scope: None,
            handlers: Vec::new(),
            state: ControlState::default(),
            desired: Size::default(),
            bounds: Rect::default(),
            measure_valid: false,
            arrange_valid: false,
            last_available: Size::new(-1.0, -1.0),
            last_final: Rect::new(-1.0, -1.0, -1.0, -1.0),
            style_dirty: true,
            style_applied: Vec::new(),
            style_template_bound: Vec::new(),
            external_refs: 0,
            window: None,
            is_root: false,
            mark: false,
        }
    }

    pub fn has_class(&self, c: &str) -> bool {
        self.classes.iter().any(|x| &**x == c)
    }
}

pub struct ThemeState {
    /// "Light" or "Dark".
    pub variant: Rc<str>,
    pub requested: Option<Rc<str>>,
}

pub struct Ui {
    nodes: Vec<Option<Node>>,
    generations: Vec<u32>,
    free: Vec<u32>,
    /// Counts mutable accesses to nodes: an unchanged value means no node
    /// was created, destroyed or written since.
    revision: u64,
    /// The [`Ui::revision`] the controls were last reconciled at.
    pub reconciled_revision: u64,
    pub windows: Vec<NodeId>,
    pub app_styles: Rc<RefCell<Styles>>,
    pub theme_styles: Rc<RefCell<Styles>>,
    pub app_resources: Rc<ResourceDict>,
    pub theme_resources: Rc<ResourceDict>,
    pub theme: ThemeState,
    pub effects: VecDeque<Box<dyn FnOnce()>>,
    pseudo_names: Vec<Rc<str>>,
    next_handler: u64,
    pub any_style_dirty: bool,
    pub bindings_dirty: bool,
    /// Some binding reads a `Bounds` (as a combo box's popup takes the box's
    /// width): layout then re-evaluates bindings when bounds change.
    pub bounds_bindings: bool,
    /// Bounds changed during this layout pass while `bounds_bindings`.
    pub bounds_moved: bool,
    pub last_data_epoch: u64,
    pub render_dirty: bool,
    pub layout_dirty: bool,
    pub created_since_gc: usize,
    /// Property change observers: (node, prop) -> callbacks (ABI change events).
    pub observers: HashMap<(NodeId, Prop), Vec<(u64, Handler)>>,
    pub focus: Option<NodeId>,
    pub hover_path: Vec<NodeId>,
    pub captured: Option<NodeId>,
    pub pressed: Option<NodeId>,
    pub in_binding_update: bool,
    pub pseudo_in_ancestor: u64,
    pub pseudo_in_template: u64,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

/// Runs `f` with exclusive access to the UI arena. Panics on re-entrant use.
pub fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    UI.with(|cell| {
        let mut guard = cell
            .try_borrow_mut()
            .expect("rustolonia-core: re-entrant UI access (a callback ran inside a UI borrow)");
        let ui = guard.get_or_insert_with(Ui::new);
        f(ui)
    })
}

/// Like [`with_ui`] but returns `None` instead of panicking when re-entered.
/// Also `None` while the thread's UI arena is being destroyed.
pub fn try_with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.try_with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let ui = guard.get_or_insert_with(Ui::new);
        Some(f(ui))
    })
    .ok()
    .flatten()
}

/// Takes the UI arena out of the thread, so it can be dropped (with every
/// control and the data they hold) while thread-locals are still alive.
pub fn take_ui() -> Option<Ui> {
    UI.with(|cell| cell.try_borrow_mut().ok().and_then(|mut g| g.take()))
}

/// Queues work to run once the current UI borrow is released.
pub fn defer(effect: impl FnOnce() + 'static) {
    if try_with_ui(|ui| ui.effects.push_back(Box::new(effect))).is_none() {
        // Already inside a borrow: cannot happen for callers that hold `&mut Ui`;
        // they use `Ui::defer` instead.
        unreachable!("defer called during a UI borrow; use Ui::defer");
    }
}

/// Runs all queued effects, outside any UI borrow.
pub fn flush_effects() {
    loop {
        let next = with_ui(|ui| ui.effects.pop_front());
        match next {
            Some(effect) => effect(),
            None => break,
        }
    }
}

pub mod pseudo {
    pub const POINTEROVER: u64 = 1 << 0;
    pub const PRESSED: u64 = 1 << 1;
    pub const DISABLED: u64 = 1 << 2;
    pub const CHECKED: u64 = 1 << 3;
    pub const UNCHECKED: u64 = 1 << 4;
    pub const INDETERMINATE: u64 = 1 << 5;
    pub const SELECTED: u64 = 1 << 6;
    pub const FOCUS: u64 = 1 << 7;
    pub const FOCUS_WITHIN: u64 = 1 << 8;
    pub const FOCUS_VISIBLE: u64 = 1 << 9;
    pub const EXPANDED: u64 = 1 << 10;
    pub const EMPTY: u64 = 1 << 11;
    pub const OPEN: u64 = 1 << 12;
    pub const VERTICAL: u64 = 1 << 13;
    pub const HORIZONTAL: u64 = 1 << 14;
    pub const ERROR: u64 = 1 << 15;
    pub const READONLY: u64 = 1 << 16;
    pub const DROPDOWNOPEN: u64 = 1 << 17;
    pub const ACTIVE: u64 = 1 << 18;
    pub const SUBMENUOPEN: u64 = 1 << 19;
    pub const PLACEHOLDER: u64 = 1 << 20;
    pub const NAMES: &[&str] = &[
        "pointerover",
        "pressed",
        "disabled",
        "checked",
        "unchecked",
        "indeterminate",
        "selected",
        "focus",
        "focus-within",
        "focus-visible",
        "expanded",
        "empty",
        "open",
        "vertical",
        "horizontal",
        "error",
        "readonly",
        "dropdownopen",
        "active",
        "submenuopen",
        "placeholder",
    ];
}

impl Ui {
    fn new() -> Self {
        Ui {
            nodes: Vec::new(),
            generations: Vec::new(),
            free: Vec::new(),
            revision: 0,
            reconciled_revision: u64::MAX,
            windows: Vec::new(),
            app_styles: Rc::new(RefCell::new(Styles::default())),
            theme_styles: Rc::new(RefCell::new(Styles::default())),
            app_resources: Rc::new(ResourceDict::default()),
            theme_resources: Rc::new(ResourceDict::default()),
            theme: ThemeState {
                variant: Rc::from(crate::platform::system_theme_variant()),
                requested: None,
            },
            effects: VecDeque::new(),
            pseudo_names: pseudo::NAMES.iter().map(|n| Rc::from(*n)).collect(),
            next_handler: 1,
            any_style_dirty: true,
            bindings_dirty: true,
            bounds_bindings: false,
            bounds_moved: false,
            last_data_epoch: 0,
            render_dirty: true,
            layout_dirty: true,
            created_since_gc: 0,
            observers: HashMap::new(),
            focus: None,
            hover_path: Vec::new(),
            captured: None,
            pressed: None,
            in_binding_update: false,
            pseudo_in_ancestor: 0,
            pseudo_in_template: 0,
        }
    }

    pub fn defer(&mut self, effect: impl FnOnce() + 'static) {
        self.effects.push_back(Box::new(effect));
    }

    pub fn next_id(&mut self) -> u64 {
        let id = self.next_handler;
        self.next_handler += 1;
        id
    }

    // ----- arena -----------------------------------------------------------

    pub fn create(&mut self, type_name: &str) -> NodeId {
        self.create_type(types::get(type_name))
    }

    pub fn create_type(&mut self, ty: &'static TypeInfo) -> NodeId {
        self.created_since_gc += 1;
        let index = if let Some(i) = self.free.pop() {
            i
        } else {
            self.nodes.push(None);
            self.generations.push(0);
            (self.nodes.len() - 1) as u32
        };
        let generation = self.generations[index as usize].wrapping_add(1);
        self.generations[index as usize] = generation;
        self.nodes[index as usize] = Some(Node::new(ty, generation));
        self.revision += 1;
        let id = NodeId { index, generation };
        crate::controls::on_created(self, id);
        id
    }

    pub fn exists(&self, id: NodeId) -> bool {
        self.nodes
            .get(id.index as usize)
            .and_then(Option::as_ref)
            .is_some_and(|n| n.generation == id.generation)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        match self.nodes.get(id.index as usize).and_then(Option::as_ref) {
            Some(n) if n.generation == id.generation => n,
            _ => panic!("stale node id {id:?}"),
        }
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        self.revision += 1;
        match self
            .nodes
            .get_mut(id.index as usize)
            .and_then(Option::as_mut)
        {
            Some(n) if n.generation == id.generation => n,
            _ => panic!("stale node id {id:?}"),
        }
    }

    pub fn try_node(&self, id: NodeId) -> Option<&Node> {
        self.nodes
            .get(id.index as usize)
            .and_then(Option::as_ref)
            .filter(|n| n.generation == id.generation)
    }

    pub fn try_node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.revision += 1;
        self.nodes
            .get_mut(id.index as usize)
            .and_then(Option::as_mut)
            .filter(|n| n.generation == id.generation)
    }

    pub fn all_ids(&self) -> Vec<NodeId> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                n.as_ref().map(|n| NodeId {
                    index: i as u32,
                    generation: n.generation,
                })
            })
            .collect()
    }

    pub fn kind(&self, id: NodeId) -> Kind {
        self.node(id).kind
    }

    pub fn type_name(&self, id: NodeId) -> &'static str {
        self.node(id).ty.name
    }

    /// Frees a node and its visual subtree (template parts and children).
    pub fn destroy(&mut self, id: NodeId) {
        if !self.exists(id) {
            return;
        }
        self.detach(id);
        // A node the application still references stays usable, like a
        // managed control removed from its parent; collection frees it once
        // the last reference goes.
        if self.node(id).external_refs > 0 {
            return;
        }
        self.free_subtree(id);
    }

    fn free_subtree(&mut self, id: NodeId) {
        let Some(node) = self.try_node(id) else {
            return;
        };

        let children = node.children.clone();
        for child in children {
            if let Some(c) = self.try_node_mut(child) {
                c.parent = None;
            }
            // Children with external references outlive their parent.
            if self.try_node(child).is_some_and(|c| c.external_refs == 0) {
                self.free_subtree(child);
            }
        }
        self.observers.retain(|(n, _), _| *n != id);
        if self.focus == Some(id) {
            self.focus = None;
        }
        self.hover_path.retain(|n| *n != id);
        crate::pixel::forget(id);
        crate::anim::forget(id);
        if self.captured == Some(id) {
            self.captured = None;
        }
        if self.pressed == Some(id) {
            self.pressed = None;
        }
        self.nodes[id.index as usize] = None;
        self.revision += 1;
        self.free.push(id.index);
    }

    // ----- tree structure ----------------------------------------------------

    /// Adds a visual child (and, unless `template` parts are being built, a
    /// logical child).
    pub fn add_child(&mut self, parent: NodeId, child: NodeId) {
        let len = self.node(parent).children.len();
        self.insert_child(parent, len, child);
    }

    pub fn insert_child(&mut self, parent: NodeId, index: usize, child: NodeId) {
        if self.node(child).parent.is_some() {
            self.detach(child);
        }
        let children = &mut self.node_mut(parent).children;
        let index = index.min(children.len());
        children.insert(index, child);
        // A window is the root of its visual tree from its creation, shown
        // or not.
        let p = self.node(parent);
        let window = p
            .window
            .or_else(|| (p.is_root && p.kind == Kind::Window).then_some(parent));
        {
            let c = self.node_mut(child);
            c.parent = Some(parent);
            if c.logical_parent.is_none() {
                c.logical_parent = Some(parent);
            }
        }
        self.set_window_recursive(child, window);
        self.mark_subtree_style_dirty(child);
        self.invalidate_measure(parent);
        self.bindings_dirty = true;
    }

    /// Removes `child` from its visual parent without destroying it.
    pub fn detach(&mut self, child: NodeId) {
        let Some(parent) = self.try_node(child).and_then(|n| n.parent) else {
            return;
        };
        if let Some(p) = self.try_node_mut(parent) {
            p.children.retain(|c| *c != child);
        }
        {
            let c = self.node_mut(child);
            c.parent = None;
            if c.logical_parent == Some(parent) {
                c.logical_parent = None;
            }
        }
        self.set_window_recursive(child, None);
        if self.exists(parent) {
            self.invalidate_measure(parent);
        }
        // Clear transient input state below the removed subtree.
        let removed: Vec<NodeId> = self
            .hover_path
            .iter()
            .copied()
            .filter(|n| self.is_ancestor_or_self(child, *n))
            .collect();
        for n in removed {
            self.hover_path.retain(|x| *x != n);
            if let Some(node) = self.try_node_mut(n) {
                node.pseudo &= !pseudo::POINTEROVER;
            }
        }
        if let Some(f) = self.focus {
            if self.is_ancestor_or_self(child, f) {
                self.focus = None;
                if let Some(node) = self.try_node_mut(f) {
                    node.pseudo &= !(pseudo::FOCUS | pseudo::FOCUS_VISIBLE);
                }
            }
        }
        if let Some(c) = self.captured {
            if self.is_ancestor_or_self(child, c) {
                self.captured = None;
            }
        }
        self.bindings_dirty = true;
        self.render_dirty = true;
    }

    /// Moves a subtree into `window` (or out of any window), raising what
    /// Avalonia raises as controls join or leave a visual tree: detached
    /// controls get `DetachedFromVisualTree` and `DetachedFromLogicalTree`
    /// (and `Unloaded` when their window had loaded), attached ones the
    /// `AttachedTo...` events (and `Loaded` when their window has), parents
    /// before children.
    fn set_window_recursive(&mut self, id: NodeId, window: Option<NodeId>) {
        let mut stack = vec![id];
        let mut moved = Vec::new();
        while let Some(n) = stack.pop() {
            let node = self.node_mut(n);
            if node.is_root {
                continue;
            }
            let old = node.window;
            node.window = window;
            node.measure_valid = false;
            stack.extend(node.children.iter().rev().copied());
            if old != window {
                moved.push((n, old));
            }
        }
        for &(n, old) in &moved {
            if let Some(old) = old {
                self.raise(n, "DetachedFromVisualTree", EventArgs::None);
                self.raise(n, "DetachedFromLogicalTree", EventArgs::None);
                if crate::platform::is_window_loaded(old) {
                    self.raise(n, "Unloaded", EventArgs::None);
                }
            }
        }
        if let Some(window) = window {
            let loaded = crate::platform::is_window_loaded(window);
            for &(n, _) in &moved {
                self.raise(n, "AttachedToVisualTree", EventArgs::None);
                self.raise(n, "AttachedToLogicalTree", EventArgs::None);
                if loaded {
                    self.raise(n, "Loaded", EventArgs::None);
                }
            }
        }
    }

    /// Raises `event` on `id` and every control below it, parents first:
    /// `Loaded` as a window opens, `Unloaded` as it closes.
    pub fn raise_subtree(&mut self, id: NodeId, event: &str) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let Some(node) = self.try_node(n) else {
                continue;
            };
            stack.extend(node.children.iter().rev().copied());
            self.raise(n, event, EventArgs::None);
        }
    }

    /// Raises `LayoutUpdated` on every control in `window` that handles it,
    /// after a layout pass there.
    pub fn raise_layout_updated(&mut self, window: NodeId) {
        let targets: Vec<NodeId> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, n)| {
                let n = n.as_ref()?;
                let id = NodeId {
                    index: index as u32,
                    generation: n.generation,
                };
                ((id == window || n.window == Some(window))
                    && n.handlers.iter().any(|(e, _, _)| &**e == "LayoutUpdated"))
                .then_some(id)
            })
            .collect();
        for n in targets {
            self.raise(n, "LayoutUpdated", EventArgs::None);
        }
    }

    pub fn clear_children(&mut self, parent: NodeId) {
        let children = self.node(parent).children.clone();
        for c in children {
            self.detach(c);
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.try_node(id).and_then(|n| n.parent)
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.node(id).children
    }

    /// Parent used for inheritance and resource lookup.
    pub fn inheritance_parent(&self, id: NodeId) -> Option<NodeId> {
        let n = self.try_node(id)?;
        n.inheritance_parent.or(n.parent).or(n.logical_parent)
    }

    pub fn logical_parent(&self, id: NodeId) -> Option<NodeId> {
        let n = self.try_node(id)?;
        n.logical_parent.or(n.inheritance_parent)
    }

    pub fn is_ancestor_or_self(&self, ancestor: NodeId, mut node: NodeId) -> bool {
        loop {
            if node == ancestor {
                return true;
            }
            match self
                .try_node(node)
                .and_then(|n| n.parent.or(n.inheritance_parent))
            {
                Some(p) => node = p,
                None => return false,
            }
        }
    }

    pub fn ancestors(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut cur = self.inheritance_parent(id);
        while let Some(c) = cur {
            out.push(c);
            cur = self.inheritance_parent(c);
        }
        out
    }

    pub fn window_of(&self, id: NodeId) -> Option<NodeId> {
        let n = self.try_node(id)?;
        if n.is_root {
            return Some(id);
        }
        n.window
    }

    /// The nearest ancestor-or-self whose type is `type_name` (or derives from it).
    pub fn find_ancestor(&self, id: NodeId, type_name: &str, level: usize) -> Option<NodeId> {
        let mut count = 0;
        let mut cur = self.inheritance_parent(id);
        while let Some(c) = cur {
            if types::is_a(self.node(c).ty, type_name) {
                count += 1;
                if count >= level.max(1) {
                    return Some(c);
                }
            }
            cur = self.inheritance_parent(c);
        }
        None
    }

    // ----- names -----------------------------------------------------------

    pub fn set_name_scope(&mut self, id: NodeId) -> Rc<RefCell<HashMap<String, NodeId>>> {
        let scope = Rc::new(RefCell::new(HashMap::new()));
        self.node_mut(id).name_scope = Some(scope.clone());
        scope
    }

    /// Finds the nearest name scope enclosing `id`.
    pub fn name_scope_of(&self, id: NodeId) -> Option<Rc<RefCell<HashMap<String, NodeId>>>> {
        let mut cur = Some(id);
        while let Some(c) = cur {
            let n = self.try_node(c)?;
            if let Some(scope) = &n.name_scope {
                return Some(scope.clone());
            }
            cur = n.logical_parent.or(n.parent).or(n.inheritance_parent);
        }
        None
    }

    pub fn find_name(&self, from: NodeId, name: &str) -> Option<NodeId> {
        let mut cur = Some(from);
        while let Some(c) = cur {
            let n = self.try_node(c)?;
            if let Some(scope) = &n.name_scope {
                if let Some(found) = scope.borrow().get(name) {
                    if self.exists(*found) {
                        return Some(*found);
                    }
                }
            }
            cur = n
                .logical_parent
                .or(n.parent)
                .or(n.inheritance_parent)
                .or(n.templated_parent);
        }
        // Fall back to a search of the window.
        let window = self.window_of(from)?;
        self.find_descendant(window, |ui, n| ui.name_of(n).as_deref() == Some(name))
    }

    pub fn find_descendant(
        &self,
        root: NodeId,
        pred: impl Fn(&Ui, NodeId) -> bool,
    ) -> Option<NodeId> {
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            if pred(self, n) {
                return Some(n);
            }
            if let Some(node) = self.try_node(n) {
                stack.extend(node.children.iter().rev().copied());
            }
        }
        None
    }

    pub fn name_of(&self, id: NodeId) -> Option<Rc<str>> {
        match self.get_local(id, p::NAME) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    pub fn register_name(&mut self, id: NodeId, name: &str) {
        self.set(id, p::NAME, Value::str(name));
        if let Some(scope) = self.name_scope_of(id) {
            scope.borrow_mut().insert(name.to_string(), id);
        }
    }

    /// The template part named `name` of the templated control `owner`.
    pub fn template_part(&self, owner: NodeId, name: &str) -> Option<NodeId> {
        self.node(owner)
            .state
            .parts
            .get(name)
            .copied()
            .filter(|p| self.exists(*p))
    }

    // ----- properties -------------------------------------------------------

    pub fn get_local(&self, id: NodeId, prop: Prop) -> Option<Value> {
        self.try_node(id)?.slots.get(&prop)?.values[Layer::Local as usize].clone()
    }

    pub fn has_local(&self, id: NodeId, prop: Prop) -> bool {
        self.try_node(id)
            .and_then(|n| n.slots.get(&prop))
            .is_some_and(|s| s.values[Layer::Local as usize].is_some() || s.binding.is_some())
    }

    /// The value set on `id` itself (any layer), without inheritance or defaults.
    pub fn get_set_value(&self, id: NodeId, prop: Prop) -> Option<Value> {
        let node = self.try_node(id)?;
        let slot = node.slots.get(&prop)?;
        for (i, v) in slot.values.iter().enumerate() {
            if i == Layer::Template as usize {
                if let Some(v) = v {
                    return Some(v.clone());
                }
                if let Some(src) = slot.template_binding {
                    if let Some(tp) = node.templated_parent {
                        if self.exists(tp) {
                            return Some(self.get(tp, src));
                        }
                    }
                }
                continue;
            }
            if let Some(v) = v {
                return Some(v.clone());
            }
        }
        None
    }

    /// The value `prop` would have without animations: what a transition
    /// animates toward.
    pub fn get_base(&self, id: NodeId, prop: Prop) -> Value {
        let animated = self
            .try_node(id)
            .and_then(|n| n.slots.get(&prop))
            .and_then(|s| s.values[Layer::Animation as usize].clone());
        let Some(_) = animated else {
            return self.get(id, prop);
        };
        // Evaluate with the animation layer skipped.
        let node = self.node(id);
        let slot = &node.slots[&prop];
        for (i, v) in slot.values.iter().enumerate().skip(1) {
            if i == Layer::Template as usize {
                if let Some(v) = v {
                    return v.clone();
                }
                if let (Some(src), Some(tp)) = (slot.template_binding, node.templated_parent) {
                    if self.exists(tp) {
                        return self.get(tp, src);
                    }
                }
                continue;
            }
            if let Some(v) = v {
                return v.clone();
            }
        }
        if props::inherits(prop) {
            let mut cur = self.inheritance_parent(id);
            while let Some(c) = cur {
                if let Some(v) = self.get_set_value(c, prop) {
                    return v;
                }
                cur = self.inheritance_parent(c);
            }
        }
        crate::controls::type_default(node.ty.name, prop)
            .or_else(|| crate::controls::kind_default(node.kind, prop))
            .unwrap_or_else(|| props::default_value(prop))
    }

    /// The effective value of `prop` on `id`.
    pub fn get(&self, id: NodeId, prop: Prop) -> Value {
        if let Some(v) = self.get_set_value(id, prop) {
            return v;
        }
        if props::inherits(prop) {
            let mut cur = self.inheritance_parent(id);
            while let Some(c) = cur {
                if let Some(v) = self.get_set_value(c, prop) {
                    return v;
                }
                cur = self.inheritance_parent(c);
            }
        }
        if let Some(n) = self.try_node(id) {
            if let Some(v) = crate::controls::lineage_default(n.ty, prop)
                .or_else(|| crate::controls::type_default(n.ty.name, prop))
                .or_else(|| crate::controls::kind_default(n.kind, prop))
            {
                return v;
            }
        }
        props::default_value(prop)
    }

    pub fn get_f64(&self, id: NodeId, prop: Prop) -> f64 {
        self.get(id, prop).as_f64().unwrap_or(f64::NAN)
    }

    pub fn get_bool(&self, id: NodeId, prop: Prop) -> bool {
        self.get(id, prop).as_bool().unwrap_or(false)
    }

    pub fn get_i64(&self, id: NodeId, prop: Prop) -> i64 {
        self.get(id, prop).as_i64().unwrap_or(0)
    }

    pub fn get_string(&self, id: NodeId, prop: Prop) -> String {
        self.get(id, prop).display_string()
    }

    pub fn get_brush(&self, id: NodeId, prop: Prop) -> Option<Brush> {
        self.get(id, prop).as_brush()
    }

    pub fn get_thickness(&self, id: NodeId, prop: Prop) -> Thickness {
        self.get(id, prop).as_thickness().unwrap_or_default()
    }

    pub fn get_corner_radius(&self, id: NodeId, prop: Prop) -> CornerRadius {
        self.get(id, prop).as_corner_radius().unwrap_or_default()
    }

    /// Sets the local value.
    pub fn set(&mut self, id: NodeId, prop: Prop, value: impl Into<Value>) {
        self.set_layer(id, prop, Layer::Local, Some(value.into()));
    }

    /// Sets the local value as a user edit: also writes through a two-way binding.
    pub fn set_from_ui(&mut self, id: NodeId, prop: Prop, value: impl Into<Value>) {
        let value = value.into();
        let two_way = self.try_node(id).and_then(|n| {
            let slot = n.slots.get(&prop)?;
            let local = slot.values[Layer::Local as usize].is_some() || slot.binding.is_some();
            let tp = n.templated_parent.filter(|tp| self.exists(*tp));
            (slot.template_two_way && !local)
                .then_some(())
                .and(tp.zip(slot.template_binding))
        });
        if let Some((tp, source)) = two_way {
            self.set_from_ui(tp, source, value);
            return;
        }
        self.set_layer(id, prop, Layer::Local, Some(value.clone()));
        crate::binding::write_back(self, id, prop, value);
    }

    pub fn clear(&mut self, id: NodeId, prop: Prop) {
        if let Some(node) = self.try_node_mut(id) {
            if let Some(slot) = node.slots.get_mut(&prop) {
                slot.binding = None;
                slot.binding_value = None;
            }
        }
        self.set_layer(id, prop, Layer::Local, None);
    }

    pub fn set_layer(&mut self, id: NodeId, prop: Prop, layer: Layer, value: Option<Value>) {
        if !self.exists(id) {
            return;
        }
        let value = value.map(|v| props::coerce(prop, v));
        let old = self.get(id, prop);
        let transitions = layer != Layer::Animation
            && !crate::anim::applying()
            && self
                .try_node(id)
                .is_some_and(|n| n.slots.contains_key(&p::TRANSITIONS));
        {
            let node = self.node_mut(id);
            let slot = node.slots.entry(prop).or_default();
            slot.values[layer as usize] = value;
            if slot.is_empty() {
                node.slots.remove(&prop);
            }
        }
        if transitions {
            crate::anim::on_base_value_changed(self, id, prop, &old);
        }
        let new = self.get(id, prop);
        if !old.same(&new) {
            self.on_changed(id, prop, old, new);
        }
    }

    pub fn set_template_binding(&mut self, id: NodeId, prop: Prop, source: Prop) {
        self.set_template_binding_mode(id, prop, source, false);
    }

    /// A template binding; `two_way` sends UI-side changes back to the
    /// templated parent (`Mode=TwoWay`).
    pub fn set_template_binding_mode(
        &mut self,
        id: NodeId,
        prop: Prop,
        source: Prop,
        two_way: bool,
    ) {
        let old = self.get(id, prop);
        let slot = self.node_mut(id).slots.entry(prop).or_default();
        slot.template_binding = Some(source);
        slot.template_two_way = two_way;
        let new = self.get(id, prop);
        if !old.same(&new) {
            self.on_changed(id, prop, old, new);
        }
    }

    /// Removes the template binding of `prop` on `id`.
    pub fn clear_template_binding(&mut self, id: NodeId, prop: Prop) {
        let bound = self
            .try_node(id)
            .and_then(|n| n.slots.get(&prop))
            .is_some_and(|s| s.template_binding.is_some());
        if !bound {
            return;
        }
        let old = self.get(id, prop);
        if let Some(slot) = self.node_mut(id).slots.get_mut(&prop) {
            slot.template_binding = None;
            slot.template_two_way = false;
        }
        let new = self.get(id, prop);
        if !old.same(&new) {
            self.on_changed(id, prop, old, new);
        }
    }

    pub fn set_binding(&mut self, id: NodeId, prop: Prop, binding: Rc<Binding>) {
        if !self.exists(id) {
            return;
        }
        if binding
            .path
            .segments
            .first()
            .is_some_and(|s| matches!(s, crate::binding::Segment::Member(m) if &**m == "Bounds"))
        {
            self.bounds_bindings = true;
        }
        let slot = self.node_mut(id).slots.entry(prop).or_default();
        slot.binding = Some(binding);
        slot.binding_value = None;
        self.bindings_dirty = true;
        crate::binding::evaluate_one(self, id, prop);
    }

    pub fn binding_of(&self, id: NodeId, prop: Prop) -> Option<Rc<Binding>> {
        self.try_node(id)?.slots.get(&prop)?.binding.clone()
    }

    /// Called whenever an effective value changes.
    pub fn on_changed(&mut self, id: NodeId, prop: Prop, old: Value, new: Value) {
        self.render_dirty = true;
        if !is_render_only(prop) {
            self.invalidate_measure(id);
            if props::inherits(prop) {
                self.invalidate_subtree_measure(id);
            }
        }
        if prop == p::DATA_CONTEXT || prop == p::CLASSES {
            self.bindings_dirty = true;
        }
        if props::inherits(prop) || is_template_source(prop) {
            // Template parts and descendants may read this value lazily.
            self.render_dirty = true;
        }
        crate::controls::on_property_changed(self, id, prop, &old, &new);
        if let Some(observers) = self.observers.get(&(id, prop)) {
            let observers: Vec<Handler> = observers.iter().map(|(_, h)| h.clone()).collect();
            for handler in observers {
                let (old, new) = (old.clone(), new.clone());
                self.defer(move || {
                    let mut e = RoutedEvent {
                        name: Rc::from("PropertyChanged"),
                        source: id,
                        current: id,
                        handled: false,
                        args: EventArgs::Changed { prop, old, new },
                    };
                    handler(&mut e);
                });
            }
        }
        // Dependent template bindings of templated children: template
        // bindings are read lazily, and `{Binding RelativeSource=
        // {RelativeSource TemplatedParent}}` (such as a text box's
        // placeholder reading its `Text`) is evaluated again.
        if self
            .try_node(id)
            .is_some_and(|n| n.state.template_root.is_some())
        {
            self.invalidate_subtree_measure(id);
            if !is_render_only(prop) {
                self.bindings_dirty = true;
            }
        }
    }

    pub fn observe(&mut self, id: NodeId, prop: Prop, handler: Handler) -> u64 {
        let token = self.next_id();
        self.observers
            .entry((id, prop))
            .or_default()
            .push((token, handler));
        token
    }

    pub fn unobserve(&mut self, token: u64) {
        for list in self.observers.values_mut() {
            list.retain(|(t, _)| *t != token);
        }
        self.observers.retain(|_, l| !l.is_empty());
    }

    // ----- classes & pseudo-classes -----------------------------------------

    pub fn add_class(&mut self, id: NodeId, class: &str) {
        if self.node(id).has_class(class) {
            return;
        }
        self.node_mut(id).classes.push(Rc::from(class));
        self.mark_subtree_style_dirty(id);
    }

    pub fn remove_class(&mut self, id: NodeId, class: &str) {
        let node = self.node_mut(id);
        let before = node.classes.len();
        node.classes.retain(|c| &**c != class);
        if node.classes.len() != before {
            self.mark_subtree_style_dirty(id);
        }
    }

    pub fn set_classes(&mut self, id: NodeId, classes: Vec<String>) {
        self.node_mut(id).classes = classes.into_iter().map(|c| Rc::from(c.as_str())).collect();
        self.mark_subtree_style_dirty(id);
    }

    pub fn pseudo_bit(&mut self, name: &str) -> u64 {
        if let Some(i) = self.pseudo_names.iter().position(|n| &**n == name) {
            return 1 << i;
        }
        if self.pseudo_names.len() >= 64 {
            return 1 << 63;
        }
        self.pseudo_names.push(Rc::from(name));
        1 << (self.pseudo_names.len() - 1)
    }

    /// The pseudo-classes set on `id`, without the leading `:`.
    pub fn pseudo_classes(&self, id: NodeId) -> Vec<Rc<str>> {
        let bits = self.try_node(id).map_or(0, |n| n.pseudo);
        self.pseudo_names
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & (1u64 << i) != 0)
            .map(|(_, name)| name.clone())
            .collect()
    }

    pub fn pseudo_bit_lookup(&self, name: &str) -> Option<u64> {
        self.pseudo_names
            .iter()
            .position(|n| &**n == name)
            .map(|i| 1 << i)
    }

    pub fn has_pseudo(&self, id: NodeId, bit: u64) -> bool {
        self.try_node(id).is_some_and(|n| n.pseudo & bit != 0)
    }

    pub fn set_pseudo(&mut self, id: NodeId, bit: u64, on: bool) {
        if self
            .try_node(id)
            .is_none_or(|n| (n.pseudo & bit != 0) == on)
        {
            return;
        }
        let Some(node) = self.try_node_mut(id) else {
            return;
        };
        let before = node.pseudo;
        if on {
            node.pseudo |= bit;
        } else {
            node.pseudo &= !bit;
        }
        if node.pseudo != before {
            node.style_dirty = true;
            self.any_style_dirty = true;
            self.render_dirty = true;
            if self.pseudo_in_ancestor & bit != 0 {
                self.mark_subtree_style_dirty(id);
            } else if self.pseudo_in_template & bit != 0 {
                self.mark_template_style_dirty(id);
            }
        }
    }

    pub fn mark_subtree_style_dirty(&mut self, id: NodeId) {
        self.any_style_dirty = true;
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(node) = self.try_node_mut(n) {
                node.style_dirty = true;
                stack.extend(node.children.iter().copied());
            }
        }
    }

    fn mark_template_style_dirty(&mut self, owner: NodeId) {
        self.any_style_dirty = true;
        let mut stack = vec![owner];
        while let Some(n) = stack.pop() {
            if let Some(node) = self.try_node_mut(n) {
                if n == owner || node.templated_parent == Some(owner) {
                    node.style_dirty = true;
                    stack.extend(node.children.iter().copied());
                }
            }
        }
    }

    pub fn mark_all_style_dirty(&mut self) {
        self.any_style_dirty = true;
        for n in self.nodes.iter_mut().flatten() {
            n.style_dirty = true;
        }
        self.bindings_dirty = true;
        self.render_dirty = true;
    }

    // ----- layout invalidation ----------------------------------------------

    pub fn invalidate_measure(&mut self, id: NodeId) {
        self.layout_dirty = true;
        self.render_dirty = true;
        // An inline is laid out by the text block that holds it.
        if self.try_node(id).is_some_and(|n| n.kind == Kind::Inline) {
            if let Some(host) = crate::controls::inlines::host_of(self, id) {
                self.invalidate_measure(host);
            }
            return;
        }
        let mut cur = Some(id);
        while let Some(c) = cur {
            let Some(node) = self.try_node_mut(c) else {
                break;
            };
            node.measure_valid = false;
            node.arrange_valid = false;
            cur = node.parent;
        }
    }

    pub fn invalidate_arrange(&mut self, id: NodeId) {
        self.layout_dirty = true;
        self.render_dirty = true;
        let mut cur = Some(id);
        while let Some(c) = cur {
            let Some(node) = self.try_node_mut(c) else {
                break;
            };
            node.arrange_valid = false;
            cur = node.parent;
        }
    }

    pub fn invalidate_subtree_measure(&mut self, id: NodeId) {
        self.invalidate_measure(id);
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(node) = self.try_node_mut(n) {
                node.measure_valid = false;
                node.arrange_valid = false;
                stack.extend(node.children.iter().copied());
            }
        }
    }

    pub fn invalidate_all_layout(&mut self) {
        for n in self.nodes.iter_mut().flatten() {
            n.measure_valid = false;
            n.arrange_valid = false;
        }
        self.layout_dirty = true;
        self.render_dirty = true;
    }

    // ----- events ------------------------------------------------------------

    pub fn add_handler(&mut self, id: NodeId, event: &str, handler: Handler) -> u64 {
        let token = self.next_id();
        self.node_mut(id)
            .handlers
            .push((Rc::from(event), token, handler));
        token
    }

    pub fn remove_handler(&mut self, id: NodeId, token: u64) {
        if let Some(n) = self.try_node_mut(id) {
            n.handlers.retain(|(_, t, _)| *t != token);
        }
    }

    pub fn handlers_for(&self, id: NodeId, event: &str) -> Vec<Handler> {
        self.try_node(id)
            .map(|n| {
                n.handlers
                    .iter()
                    .filter(|(e, _, _)| &**e == event)
                    .map(|(_, _, h)| h.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Queues a direct (non-routed) event on `id`.
    pub fn raise(&mut self, id: NodeId, event: &str, args: EventArgs) {
        let handlers = self.handlers_for(id, event);
        if handlers.is_empty() {
            return;
        }
        let name: Rc<str> = Rc::from(event);
        self.defer(move || {
            let mut e = RoutedEvent {
                name,
                source: id,
                current: id,
                handled: false,
                args,
            };
            for h in handlers {
                h(&mut e);
            }
        });
    }

    /// Raises a cancelable event: `then` runs once its handlers have, with
    /// whether one marked it handled (cancelled). Without handlers `then`
    /// runs now.
    pub fn raise_then(
        &mut self,
        id: NodeId,
        event: &str,
        args: EventArgs,
        then: impl FnOnce(&mut Ui, bool) + 'static,
    ) {
        let handlers = self.handlers_for(id, event);
        if handlers.is_empty() {
            then(self, false);
            return;
        }
        let name: Rc<str> = Rc::from(event);
        self.defer(move || {
            let mut e = RoutedEvent {
                name,
                source: id,
                current: id,
                handled: false,
                args,
            };
            for h in handlers {
                h(&mut e);
            }
            let cancelled = e.handled;
            with_ui(|ui| then(ui, cancelled));
        });
    }

    /// Queues a bubbling event from `id` up its ancestors.
    pub fn raise_bubbling(&mut self, id: NodeId, event: &str, args: EventArgs) {
        self.raise_bubbling_to(id, event, args, None);
    }

    /// Like [`Ui::raise_bubbling`], but the event is handled at `last` (a
    /// control whose own class handling marks it handled, as a button does
    /// with a press): ancestors above it do not see it.
    pub fn raise_bubbling_to(
        &mut self,
        id: NodeId,
        event: &str,
        args: EventArgs,
        last: Option<NodeId>,
    ) {
        let mut route = vec![id];
        route.extend(self.ancestors(id));
        if let Some(i) = last.and_then(|l| route.iter().position(|n| *n == l)) {
            route.truncate(i + 1);
        }
        let route: Vec<(NodeId, Vec<Handler>)> = route
            .into_iter()
            .map(|n| (n, self.handlers_for(n, event)))
            .filter(|(_, h)| !h.is_empty())
            .collect();
        if route.is_empty() {
            return;
        }
        let name: Rc<str> = Rc::from(event);
        self.defer(move || {
            let mut e = RoutedEvent {
                name,
                source: id,
                current: id,
                handled: false,
                args,
            };
            for (node, handlers) in route {
                e.current = node;
                for h in handlers {
                    h(&mut e);
                }
                if e.handled {
                    break;
                }
            }
        });
    }

    // ----- garbage collection -----------------------------------------------

    /// Frees nodes unreachable from windows, external references and values.
    pub fn collect_garbage(&mut self) {
        for n in self.nodes.iter_mut().flatten() {
            n.mark = false;
        }
        let mut stack: Vec<NodeId> = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if let Some(n) = n {
                if n.is_root || n.external_refs > 0 || n.parent.is_some() {
                    stack.push(NodeId {
                        index: i as u32,
                        generation: n.generation,
                    });
                }
            }
        }
        // Nodes held only by application resources.
        collect_resource_nodes(&self.app_resources, &mut stack);
        // Nodes with a parent are only roots if the parent chain is alive; be
        // conservative and keep them, then sweep orphans only.
        while let Some(id) = stack.pop() {
            let Some(node) = self.try_node_mut(id) else {
                continue;
            };
            if node.mark {
                continue;
            }
            node.mark = true;
            let mut next: Vec<NodeId> = node.children.clone();
            for slot in node.slots.values() {
                for v in slot.values.iter().flatten() {
                    collect_nodes(v, &mut next);
                }
            }
            if let Some(res) = &node.resources {
                collect_resource_nodes(res, &mut next);
            }
            next.extend(node.state.containers.iter().map(|(_, n)| *n));
            next.extend(node.state.content_child);
            next.extend(node.state.header_child);
            next.extend(node.state.template_root);
            next.extend(node.state.popup);
            next.extend(node.state.panel);
            stack.extend(next);
        }
        let dead: Vec<u32> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match n {
                Some(n) if !n.mark => Some(i as u32),
                _ => None,
            })
            .collect();
        for index in dead {
            // An earlier dead node may have freed this one with its subtree.
            let Some(generation) = self.nodes[index as usize].as_ref().map(|n| n.generation) else {
                continue;
            };
            // Its unreferenced children go with it, as `destroy` does.
            self.free_subtree(NodeId { index, generation });
        }
        self.created_since_gc = 0;
    }

    /// See the `revision` field.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn node_count(&self) -> usize {
        self.nodes.iter().flatten().count()
    }
}

/// Nodes a property value refers to, directly or as list items.
fn collect_nodes(v: &Value, out: &mut Vec<NodeId>) {
    match v {
        Value::Node(n) => out.push(*n),
        Value::List(l) => {
            for i in 0..l.len() {
                if let Value::Node(n) = l.get(i) {
                    out.push(n);
                }
            }
        }
        _ => {}
    }
}

fn collect_resource_nodes(res: &crate::resources::ResourceDict, out: &mut Vec<NodeId>) {
    for v in res.map.borrow().values() {
        collect_nodes(v, out);
    }
    for m in res.merged.borrow().iter() {
        collect_resource_nodes(m, out);
    }
    for t in res.themes.borrow().values() {
        collect_resource_nodes(t, out);
    }
}

fn is_render_only(prop: Prop) -> bool {
    matches!(
        prop,
        p::BACKGROUND
            | p::BORDER_BRUSH
            | p::FOREGROUND
            | p::OPACITY
            | p::FILL
            | p::STROKE
            | p::IS_POINTER_OVER
            | p::IS_FOCUSED
            | p::CARET_BRUSH
            | p::SELECTION_BRUSH
            | p::RENDER_TRANSFORM
            | p::CURSOR
            | p::TAG
            | p::AUTOMATION_NAME
            | p::COMMAND
            | p::COMMAND_PARAMETER
            | p::IS_PRESSED
            | p::TOOLTIP_TIP
    )
}

fn is_template_source(prop: Prop) -> bool {
    matches!(
        prop,
        p::BACKGROUND | p::BORDER_BRUSH | p::BORDER_THICKNESS | p::CORNER_RADIUS | p::PADDING
    )
}
