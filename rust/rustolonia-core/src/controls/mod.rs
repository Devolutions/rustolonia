//! Control behavior: per-type defaults, property-change reactions
//! (pseudo-classes, events), and the reconcile pass that realizes templates,
//! content presenters, decorator children, items and popups before layout.

pub mod chrome;
pub mod composite;
pub mod inlines;
pub mod items;
pub mod menu;
pub mod pseudo_classes;
pub mod table;

use crate::props::{self, p, Prop};
use crate::template::{Template, TemplateKind};
use crate::tree::{pseudo, EventArgs, Layer, NodeId, Ui};
use crate::types::Kind;
use crate::value::*;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static DYNAMIC: RefCell<Vec<(NodeId, Prop, String, Layer)>> = const { RefCell::new(Vec::new()) };
}

// ----- creation & defaults -----------------------------------------------------

pub fn on_created(ui: &mut Ui, id: NodeId) {
    let kind = ui.kind(id);
    match kind {
        Kind::Window => {
            ui.set_name_scope(id);
            ui.node_mut(id).is_root = true;
        }
        Kind::UserControl => {
            ui.set_name_scope(id);
        }
        Kind::ToggleButton | Kind::CheckBox | Kind::RadioButton | Kind::ToggleSwitch => {
            ui.node_mut(id).pseudo |= pseudo::UNCHECKED;
        }
        Kind::Inline => inlines::on_created(ui, id),
        _ => {}
    }
    let orientation = kind_default(kind, p::ORIENTATION)
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    if has_orientation_pseudo_classes(kind) {
        let bit = if orientation == 0 {
            pseudo::HORIZONTAL
        } else {
            pseudo::VERTICAL
        };
        ui.node_mut(id).pseudo |= bit;
    }
    if matches!(kind, Kind::TextBox) || content_control_with_empty(ui, id) {
        ui.node_mut(id).pseudo |= pseudo::EMPTY;
    }
}

/// Content controls and presenters Avalonia gives `:empty` while they have
/// no content (`CommandBar` has none; `TransitioningContentControl` keeps
/// its own).
fn content_control_with_empty(ui: &Ui, id: NodeId) -> bool {
    let ty = ui.node(id).ty;
    crate::types::is_a(ty, "ContentPresenter")
        || crate::types::is_a(ty, "ContentControl")
            && !crate::types::is_a(ty, "CommandBar")
            && !crate::types::is_a(ty, "TransitioningContentControl")
}

/// The controls Avalonia gives `:horizontal` or `:vertical` (ScrollBar,
/// Slider, ProgressBar, Track; panels have none).
fn has_orientation_pseudo_classes(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::ScrollBar | Kind::Slider | Kind::ProgressBar | Kind::Track
    )
}

/// Per-type default values (Avalonia's `OverrideDefaultValue`) for types
/// that share a kind with others; checked before [`kind_default`].
/// .NET's `decimal.MaxValue`, `NumericUpDown`'s range.
pub const DECIMAL_MAX: f64 = 79_228_162_514_264_337_593_543_950_335.0;

/// [`DECIMAL_MAX`] as .NET prints it.
pub const DECIMAL_MAX_TEXT: &str = "79228162514264337593543950335";

pub fn type_default(type_name: &str, prop: Prop) -> Option<Value> {
    Some(match (type_name, prop) {
        ("Window", p::TITLE) => Value::str("Window"),
        ("AutoCompleteBox", p::MAX_DROP_DOWN_HEIGHT) => Value::Double(f64::INFINITY),
        ("AutoCompleteBox" | "ComboBox", p::TEXT) => Value::str(""),
        ("CalendarDatePicker", p::IS_TODAY_HIGHLIGHTED) => Value::Bool(false),
        ("AutoCompleteBox" | "CalendarDatePicker" | "SelectableTextBlock", p::FOCUSABLE) => {
            Value::Bool(true)
        }
        // `Shape`'s default; open shapes (`Line`, `Polyline`, `Arc`,
        // `Sector`) override it to 1.
        ("Ellipse" | "Rectangle" | "Path" | "Polygon", p::STROKE_THICKNESS) => Value::Double(0.0),
        ("TableViewColumn", p::WIDTH) => Value::str("1*"),
        ("TableViewColumn", p::HORIZONTAL_CONTENT_ALIGNMENT) => Value::Int(1),
        ("TableViewColumn", x) if x == crate::props::prop("ActualWidth") => Value::Double(f64::NAN),
        ("ThemeVariantScope" | "Window", p::REQUESTED_THEME_VARIANT) => Value::str("Default"),
        // Their text box is the tab stop.
        ("AutoCompleteBox" | "CalendarDatePicker" | "NumericUpDown" | "Label", p::IS_TAB_STOP) => {
            Value::Bool(false)
        }
        // `TopLevel`'s default, before the theme styles it.
        ("Window", p::BACKGROUND) => Value::Brush(crate::value::Brush::solid(
            crate::value::Color::from_u32(0xFFFFFFFF),
        )),
        _ => return None,
    })
}

/// Defaults Avalonia overrides on a base class, for every type derived
/// from it; checked before [`type_default`].
pub fn lineage_default(ty: &crate::types::TypeInfo, prop: Prop) -> Option<Value> {
    match prop {
        // Templated controls, text and some panels clip to their bounds.
        p::CLIP_TO_BOUNDS => [
            "TemplatedControl",
            "TextBlock",
            "RelativePanel",
            "Viewbox",
            "LayoutTransformControl",
        ]
        .iter()
        .any(|base| crate::types::is_a(ty, base))
        .then_some(Value::Bool(true)),
        _ => None,
    }
}

/// Per-kind default values that differ from the property registry default.
pub fn kind_default(kind: Kind, prop: Prop) -> Option<Value> {
    Some(match prop {
        p::FOCUSABLE if kind.default_focusable() => Value::Bool(true),
        p::ORIENTATION => match kind {
            Kind::WrapPanel
            | Kind::Slider
            | Kind::Track
            | Kind::TickBar
            | Kind::ProgressBar
            | Kind::ScrollBar
            | Kind::Menu
            | Kind::NativeMenuBar
            | Kind::Composite => Value::Int(0),
            _ => return None,
        },
        p::DISPLAY_MODE if kind == Kind::Composite => Value::Int(0),
        p::HORIZONTAL_SCROLL_BAR_VISIBILITY => match kind {
            Kind::ScrollViewer => Value::Int(0),
            _ => return None,
        },
        p::VERTICAL_SCROLL_BAR_VISIBILITY => match kind {
            Kind::ScrollViewer => Value::Int(1),
            _ => return None,
        },
        p::MAXIMUM => match kind {
            Kind::ProgressBar | Kind::Slider | Kind::ScrollBar | Kind::Track | Kind::TickBar => {
                Value::Double(100.0)
            }
            Kind::NumericUpDown => Value::Double(DECIMAL_MAX),
            _ => return None,
        },
        p::MINIMUM if kind == Kind::NumericUpDown => Value::Double(-DECIMAL_MAX),
        // A `decimal?`: empty until set.
        p::VALUE if kind == Kind::NumericUpDown => Value::Null,
        p::INCREMENT if kind == Kind::NumericUpDown => Value::Double(1.0),
        p::IS_TEXT_SEARCH_ENABLED if kind == Kind::ComboBox => Value::Bool(true),
        // Context menus and tool tips open at the pointer.
        p::PLACEMENT if matches!(kind, Kind::ContextMenu | Kind::ToolTip) => Value::Int(0),
        p::VERTICAL_OFFSET if kind == Kind::ToolTip => Value::Double(20.0),
        // `ScrollViewer.SmallChange` is a size: a 16 pixel line.
        p::SMALL_CHANGE if kind == Kind::ScrollViewer => {
            Value::Size(crate::geom::Size::new(16.0, 16.0))
        }
        p::SMALL_CHANGE => Value::Double(1.0),
        // A shape draws its geometry as it is unless told to stretch.
        p::STRETCH
            if matches!(
                kind,
                Kind::Rectangle
                    | Kind::Ellipse
                    | Kind::Path
                    | Kind::Polygon
                    | Kind::Polyline
                    | Kind::Line
                    | Kind::Arc
                    | Kind::Sector
            ) =>
        {
            Value::Int(0)
        }
        p::LARGE_CHANGE => Value::Double(10.0),
        p::CLIP_TO_BOUNDS => match kind {
            Kind::ScrollViewer | Kind::ScrollContentPresenter | Kind::TextBox | Kind::TableView => {
                Value::Bool(true)
            }
            _ => return None,
        },
        p::IS_CHECKED => match kind {
            Kind::ToggleButton | Kind::CheckBox | Kind::RadioButton | Kind::ToggleSwitch => {
                Value::Bool(false)
            }
            _ => return None,
        },
        p::SIZE_TO_CONTENT => Value::Int(0),
        p::LAST_CHILD_FILL => Value::Bool(true),
        p::IS_TAB_STOP => Value::Bool(true),
        p::SHOW_IN_TASKBAR => Value::Bool(true),
        p::CAN_RESIZE => Value::Bool(true),
        p::TICK_FREQUENCY => Value::Double(0.0),
        _ => return None,
    })
}

// ----- property change reactions ---------------------------------------------

pub fn on_property_changed(ui: &mut Ui, id: NodeId, prop: Prop, old: &Value, new: &Value) {
    let kind = ui.kind(id);
    if kind == Kind::TextBlock && prop == p::TEXT {
        inlines::on_text_changed(ui, id, new);
    }
    match prop {
        p::IS_CHECKED => {
            let state = new.as_bool();
            ui.set_pseudo(id, pseudo::CHECKED, state == Some(true));
            ui.set_pseudo(id, pseudo::UNCHECKED, state == Some(false));
            ui.set_pseudo(id, pseudo::INDETERMINATE, state.is_none());
            ui.raise(id, "IsCheckedChanged", EventArgs::None);
            match state {
                Some(true) => ui.raise(id, "Checked", EventArgs::None),
                Some(false) => ui.raise(id, "Unchecked", EventArgs::None),
                None => ui.raise(id, "Indeterminate", EventArgs::None),
            }
            if kind == Kind::RadioButton && state == Some(true) {
                uncheck_radio_group(ui, id);
            }
            if kind == Kind::ToggleSwitch {
                ui.node_mut(id).state.header_key = None;
                ui.invalidate_measure(id);
            }
        }
        p::IS_ENABLED => {
            ui.render_dirty = true;
        }
        p::EXTEND_CLIENT_AREA_TO_DECORATIONS_HINT
        | p::EXTEND_CLIENT_AREA_TITLE_BAR_HEIGHT_HINT
        | p::WINDOW_DECORATIONS
        | p::WINDOW_STATE
            if kind == Kind::Window =>
        {
            chrome::update_state(ui, id);
            ui.invalidate_measure(id);
        }
        p::IS_SHARED_SIZE_SCOPE => {
            // The grids below join or leave the scope's shared size groups.
            let mut stack = vec![id];
            while let Some(n) = stack.pop() {
                if ui.kind(n) == Kind::Grid {
                    ui.invalidate_measure(n);
                }
                stack.extend(ui.children(n).iter().copied());
            }
        }
        p::IS_SELECTED => {
            ui.set_pseudo(id, pseudo::SELECTED, new.is_truthy());
            if kind == Kind::TabItem && new.is_truthy() {
                if let Some(owner) = items::owner_of_container(ui, id) {
                    items::select_container(ui, owner, id, false);
                }
            }
        }
        p::IS_EXPANDED => {
            ui.set_pseudo(id, pseudo::EXPANDED, new.is_truthy());
            if new.is_truthy() {
                ui.raise(id, "Expanded", EventArgs::None);
            } else {
                ui.raise(id, "Collapsed", EventArgs::None);
            }
        }
        p::IS_PRESSED => ui.set_pseudo(id, pseudo::PRESSED, new.is_truthy()),
        p::IS_DROP_DOWN_OPEN => {
            ui.set_pseudo(id, pseudo::DROPDOWNOPEN, new.is_truthy());
            ui.raise(
                id,
                if new.is_truthy() {
                    "DropDownOpened"
                } else {
                    "DropDownClosed"
                },
                EventArgs::None,
            );
        }
        p::IS_SUB_MENU_OPEN => {
            ui.set_pseudo(id, pseudo::SUBMENUOPEN, new.is_truthy());
            ui.set_pseudo(id, pseudo::OPEN, new.is_truthy());
            if new.is_truthy() {
                // Avalonia selects a menu item whose submenu opens.
                if kind == Kind::MenuItem && !ui.get_bool(id, p::IS_SELECTED) {
                    ui.set(id, p::IS_SELECTED, Value::Bool(true));
                }
                ui.raise(id, "SubmenuOpened", EventArgs::None);
            }
        }
        p::IS_OPEN => {
            ui.set_pseudo(id, pseudo::OPEN, new.is_truthy());
            ui.raise(
                id,
                if new.is_truthy() { "Opened" } else { "Closed" },
                EventArgs::None,
            );
        }
        p::IS_PANE_OPEN => {
            let open = new.is_truthy();
            ui.set_pseudo(id, pseudo::OPEN, open);
            if kind == Kind::SplitView {
                OPEN_SPLIT_VIEWS.with(|s| {
                    let mut s = s.borrow_mut();
                    s.retain(|n| *n != id && ui.exists(*n));
                    if open {
                        s.push(id);
                    }
                });
                ui.invalidate_measure(id);
                ui.raise(
                    id,
                    if open { "PaneOpened" } else { "PaneClosed" },
                    EventArgs::None,
                );
            }
        }
        p::INDICATOR_TEMPLATE if kind == Kind::TabControl => {
            for c in items::containers(ui, id) {
                items::apply_indicator_template(ui, id, c);
            }
        }
        // A new control theme restyles the control and its template.
        p::THEME => ui.mark_subtree_style_dirty(id),
        p::RECOGNIZES_ACCESS_KEY if kind == Kind::ContentPresenter => {
            // A generated text child is a TextBlock or an AccessText: build
            // it again rather than reuse it with new text.
            let st = &mut ui.node_mut(id).state;
            st.content_key = None;
            if st.content_generated {
                if let Some(c) = st.content_child.take() {
                    st.content_generated = false;
                    if ui.exists(c) && ui.parent(c) == Some(id) {
                        ui.detach(c);
                        ui.destroy(c);
                    }
                }
            }
            ui.invalidate_measure(id);
        }
        p::ON_CONTENT | p::OFF_CONTENT | p::ON_CONTENT_TEMPLATE | p::OFF_CONTENT_TEMPLATE
            if kind == Kind::ToggleSwitch =>
        {
            ui.node_mut(id).state.header_key = None;
            ui.invalidate_measure(id);
        }
        p::INNER_LEFT_CONTENT if matches!(kind, Kind::TextBox | Kind::NumericUpDown) => {
            ui.node_mut(id).state.content_key = None;
            ui.invalidate_measure(id);
        }
        p::INNER_RIGHT_CONTENT if matches!(kind, Kind::TextBox | Kind::NumericUpDown) => {
            ui.node_mut(id).state.header_key = None;
            ui.invalidate_measure(id);
        }
        p::PANE | p::PANE_TEMPLATE if kind == Kind::SplitView => {
            ui.node_mut(id).state.header_key = None;
            ui.invalidate_measure(id);
        }
        p::PANE_BACKGROUND
        | p::DISPLAY_MODE
        | p::PANE_PLACEMENT
        | p::OPEN_PANE_LENGTH
        | p::COMPACT_PANE_LENGTH
        | p::USE_LIGHT_DISMISS_OVERLAY_MODE
            if kind == Kind::SplitView =>
        {
            if prop == p::PANE_BACKGROUND {
                if let Some(h) = ui.node(id).state.header_child.filter(|h| ui.exists(*h)) {
                    ui.set(h, p::BACKGROUND, new.clone());
                }
            }
            ui.invalidate_measure(id);
            ui.render_dirty = true;
        }
        // Avalonia's LayoutTransformControl.UseRenderTransform: a render
        // transform set while it is on becomes the layout transform.
        p::RENDER_TRANSFORM
            if kind == Kind::LayoutTransform && ui.get_bool(id, p::USE_RENDER_TRANSFORM) =>
        {
            ui.set(id, p::LAYOUT_TRANSFORM, new.clone());
        }
        p::ORIENTATION if has_orientation_pseudo_classes(kind) => {
            let horizontal = new.as_i64() == Some(0);
            ui.set_pseudo(id, pseudo::HORIZONTAL, horizontal);
            ui.set_pseudo(id, pseudo::VERTICAL, !horizontal);
        }
        p::IS_READ_ONLY => ui.set_pseudo(id, pseudo::READONLY, new.is_truthy()),
        p::CONTENT if content_control_with_empty(ui, id) => {
            ui.set_pseudo(id, pseudo::EMPTY, new.is_null())
        }
        p::TEXT if kind == Kind::TextBox => {
            let len = new.as_str().map(|s| s.chars().count()).unwrap_or(0);
            ui.set_pseudo(id, pseudo::EMPTY, len == 0);
            let st = &mut ui.node_mut(id).state;
            st.caret = st.caret.min(len);
            if let Some(a) = st.selection_anchor {
                if a > len {
                    st.selection_anchor = None;
                }
            }
            crate::input::sync_box_selection(ui, id);
            // TextBox.RaiseTextChangeEvents: TextChanging for every change,
            // typed or set, then TextChanged.
            ui.raise(id, "TextChanging", EventArgs::None);
            ui.raise(id, "TextChanged", EventArgs::None);
        }
        // A new command or parameter re-queries CanExecute.
        p::COMMAND | p::COMMAND_PARAMETER if kind.is_button() || kind == Kind::MenuItem => {
            let parent = ui
                .inheritance_parent(id)
                .is_none_or(|p| is_effectively_enabled(ui, p));
            let enabled = parent && ui.get_bool(id, p::IS_ENABLED) && !command_disabled(ui, id);
            ui.set_pseudo(id, pseudo::DISABLED, !enabled);
        }
        p::CARET_INDEX | p::SELECTION_START | p::SELECTION_END | p::SELECTED_TEXT
            if kind == Kind::TextBox =>
        {
            crate::input::text_box_selection_changed(ui, id, prop, new);
        }
        p::CARET_BLINK_INTERVAL if ui.focus == Some(id) => {
            crate::input::apply_caret_blink_interval(ui, id);
            crate::platform::reset_caret_blink();
        }
        p::TOOLTIP_IS_OPEN => crate::input::tooltip_is_open_changed(ui, id, new.is_truthy()),
        p::MINIMUM | p::MAXIMUM
            if kind == Kind::NumericUpDown && ui.get_bool(id, p::CLIP_VALUE_TO_MIN_MAX) =>
        {
            let v = ui.get(id, p::VALUE);
            if let Some(x) = v.as_f64() {
                let (lo, hi) = (ui.get_f64(id, p::MINIMUM), ui.get_f64(id, p::MAXIMUM));
                if lo <= hi && (x < lo || x > hi) {
                    ui.set_from_ui(id, p::VALUE, Value::Double(x.clamp(lo, hi)));
                }
            }
        }
        p::IS_UNDO_ENABLED if kind == Kind::TextBox && !new.is_truthy() => {
            let st = &mut ui.node_mut(id).state;
            st.undo.clear();
            st.redo.clear();
        }
        p::SELECTED_INDEX | p::SELECTED_ITEM => {
            items::on_selection_property(ui, id, prop, old, new)
        }
        p::SELECTED_VALUE if items::is_selecting(kind) => items::on_selected_value(ui, id, new),
        p::TEXT if kind == Kind::ComboBox => {
            items::on_combo_text(ui, id, new.as_str().unwrap_or(""));
        }
        p::IS_EDITABLE if kind == Kind::ComboBox => {
            if new.is_truthy() {
                items::on_combo_selection(ui, id);
            }
            ui.node_mut(id).state.header_key = None;
            ui.invalidate_measure(id);
        }
        p::SELECTION_BOX_ITEM_TEMPLATE | p::DISPLAY_MEMBER_BINDING if kind == Kind::ComboBox => {
            ui.node_mut(id).state.header_key = None;
            ui.invalidate_measure(id);
        }
        p::SELECTED_VALUE_BINDING if items::is_selecting(kind) => {
            let item = ui.get(id, p::SELECTED_ITEM);
            let value = items::selected_value_of(ui, id, &item);
            ui.set(id, p::SELECTED_VALUE, value);
        }
        p::VALUE => {
            if matches!(
                kind,
                Kind::Slider | Kind::ProgressBar | Kind::ScrollBar | Kind::NumericUpDown
            ) {
                ui.raise(
                    id,
                    "ValueChanged",
                    EventArgs::Changed {
                        prop,
                        old: old.clone(),
                        new: new.clone(),
                    },
                );
            }
        }
        p::CLASSES => {
            let classes: Vec<String> = match new {
                Value::Str(s) => s.split_whitespace().map(str::to_string).collect(),
                Value::Strings(v) => (**v).clone(),
                _ => Vec::new(),
            };
            ui.set_classes(id, classes);
        }
        p::DATA_CONTEXT => {
            ui.raise(id, "DataContextChanged", EventArgs::None);
        }
        p::REQUESTED_THEME_VARIANT => {
            ui.mark_subtree_style_dirty(id);
            DYNAMIC_DIRTY.with(|d| *d.borrow_mut() = true);
        }
        p::IS_VISIBLE | p::FOCUSABLE => {
            if !new.is_truthy() {
                if let Some(f) = ui.focus {
                    if ui.is_ancestor_or_self(id, f) {
                        crate::input::set_focus(ui, None);
                    }
                }
            }
        }
        _ => {
            if !props::is_builtin(prop) {
                let name = props::name(prop);
                if let Some(class) = name.strip_prefix("Classes.") {
                    if new.is_truthy() {
                        ui.add_class(id, class);
                    } else {
                        ui.remove_class(id, class);
                    }
                }
            }
        }
    }
    composite::property_changed(ui, id, kind, prop, old, new);
    if ui.type_name(id) == "TrayIcon" {
        crate::tray::node_changed(ui, id, prop);
    }
}

fn uncheck_radio_group(ui: &mut Ui, id: NodeId) {
    let group = ui.get(id, p::GROUP_NAME);
    let scope_root = if group.is_null() {
        ui.parent(id)
    } else {
        ui.window_of(id).or_else(|| ui.parent(id))
    };
    let Some(root) = scope_root else {
        return;
    };
    let mut others = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if n != id && ui.kind(n) == Kind::RadioButton {
            let same = if group.is_null() {
                ui.parent(n) == ui.parent(id) && ui.get(n, p::GROUP_NAME).is_null()
            } else {
                ui.get(n, p::GROUP_NAME).same(&group)
            };
            if same {
                others.push(n);
            }
        }
        if group.is_null() && n != root {
            continue;
        }
        stack.extend(ui.children(n).iter().copied());
    }
    for n in others {
        if ui.get(n, p::IS_CHECKED).as_bool() == Some(true) {
            ui.set_from_ui(n, p::IS_CHECKED, Value::Bool(false));
        }
    }
}

thread_local! {
    static DYNAMIC_DIRTY: RefCell<bool> = const { RefCell::new(false) };
}

// ----- enabled state -------------------------------------------------------------

pub fn is_effectively_enabled(ui: &Ui, id: NodeId) -> bool {
    let mut cur = Some(id);
    while let Some(c) = cur {
        let Some(n) = ui.try_node(c) else {
            break;
        };
        if n.pseudo & pseudo::DISABLED != 0 && c == id {
            return false;
        }
        if !ui.get_bool(c, p::IS_ENABLED) || command_disabled(ui, c) {
            return false;
        }
        cur = ui.inheritance_parent(c);
    }
    true
}

fn command_disabled(ui: &Ui, id: NodeId) -> bool {
    let kind = ui.kind(id);
    if !(kind.is_button() || kind == Kind::MenuItem) {
        return false;
    }
    match ui.get(id, p::COMMAND) {
        Value::Command(c) => !c.can_execute(&ui.get(id, p::COMMAND_PARAMETER)),
        _ => false,
    }
}

/// Re-queries `CanExecute` of the commands that buttons and menu items hold,
/// as they do when a command raises `CanExecuteChanged`.
pub fn requery_commands(ui: &mut Ui) {
    for w in ui.windows.clone() {
        if ui.exists(w) {
            update_enabled(ui, w, true);
        }
    }
}

/// Recomputes `:disabled` for every node under `root`.
fn update_enabled(ui: &mut Ui, root: NodeId, parent_enabled: bool) {
    let mut stack = vec![(root, parent_enabled)];
    while let Some((n, parent)) = stack.pop() {
        let enabled = parent && ui.get_bool(n, p::IS_ENABLED) && !command_disabled(ui, n);
        ui.set_pseudo(n, pseudo::DISABLED, !enabled);
        let node = ui.node(n);
        for c in node.children.iter() {
            stack.push((*c, enabled));
        }
        // Open popups are visited through the overlay; follow only detached
        // ones (a popup root's `popup` is a back-reference to its owner).
        if let Some(popup) = node.state.popup {
            if ui.exists(popup)
                && ui.node(popup).parent.is_none()
                && ui.node(popup).state.popup != Some(n)
            {
                stack.push((popup, enabled));
            }
        }
    }
}

// ----- dynamic resources --------------------------------------------------------

pub fn track_dynamic_resource(_ui: &mut Ui, node: NodeId, prop: Prop, key: &str, layer: Layer) {
    DYNAMIC.with(|d| d.borrow_mut().push((node, prop, key.to_string(), layer)));
}

/// Re-resolves `DynamicResource` references (after a theme change).
pub fn refresh_dynamic_resources(ui: &mut Ui) {
    let entries = DYNAMIC.with(|d| {
        let mut d = d.borrow_mut();
        d.retain(|(n, _, _, _)| ui.exists(*n));
        d.clone()
    });
    for (node, prop, key, layer) in entries {
        if let Some(v) = crate::resources::find_resource(ui, node, &key) {
            ui.set_layer(node, prop, layer, Some(v));
        }
    }
}

pub fn invalidate_dynamic_resources() {
    DYNAMIC_DIRTY.with(|d| *d.borrow_mut() = true);
}

// ----- reconcile -----------------------------------------------------------------

thread_local! {
    /// Popup roots whose content takes focus once built (flyouts shown in
    /// `ShowMode` Standard).
    static FOCUS_ON_OPEN: RefCell<Vec<NodeId>> = const { RefCell::new(Vec::new()) };
}

/// Realizes templates, presenters, items and popups for every window.
pub fn reconcile(ui: &mut Ui) {
    reconcile_windows(ui);
    let pending: Vec<NodeId> = FOCUS_ON_OPEN.with(|f| std::mem::take(&mut *f.borrow_mut()));
    for root in pending {
        if ui.exists(root) && ui.parent(root).is_some() {
            crate::input::focus_first_in(ui, root);
        }
    }
}

fn reconcile_windows(ui: &mut Ui) {
    crate::theme::ensure_installed(ui);
    if DYNAMIC_DIRTY.with(|d| std::mem::take(&mut *d.borrow_mut())) {
        refresh_dynamic_resources(ui);
    }
    // Nothing changed since the last pass: there is nothing to reconcile,
    // and enabled states change only with a property or `CanExecuteChanged`
    // (see `requery_commands`).
    if ui.revision() == ui.reconciled_revision && !ui.any_style_dirty && !ui.bindings_dirty {
        return;
    }
    let windows = ui.windows.clone();
    for w in windows {
        if !ui.exists(w) {
            continue;
        }
        // Templates and presenters can create new nodes that need the same
        // treatment, so iterate to a fixed point (bounded).
        for _ in 0..8 {
            if ui.any_style_dirty {
                crate::style::update_styles(ui);
            }
            let changed = reconcile_subtree(ui, w);
            if ui.bindings_dirty {
                crate::binding::update_bindings(ui);
            }
            if !changed && !ui.any_style_dirty {
                break;
            }
        }
        update_enabled(ui, w, true);
    }
    ui.reconciled_revision = ui.revision();
}

/// Returns true if the subtree's structure changed.
fn reconcile_subtree(ui: &mut Ui, root: NodeId) -> bool {
    let mut changed = false;
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if !ui.exists(n) {
            continue;
        }
        changed |= reconcile_node(ui, n);
        let node = ui.node(n);
        stack.extend(node.children.iter().rev().copied());
        if let Some(popup) = node.state.popup {
            if ui.exists(popup) && ui.node(popup).parent.is_none() {
                stack.push(popup);
            }
        }
    }
    changed
}

fn reconcile_node(ui: &mut Ui, id: NodeId) -> bool {
    let kind = ui.kind(id);
    let mut changed = false;
    if kind == Kind::Window {
        changed |= ensure_overlay(ui, id);
        changed |= chrome::sync(ui, id);
    }
    // Control template: Avalonia applies it when the control is first
    // measured, which a hidden control is not.
    if (kind.is_templated() || crate::types::is_dynamic(ui.type_name(id)))
        && !awaits_first_measure(ui, id)
    {
        changed |= apply_template(ui, id);
    }
    let has_template = ui.node(id).state.template_root.is_some();
    // `DataValidationErrors.Owner`: the control whose template holds it.
    if kind == Kind::ContentControl && ui.get(id, p::DATA_VALIDATION_OWNER).is_null() {
        if let Some(tp) = ui.node(id).templated_parent {
            if ui.type_name(id) == "DataValidationErrors" {
                ui.set(id, p::DATA_VALIDATION_OWNER, Value::Node(tp));
                changed = true;
            }
        }
    }
    match kind {
        Kind::ContentPresenter => {
            changed |= update_presenter(ui, id, p::CONTENT, p::CONTENT_TEMPLATE, false)
        }
        Kind::Viewbox => changed |= update_viewbox(ui, id),
        Kind::Border | Kind::Decorator | Kind::LayoutTransform => changed |= update_child(ui, id),
        Kind::Track => changed |= update_track(ui, id),
        Kind::ItemsPresenter => changed |= items::update_items_presenter(ui, id),
        Kind::TableView => changed |= table::update_table(ui, id),
        Kind::TableViewRow => changed |= table::update_row(ui, id),
        Kind::Menu | Kind::NativeMenuBar | Kind::ContextMenu | Kind::MenuItem => {
            changed |= menu::update_menu_node(ui, id);
        }
        _ if !has_template && kind.is_items_control() => {
            changed |= items::update_items_host(ui, id)
        }
        Kind::TabItem => {}
        _ if !has_template && kind.is_content_control() => {
            changed |= update_presenter(ui, id, p::CONTENT, p::CONTENT_TEMPLATE, true);
        }
        _ => {}
    }
    if matches!(
        kind,
        Kind::Expander | Kind::TabItem | Kind::HeaderedContentControl | Kind::TreeViewItem
    ) && !has_template
    {
        changed |= update_header(ui, id);
    }
    if kind == Kind::SplitView && !has_template {
        changed |= update_split_view_pane(ui, id);
    }
    if kind == Kind::ToggleSwitch {
        if has_template {
            place_toggle_knob(ui, id);
        } else {
            changed |= update_toggle_switch_state_content(ui, id);
        }
    }
    if matches!(kind, Kind::TextBox | Kind::NumericUpDown) && !has_template {
        // `InnerLeftContent` in the content slot, `InnerRightContent` in
        // the header slot.
        let left = ui.get(id, p::INNER_LEFT_CONTENT);
        changed |= sync_generated(ui, id, left, Value::Null, false);
        let right = ui.get(id, p::INNER_RIGHT_CONTENT);
        changed |= sync_generated(ui, id, right, Value::Null, true);
    }
    if kind == Kind::Carousel {
        composite::reconcile(ui, id);
    }
    if matches!(kind, Kind::ComboBox) {
        changed |= items::update_combo(ui, id);
    }
    if kind == Kind::TabControl {
        changed |= items::update_tab_content(ui, id);
    }
    if items::is_selecting(kind) {
        items::poll_selected_items(ui, id);
        items::ensure_always_selected(ui, id);
    }
    if kind == Kind::Carousel
        && ui.get_i64(id, p::SELECTED_INDEX) < 0
        && items::item_count(ui, id) > 0
    {
        // Carousel is `AlwaysSelected`.
        ui.set(id, p::SELECTED_INDEX, Value::Int(0));
    }
    changed |= update_popup(ui, id);
    changed
}

/// Ensures each window has an overlay layer (for popups) as its last child.
fn ensure_overlay(ui: &mut Ui, window: NodeId) -> bool {
    let existing = ui.node(window).state.panel.filter(|o| ui.exists(*o));
    if let Some(o) = existing {
        let children = ui.children(window);
        if children.last() == Some(&o) {
            return false;
        }
        ui.detach(o);
        ui.add_child(window, o);
        return true;
    }
    let overlay = ui.create("OverlayLayer");
    ui.node_mut(window).state.panel = Some(overlay);
    ui.add_child(window, overlay);
    true
}

/// Creates `window`'s overlay layer if it has none.
pub fn ensure_overlay_pub(ui: &mut Ui, window: NodeId) {
    ensure_overlay(ui, window);
}

pub fn overlay_of(ui: &Ui, id: NodeId) -> Option<NodeId> {
    let w = ui
        .window_of(id)
        .or_else(|| ui.ancestors(id).into_iter().find(|a| ui.node(*a).is_root))?;
    ui.node(w).state.panel.filter(|o| ui.exists(*o))
}

fn template_ptr(t: &Rc<Template>) -> usize {
    Rc::as_ptr(t) as *const u8 as usize
}

/// Builds or replaces the control template.
/// A control with a template not applied yet that is hidden, itself or by
/// an ancestor: Avalonia templates it once it shows.
fn awaits_first_measure(ui: &Ui, id: NodeId) -> bool {
    if ui.node(id).state.template_root.is_some()
        || !matches!(ui.get(id, p::TEMPLATE), Value::Template(_))
    {
        return false;
    }
    let mut cur = Some(id);
    while let Some(c) = cur {
        if !ui.get_bool(c, p::IS_VISIBLE) {
            return true;
        }
        cur = ui.parent(c);
    }
    false
}

fn apply_template(ui: &mut Ui, id: NodeId) -> bool {
    let template = match ui.get(id, p::TEMPLATE) {
        Value::Template(t) if t.kind() == TemplateKind::Control => Some(t),
        _ => None,
    };
    let key = template.as_ref().map(template_ptr).unwrap_or(0);
    if ui.node(id).state.template_key == key {
        return false;
    }
    // Tear down the old template.
    if let Some(old) = ui.node_mut(id).state.template_root.take() {
        // Content nodes hosted by presenters belong to the control; detach them first.
        release_hosted_content(ui, old);
        release_owned_nodes(ui, id, old);
        ui.destroy(old);
    }
    ui.node_mut(id).state.parts.clear();
    ui.node_mut(id).state.template_key = key;
    let Some(template) = template else {
        return true;
    };
    // Remove direct content children realized while untemplated.
    if let Some(child) = ui.node_mut(id).state.content_child.take() {
        let hosted = ui.node(id).state.content_generated;
        ui.detach(child);
        if hosted {
            ui.destroy(child);
        }
    }
    if let Some(header) = ui.node_mut(id).state.header_child.take() {
        let generated = !matches!(ui.node(id).state.header_key, Some(Value::Node(_)));
        if ui.exists(header) {
            ui.detach(header);
            if generated {
                ui.destroy(header);
            }
        }
    }
    ui.node_mut(id).state.header_key = None;
    if let Some(panel) = ui.node_mut(id).state.panel.take() {
        if ui.kind(id) != Kind::Window {
            release_hosted_content(ui, panel);
            release_owned_nodes(ui, id, panel);
            ui.destroy(panel);
        } else {
            ui.node_mut(id).state.panel = Some(panel);
        }
    }
    ui.node_mut(id).state.content_key = None;
    let Some(root) = template.build(ui, Some(id), &Value::Null) else {
        return true;
    };
    mark_templated(ui, root, id);
    ui.node_mut(id).state.template_root = Some(root);
    ui.insert_child(id, 0, root);
    ui.node_mut(root).logical_parent = Some(id);
    // Collect named parts.
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let node = ui.node(n);
        if node.templated_parent == Some(id) {
            if let Some(name) = ui.name_of(n) {
                ui.node_mut(id).state.parts.insert(name.to_string(), n);
            }
        }
        stack.extend(ui.node(n).children.iter().copied());
        // A track's parts are its children only once it reconciles.
        if ui.kind(n) == Kind::Track {
            for prop in [p::DECREASE_BUTTON, p::INCREASE_BUTTON, p::THUMB] {
                if let Some(part) = ui.get(n, prop).as_node() {
                    if ui.parent(part).is_none() {
                        stack.push(part);
                    }
                }
            }
        }
        // A popup's child lives outside the tree until it opens.
        if ui.kind(n) == Kind::Popup {
            if let Some(child) = ui.get(n, p::CHILD).as_node() {
                if ui.parent(child).is_none() {
                    stack.push(child);
                }
            }
        }
    }
    composite::template_applied(ui, id);
    ui.raise(id, "TemplateApplied", EventArgs::None);
    true
}

fn mark_templated(ui: &mut Ui, root: NodeId, owner: NodeId) {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let node = ui.node_mut(n);
        if node.templated_parent.is_none() {
            node.templated_parent = Some(owner);
        }
        if node.templated_parent != Some(owner) {
            continue;
        }
        stack.extend(node.children.iter().copied());
    }
}

/// Detaches nodes that presenters inside `root` host but do not own (logical
/// content of the templated parent), so destroying `root` keeps them alive.
fn release_hosted_content(ui: &mut Ui, root: NodeId) {
    let mut keep = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let Some(node) = ui.try_node(n) else {
            continue;
        };
        if let Some(c) = node.state.content_child {
            if !node.state.content_generated {
                keep.push(c);
                continue;
            }
        }
        if node.kind == Kind::ItemsPresenter || node.state.containers.iter().any(|_| true) {
            for (item, c) in node.state.containers.iter() {
                if matches!(item, Value::Node(x) if x == c) {
                    keep.push(*c);
                }
            }
        }
        stack.extend(node.children.iter().copied());
    }
    for k in keep {
        ui.detach(k);
    }
}

/// Detaches from `root` (an old template tree of `owner`) the nodes that
/// belong to `owner` itself (its item, content and header controls), so
/// freeing the tree does not free them.
fn release_owned_nodes(ui: &mut Ui, owner: NodeId, root: NodeId) {
    let mut owned = Vec::new();
    for prop in [p::ITEMS, p::CONTENT, p::HEADER] {
        match ui.get(owner, prop) {
            Value::Node(n) => owned.push(n),
            Value::List(l) => owned.extend((0..l.len()).filter_map(|i| l.get(i).as_node())),
            _ => {}
        }
    }
    for n in owned {
        if ui.exists(n) && n != root && ui.is_ancestor_or_self(root, n) {
            ui.detach(n);
        }
    }
}

/// Decorator `Child`.
/// A `Track`'s children: its `DecreaseButton`, `IncreaseButton` and
/// `Thumb`, in Avalonia's order.
fn update_track(ui: &mut Ui, id: NodeId) -> bool {
    let wanted: Vec<NodeId> = [p::DECREASE_BUTTON, p::INCREASE_BUTTON, p::THUMB]
        .into_iter()
        .filter_map(|prop| ui.get(id, prop).as_node())
        .filter(|n| ui.exists(*n))
        .collect();
    if ui.children(id) == wanted.as_slice() {
        return false;
    }
    for c in ui.children(id).to_vec() {
        ui.detach(c);
    }
    for c in wanted {
        if ui.parent(c).is_some() {
            ui.detach(c);
        }
        ui.node_mut(c).logical_parent = Some(id);
        ui.add_child(id, c);
    }
    true
}

/// A Viewbox holds its child in Avalonia's internal `ViewboxContainer`,
/// which takes the child's natural size and is what the Viewbox scales.
fn update_viewbox(ui: &mut Ui, id: NodeId) -> bool {
    let mut changed = false;
    let container = match ui.node(id).state.panel.filter(|c| ui.exists(*c)) {
        Some(c) => c,
        None => {
            let c = ui.create("ViewboxContainer");
            ui.node_mut(c).logical_parent = Some(id);
            ui.node_mut(c).templated_parent = ui.node(id).templated_parent;
            ui.node_mut(id).state.panel = Some(c);
            c
        }
    };
    if ui.parent(container) != Some(id) {
        ui.add_child(id, container);
        changed = true;
    }
    let child = ui.get(id, p::CHILD);
    if !ui.get(container, p::CHILD).same(&child) {
        if let Value::Node(c) = child {
            if ui.exists(c) && ui.node(c).logical_parent.is_none() {
                ui.node_mut(c).logical_parent = Some(id);
            }
        }
        ui.set(container, p::CHILD, child);
        changed = true;
    }
    changed
}

fn update_child(ui: &mut Ui, id: NodeId) -> bool {
    let child = ui.get(id, p::CHILD).as_node();
    let current = ui.node(id).state.content_child;
    if child == current && child.is_none_or(|c| ui.parent(c) == Some(id)) {
        return false;
    }
    if let Some(old) = current {
        if ui.parent(old) == Some(id) {
            ui.detach(old);
        }
    }
    ui.node_mut(id).state.content_child = child;
    ui.node_mut(id).state.content_generated = false;
    if let Some(c) = child {
        if ui.exists(c) {
            if ui.node(c).logical_parent.is_none() || ui.node(c).logical_parent == Some(id) {
                ui.node_mut(c).logical_parent = Some(id);
            }
            ui.add_child(id, c);
        }
    }
    true
}

/// Finds a data template for `data` among `explicit` and the `DataTemplates`
/// of `id` and its ancestors.
pub fn find_data_template(
    ui: &Ui,
    id: NodeId,
    explicit: &Value,
    data: &Value,
) -> Option<Rc<Template>> {
    if let Value::Template(t) = explicit {
        return Some(t.clone());
    }
    if data.is_null() {
        return None;
    }
    let dt = props::find_prop("DataTemplates")?;
    let mut cur = Some(id);
    while let Some(c) = cur {
        if let Some(Value::Any(a)) = ui.get_set_value(c, dt) {
            if let Some(list) = a.downcast_ref::<Vec<Rc<Template>>>() {
                if let Some(t) = list
                    .iter()
                    .find(|t| t.data_type().is_some() && t.matches(data))
                {
                    return Some(t.clone());
                }
            }
        }
        cur = ui.inheritance_parent(c);
    }
    None
}

/// Realizes `content_prop` (with `template_prop`) as the single child of `id`.
/// `own` is true when `id` is a content control acting as its own presenter.
pub fn update_presenter(
    ui: &mut Ui,
    id: NodeId,
    content_prop: Prop,
    template_prop: Prop,
    own: bool,
) -> bool {
    let content = ui.get(id, content_prop);
    let explicit = ui.get(id, template_prop);
    let template = find_data_template(ui, id, &explicit, &content);
    let key_template = template.as_ref().map(template_ptr).unwrap_or(0);
    let state = &ui.node(id).state;
    let same_content = state.content_key.as_ref().is_some_and(|k| k.same(&content));
    let child_alive = state
        .content_child
        .is_none_or(|c| ui.exists(c) && ui.parent(c) == Some(id));
    if same_content && state.content_template_key == key_template && child_alive {
        return false;
    }
    let old_child = state.content_child;
    let old_generated = state.content_generated;
    let old_template = state.content_template_key;
    // Reuse a generated child when only the data changed.
    if let (Some(c), true, false) = (old_child, old_generated, matches!(content, Value::Node(_))) {
        if ui.exists(c) && key_template == old_template && !content.is_null() {
            if template.is_some() {
                ui.set_layer(c, p::DATA_CONTEXT, Layer::Template, Some(content.clone()));
                ui.node_mut(id).state.content_key = Some(content);
                return false;
            } else if ui.kind(c) == Kind::TextBlock && !matches!(content, Value::Object(_)) {
                ui.set(c, p::TEXT, Value::from(content.display_string()));
                ui.node_mut(id).state.content_key = Some(content);
                return false;
            }
        }
    }
    if let Some(c) = old_child {
        if ui.exists(c) && ui.parent(c) == Some(id) {
            ui.detach(c);
            if old_generated {
                ui.destroy(c);
            }
        }
    }
    let st = &mut ui.node_mut(id).state;
    st.content_key = Some(content.clone());
    st.content_template_key = key_template;
    st.content_child = None;
    st.content_generated = false;
    let logical_owner = if own {
        id
    } else {
        ui.node(id).templated_parent.unwrap_or(id)
    };
    let child = match &content {
        Value::Null => None,
        Value::Node(n) => {
            let n = *n;
            if !ui.exists(n) {
                None
            } else {
                if ui.node(n).logical_parent.is_none() || ui.node(n).parent.is_none() {
                    ui.node_mut(n).logical_parent = Some(logical_owner);
                }
                Some((n, false))
            }
        }
        data => {
            if let Some(t) = &template {
                t.build(ui, Some(id), data).map(|n| (n, true))
            } else {
                // A template's presenter shows an access key when its
                // `RecognizesAccessKey` says so (as the Fluent templates set
                // it); content a control hosts itself, by the control's kind.
                let access = matches!(data, Value::Str(_))
                    && if own {
                        menu::recognizes_access_key(ui, logical_owner)
                    } else {
                        ui.get_bool(id, p::RECOGNIZES_ACCESS_KEY)
                    };
                let tb = ui.create(if access { "AccessText" } else { "TextBlock" });
                ui.set(tb, p::TEXT, Value::from(data.display_string()));
                Some((tb, true))
            }
        }
    };
    if let Some((c, generated)) = child {
        ui.add_child(id, c);
        let st = &mut ui.node_mut(id).state;
        st.content_child = Some(c);
        st.content_generated = generated;
    }
    true
}

/// Header presenter for headered controls without a template.
/// A `SplitView`'s pane: `Pane` (through `PaneTemplate`) in a border
/// painted with `PaneBackground`, after the content so an overlay pane
/// covers it. Kept in `header_child`.
fn update_split_view_pane(ui: &mut Ui, id: NodeId) -> bool {
    let pane = ui.get(id, p::PANE);
    let st = &ui.node(id).state;
    let host = st
        .header_child
        .filter(|c| ui.exists(*c) && ui.parent(*c) == Some(id));
    if let Some(h) = host {
        let bg = ui.get(id, p::PANE_BACKGROUND);
        if !ui.get(h, p::BACKGROUND).same(&bg) {
            ui.set(h, p::BACKGROUND, bg);
        }
        if ui
            .node(id)
            .state
            .header_key
            .as_ref()
            .is_some_and(|k| k.same(&pane))
        {
            // Keep the pane last.
            if ui.children(id).last() != Some(&h) {
                ui.detach(h);
                let n = ui.children(id).len();
                ui.insert_child(id, n, h);
            }
            return false;
        }
    }
    if let Some(old) = ui.node_mut(id).state.header_child.take() {
        if ui.exists(old) {
            let inner = ui.children(old).first().copied();
            if let Some(c) = inner {
                ui.detach(c);
                if !matches!(ui.node(id).state.header_key, Some(Value::Node(_))) {
                    ui.destroy(c);
                }
            }
            ui.detach(old);
            ui.destroy(old);
        }
    }
    ui.node_mut(id).state.header_key = Some(pane.clone());
    let template = ui.get(id, p::PANE_TEMPLATE);
    let tmpl = find_data_template(ui, id, &template, &pane);
    let child = match &pane {
        Value::Null => None,
        Value::Node(n) => Some(*n),
        data => match &tmpl {
            Some(t) => t.build(ui, Some(id), data),
            None => {
                let tb = ui.create("TextBlock");
                ui.set(tb, p::TEXT, Value::from(data.display_string()));
                Some(tb)
            }
        },
    };
    let host = ui.create("Border");
    ui.add_class(host, "splitViewPane");
    ui.set(host, p::BACKGROUND, ui.get(id, p::PANE_BACKGROUND));
    ui.set(host, p::CLIP_TO_BOUNDS, Value::Bool(true));
    ui.node_mut(host).logical_parent = Some(id);
    if let Some(c) = child {
        ui.node_mut(c).logical_parent = Some(id);
        ui.insert_child(host, 0, c);
    }
    let n = ui.children(id).len();
    ui.insert_child(id, n, host);
    ui.node_mut(id).state.header_child = Some(host);
    true
}

/// `ToggleSwitch.UpdateKnobPos` and `UpdateKnobTransitions` for a templated
/// switch: `PART_MovingKnobs` sits at the left of `PART_SwitchKnob` when off
/// and past it when on, and slides there with `KnobTransitions` once laid
/// out (so the first placement does not animate).
fn place_toggle_knob(ui: &mut Ui, id: NodeId) {
    let Some(knobs) = ui.template_part(id, "PART_MovingKnobs") else {
        return;
    };
    let left = if ui.get(id, p::IS_CHECKED).as_bool() == Some(true) {
        ui.template_part(id, "PART_SwitchKnob").map_or(0.0, |k| {
            let laid_out = ui.node(k).bounds.width;
            // Before the first layout, the width it asks for.
            if laid_out > 0.0 {
                laid_out
            } else {
                ui.get_f64(k, p::WIDTH).max(0.0)
            }
        })
    } else {
        0.0
    };
    if ui.get_f64(knobs, p::CANVAS_LEFT) != left {
        ui.set(knobs, p::CANVAS_LEFT, Value::Double(left));
    }
    if ui.node(knobs).bounds.width > 0.0 {
        let transitions = ui.get(id, p::KNOB_TRANSITIONS);
        if !ui.get(knobs, p::TRANSITIONS).same(&transitions) {
            ui.set(knobs, p::TRANSITIONS, transitions);
        }
    }
}

/// A `ToggleSwitch`'s `OnContent` or `OffContent` (through
/// `OnContentTemplate` / `OffContentTemplate`) beside the knob, by
/// `IsChecked`. Kept in `header_child`.
fn update_toggle_switch_state_content(ui: &mut Ui, id: NodeId) -> bool {
    let on = ui.get(id, p::IS_CHECKED).as_bool() == Some(true);
    let (content, template) = if on {
        (
            ui.get(id, p::ON_CONTENT),
            ui.get(id, p::ON_CONTENT_TEMPLATE),
        )
    } else {
        (
            ui.get(id, p::OFF_CONTENT),
            ui.get(id, p::OFF_CONTENT_TEMPLATE),
        )
    };
    sync_generated(ui, id, content, template, true)
}

/// Keeps one generated child of `id` showing `content` (with `template`,
/// or a data template, or as text): in the header slot (`header_key` /
/// `header_child`) or the content slot. True when it changed.
fn sync_generated(ui: &mut Ui, id: NodeId, content: Value, template: Value, header: bool) -> bool {
    let st = &ui.node(id).state;
    let (key, child) = if header {
        (&st.header_key, st.header_child)
    } else {
        (&st.content_key, st.content_child)
    };
    if key.as_ref().is_some_and(|k| k.same(&content))
        && child.is_none_or(|c| ui.exists(c) && ui.parent(c) == Some(id))
    {
        return false;
    }
    let st = &mut ui.node_mut(id).state;
    let (old, old_key) = if header {
        (st.header_child.take(), st.header_key.take())
    } else {
        (st.content_child.take(), st.content_key.take())
    };
    if let Some(old) = old {
        if ui.exists(old) {
            let generated = !matches!(old_key, Some(Value::Node(_)));
            ui.detach(old);
            if generated {
                ui.destroy(old);
            }
        }
    }
    let st = &mut ui.node_mut(id).state;
    if header {
        st.header_key = Some(content.clone());
    } else {
        st.content_key = Some(content.clone());
    }
    let tmpl = find_data_template(ui, id, &template, &content);
    let child = match &content {
        Value::Null => None,
        Value::Node(n) => Some(*n),
        data => match &tmpl {
            Some(t) => t.build(ui, Some(id), data),
            None => {
                let tb = ui.create("TextBlock");
                ui.set(tb, p::TEXT, Value::from(data.display_string()));
                Some(tb)
            }
        },
    };
    if let Some(c) = child {
        ui.node_mut(c).logical_parent = Some(id);
        let n = ui.children(id).len();
        ui.insert_child(id, n, c);
        let st = &mut ui.node_mut(id).state;
        if header {
            st.header_child = Some(c);
        } else {
            st.content_child = Some(c);
        }
    }
    true
}

/// True in the display modes where the open pane covers the content.
pub fn split_view_is_overlay(ui: &Ui, id: NodeId) -> bool {
    matches!(ui.get_i64(id, p::DISPLAY_MODE), 2 | 3)
}

/// Avalonia closes an overlay pane on a press outside it.
pub fn split_view_light_dismiss(ui: &mut Ui, target: NodeId) {
    let open: Vec<NodeId> = OPEN_SPLIT_VIEWS.with(|s| s.borrow().clone());
    for sv in open {
        if !ui.exists(sv) || !ui.get_bool(sv, p::IS_PANE_OPEN) || !split_view_is_overlay(ui, sv) {
            continue;
        }
        let inside = ui
            .node(sv)
            .state
            .header_child
            .is_some_and(|pane| ui.is_ancestor_or_self(pane, target));
        if !inside {
            ui.set_from_ui(sv, p::IS_PANE_OPEN, Value::Bool(false));
        }
    }
}

thread_local! {
    /// Split views whose pane is open, for light dismiss.
    static OPEN_SPLIT_VIEWS: std::cell::RefCell<Vec<NodeId>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn update_header(ui: &mut Ui, id: NodeId) -> bool {
    let header = ui.get(id, p::HEADER);
    let template = ui.get(id, p::HEADER_TEMPLATE);
    let tmpl = find_data_template(ui, id, &template, &header);
    let st = &ui.node(id).state;
    if st.header_key.as_ref().is_some_and(|k| k.same(&header))
        && st
            .header_child
            .is_none_or(|c| ui.exists(c) && ui.parent(c) == Some(id))
    {
        return false;
    }
    if let Some(old) = ui.node_mut(id).state.header_child.take() {
        if ui.exists(old) {
            let generated = !matches!(ui.node(id).state.header_key, Some(Value::Node(_)));
            ui.detach(old);
            if generated {
                ui.destroy(old);
            }
        }
    }
    ui.node_mut(id).state.header_key = Some(header.clone());
    let child = match &header {
        Value::Null => None,
        Value::Node(n) => Some(*n),
        data => match &tmpl {
            Some(t) => t.build(ui, Some(id), data),
            None => {
                let tb = ui.create("TextBlock");
                ui.set(tb, p::TEXT, Value::from(data.display_string()));
                Some(tb)
            }
        },
    };
    if let Some(c) = child {
        ui.insert_child(id, 0, c);
        ui.node_mut(id).state.header_child = Some(c);
    }
    true
}

// ----- popups ----------------------------------------------------------------------

/// Opens/closes the popup owned by `id` (combo drop-downs, context menus,
/// submenus, `Popup` controls, tooltips).
pub fn update_popup(ui: &mut Ui, id: NodeId) -> bool {
    let kind = ui.kind(id);
    let want_open = match kind {
        // A templated combo box opens its template's `PART_Popup`.
        Kind::ComboBox => {
            ui.node(id).state.template_root.is_none() && ui.get_bool(id, p::IS_DROP_DOWN_OPEN)
        }
        Kind::MenuItem => ui.get_bool(id, p::IS_SUB_MENU_OPEN) && items::item_count(ui, id) > 0,
        Kind::Popup | Kind::ContextMenu | Kind::ToolTip | Kind::Flyout => {
            ui.get_bool(id, p::IS_OPEN)
        }
        _ => return false,
    };
    let popup = ui.node(id).state.popup.filter(|p| ui.exists(*p));
    let is_open = popup.is_some_and(|p| ui.parent(p).is_some());
    if want_open == is_open {
        return false;
    }
    if want_open {
        let root = match popup {
            Some(p) => p,
            None => {
                let Some(p) = create_popup_root(ui, id) else {
                    return false;
                };
                ui.node_mut(id).state.popup = Some(p);
                p
            }
        };
        if let Some(overlay) = overlay_of(ui, id) {
            ui.add_child(overlay, root);
            ui.node_mut(root).inheritance_parent = Some(id);
            ui.node_mut(root).logical_parent = Some(id);
            ui.mark_subtree_style_dirty(root);
            ui.bindings_dirty = true;
        }
        // `ShowMode` Standard: the flyout's content takes focus.
        if kind == Kind::Flyout && ui.get_i64(id, p::SHOW_MODE) == 0 {
            FOCUS_ON_OPEN.with(|f| f.borrow_mut().push(root));
        }
    } else if let Some(p) = popup {
        ui.detach(p);
        ui.node_mut(p).inheritance_parent = Some(id);
        ui.node_mut(p).logical_parent = Some(id);
    }
    true
}

/// The popup content for `owner`.
fn create_popup_root(ui: &mut Ui, owner: NodeId) -> Option<NodeId> {
    let kind = ui.kind(owner);
    let root = ui.create("Border");
    ui.add_class(root, "popup");
    ui.node_mut(root).inheritance_parent = Some(owner);
    ui.node_mut(root).logical_parent = Some(owner);
    ui.node_mut(root).state.popup = Some(owner); // back-reference: popup owner
    match kind {
        Kind::ComboBox | Kind::MenuItem | Kind::ContextMenu => {
            let sv = ui.create("ScrollViewer");
            let presenter = ui.create("ItemsPresenter");
            ui.node_mut(presenter).templated_parent = Some(owner);
            ui.node_mut(presenter).logical_parent = Some(owner);
            ui.set(sv, p::CONTENT, Value::Node(presenter));
            ui.set(root, p::CHILD, Value::Node(sv));
            if kind == Kind::ComboBox {
                ui.add_class(root, "dropdown");
                let max = ui.get_f64(owner, p::MAX_DROP_DOWN_HEIGHT);
                ui.set(root, p::MAX_HEIGHT, Value::Double(max));
            } else {
                ui.add_class(root, "menu");
            }
        }
        Kind::Popup | Kind::Flyout => {
            let child = ui.get(owner, p::CHILD);
            let child = if child.is_null() {
                ui.get(owner, p::CONTENT)
            } else {
                child
            };
            if let Value::Node(c) = child {
                ui.detach(c);
                ui.set(root, p::CHILD, Value::Node(c));
            }
            // A templated popup's classes style its root (`dropdown`, `bare`).
            let classes: Vec<String> = ui
                .node(owner)
                .classes
                .iter()
                .map(|c| c.to_string())
                .collect();
            if kind == Kind::Popup && !classes.is_empty() {
                for c in classes {
                    ui.add_class(root, &c);
                }
            } else if kind == Kind::Popup && ui.node(owner).templated_parent.is_some() {
                // A Fluent template's popup draws its own chrome.
                ui.add_class(root, "bare");
            } else {
                ui.add_class(root, "flyout");
            }
        }
        Kind::ToolTip => {
            let cp = ui.create("ContentPresenter");
            let content = ui.get(owner, p::CONTENT);
            ui.set(cp, p::CONTENT, content);
            ui.set(root, p::CHILD, Value::Node(cp));
            ui.add_class(root, "tooltip");
        }
        _ => {}
    }
    Some(root)
}

/// The control owning popup root `root`, if `root` is a popup root.
pub fn popup_owner(ui: &Ui, root: NodeId) -> Option<NodeId> {
    let n = ui.try_node(root)?;
    let owner = n.state.popup?;
    (ui.try_node(owner)?.state.popup == Some(root)).then_some(owner)
}

/// Closes every open popup in `window` that does not contain `keep`.
///
/// With `keep` (a press at that control) this is Avalonia's light dismiss:
/// a `Popup` closes only when `IsLightDismissEnabled`, and the result says
/// whether a closed popup consumes the press (its
/// `OverlayDismissEventPassThrough` is off).
pub fn close_popups(ui: &mut Ui, window: NodeId, keep: Option<NodeId>) -> bool {
    let Some(overlay) = ui.node(window).state.panel.filter(|o| ui.exists(*o)) else {
        return false;
    };
    let mut consumed = false;
    let roots: Vec<NodeId> = ui.children(overlay).to_vec();
    for root in roots {
        // Notification managers live in the overlay but are not popups.
        if popup_owner(ui, root).is_none() && ui.kind(root) != Kind::Border {
            continue;
        }
        if let Some(k) = keep {
            if ui.is_ancestor_or_self(root, k) {
                continue;
            }
            // Keep ancestors' popups of a submenu chain.
            if let Some(owner) = popup_owner(ui, root) {
                if popup_contains_chain(ui, owner, k) {
                    continue;
                }
                match ui.kind(owner) {
                    Kind::Popup if !ui.get_bool(owner, p::IS_LIGHT_DISMISS_ENABLED) => continue,
                    Kind::Popup | Kind::Flyout => {
                        // `OverlayInputPassThroughElement` gets the press
                        // that closes the popup.
                        let pass_through = ui
                            .get(owner, p::OVERLAY_INPUT_PASS_THROUGH_ELEMENT)
                            .as_node()
                            .is_some_and(|e| ui.exists(e) && ui.is_ancestor_or_self(e, k));
                        consumed |= !ui.get_bool(owner, p::OVERLAY_DISMISS_EVENT_PASS_THROUGH)
                            && !pass_through;
                    }
                    // A combo box's drop-down consumes the press; context
                    // menus, menus and tool tips pass it on.
                    Kind::ComboBox => consumed = true,
                    _ => {}
                }
            }
        }
        close_popup_root(ui, root);
    }
    consumed
}

fn popup_contains_chain(ui: &Ui, owner: NodeId, target: NodeId) -> bool {
    // `target` lies inside a popup whose owner chain passes through `owner`'s popup.
    let mut cur = Some(target);
    while let Some(c) = cur {
        if c == owner {
            return true;
        }
        cur = ui.inheritance_parent(c);
    }
    false
}

pub fn close_popup_root(ui: &mut Ui, root: NodeId) {
    let Some(owner) = popup_owner(ui, root) else {
        ui.detach(root);
        return;
    };
    match ui.kind(owner) {
        Kind::ComboBox => ui.set_from_ui(owner, p::IS_DROP_DOWN_OPEN, Value::Bool(false)),
        Kind::MenuItem => ui.set(owner, p::IS_SUB_MENU_OPEN, Value::Bool(false)),
        _ => ui.set_from_ui(owner, p::IS_OPEN, Value::Bool(false)),
    }
    ui.detach(root);
}

/// Sets a value at the template layer (container values that local values override).
pub fn set_template_value(ui: &mut Ui, id: NodeId, prop: Prop, v: Value) {
    ui.set_layer(id, prop, Layer::Template, Some(v));
}
