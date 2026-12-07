//! Behaviour of the composite controls whose looks are theme templates
//! (`theme_controls`): this module wires their named `PART_` elements once the
//! template is applied and reacts to their properties.

use super::items;
use crate::anim;
use crate::data::VecList;
use crate::date::{self, Date, Time};
use crate::props::{p, Prop};
use crate::tree::{with_ui, EventArgs, Layer, NodeId, RoutedEvent, Ui};
use crate::types::{self, Kind};
use crate::value::*;
use crate::Thickness;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    /// Set while this module writes properties it also observes.
    static SYNCING: Cell<bool> = const { Cell::new(false) };
    /// When each popup-owning control last lost its popup to light dismiss,
    /// so the click that dismissed it does not reopen it.
    static DISMISSED: RefCell<HashMap<NodeId, f64>> = RefCell::new(HashMap::new());
    /// Notification callbacks, by card.
    static NOTIFICATIONS: RefCell<HashMap<NodeId, NotificationCallbacks>> = RefCell::new(HashMap::new());
    /// Pending `RefreshContainer` completions.
    static REFRESHING: RefCell<HashMap<NodeId, u64>> = RefCell::new(HashMap::new());
}

fn syncing() -> bool {
    SYNCING.with(Cell::get)
}

fn synced<R>(f: impl FnOnce() -> R) -> R {
    let was = SYNCING.with(|s| s.replace(true));
    let r = f();
    SYNCING.with(|s| s.set(was));
    r
}

/// The control types this module drives, most derived first.
const ROLES: &[&str] = &[
    "ToggleSplitButton",
    "SplitButton",
    "ButtonSpinner",
    "HyperlinkButton",
    "AutoCompleteBox",
    "CalendarDatePicker",
    "Calendar",
    "DatePicker",
    "TimePicker",
    "CommandBarButton",
    "CommandBarToggleButton",
    "CommandBar",
    "Carousel",
    "PipsPager",
    "RefreshContainer",
    "NotificationCard",
    "WindowNotificationManager",
    "TransitioningContentControl",
    "MaskedTextBox",
    "SelectableTextBlock",
];

/// The composite control type `id` is or derives from.
pub fn role(ui: &Ui, id: NodeId) -> Option<&'static str> {
    let mut t = types::lookup(ui.type_name(id));
    while let Some(info) = t {
        if let Some(r) = ROLES.iter().find(|r| **r == info.name) {
            return Some(r);
        }
        t = info.base.and_then(types::lookup);
    }
    None
}

pub fn is(ui: &Ui, id: NodeId, role_name: &str) -> bool {
    role(ui, id) == Some(role_name)
}

pub fn part(ui: &Ui, id: NodeId, name: &str) -> Option<NodeId> {
    ui.try_node(id)?
        .state
        .parts
        .get(name)
        .copied()
        .filter(|n| ui.exists(*n))
}

/// Registers `f` for `event` on `node`; it runs with the UI borrowed.
fn on(ui: &mut Ui, node: NodeId, event: &str, f: impl Fn(&mut Ui, &mut RoutedEvent) + 'static) {
    ui.add_handler(
        node,
        event,
        Rc::new(move |e: &mut RoutedEvent| with_ui(|ui| f(ui, e))),
    );
}

/// Runs `f` when `prop` of `node` changes.
fn watch(ui: &mut Ui, node: NodeId, prop: Prop, f: impl Fn(&mut Ui, &Value) + 'static) {
    ui.observe(
        node,
        prop,
        Rc::new(move |e: &mut RoutedEvent| {
            if let EventArgs::Changed { new, .. } = &e.args {
                let new = new.clone();
                with_ui(|ui| f(ui, &new));
            }
        }),
    );
}

fn on_click(ui: &mut Ui, node: NodeId, f: impl Fn(&mut Ui) + 'static) {
    on(ui, node, "Click", move |ui, e| {
        e.handled = true;
        f(ui);
    });
}

fn set_class(ui: &mut Ui, id: NodeId, class: &str, on: bool) {
    let has = ui.try_node(id).is_some_and(|n| n.has_class(class));
    if on && !has {
        ui.add_class(id, class);
    } else if !on && has {
        ui.remove_class(id, class);
    }
}

fn set_pseudo_named(ui: &mut Ui, id: NodeId, name: &str, on: bool) {
    let bit = ui.pseudo_bit(name);
    ui.set_pseudo(id, bit, on);
}

fn set_if_changed(ui: &mut Ui, id: NodeId, prop: Prop, v: Value) {
    if !ui.get(id, prop).same(&v) {
        ui.set(id, prop, v);
    }
}

fn set_text(ui: &mut Ui, id: Option<NodeId>, text: &str) {
    if let Some(id) = id {
        set_if_changed(ui, id, p::TEXT, Value::str(text));
    }
}

fn set_visible(ui: &mut Ui, id: Option<NodeId>, visible: bool) {
    if let Some(id) = id {
        set_if_changed(ui, id, p::IS_VISIBLE, Value::Bool(visible));
    }
}

fn node_list(v: &Value) -> Vec<NodeId> {
    match v {
        Value::Node(n) => vec![*n],
        Value::List(l) => (0..l.len()).filter_map(|i| l.get(i).as_node()).collect(),
        _ => Vec::new(),
    }
}

fn list_values(v: &Value) -> Vec<Value> {
    match v {
        Value::List(l) => (0..l.len()).map(|i| l.get(i)).collect(),
        Value::Strings(s) => s.iter().map(Value::str).collect(),
        Value::Null => Vec::new(),
        other => vec![other.clone()],
    }
}

fn strings(items: impl IntoIterator<Item = String>) -> Value {
    Value::List(VecList::from_vec(
        items.into_iter().map(Value::from).collect(),
    ))
}

/// A popup part that follows `owner`'s `IsDropDownOpen`, and clears it when
/// the popup is light-dismissed.
fn bind_drop_down(ui: &mut Ui, owner: NodeId, popup: Option<NodeId>) {
    let Some(popup) = popup else {
        return;
    };
    ui.set(popup, p::PLACEMENT_TARGET, Value::Node(owner));
    // Observers run after the change, so look at the popup as it is now.
    watch(ui, popup, p::IS_OPEN, move |ui, _| {
        if !ui.get_bool(popup, p::IS_OPEN) && ui.get_bool(owner, p::IS_DROP_DOWN_OPEN) {
            DISMISSED.with(|d| d.borrow_mut().insert(owner, anim::now()));
            ui.set_from_ui(owner, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
        }
    });
    let open = ui.get_bool(owner, p::IS_DROP_DOWN_OPEN);
    ui.set(popup, p::IS_OPEN, Value::Bool(open));
}

/// Toggles `owner`'s drop-down, unless light dismiss just closed it.
fn toggle_drop_down(ui: &mut Ui, owner: NodeId) {
    let open = ui.get_bool(owner, p::IS_DROP_DOWN_OPEN);
    let just_closed = DISMISSED
        .with(|d| d.borrow_mut().remove(&owner))
        .is_some_and(|t| (anim::now() - t).abs() < 0.3);
    if !open && just_closed {
        return;
    }
    ui.set_from_ui(owner, p::IS_DROP_DOWN_OPEN, Value::Bool(!open));
}

fn popup_part(ui: &Ui, id: NodeId) -> Option<NodeId> {
    part(ui, id, "PART_Popup")
}

/// Opens or closes the flyout attached to `owner` (`Button.Flyout`).
pub fn toggle_flyout(ui: &mut Ui, owner: NodeId) {
    if let Value::Node(flyout) = ui.get(owner, p::FLYOUT) {
        if ui.exists(flyout) {
            ui.set(flyout, p::PLACEMENT_TARGET, Value::Node(owner));
            ui.node_mut(flyout).inheritance_parent = Some(owner);
            ui.node_mut(flyout).state.at_pointer = false;
            let open = ui.get_bool(flyout, p::IS_OPEN);
            ui.set(flyout, p::IS_OPEN, Value::Bool(!open));
            super::update_popup(ui, flyout);
        }
    }
}

fn run_command(ui: &mut Ui, id: NodeId) {
    if let Value::Command(cmd) = ui.get(id, p::COMMAND) {
        let param = ui.get(id, p::COMMAND_PARAMETER);
        ui.defer(move || {
            if cmd.can_execute(&param) {
                cmd.execute(param);
            }
        });
    }
}

// ----- hooks --------------------------------------------------------------------------------

/// Called once a control's template is built and its parts collected.
pub fn template_applied(ui: &mut Ui, id: NodeId) {
    let Some(r) = role(ui, id) else {
        return;
    };
    match r {
        "SplitButton" | "ToggleSplitButton" => split_button_setup(ui, id),
        "ButtonSpinner" => spinner_setup(ui, id),
        "AutoCompleteBox" => auto_complete_setup(ui, id),
        "Calendar" => calendar_setup(ui, id),
        "CalendarDatePicker" => calendar_picker_setup(ui, id),
        "DatePicker" => date_picker_setup(ui, id),
        "TimePicker" => time_picker_setup(ui, id),
        "CommandBar" => command_bar_setup(ui, id),
        "CommandBarButton" | "CommandBarToggleButton" => command_button_layout(ui, id),
        "PipsPager" => pips_setup(ui, id),
        "RefreshContainer" => refresh_setup(ui, id),
        "NotificationCard" => card_setup(ui, id),
        "WindowNotificationManager" => manager_layout(ui, id),
        "TransitioningContentControl" => {
            set_visible(ui, part(ui, id, "PART_ContentPresenter2"), false);
        }
        _ => {}
    }
}

/// Property-change reactions of the composite controls.
pub fn property_changed(ui: &mut Ui, id: NodeId, kind: Kind, prop: Prop, old: &Value, new: &Value) {
    match kind {
        Kind::Composite | Kind::CompositeContent | Kind::Carousel => {}
        Kind::TextBox if prop == p::MASK || prop == p::PROMPT_CHAR => {
            mask_reset(ui, id);
            return;
        }
        Kind::TextBlock if prop == p::SELECTION_START || prop == p::SELECTION_END => {
            // Programmatic selection (the pointer keeps both in step).
            let start = ui.get_i64(id, p::SELECTION_START).max(0) as usize;
            let end = ui.get_i64(id, p::SELECTION_END).max(0) as usize;
            let st = &mut ui.node_mut(id).state;
            let current = match st.selection_anchor {
                Some(a) => (a.min(st.caret), a.max(st.caret)),
                None => (st.caret, st.caret),
            };
            if current != (start.min(end), start.max(end)) {
                st.selection_anchor = Some(start);
                st.caret = end;
            }
            ui.render_dirty = true;
            return;
        }
        Kind::Button | Kind::ToggleButton if prop == p::IS_VISITED => {
            set_pseudo_named(ui, id, "visited", new.is_truthy());
            return;
        }
        Kind::Button | Kind::ToggleButton if prop == p::ICON || prop == p::LABEL => {
            if ui.node(id).state.template_root.is_some() {
                command_button_layout(ui, id);
            }
            return;
        }
        _ => return,
    }
    let Some(r) = role(ui, id) else {
        return;
    };
    let has_template = ui.node(id).state.template_root.is_some();
    match (r, prop) {
        (_, p::IS_DROP_DOWN_OPEN) => {
            let open = new.is_truthy();
            match r {
                "AutoCompleteBox" => {
                    let (before, after) = if open {
                        ("DropDownOpening", "DropDownOpened")
                    } else {
                        ("DropDownClosing", "DropDownClosed")
                    };
                    ui.raise(id, before, EventArgs::None);
                    ui.raise(id, after, EventArgs::None);
                }
                "CalendarDatePicker" if !open => ui.raise(id, "CalendarClosed", EventArgs::None),
                _ => {}
            }
            if let Some(popup) = popup_part(ui, id) {
                set_if_changed(ui, popup, p::IS_OPEN, Value::Bool(new.is_truthy()));
            }
            if new.is_truthy() {
                match r {
                    "CalendarDatePicker" => calendar_picker_opened(ui, id),
                    "DatePicker" => date_picker_opened(ui, id),
                    "TimePicker" => time_picker_opened(ui, id),
                    "AutoCompleteBox" => auto_complete_opened(ui, id),
                    _ => {}
                }
            }
        }
        ("Calendar", _) => calendar_changed(ui, id, prop, old, new),
        ("CalendarDatePicker", p::SELECTED_DATE) => {
            changed_event(ui, id, "SelectedDateChanged", prop, old, new);
            calendar_picker_text(ui, id);
        }
        ("CalendarDatePicker", p::SELECTED_DATE_FORMAT | p::CUSTOM_DATE_FORMAT_STRING) => {
            calendar_picker_text(ui, id)
        }
        ("DatePicker", p::SELECTED_DATE) => {
            changed_event(ui, id, "SelectedDateChanged", prop, old, new);
            date_picker_text(ui, id);
        }
        (
            "DatePicker",
            p::DAY_FORMAT
            | p::MONTH_FORMAT
            | p::YEAR_FORMAT
            | p::DAY_VISIBLE
            | p::MONTH_VISIBLE
            | p::YEAR_VISIBLE,
        ) => date_picker_text(ui, id),
        ("TimePicker", p::SELECTED_TIME) => {
            changed_event(ui, id, "SelectedTimeChanged", prop, old, new);
            time_picker_text(ui, id);
        }
        ("TimePicker", p::CLOCK_IDENTIFIER | p::USE_SECONDS) => time_picker_text(ui, id),
        ("AutoCompleteBox", p::TEXT) if !syncing() => {
            if let Some(tb) = part(ui, id, "PART_TextBox") {
                let text = new.as_str().unwrap_or("").to_string();
                synced(|| set_if_changed(ui, tb, p::TEXT, Value::str(&text)));
            }
            ui.raise(id, "TextChanged", EventArgs::None);
            // Text set by the application searches as typing would, without
            // opening the drop-down.
            let text = new.as_str().unwrap_or("").to_string();
            let min = ui.get_i64(id, p::MINIMUM_PREFIX_LENGTH);
            let search = if min >= 0 && text.chars().count() as i64 >= min {
                text
            } else {
                String::new()
            };
            set_if_changed(ui, id, p::SEARCH_TEXT, Value::str(&search));
        }
        ("AutoCompleteBox", p::SELECTED_ITEM) => {
            // The selected item's text becomes the text, without a search.
            if !new.is_null() && !syncing() {
                let text = item_text(ui, id, "", new);
                if ui.get_string(id, p::TEXT) != text {
                    synced(|| {
                        if let Some(tb) = part(ui, id, "PART_TextBox") {
                            set_if_changed(ui, tb, p::TEXT, Value::str(&text));
                        }
                        ui.set_from_ui(id, p::TEXT, Value::str(&text));
                    });
                    ui.raise(id, "TextChanged", EventArgs::None);
                }
            }
            ui.raise(
                id,
                "SelectionChanged",
                EventArgs::Selection {
                    added: if new.is_null() {
                        vec![]
                    } else {
                        vec![new.clone()]
                    },
                    removed: if old.is_null() {
                        vec![]
                    } else {
                        vec![old.clone()]
                    },
                },
            );
        }
        ("ButtonSpinner", p::VALID_SPIN_DIRECTION | p::ALLOW_SPIN) if has_template => {
            spinner_update(ui, id)
        }
        ("CommandBar", p::PRIMARY_COMMANDS | p::SECONDARY_COMMANDS) if has_template => {
            command_bar_place(ui, id)
        }
        ("CommandBar", p::DEFAULT_LABEL_POSITION | p::OVERFLOW_BUTTON_VISIBILITY)
            if has_template =>
        {
            command_bar_place(ui, id);
            command_bar_overflow(ui, id);
        }
        (
            "CommandBar",
            p::ITEM_WIDTH_BOTTOM
            | p::ITEM_WIDTH_RIGHT
            | p::ITEM_WIDTH_COLLAPSED
            | p::IS_DYNAMIC_OVERFLOW_ENABLED,
        ) if has_template => command_bar_overflow(ui, id),
        ("CommandBar", p::IS_STICKY) => command_bar_sticky(ui, id),
        ("CommandBarButton" | "CommandBarToggleButton", p::DYNAMIC_OVERFLOW_ORDER) => {
            if let Some(bar) = owning_command_bar(ui, id) {
                command_bar_overflow(ui, bar);
            }
        }
        ("CommandBarButton" | "CommandBarToggleButton", p::LABEL_POSITION | p::IS_COMPACT)
            if has_template =>
        {
            command_button_layout(ui, id)
        }
        ("CommandBar", p::IS_OPEN) => {
            let (before, after) = if new.is_truthy() {
                ("Opening", "Opened")
            } else {
                ("Closing", "Closed")
            };
            ui.raise(id, before, EventArgs::None);
            ui.raise(id, after, EventArgs::None);
            if let Some(popup) = part(ui, id, "PART_OverflowPopup") {
                set_if_changed(ui, popup, p::IS_OPEN, Value::Bool(new.is_truthy()));
            }
        }
        ("Carousel", p::SELECTED_INDEX) => carousel_changed(ui, id, old, new),
        ("Carousel", p::VIEWPORT_FRACTION) => {
            carousel_show(ui, id);
            ui.invalidate_measure(id);
        }
        ("PipsPager", p::SELECTED_PAGE_INDEX) => {
            changed_event(ui, id, "SelectedIndexChanged", prop, old, new);
            pips_update(ui, id);
        }
        (
            "PipsPager",
            p::NUMBER_OF_PAGES
            | p::MAX_VISIBLE_PIPS
            | p::ORIENTATION
            | p::IS_PREVIOUS_BUTTON_VISIBLE
            | p::IS_NEXT_BUTTON_VISIBLE,
        ) if has_template => pips_update(ui, id),
        ("NotificationCard", p::NOTIFICATION_TYPE) => card_type(ui, id),
        ("NotificationCard", p::IS_CLOSED) if new.is_truthy() => {
            ui.raise(id, "NotificationClosed", EventArgs::None);
        }
        ("WindowNotificationManager", p::POSITION) if has_template => manager_layout(ui, id),
        ("TransitioningContentControl", p::CONTENT) if has_template => {
            transition_content(ui, id, old)
        }
        ("RefreshContainer", p::PULL_DIRECTION) if has_template => refresh_layout(ui, id),
        _ => {}
    }
}

fn changed_event(ui: &mut Ui, id: NodeId, event: &str, prop: Prop, old: &Value, new: &Value) {
    ui.raise(
        id,
        event,
        EventArgs::Changed {
            prop,
            old: old.clone(),
            new: new.clone(),
        },
    );
}

/// Extra reactions to a click on a button-kind control.
pub fn clicked(ui: &mut Ui, id: NodeId) {
    if is(ui, id, "HyperlinkButton") {
        if let Some(uri) = ui.get(id, p::NAVIGATE_URI).as_str().map(str::to_string) {
            if !uri.is_empty() {
                crate::platform::open_uri(&uri);
            }
        }
        ui.set_from_ui(id, p::IS_VISITED, Value::Bool(true));
    }
}

/// Per-frame upkeep during reconcile (carousel pages).
pub fn reconcile(ui: &mut Ui, id: NodeId) {
    if ui.kind(id) == Kind::Carousel {
        carousel_show(ui, id);
    }
}

// ----- SplitButton / ToggleSplitButton -----------------------------------------------------

fn split_button_setup(ui: &mut Ui, id: NodeId) {
    if let Some(primary) = part(ui, id, "PART_PrimaryButton") {
        on_click(ui, primary, move |ui| {
            if is(ui, id, "ToggleSplitButton") {
                let checked = ui.get(id, p::IS_CHECKED).as_bool() == Some(true);
                ui.set_from_ui(id, p::IS_CHECKED, Value::Bool(!checked));
            }
            ui.raise_bubbling(id, "Click", EventArgs::None);
            run_command(ui, id);
        });
    }
    if let Some(secondary) = part(ui, id, "PART_SecondaryButton") {
        on_click(ui, secondary, move |ui| toggle_flyout(ui, id));
    }
    if is(ui, id, "ToggleSplitButton") {
        let checked = ui.get(id, p::IS_CHECKED).as_bool() == Some(true);
        ui.set_pseudo(id, crate::tree::pseudo::CHECKED, checked);
        ui.set_pseudo(id, crate::tree::pseudo::UNCHECKED, !checked);
    }
}

// ----- ButtonSpinner ------------------------------------------------------------------------

fn spinner_setup(ui: &mut Ui, id: NodeId) {
    for (name, direction) in [("PART_IncreaseButton", 0), ("PART_DecreaseButton", 1)] {
        if let Some(b) = part(ui, id, name) {
            on_click(ui, b, move |ui| spin(ui, id, direction));
        }
    }
    on(ui, id, "PointerWheelChanged", move |ui, e| {
        if let EventArgs::Pointer(a) = &e.args {
            if a.delta.y != 0.0 {
                spin(ui, id, if a.delta.y > 0.0 { 0 } else { 1 });
                e.handled = true;
            }
        }
    });
    spinner_update(ui, id);
}

fn spinner_update(ui: &mut Ui, id: NodeId) {
    let valid = ui.get_i64(id, p::VALID_SPIN_DIRECTION);
    let allow = ui.get(id, p::ALLOW_SPIN).as_bool() != Some(false);
    if let Some(b) = part(ui, id, "PART_IncreaseButton") {
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(allow && valid & 1 != 0));
    }
    if let Some(b) = part(ui, id, "PART_DecreaseButton") {
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(allow && valid & 2 != 0));
    }
    if let Some(panel) = part(ui, id, "PART_SpinnerPanel") {
        let left = ui.get_i64(id, p::BUTTON_SPINNER_LOCATION) == 0;
        set_if_changed(
            ui,
            panel,
            p::GRID_COLUMN,
            Value::Int(if left { 0 } else { 1 }),
        );
        if let Some(cp) = part(ui, id, "PART_ContentPresenter") {
            set_if_changed(ui, cp, p::GRID_COLUMN, Value::Int(if left { 1 } else { 0 }));
        }
        if let Some(grid) = part(ui, id, "PART_Grid") {
            let cols = if left {
                vec![GridLength::AUTO, GridLength::star(1.0)]
            } else {
                vec![GridLength::star(1.0), GridLength::AUTO]
            };
            set_if_changed(
                ui,
                grid,
                p::COLUMN_DEFINITIONS,
                Value::GridLengths(Rc::new(cols)),
            );
        }
    }
}

/// Raises `Spin` (direction 0 increase, 1 decrease) when allowed.
pub fn spin(ui: &mut Ui, id: NodeId, direction: i64) {
    let valid = ui.get_i64(id, p::VALID_SPIN_DIRECTION);
    let bit = if direction == 0 { 1 } else { 2 };
    if ui.get(id, p::ALLOW_SPIN).as_bool() == Some(false) || valid & bit == 0 {
        return;
    }
    ui.raise_bubbling(
        id,
        "Spin",
        EventArgs::Changed {
            prop: p::VALID_SPIN_DIRECTION,
            old: Value::Null,
            new: Value::Int(direction),
        },
    );
}

// ----- AutoCompleteBox -----------------------------------------------------------------------

/// `AutoCompleteBox.ItemFilter`: (search text, item) -> keep.
pub struct ItemFilter(pub Box<dyn Fn(&str, &Value) -> bool>);

/// What a `CustomPopupPlacementCallback` decides: the offset, anchor,
/// gravity and constraint adjustment the positioner then applies.
pub struct CustomPlacement {
    pub offset: crate::geom::Point,
    pub anchor: i64,
    pub gravity: i64,
    pub constraint: i64,
}

/// `CustomPopupPlacementCallback`: called with the popup size and the
/// anchor rectangle (the placement target's bounds).
pub struct PopupPlacementCallback(
    pub Box<dyn Fn(crate::geom::Size, crate::geom::Rect) -> Option<CustomPlacement>>,
);
/// `AutoCompleteBox.TextFilter`: (search text, item text) -> keep.
pub struct TextFilter(pub Box<dyn Fn(&str, &str) -> bool>);
/// `AutoCompleteBox.ItemSelector`: (search text, item) -> new text.
pub struct ItemSelector(pub Box<dyn Fn(&str, &Value) -> String>);
/// `AutoCompleteBox.TextSelector`: (search text, item text) -> new text.
pub struct TextSelector(pub Box<dyn Fn(&str, &str) -> String>);
/// `AutoCompleteBox.AsyncPopulator`: starts a search; the host answers with
/// [`auto_complete_populated`].
pub struct AsyncPopulator(pub Box<dyn Fn(NodeId, &str)>);

fn any_of<T: 'static>(v: &Value) -> Option<Rc<T>> {
    match v {
        Value::Any(a) => a.clone().downcast::<T>().ok(),
        _ => None,
    }
}

fn auto_complete_setup(ui: &mut Ui, id: NodeId) {
    bind_drop_down(ui, id, popup_part(ui, id));
    if let Some(tb) = part(ui, id, "PART_TextBox") {
        let text = ui.get(id, p::TEXT);
        if !text.is_null() {
            synced(|| ui.set(tb, p::TEXT, text));
        }
        watch(ui, tb, p::TEXT, move |ui, _| {
            // Runs after the change: text this module wrote is already the
            // control's text; anything else was typed.
            let text = ui.get_string(tb, p::TEXT);
            if ui.get_string(id, p::TEXT) == text {
                return;
            }
            synced(|| ui.set_from_ui(id, p::TEXT, Value::str(&text)));
            ui.raise(id, "TextChanged", EventArgs::None);
            let focused = ui.focus == Some(tb);
            if focused {
                auto_complete_search(ui, id, &text);
            }
        });
        on(ui, tb, "LostFocus", move |ui, _| {
            if let Some(list) = part(ui, id, "PART_SelectingItemsControl") {
                if ui.focus.is_some_and(|f| ui.is_ancestor_or_self(list, f)) {
                    return;
                }
            }
            if ui.get_bool(id, p::IS_DROP_DOWN_OPEN) {
                ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
            }
        });
    }
    if let Some(list) = part(ui, id, "PART_SelectingItemsControl") {
        ui.set(list, p::FOCUSABLE, Value::Bool(false));
        on(ui, list, "Tapped", move |ui, _| {
            auto_complete_commit(ui, id)
        });
    }
}

fn item_text(ui: &Ui, id: NodeId, search: &str, item: &Value) -> String {
    if let Some(sel) = any_of::<ItemSelector>(&ui.get(id, p::ITEM_SELECTOR)) {
        return (sel.0)(search, item);
    }
    let text = match item {
        Value::Node(n) => items::text_of(ui, *n),
        Value::Object(o) => match ui.get(id, p::VALUE_MEMBER_BINDING) {
            Value::Str(path) => o.get(&path).map(|v| v.display_string()).unwrap_or_default(),
            _ => item.display_string(),
        },
        other => other.display_string(),
    };
    if let Some(sel) = any_of::<TextSelector>(&ui.get(id, p::TEXT_SELECTOR)) {
        return (sel.0)(search, &text);
    }
    text
}

/// `AutoCompleteFilterMode` matching.
pub fn filter_matches(mode: i64, search: &str, text: &str) -> bool {
    let (s, t) = (search.to_lowercase(), text.to_lowercase());
    match mode {
        0 => true,
        1 | 3 => t.starts_with(&s),
        2 | 4 => text.starts_with(search),
        5 | 7 => t.contains(&s),
        6 | 8 => text.contains(search),
        9 | 11 => t == s,
        10 | 12 => text == search,
        _ => true,
    }
}

fn auto_complete_search(ui: &mut Ui, id: NodeId, text: &str) {
    let min = ui.get_i64(id, p::MINIMUM_PREFIX_LENGTH).max(0) as usize;
    if text.chars().count() < min.max(1) && min > 0 {
        ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
        return;
    }
    ui.set(id, p::SEARCH_TEXT, Value::str(text));
    let delay = match ui.get(id, p::MINIMUM_POPULATE_DELAY) {
        Value::Str(s) => anim::parse_duration(&s).unwrap_or(0.0),
        Value::Double(ms) => ms / 1000.0,
        // A `TimeSpan` from the ABI, in 100 ns ticks.
        Value::Int(ticks) => ticks as f64 / 1e7,
        _ => 0.0,
    };
    let text = text.to_string();
    if delay > 0.0 {
        anim::after(
            delay,
            Box::new(move |ui| {
                if ui.exists(id) && ui.get(id, p::SEARCH_TEXT).as_str() == Some(text.as_str()) {
                    auto_complete_populate(ui, id, &text);
                }
            }),
        );
    } else {
        auto_complete_populate(ui, id, &text);
    }
}

fn auto_complete_populate(ui: &mut Ui, id: NodeId, search: &str) {
    let text = search.to_string();
    ui.raise_then(
        id,
        "Populating",
        EventArgs::Text(text.clone()),
        move |ui, cancelled| {
            // A cancelled population is finished by `PopulateComplete`.
            if !cancelled && ui.exists(id) {
                auto_complete_populate_now(ui, id, &text);
            }
        },
    );
}

/// `AutoCompleteBox.PopulateComplete()`: shows the current items for the
/// current search.
pub fn populate_complete(ui: &mut Ui, id: NodeId) {
    let search = ui.get_string(id, p::SEARCH_TEXT);
    auto_complete_show(ui, id, &search);
}

fn auto_complete_populate_now(ui: &mut Ui, id: NodeId, search: &str) {
    if let Some(populator) = any_of::<AsyncPopulator>(&ui.get(id, p::ASYNC_POPULATOR)) {
        let search = search.to_string();
        ui.defer(move || (populator.0)(id, &search));
        return;
    }
    auto_complete_show(ui, id, search);
}

/// Completes an asynchronous population with `items`.
pub fn auto_complete_populated(ui: &mut Ui, id: NodeId, items_found: Vec<Value>) {
    if !ui.exists(id) {
        return;
    }
    ui.set(
        id,
        p::ITEMS_SOURCE,
        Value::List(VecList::from_vec(items_found)),
    );
    let search = ui.get_string(id, p::SEARCH_TEXT);
    auto_complete_show(ui, id, &search);
}

fn auto_complete_show(ui: &mut Ui, id: NodeId, search: &str) {
    let all: Vec<Value> = items::items_of(ui, id)
        .map(|l| (0..l.len()).map(|i| l.get(i)).collect())
        .unwrap_or_default();
    let mode = ui.get_i64(id, p::FILTER_MODE);
    let item_filter = any_of::<ItemFilter>(&ui.get(id, p::ITEM_FILTER));
    // Avalonia's rules: a `TextFilter` (set, or the `FilterMode`'s) filters
    // by text; without one, `Custom` filters with the `ItemFilter`. A
    // `TextFilter` set to null filters nothing.
    let text_filter = match ui.get_set_value(id, p::TEXT_FILTER) {
        Some(v) => any_of::<TextFilter>(&v).map(Some),
        None => Some(None),
    };
    let found: Vec<Value> = all
        .into_iter()
        .filter(|item| match &text_filter {
            Some(Some(f)) => (f.0)(search, &item_text(ui, id, search, item)),
            Some(None) if mode != 13 => {
                filter_matches(mode, search, &item_text(ui, id, search, item))
            }
            _ if mode == 13 => item_filter.as_ref().is_none_or(|f| (f.0)(search, item)),
            _ => true,
        })
        .collect();
    ui.raise(id, "Populated", EventArgs::None);
    let first = found.first().cloned();
    if let Some(list) = part(ui, id, "PART_SelectingItemsControl") {
        ui.set(
            list,
            p::ITEMS_SOURCE,
            Value::List(VecList::from_vec(found.clone())),
        );
        ui.set(list, p::SELECTED_INDEX, Value::Int(-1));
    }
    let open = !found.is_empty() && !search.is_empty();
    ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(open));
    // Text completion: fill in the rest of the first match, selected.
    if ui.get_bool(id, p::IS_TEXT_COMPLETION_ENABLED) && !search.is_empty() {
        if let (Some(item), Some(tb)) = (first, part(ui, id, "PART_TextBox")) {
            let full = item_text(ui, id, search, &item);
            if full.to_lowercase().starts_with(&search.to_lowercase()) && full != search {
                let typed = search.chars().count();
                let total = full.chars().count();
                synced(|| {
                    ui.set(tb, p::TEXT, Value::str(&full));
                    ui.set_from_ui(id, p::TEXT, Value::str(&full));
                });
                let st = &mut ui.node_mut(tb).state;
                st.selection_anchor = Some(typed);
                st.caret = total;
            }
        }
    }
}

fn auto_complete_opened(ui: &mut Ui, id: NodeId) {
    let width = ui.node(id).bounds.width;
    if let Some(list) = part(ui, id, "PART_SelectingItemsControl") {
        if width > 0.0 {
            ui.set(list, p::MIN_WIDTH, Value::Double(width));
        }
    }
}

/// Moves the drop-down selection, or commits / cancels it. Returns true if
/// the key was used.
fn auto_complete_key(ui: &mut Ui, id: NodeId, key: i32) -> bool {
    use crate::input::key;
    let open = ui.get_bool(id, p::IS_DROP_DOWN_OPEN);
    let Some(list) = part(ui, id, "PART_SelectingItemsControl") else {
        return false;
    };
    let count = items::item_count(ui, list) as i64;
    match key {
        k if (k == key::DOWN || k == key::UP) && open && count > 0 => {
            let cur = ui.get_i64(list, p::SELECTED_INDEX);
            let next = if k == key::DOWN {
                if cur + 1 >= count {
                    -1
                } else {
                    cur + 1
                }
            } else if cur <= -1 {
                count - 1
            } else {
                cur - 1
            };
            ui.set(list, p::SELECTED_INDEX, Value::Int(next));
            if next >= 0 {
                items::scroll_index_into_view(ui, list, next as usize);
                let item = items::items_of(ui, list)
                    .map(|l| l.get(next as usize))
                    .unwrap_or_default();
                let search = ui.get_string(id, p::SEARCH_TEXT);
                let text = item_text(ui, id, &search, &item);
                auto_complete_set_text(ui, id, &text);
            } else {
                let search = ui.get_string(id, p::SEARCH_TEXT);
                auto_complete_set_text(ui, id, &search);
            }
            true
        }
        k if k == key::DOWN && !open => {
            let text = ui.get_string(id, p::TEXT);
            auto_complete_populate(ui, id, &text);
            true
        }
        k if k == key::ENTER && open => {
            auto_complete_commit(ui, id);
            true
        }
        k if k == key::ESCAPE && open => {
            let search = ui.get_string(id, p::SEARCH_TEXT);
            auto_complete_set_text(ui, id, &search);
            ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
            true
        }
        _ => false,
    }
}

fn auto_complete_set_text(ui: &mut Ui, id: NodeId, text: &str) {
    if let Some(tb) = part(ui, id, "PART_TextBox") {
        synced(|| {
            ui.set(tb, p::TEXT, Value::str(text));
            ui.set_from_ui(id, p::TEXT, Value::str(text));
        });
        let n = text.chars().count();
        let st = &mut ui.node_mut(tb).state;
        st.caret = n;
        st.selection_anchor = None;
    }
}

fn auto_complete_commit(ui: &mut Ui, id: NodeId) {
    let Some(list) = part(ui, id, "PART_SelectingItemsControl") else {
        return;
    };
    let index = ui.get_i64(list, p::SELECTED_INDEX);
    if index >= 0 {
        let item = items::items_of(ui, list)
            .map(|l| l.get(index as usize))
            .unwrap_or_default();
        let search = ui.get_string(id, p::SEARCH_TEXT);
        let text = item_text(ui, id, &search, &item);
        auto_complete_set_text(ui, id, &text);
        ui.set_from_ui(id, p::SELECTED_ITEM, item);
    }
    ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
    if let Some(tb) = part(ui, id, "PART_TextBox") {
        crate::input::set_focus(ui, Some(tb));
    }
}

/// Keys for the composite controls, before the focused text box sees them.
pub fn key_down(ui: &mut Ui, target: NodeId, key: i32, mods: u32) -> bool {
    if ui.kind(target) == Kind::TextBlock {
        return is(ui, target, "SelectableTextBlock")
            && crate::input::text_block_key(ui, target, key, mods);
    }
    let Some(owner) = ui.try_node(target).and_then(|n| n.templated_parent) else {
        return mask_key(ui, target, key, mods);
    };
    match role(ui, owner) {
        Some("AutoCompleteBox") => auto_complete_key(ui, owner, key),
        Some("CalendarDatePicker") if key == crate::input::key::ENTER => {
            calendar_picker_parse(ui, owner);
            true
        }
        Some("CalendarDatePicker")
            if key == crate::input::key::DOWN && mods & crate::tree::modifiers::ALT != 0 =>
        {
            toggle_drop_down(ui, owner);
            true
        }
        _ => mask_key(ui, target, key, mods),
    }
}

// ----- Calendar -----------------------------------------------------------------------------

const CALENDAR_CELLS: usize = 42;

fn calendar_setup(ui: &mut Ui, id: NodeId) {
    if let Some(b) = part(ui, id, "PART_PreviousButton") {
        on_click(ui, b, move |ui| calendar_step(ui, id, -1));
    }
    if let Some(b) = part(ui, id, "PART_NextButton") {
        on_click(ui, b, move |ui| calendar_step(ui, id, 1));
    }
    if let Some(b) = part(ui, id, "PART_HeaderButton") {
        on_click(ui, b, move |ui| {
            let mode = ui.get_i64(id, p::DISPLAY_MODE);
            if mode < 2 {
                ui.set_from_ui(id, p::DISPLAY_MODE, Value::Int(mode + 1));
            }
        });
    }
    if let Some(names) = part(ui, id, "PART_DayNames") {
        for _ in 0..7 {
            let t = ui.create("TextBlock");
            ui.add_class(t, "calendarDayName");
            ui.add_child(names, t);
        }
    }
    if let Some(weeks) = part(ui, id, "PART_WeekNumbers") {
        for _ in 0..6 {
            let t = ui.create("TextBlock");
            ui.add_class(t, "calendarWeekNumber");
            ui.add_child(weeks, t);
        }
    }
    if let Some(days) = part(ui, id, "PART_Days") {
        for _ in 0..CALENDAR_CELLS {
            let b = ui.create("Button");
            ui.add_class(b, "calendarItem");
            ui.add_child(days, b);
            on_click(ui, b, move |ui| calendar_item_clicked(ui, id, b));
        }
    }
    on(ui, id, "PointerWheelChanged", move |ui, e| {
        if let EventArgs::Pointer(a) = &e.args {
            if a.delta.y != 0.0 {
                calendar_step(ui, id, if a.delta.y > 0.0 { -1 } else { 1 });
                e.handled = true;
            }
        }
    });
    calendar_refresh(ui, id);
}

fn calendar_range(ui: &Ui, id: NodeId) -> (Option<Date>, Option<Date>) {
    (
        date::date_of(&ui.get(id, p::DISPLAY_DATE_START)),
        date::date_of(&ui.get(id, p::DISPLAY_DATE_END)),
    )
}

/// The first of the month the calendar shows.
fn calendar_display(ui: &Ui, id: NodeId) -> Date {
    date::date_of(&ui.get(id, p::DISPLAY_DATE))
        .or_else(|| calendar_selected(ui, id).first().copied())
        .unwrap_or_else(Date::today)
        .first_of_month()
}

/// The calendar's selected dates, in selection order.
pub fn calendar_selected(ui: &Ui, id: NodeId) -> Vec<Date> {
    let mut v: Vec<Date> = list_values(&ui.get(id, p::SELECTED_DATES))
        .iter()
        .filter_map(date::date_of)
        .collect();
    if v.is_empty() {
        if let Some(d) = date::date_of(&ui.get(id, p::SELECTED_DATE)) {
            v.push(d);
        }
    }
    v
}

fn calendar_set_selection(ui: &mut Ui, id: NodeId, dates: Vec<Date>) {
    let old = calendar_selected(ui, id);
    let added: Vec<Value> = dates
        .iter()
        .filter(|d| !old.contains(d))
        .map(|d| Value::from(d.iso()))
        .collect();
    let removed: Vec<Value> = old
        .iter()
        .filter(|d| !dates.contains(d))
        .map(|d| Value::from(d.iso()))
        .collect();
    synced(|| {
        ui.set_from_ui(
            id,
            p::SELECTED_DATES,
            strings(dates.iter().map(|d| d.iso())),
        );
        let first = dates.first().map_or(Value::Null, |d| Value::from(d.iso()));
        ui.set_from_ui(id, p::SELECTED_DATE, first);
    });
    if !added.is_empty() || !removed.is_empty() {
        ui.raise(
            id,
            "SelectedDatesChanged",
            EventArgs::Selection { added, removed },
        );
    }
    calendar_refresh(ui, id);
}

fn calendar_changed(ui: &mut Ui, id: NodeId, prop: Prop, old: &Value, new: &Value) {
    match prop {
        p::SELECTED_DATE if !syncing() => {
            let dates: Vec<Date> = date::date_of(new).into_iter().collect();
            synced(|| {
                ui.set_from_ui(
                    id,
                    p::SELECTED_DATES,
                    strings(dates.iter().map(|d| d.iso())),
                );
            });
            if let Some(d) = dates.first() {
                if d.first_of_month() != calendar_display(ui, id) {
                    ui.set_from_ui(id, p::DISPLAY_DATE, Value::from(d.first_of_month().iso()));
                }
            }
            ui.raise(
                id,
                "SelectedDatesChanged",
                EventArgs::Selection {
                    added: if new.is_null() {
                        vec![]
                    } else {
                        vec![new.clone()]
                    },
                    removed: if old.is_null() {
                        vec![]
                    } else {
                        vec![old.clone()]
                    },
                },
            );
            calendar_refresh(ui, id);
        }
        p::DISPLAY_DATE => {
            changed_event(ui, id, "DisplayDateChanged", prop, old, new);
            calendar_refresh(ui, id);
        }
        p::DISPLAY_MODE => {
            changed_event(ui, id, "DisplayModeChanged", prop, old, new);
            calendar_refresh(ui, id);
        }
        p::SELECTED_DATES
        | p::FIRST_DAY_OF_WEEK
        | p::IS_TODAY_HIGHLIGHTED
        | p::DISPLAY_DATE_START
        | p::DISPLAY_DATE_END
        | p::IS_WEEK_NUMBER_VISIBLE
        | p::WEEK_NUMBER_RULE
        | p::SELECTION_MODE => calendar_refresh(ui, id),
        _ => {}
    }
}

fn calendar_step(ui: &mut Ui, id: NodeId, dir: i32) {
    let display = calendar_display(ui, id);
    let months = match ui.get_i64(id, p::DISPLAY_MODE) {
        0 => dir,
        1 => 12 * dir,
        _ => 120 * dir,
    };
    let mut next = display.add_months(months);
    let (start, end) = calendar_range(ui, id);
    if let Some(s) = start {
        if next < s.first_of_month() {
            next = s.first_of_month();
        }
    }
    if let Some(e) = end {
        if next > e.first_of_month() {
            next = e.first_of_month();
        }
    }
    if next != display {
        ui.set_from_ui(id, p::DISPLAY_DATE, Value::from(next.iso()));
    }
}

fn calendar_item_clicked(ui: &mut Ui, id: NodeId, button: NodeId) {
    let Some(d) = ui.get(button, p::TAG).as_str().and_then(Date::parse) else {
        return;
    };
    let display = calendar_display(ui, id);
    match ui.get_i64(id, p::DISPLAY_MODE) {
        0 => {
            if d.first_of_month() != display {
                ui.set_from_ui(id, p::DISPLAY_DATE, Value::from(d.first_of_month().iso()));
            }
            let current = calendar_selected(ui, id);
            let dates = match ui.get_i64(id, p::SELECTION_MODE) {
                3 => return,
                1 => {
                    let range_tap = ui.get_bool(id, p::ALLOW_TAP_RANGE_SELECTION)
                        || crate::input::modifiers_down() & crate::tree::modifiers::SHIFT != 0;
                    match current.first() {
                        Some(&a) if range_tap && current.len() == 1 && a != d => {
                            let (lo, hi) = if a < d { (a, d) } else { (d, a) };
                            let n = hi.days_from_epoch() - lo.days_from_epoch();
                            let mut v: Vec<Date> = (0..=n).map(|i| lo.add_days(i)).collect();
                            if a > d {
                                v.reverse();
                            }
                            v
                        }
                        _ => vec![d],
                    }
                }
                2 => {
                    let mut v = current;
                    if let Some(i) = v.iter().position(|x| *x == d) {
                        v.remove(i);
                    } else {
                        v.push(d);
                    }
                    v
                }
                _ => vec![d],
            };
            calendar_set_selection(ui, id, dates);
            // The calendar of a CalendarDatePicker: a day click picks it.
            if let Some(picker) = ui.try_node(id).and_then(|n| n.templated_parent) {
                if is(ui, picker, "CalendarDatePicker") {
                    ui.set_from_ui(picker, p::SELECTED_DATE, Value::from(d.iso()));
                    ui.set_from_ui(picker, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
                }
            }
        }
        1 => {
            ui.set_from_ui(id, p::DISPLAY_DATE, Value::from(d.first_of_month().iso()));
            ui.set_from_ui(id, p::DISPLAY_MODE, Value::Int(0));
        }
        _ => {
            let target = Date::new(d.year, display.month, 1).unwrap_or(d);
            ui.set_from_ui(id, p::DISPLAY_DATE, Value::from(target.iso()));
            ui.set_from_ui(id, p::DISPLAY_MODE, Value::Int(1));
        }
    }
}

fn calendar_refresh(ui: &mut Ui, id: NodeId) {
    if ui.node(id).state.template_root.is_none() {
        return;
    }
    let mode = ui.get_i64(id, p::DISPLAY_MODE);
    let display = calendar_display(ui, id);
    let today = Date::today();
    let selected = calendar_selected(ui, id);
    let highlight_today = ui.get_bool(id, p::IS_TODAY_HIGHLIGHTED);
    let first_day = (ui.get_i64(id, p::FIRST_DAY_OF_WEEK).rem_euclid(7)) as u32;
    let (start, end) = calendar_range(ui, id);
    let header = match mode {
        0 => format!(
            "{} {}",
            date::MONTHS[display.month as usize - 1],
            display.year
        ),
        1 => display.year.to_string(),
        _ => {
            let d0 = display.year - display.year.rem_euclid(10);
            format!("{}-{}", d0, d0 + 9)
        }
    };
    if let Some(h) = part(ui, id, "PART_HeaderButton") {
        set_if_changed(ui, h, p::CONTENT, Value::from(header));
    }
    if let Some(prev) = part(ui, id, "PART_PreviousButton") {
        let can = start.is_none_or(|s| display > s.first_of_month());
        set_if_changed(ui, prev, p::IS_ENABLED, Value::Bool(can));
    }
    if let Some(next) = part(ui, id, "PART_NextButton") {
        let can = end.is_none_or(|e| display < e.first_of_month());
        set_if_changed(ui, next, p::IS_ENABLED, Value::Bool(can));
    }
    let names = part(ui, id, "PART_DayNames");
    set_visible(ui, names, mode == 0);
    if let Some(names) = names {
        for (i, t) in ui.children(names).to_vec().into_iter().enumerate() {
            let day = date::DAYS[(first_day as usize + i) % 7];
            set_text(ui, Some(t), &day[..2]);
        }
    }
    let Some(days) = part(ui, id, "PART_Days") else {
        return;
    };
    let (cols, rows) = if mode == 0 { (7, 6) } else { (4, 3) };
    set_if_changed(ui, days, p::COLUMNS, Value::Int(cols));
    set_if_changed(ui, days, p::ROWS, Value::Int(rows));
    let in_range = |d: Date| start.is_none_or(|s| d >= s) && end.is_none_or(|e| d <= e);
    let cells = ui.children(days).to_vec();
    let grid_start = {
        let back = (display.weekday() + 7 - first_day) % 7;
        display.add_days(-(back as i64))
    };
    // `IsWeekNumberVisible`: each row's week of the year by
    // `WeekNumberRule`, in the month view.
    let weeks = part(ui, id, "PART_WeekNumbers");
    set_visible(
        ui,
        weeks,
        mode == 0 && ui.get_bool(id, p::IS_WEEK_NUMBER_VISIBLE),
    );
    if let (Some(weeks), 0) = (weeks, mode) {
        let rule = ui.get_i64(id, p::WEEK_NUMBER_RULE);
        for (row, t) in ui.children(weeks).to_vec().into_iter().enumerate() {
            let week = grid_start
                .add_days(row as i64 * 7)
                .week_of_year(rule, first_day);
            set_text(ui, Some(t), &week.to_string());
        }
    }
    let multi = selected.len() > 1;
    for (i, b) in cells.into_iter().enumerate() {
        let (date, label, other, is_today, is_selected, visible, enabled) = match mode {
            0 => {
                let d = grid_start.add_days(i as i64);
                (
                    d,
                    d.day.to_string(),
                    d.month != display.month,
                    d == today,
                    selected.contains(&d),
                    true,
                    in_range(d),
                )
            }
            1 => {
                let d = Date::new(display.year, (i as u32 % 12) + 1, 1).unwrap_or(display);
                let month_in_range = start.is_none_or(|s| d >= s.first_of_month())
                    && end.is_none_or(|e| d <= e.first_of_month());
                (
                    d,
                    date::MONTHS[d.month as usize - 1][..3].to_string(),
                    false,
                    d.year == today.year && d.month == today.month,
                    selected
                        .iter()
                        .any(|s| s.year == d.year && s.month == d.month),
                    i < 12,
                    month_in_range,
                )
            }
            _ => {
                let d0 = display.year - display.year.rem_euclid(10) - 1;
                let year = d0 + i as i32;
                let d = Date::new(year, 1, 1).unwrap_or(display);
                let year_in_range =
                    start.is_none_or(|s| year >= s.year) && end.is_none_or(|e| year <= e.year);
                (
                    d,
                    year.to_string(),
                    i == 0 || i == 11,
                    year == today.year,
                    selected.iter().any(|s| s.year == year),
                    i < 12,
                    year_in_range,
                )
            }
        };
        set_if_changed(ui, b, p::TAG, Value::from(date.iso()));
        set_if_changed(ui, b, p::CONTENT, Value::from(label));
        set_if_changed(ui, b, p::IS_VISIBLE, Value::Bool(visible));
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(enabled));
        set_class(ui, b, "wide", mode != 0);
        set_class(ui, b, "otherMonth", other);
        set_class(ui, b, "today", highlight_today && is_today);
        set_class(ui, b, "selected", is_selected && !(multi && mode == 0));
        set_class(ui, b, "inRange", is_selected && multi && mode == 0);
        set_class(ui, b, "blackout", !enabled);
    }
}

// ----- CalendarDatePicker -------------------------------------------------------------------

fn calendar_picker_setup(ui: &mut Ui, id: NodeId) {
    bind_drop_down(ui, id, popup_part(ui, id));
    if let Some(b) = part(ui, id, "PART_Button") {
        on_click(ui, b, move |ui| toggle_drop_down(ui, id));
    }

    if let Some(tb) = part(ui, id, "PART_TextBox") {
        on(ui, tb, "LostFocus", move |ui, _| {
            calendar_picker_parse(ui, id)
        });
        if ui.get(id, p::WATERMARK).is_null() {
            let wm = match ui.get_i64(id, p::SELECTED_DATE_FORMAT) {
                0 => "dddd, MMMM d, yyyy".to_string(),
                2 => ui.get_string(id, p::CUSTOM_DATE_FORMAT_STRING),
                _ => "M/d/yyyy".to_string(),
            };
            ui.set(tb, p::WATERMARK, Value::from(wm));
        }
    }
    calendar_picker_text(ui, id);
}

fn calendar_picker_format(ui: &Ui, id: NodeId, d: Date) -> String {
    match ui.get_i64(id, p::SELECTED_DATE_FORMAT) {
        0 => d.long(),
        2 => {
            let pattern = ui.get_string(id, p::CUSTOM_DATE_FORMAT_STRING);
            if pattern.is_empty() {
                d.short()
            } else {
                d.format(&pattern)
            }
        }
        _ => d.short(),
    }
}

fn calendar_picker_text(ui: &mut Ui, id: NodeId) {
    let Some(tb) = part(ui, id, "PART_TextBox") else {
        return;
    };
    let text = date::date_of(&ui.get(id, p::SELECTED_DATE))
        .map(|d| calendar_picker_format(ui, id, d))
        .unwrap_or_default();
    synced(|| set_if_changed(ui, tb, p::TEXT, Value::from(text.clone())));
    ui.set_from_ui(id, p::TEXT, Value::from(text));
}

/// Parses the typed text into `SelectedDate`, raising `DateValidationError`
/// when it is not a date.
fn calendar_picker_parse(ui: &mut Ui, id: NodeId) {
    let Some(tb) = part(ui, id, "PART_TextBox") else {
        return;
    };
    let text = ui.get_string(tb, p::TEXT);
    let current = date::date_of(&ui.get(id, p::SELECTED_DATE));
    if text.trim().is_empty() {
        if current.is_some() {
            ui.set_from_ui(id, p::SELECTED_DATE, Value::Null);
        }
        return;
    }
    match Date::parse(text.trim()) {
        Some(d) if Some(d) != current => ui.set_from_ui(id, p::SELECTED_DATE, Value::from(d.iso())),
        Some(_) => calendar_picker_text(ui, id),
        None => {
            ui.raise(id, "DateValidationError", EventArgs::Text(text));
            calendar_picker_text(ui, id);
        }
    }
}

fn calendar_picker_opened(ui: &mut Ui, id: NodeId) {
    let Some(cal) = part(ui, id, "PART_Calendar") else {
        return;
    };
    for prop in [
        p::FIRST_DAY_OF_WEEK,
        p::IS_TODAY_HIGHLIGHTED,
        p::IS_WEEK_NUMBER_VISIBLE,
        p::WEEK_NUMBER_RULE,
        p::DISPLAY_DATE_START,
        p::DISPLAY_DATE_END,
    ] {
        let v = ui.get(id, prop);
        set_if_changed(ui, cal, prop, v);
    }
    let selected = date::date_of(&ui.get(id, p::SELECTED_DATE));
    let display = selected
        .or_else(|| date::date_of(&ui.get(id, p::DISPLAY_DATE)))
        .unwrap_or_else(Date::today);
    synced(|| {
        ui.set(
            cal,
            p::SELECTED_DATE,
            selected.map_or(Value::Null, |d| Value::from(d.iso())),
        );
        ui.set(
            cal,
            p::SELECTED_DATES,
            strings(selected.iter().map(|d| d.iso())),
        );
    });
    ui.set(cal, p::DISPLAY_MODE, Value::Int(0));
    ui.set(
        cal,
        p::DISPLAY_DATE,
        Value::from(display.first_of_month().iso()),
    );
    calendar_refresh(ui, cal);
    ui.raise(id, "CalendarOpened", EventArgs::None);
}

// ----- DatePicker ---------------------------------------------------------------------------

fn picker_common_setup(ui: &mut Ui, id: NodeId, accept: fn(&mut Ui, NodeId)) {
    bind_drop_down(ui, id, popup_part(ui, id));
    if let Some(b) = part(ui, id, "PART_FlyoutButton") {
        on_click(ui, b, move |ui| toggle_drop_down(ui, id));
    }
    if let Some(b) = part(ui, id, "PART_AcceptButton") {
        on_click(ui, b, move |ui| {
            accept(ui, id);
            ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(false));
        });
    }
    if let Some(b) = part(ui, id, "PART_DismissButton") {
        on_click(ui, b, move |ui| {
            ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, Value::Bool(false))
        });
    }
}

/// Lays the visible columns of a picker out left to right.
fn picker_columns(ui: &mut Ui, grid: Option<NodeId>, cells: &[(Option<NodeId>, bool)]) {
    let mut col = 0;
    for (cell, visible) in cells {
        set_visible(ui, *cell, *visible);
        if let (Some(c), true) = (cell, visible) {
            set_if_changed(ui, *c, p::GRID_COLUMN, Value::Int(col));
            col += 1;
        }
    }
    if let Some(g) = grid {
        let cols = vec![GridLength::star(1.0); col.max(1) as usize];
        set_if_changed(
            ui,
            g,
            p::COLUMN_DEFINITIONS,
            Value::GridLengths(Rc::new(cols)),
        );
    }
}

fn date_picker_setup(ui: &mut Ui, id: NodeId) {
    picker_common_setup(ui, id, date_picker_accept);
    date_picker_text(ui, id);
}

fn year_bounds(ui: &Ui, id: NodeId) -> (i32, i32) {
    let today = Date::today();
    let min = date::date_of(&ui.get(id, p::MIN_YEAR)).map_or(today.year - 100, |d| d.year);
    let max = date::date_of(&ui.get(id, p::MAX_YEAR)).map_or(today.year + 100, |d| d.year);
    (min.min(max), max.max(min))
}

fn strip_percent(s: &str) -> &str {
    s.strip_prefix('%').unwrap_or(s)
}

fn date_picker_text(ui: &mut Ui, id: NodeId) {
    let date = date::date_of(&ui.get(id, p::SELECTED_DATE));
    let fmt = |ui: &Ui, prop: Prop, default: &str| {
        let s = ui.get_string(id, prop);
        if s.is_empty() {
            default.to_string()
        } else {
            s
        }
    };
    let (month, day, year) = match date {
        Some(d) => (
            d.format(strip_percent(&fmt(ui, p::MONTH_FORMAT, "MMMM"))),
            d.format(strip_percent(&fmt(ui, p::DAY_FORMAT, "%d"))),
            d.format(strip_percent(&fmt(ui, p::YEAR_FORMAT, "yyyy"))),
        ),
        None => ("month".into(), "day".into(), "year".into()),
    };
    let blocks = [
        (part(ui, id, "PART_MonthTextBlock"), month, p::MONTH_VISIBLE),
        (part(ui, id, "PART_DayTextBlock"), day, p::DAY_VISIBLE),
        (part(ui, id, "PART_YearTextBlock"), year, p::YEAR_VISIBLE),
    ];
    let mut cells = Vec::new();
    let mut lists = Vec::new();
    for (i, (block, text, visible_prop)) in blocks.iter().enumerate() {
        set_text(ui, *block, text);
        if let Some(b) = block {
            set_class(ui, *b, "placeholder", date.is_none());
        }
        let visible = ui.get(id, *visible_prop).as_bool() != Some(false);
        cells.push((*block, visible));
        let list = [
            "PART_MonthSelector",
            "PART_DaySelector",
            "PART_YearSelector",
        ][i];
        lists.push((part(ui, id, list), visible));
    }
    picker_columns(ui, part(ui, id, "PART_ButtonContentGrid"), &cells);
    picker_columns(ui, part(ui, id, "PART_PickerHost"), &lists);
}

fn date_picker_opened(ui: &mut Ui, id: NodeId) {
    let d = date::date_of(&ui.get(id, p::SELECTED_DATE)).unwrap_or_else(Date::today);
    let (min, max) = year_bounds(ui, id);
    let month_fmt = {
        let s = ui.get_string(id, p::MONTH_FORMAT);
        if s.is_empty() {
            "MMMM".to_string()
        } else {
            s
        }
    };
    let lists = [
        (
            "PART_MonthSelector",
            (1..=12)
                .map(|m| {
                    Date::new(2000, m, 1)
                        .unwrap()
                        .format(strip_percent(&month_fmt))
                })
                .collect::<Vec<_>>(),
            d.month as i64 - 1,
        ),
        (
            "PART_DaySelector",
            (1..=31).map(|v: u32| v.to_string()).collect(),
            d.day as i64 - 1,
        ),
        (
            "PART_YearSelector",
            (min..=max).map(|y| y.to_string()).collect(),
            (d.year.clamp(min, max) - min) as i64,
        ),
    ];
    for (name, values, index) in lists {
        if let Some(list) = part(ui, id, name) {
            ui.set(list, p::ITEMS_SOURCE, strings(values));
            ui.set(list, p::SELECTED_INDEX, Value::Int(index));
            items::scroll_index_into_view(ui, list, index.max(0) as usize);
        }
    }
}

fn date_picker_accept(ui: &mut Ui, id: NodeId) {
    let index = |ui: &Ui, name: &str| part(ui, id, name).map(|l| ui.get_i64(l, p::SELECTED_INDEX));
    let current = date::date_of(&ui.get(id, p::SELECTED_DATE)).unwrap_or_else(Date::today);
    let (min, _) = year_bounds(ui, id);
    let month = index(ui, "PART_MonthSelector")
        .filter(|i| *i >= 0)
        .map_or(current.month, |i| i as u32 + 1);
    let year = index(ui, "PART_YearSelector")
        .filter(|i| *i >= 0)
        .map_or(current.year, |i| min + i as i32);
    let day = index(ui, "PART_DaySelector")
        .filter(|i| *i >= 0)
        .map_or(current.day, |i| i as u32 + 1)
        .min(date::days_in_month(year, month));
    if let Some(d) = Date::new(year, month, day) {
        ui.set_from_ui(
            id,
            p::SELECTED_DATE,
            Value::from(date::date_time_offset_string(d)),
        );
    }
}

// ----- TimePicker ---------------------------------------------------------------------------

fn twelve_hour(ui: &Ui, id: NodeId) -> bool {
    !ui.get_string(id, p::CLOCK_IDENTIFIER).starts_with("24")
}

fn increment(ui: &Ui, id: NodeId, prop: Prop) -> u32 {
    (ui.get_i64(id, prop).clamp(1, 59)) as u32
}

fn time_picker_setup(ui: &mut Ui, id: NodeId) {
    picker_common_setup(ui, id, time_picker_accept);
    time_picker_text(ui, id);
}

fn time_picker_text(ui: &mut Ui, id: NodeId) {
    let time = date::time_of(&ui.get(id, p::SELECTED_TIME));
    let twelve = twelve_hour(ui, id);
    let seconds = ui.get_bool(id, p::USE_SECONDS);
    let (h, m, s, period) = match time {
        Some(t) => {
            let hour = if twelve {
                match t.hour % 12 {
                    0 => 12,
                    h => h,
                }
            } else {
                t.hour
            };
            (
                hour.to_string(),
                format!("{:02}", t.minute),
                format!("{:02}", t.second),
                if t.hour < 12 { "AM" } else { "PM" }.to_string(),
            )
        }
        None => (
            "hour".into(),
            "minute".into(),
            "second".into(),
            "AM".to_string(),
        ),
    };
    let blocks = [
        (part(ui, id, "PART_HourTextBlock"), h, true),
        (part(ui, id, "PART_MinuteTextBlock"), m, true),
        (part(ui, id, "PART_SecondTextBlock"), s, seconds),
        (part(ui, id, "PART_PeriodTextBlock"), period, twelve),
    ];
    let mut cells = Vec::new();
    for (block, text, visible) in &blocks {
        set_text(ui, *block, text);
        if let Some(b) = block {
            set_class(ui, *b, "placeholder", time.is_none());
        }
        cells.push((*block, *visible));
    }
    picker_columns(ui, part(ui, id, "PART_ButtonContentGrid"), &cells);
    let lists: Vec<(Option<NodeId>, bool)> = [
        ("PART_HourSelector", true),
        ("PART_MinuteSelector", true),
        ("PART_SecondSelector", seconds),
        ("PART_PeriodSelector", twelve),
    ]
    .iter()
    .map(|(n, v)| (part(ui, id, n), *v))
    .collect();
    picker_columns(ui, part(ui, id, "PART_PickerHost"), &lists);
}

fn time_picker_opened(ui: &mut Ui, id: NodeId) {
    let t = date::time_of(&ui.get(id, p::SELECTED_TIME)).unwrap_or_else(Time::now);
    let twelve = twelve_hour(ui, id);
    let mi = increment(ui, id, p::MINUTE_INCREMENT);
    let si = increment(ui, id, p::SECOND_INCREMENT);
    let hours: Vec<String> = if twelve {
        (0..12)
            .map(|h| if h == 0 { 12 } else { h }.to_string())
            .collect()
    } else {
        (0..24).map(|h: u32| h.to_string()).collect()
    };
    let hour_index = if twelve { t.hour % 12 } else { t.hour } as i64;
    let lists = [
        ("PART_HourSelector", hours, hour_index),
        (
            "PART_MinuteSelector",
            (0..60)
                .step_by(mi as usize)
                .map(|m| format!("{m:02}"))
                .collect(),
            (t.minute / mi) as i64,
        ),
        (
            "PART_SecondSelector",
            (0..60)
                .step_by(si as usize)
                .map(|s| format!("{s:02}"))
                .collect(),
            (t.second / si) as i64,
        ),
        (
            "PART_PeriodSelector",
            vec!["AM".to_string(), "PM".to_string()],
            (t.hour >= 12) as i64,
        ),
    ];
    for (name, values, index) in lists {
        if let Some(list) = part(ui, id, name) {
            ui.set(list, p::ITEMS_SOURCE, strings(values));
            ui.set(list, p::SELECTED_INDEX, Value::Int(index));
            items::scroll_index_into_view(ui, list, index.max(0) as usize);
        }
    }
}

fn time_picker_accept(ui: &mut Ui, id: NodeId) {
    let index = |ui: &Ui, name: &str| {
        part(ui, id, name)
            .map(|l| ui.get_i64(l, p::SELECTED_INDEX))
            .filter(|i| *i >= 0)
    };
    let current = date::time_of(&ui.get(id, p::SELECTED_TIME)).unwrap_or_else(Time::now);
    let twelve = twelve_hour(ui, id);
    let mi = increment(ui, id, p::MINUTE_INCREMENT);
    let si = increment(ui, id, p::SECOND_INCREMENT);
    let mut hour = index(ui, "PART_HourSelector").map_or(current.hour, |i| i as u32);
    if twelve {
        let pm = index(ui, "PART_PeriodSelector").map_or(current.hour >= 12, |i| i == 1);
        hour = hour % 12 + if pm { 12 } else { 0 };
    }
    let minute = index(ui, "PART_MinuteSelector").map_or(current.minute, |i| i as u32 * mi);
    let second = if ui.get_bool(id, p::USE_SECONDS) {
        index(ui, "PART_SecondSelector").map_or(current.second, |i| i as u32 * si)
    } else {
        0
    };
    if let Some(t) = Time::new(hour, minute.min(59), second.min(59)) {
        ui.set_from_ui(id, p::SELECTED_TIME, Value::from(t.iso()));
    }
}

// ----- CommandBar ---------------------------------------------------------------------------

fn command_bar_setup(ui: &mut Ui, id: NodeId) {
    if let Some(b) = part(ui, id, "PART_OverflowButton") {
        on_click(ui, b, move |ui| {
            let open = ui.get_bool(id, p::IS_OPEN);
            let just_closed = DISMISSED
                .with(|d| d.borrow_mut().remove(&id))
                .is_some_and(|t| (anim::now() - t).abs() < 0.3);
            if open || !just_closed {
                ui.set_from_ui(id, p::IS_OPEN, Value::Bool(!open));
            }
        });
    }
    if let Some(popup) = part(ui, id, "PART_OverflowPopup") {
        ui.set(popup, p::PLACEMENT_TARGET, Value::Node(id));
        ui.set(popup, p::PLACEMENT, Value::Int(0));
        watch(ui, popup, p::IS_OPEN, move |ui, _| {
            if !ui.get_bool(popup, p::IS_OPEN) && ui.get_bool(id, p::IS_OPEN) {
                DISMISSED.with(|d| d.borrow_mut().insert(id, anim::now()));
                ui.set_from_ui(id, p::IS_OPEN, Value::Bool(false));
            }
        });
    }
    if let Some(host) = part(ui, id, "PART_SecondaryItemsHost") {
        on(ui, host, "Click", move |ui, _| {
            ui.set_from_ui(id, p::IS_OPEN, Value::Bool(false));
        });
    }
    on(ui, id, "SizeChanged", move |ui, _| {
        command_bar_overflow(ui, id)
    });
    command_bar_sticky(ui, id);
    command_bar_place(ui, id);
}

/// `IsSticky`: the overflow menu stays open on a press outside it.
fn command_bar_sticky(ui: &mut Ui, id: NodeId) {
    if let Some(popup) = part(ui, id, "PART_OverflowPopup") {
        let dismiss = !ui.get_bool(id, p::IS_STICKY);
        set_if_changed(ui, popup, p::IS_LIGHT_DISMISS_ENABLED, Value::Bool(dismiss));
    }
}

/// The bar sets each command's `LabelPosition` (Right in the overflow,
/// else the bar's `DefaultLabelPosition`) and `IsCompact` (Collapsed).
fn apply_label_position(ui: &mut Ui, bar: NodeId, element: NodeId, in_overflow: bool) {
    let position = if in_overflow {
        1
    } else {
        ui.get_i64(bar, p::DEFAULT_LABEL_POSITION)
    };
    set_if_changed(ui, element, p::IS_COMPACT, Value::Bool(position == 2));
    if is(ui, element, "CommandBarButton") || is(ui, element, "CommandBarToggleButton") {
        set_if_changed(ui, element, p::LABEL_POSITION, Value::Int(position));
    }
}

fn command_bar_place(ui: &mut Ui, id: NodeId) {
    let (Some(primary), Some(secondary)) = (
        part(ui, id, "PART_PrimaryItemsHost"),
        part(ui, id, "PART_SecondaryItemsHost"),
    ) else {
        return;
    };
    let primaries = node_list(&ui.get(id, p::PRIMARY_COMMANDS));
    let secondaries = node_list(&ui.get(id, p::SECONDARY_COMMANDS));
    for host in [primary, secondary] {
        for c in ui.children(host).to_vec() {
            ui.detach(c);
        }
    }
    for c in &primaries {
        ui.detach(*c);
        ui.add_child(primary, *c);
        ui.node_mut(*c).logical_parent = Some(id);
        set_class(ui, *c, "overflow", false);
        ui.set(*c, p::IS_IN_OVERFLOW, Value::Bool(false));
        apply_label_position(ui, id, *c, false);
    }
    for c in &secondaries {
        ui.detach(*c);
        ui.add_child(secondary, *c);
        ui.node_mut(*c).logical_parent = Some(id);
        set_class(ui, *c, "overflow", true);
        ui.set(*c, p::IS_IN_OVERFLOW, Value::Bool(true));
        apply_label_position(ui, id, *c, true);
    }
    for c in primaries.iter().chain(secondaries.iter()) {
        if ui.node(*c).state.template_root.is_some() {
            command_button_layout(ui, *c);
        }
    }
    command_bar_overflow_button(ui, id);
    ui.invalidate_measure(id);
}

fn command_bar_overflow_button(ui: &mut Ui, id: NodeId) {
    let visible = match ui.get_i64(id, p::OVERFLOW_BUTTON_VISIBILITY) {
        1 => true,
        2 => false,
        _ => part(ui, id, "PART_SecondaryItemsHost").is_some_and(|h| !ui.children(h).is_empty()),
    };
    set_visible(ui, part(ui, id, "PART_OverflowButton"), visible);
}

/// Which primary commands stay on the bar, as Avalonia's dynamic overflow
/// decides: as many as fit at the label position's item width, kept by
/// `DynamicOverflowOrder` (lower stays longer, then document order), with
/// separators kept between shown commands only.
fn command_bar_visible(ui: &Ui, id: NodeId, primaries: &[NodeId], secondaries: usize) -> Vec<bool> {
    let n = primaries.len();
    let width = ui.node(id).bounds.width;
    if ui.get(id, p::IS_DYNAMIC_OVERFLOW_ENABLED).as_bool() == Some(false)
        || width <= 0.0
        || width < 50.0
    {
        return vec![true; n];
    }
    let separator = |c: NodeId| is(ui, c, "CommandBarSeparator");
    let item_width = match ui.get_i64(id, p::DEFAULT_LABEL_POSITION) {
        1 => ui.get_f64(id, p::ITEM_WIDTH_RIGHT),
        2 => ui.get_f64(id, p::ITEM_WIDTH_COLLAPSED),
        _ => ui.get_f64(id, p::ITEM_WIDTH_BOTTOM),
    };
    let item_width = if item_width.is_finite() && item_width > 0.0 {
        item_width
    } else {
        70.0
    };
    let commands = primaries.iter().filter(|c| !separator(**c)).count();
    let content = part(ui, id, "PART_ContentPresenter").map_or(0.0, |c| ui.node(c).desired.width);
    let pad = ui.get_thickness(id, p::PADDING);
    let base = width - content - pad.left - pad.right;
    let max_items = if secondaries == 0 && base + 2.0 >= commands as f64 * item_width {
        commands
    } else {
        let room = base - 48.0;
        let fit = (room / item_width).max(0.0) as usize;
        if fit == 0 && n > 0 && room > 32.0 {
            1
        } else {
            fit
        }
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|i| (ui.get_i64(primaries[*i], p::DYNAMIC_OVERFLOW_ORDER), *i));
    let mut visible = vec![false; n];
    let mut shown = 0;
    for i in order {
        if separator(primaries[i]) {
            visible[i] = true;
        } else if shown < max_items {
            visible[i] = true;
            shown += 1;
        }
    }
    if shown == 0 {
        return vec![false; n];
    }
    // Separators only between shown commands.
    let mut last_command = false;
    for i in 0..n {
        if !visible[i] {
            continue;
        }
        if separator(primaries[i]) {
            let more = (i + 1..n).any(|j| visible[j] && !separator(primaries[j]));
            if !last_command || !more {
                visible[i] = false;
            } else {
                last_command = false;
            }
        } else {
            last_command = true;
        }
    }
    visible
}

/// Moves primary commands that do not fit into the overflow (dynamic
/// overflow), and back when there is room.
fn command_bar_overflow(ui: &mut Ui, id: NodeId) {
    let (Some(primary), Some(secondary)) = (
        part(ui, id, "PART_PrimaryItemsHost"),
        part(ui, id, "PART_SecondaryItemsHost"),
    ) else {
        return;
    };
    let primaries = node_list(&ui.get(id, p::PRIMARY_COMMANDS));
    if primaries.is_empty() {
        return;
    }
    let secondary_count = node_list(&ui.get(id, p::SECONDARY_COMMANDS)).len();
    let visible = command_bar_visible(ui, id, &primaries, secondary_count);
    let mut fits = Vec::new();
    let mut moved = Vec::new();
    for (c, shown) in primaries.iter().zip(&visible) {
        if *shown {
            fits.push(*c);
        } else if !is(ui, *c, "CommandBarSeparator") {
            moved.push(*c);
        }
    }
    let current: Vec<NodeId> = ui.children(primary).to_vec();
    let current_overflow: Vec<NodeId> = ui.children(secondary).to_vec();
    let secondaries_now = node_list(&ui.get(id, p::SECONDARY_COMMANDS));
    let wanted_overflow: Vec<NodeId> = moved
        .iter()
        .chain(secondaries_now.iter())
        .copied()
        .collect();
    if current == fits && current_overflow == wanted_overflow {
        return;
    }
    let secondaries = node_list(&ui.get(id, p::SECONDARY_COMMANDS));
    for host in [primary, secondary] {
        for c in ui.children(host).to_vec() {
            ui.detach(c);
        }
    }
    for c in &fits {
        ui.add_child(primary, *c);
        set_class(ui, *c, "overflow", false);
        ui.set(*c, p::IS_IN_OVERFLOW, Value::Bool(false));
        apply_label_position(ui, id, *c, false);
    }
    let has_moved = !moved.is_empty();
    for c in moved.iter().chain(secondaries.iter()) {
        ui.add_child(secondary, *c);
        set_class(ui, *c, "overflow", true);
        ui.set(*c, p::IS_IN_OVERFLOW, Value::Bool(true));
        apply_label_position(ui, id, *c, true);
    }
    for c in primaries.iter().chain(secondaries.iter()) {
        if ui.node(*c).state.template_root.is_some() {
            command_button_layout(ui, *c);
        }
    }
    if has_moved {
        set_visible(ui, part(ui, id, "PART_OverflowButton"), true);
    } else {
        command_bar_overflow_button(ui, id);
    }
}

fn owning_command_bar(ui: &Ui, id: NodeId) -> Option<NodeId> {
    let mut cur = ui.logical_parent(id);
    while let Some(c) = cur {
        if is(ui, c, "CommandBar") {
            return Some(c);
        }
        cur = ui.logical_parent(c);
    }
    None
}

/// Icon and label arrangement of a command bar button: its
/// `LabelPosition` (set by its bar), the label hidden when `IsCompact`.
fn command_button_layout(ui: &mut Ui, id: NodeId) {
    let overflow = ui.try_node(id).is_some_and(|n| n.has_class("overflow"));
    let position = if ui.get_bool(id, p::IS_COMPACT) {
        2
    } else {
        ui.get_i64(id, p::LABEL_POSITION)
    };
    let has_icon = !ui.get(id, p::ICON).is_null();
    let label = ui.get_string(id, p::LABEL);
    if let Some(stack) = part(ui, id, "PART_Stack") {
        set_if_changed(
            ui,
            stack,
            p::ORIENTATION,
            Value::Int(if position == 1 { 0 } else { 1 }),
        );
        set_if_changed(
            ui,
            stack,
            p::SPACING,
            Value::Double(if position == 1 { 8.0 } else { 2.0 }),
        );
        if overflow {
            set_if_changed(ui, stack, p::HORIZONTAL_ALIGNMENT, Value::Int(0));
        }
    }
    set_visible(ui, part(ui, id, "PART_IconPresenter"), has_icon);
    set_visible(
        ui,
        part(ui, id, "PART_LabelText"),
        !label.is_empty() && (position != 2 || !has_icon),
    );
}

// ----- Carousel -----------------------------------------------------------------------------

fn carousel_index(ui: &Ui, id: NodeId) -> i64 {
    let count = items::item_count(ui, id) as i64;
    let i = ui.get_i64(id, p::SELECTED_INDEX);
    if count == 0 {
        -1
    } else {
        i.clamp(0, count - 1)
    }
}

/// `Carousel.ViewportFraction` when it is not 1: each page takes that
/// fraction of the viewport and its neighbours show beside it.
pub fn carousel_viewport_fraction(ui: &Ui, id: NodeId) -> Option<f64> {
    let f = ui.get_f64(id, p::VIEWPORT_FRACTION);
    (f.is_finite() && f > 0.0 && (f - 1.0).abs() > 1e-9).then_some(f)
}

/// The selected page of a carousel (clamped), or -1 with no items.
pub fn carousel_selected(ui: &Ui, id: NodeId) -> i64 {
    carousel_index(ui, id)
}

fn carousel_show(ui: &mut Ui, id: NodeId) {
    if ui.node(id).state.transitioning {
        return;
    }
    let index = carousel_index(ui, id);
    let all = carousel_viewport_fraction(ui, id).is_some();
    for (i, c) in items::containers(ui, id).into_iter().enumerate() {
        let visible = all || i as i64 == index;
        if ui.get_bool(c, p::IS_VISIBLE) != visible {
            ui.set(c, p::IS_VISIBLE, Value::Bool(visible));
        }
    }
}

fn carousel_changed(ui: &mut Ui, id: NodeId, old: &Value, new: &Value) {
    let (Some(from), Some(to)) = (old.as_i64(), new.as_i64()) else {
        return;
    };
    let from_c = items::container_at(ui, id, from.max(0) as usize);
    let to_c = items::container_at(ui, id, to.max(0) as usize);
    let transition = anim::page_transition_of(&ui.get(id, p::PAGE_TRANSITION))
        // With a viewport fraction the pages slide by layout instead.
        .filter(|_| carousel_viewport_fraction(ui, id).is_none());
    if carousel_viewport_fraction(ui, id).is_some() {
        ui.invalidate_measure(id);
    }
    match (transition, from_c, to_c) {
        (Some(t), Some(a), Some(b)) if a != b && ui.node(id).bounds.width > 0.0 => {
            let extent = ui.node(id).bounds.size();
            ui.set(b, p::IS_VISIBLE, Value::Bool(true));
            ui.node_mut(id).state.transitioning = true;
            let forward = to > from;
            anim::run_page_transition(
                ui,
                &t,
                Some(a),
                Some(b),
                extent,
                forward,
                Box::new(move |ui| {
                    if ui.exists(id) {
                        ui.node_mut(id).state.transitioning = false;
                        carousel_show(ui, id);
                    }
                }),
            );
        }
        _ => carousel_show(ui, id),
    }
}

/// `Carousel.Next()` / `Previous()`.
pub fn carousel_step(ui: &mut Ui, id: NodeId, dir: i64) {
    let count = items::item_count(ui, id) as i64;
    if count == 0 {
        return;
    }
    let i = carousel_index(ui, id);
    let next = (i + dir).clamp(0, count - 1);
    if next != i {
        ui.set_from_ui(id, p::SELECTED_INDEX, Value::Int(next));
    }
}

// ----- PipsPager ----------------------------------------------------------------------------

fn pips_setup(ui: &mut Ui, id: NodeId) {
    if let Some(b) = part(ui, id, "PART_PreviousButton") {
        on_click(ui, b, move |ui| pips_step(ui, id, -1));
    }
    if let Some(b) = part(ui, id, "PART_NextButton") {
        on_click(ui, b, move |ui| pips_step(ui, id, 1));
    }
    pips_update(ui, id);
}

fn pips_step(ui: &mut Ui, id: NodeId, dir: i64) {
    let n = ui.get_i64(id, p::NUMBER_OF_PAGES);
    let i = ui.get_i64(id, p::SELECTED_PAGE_INDEX);
    let next = (i + dir).clamp(0, (n - 1).max(0));
    if next != i {
        ui.set_from_ui(id, p::SELECTED_PAGE_INDEX, Value::Int(next));
    }
}

fn pips_update(ui: &mut Ui, id: NodeId) {
    let Some(list) = part(ui, id, "PART_PipsPagerList") else {
        return;
    };
    let pages = ui.get_i64(id, p::NUMBER_OF_PAGES).max(0);
    let max = ui.get_i64(id, p::MAX_VISIBLE_PIPS).max(1);
    let selected = ui
        .get_i64(id, p::SELECTED_PAGE_INDEX)
        .clamp(0, (pages - 1).max(0));
    let shown = pages.min(max);
    let first = (selected - shown / 2).clamp(0, (pages - shown).max(0));
    let current = ui.children(list).len() as i64;
    for _ in current..shown {
        let b = ui.create("Button");
        ui.add_class(b, "pip");
        let dot = ui.create("Ellipse");
        ui.set(b, p::CONTENT, Value::Node(dot));
        ui.add_child(list, b);
        on_click(ui, b, move |ui| {
            if let Some(i) = ui.get(b, p::TAG).as_i64() {
                ui.set_from_ui(id, p::SELECTED_PAGE_INDEX, Value::Int(i));
            }
        });
    }
    for (k, b) in ui.children(list).to_vec().into_iter().enumerate() {
        let k = k as i64;
        let index = first + k;
        set_if_changed(ui, b, p::IS_VISIBLE, Value::Bool(k < shown));
        set_if_changed(ui, b, p::TAG, Value::Int(index));
        set_class(ui, b, "selected", index == selected);
    }
    let vertical = ui.get_i64(id, p::ORIENTATION) == 1;
    let prev_visible = ui.get(id, p::IS_PREVIOUS_BUTTON_VISIBLE).as_bool() != Some(false);
    let next_visible = ui.get(id, p::IS_NEXT_BUTTON_VISIBLE).as_bool() != Some(false);
    if let Some(b) = part(ui, id, "PART_PreviousButton") {
        set_if_changed(ui, b, p::IS_VISIBLE, Value::Bool(prev_visible));
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(selected > 0));
    }
    if let Some(b) = part(ui, id, "PART_NextButton") {
        set_if_changed(ui, b, p::IS_VISIBLE, Value::Bool(next_visible));
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(selected < pages - 1));
    }
    let glyphs = if vertical {
        ("M0,4 L4,0 L8,4", "M0,0 L4,4 L8,0")
    } else {
        ("M4,0 L0,4 L4,8", "M0,0 L4,4 L0,8")
    };
    for (name, data) in [
        ("PART_PreviousGlyph", glyphs.0),
        ("PART_NextGlyph", glyphs.1),
    ] {
        if let (Some(path), Some(g)) = (part(ui, id, name), crate::geometry::Geometry::parse(data))
        {
            ui.set(path, p::DATA, Value::Geometry(Rc::new(g)));
        }
    }
}

// ----- RefreshContainer ---------------------------------------------------------------------

/// Pull distance that triggers a refresh.
const PULL_THRESHOLD: f64 = 80.0;

fn refresh_setup(ui: &mut Ui, id: NodeId) {
    refresh_layout(ui, id);
    on(ui, id, "PointerPressed", move |ui, e| {
        if let EventArgs::Pointer(a) = &e.args {
            if ui.get(id, p::IS_MOUSE_ENABLED).as_bool() != Some(false) && a.left {
                ui.node_mut(id).state.pull_start = a.position;
                ui.node_mut(id).state.pulling = true;
            }
        }
    });
    on(ui, id, "PointerMoved", move |ui, e| {
        if let EventArgs::Pointer(a) = &e.args {
            if !ui.node(id).state.pulling || !a.left {
                return;
            }
            let start = ui.node(id).state.pull_start;
            let pull = refresh_pull(ui, id, a.position.x - start.x, a.position.y - start.y);
            refresh_visual(ui, id, pull);
        }
    });
    on(ui, id, "PointerReleased", move |ui, e| {
        if let EventArgs::Pointer(a) = &e.args {
            if !ui.node(id).state.pulling {
                return;
            }
            ui.node_mut(id).state.pulling = false;
            let start = ui.node(id).state.pull_start;
            let pull = refresh_pull(ui, id, a.position.x - start.x, a.position.y - start.y);
            if pull >= PULL_THRESHOLD {
                request_refresh(ui, id);
            } else if !REFRESHING.with(|r| r.borrow().contains_key(&id)) {
                refresh_visual(ui, id, 0.0);
            }
        }
    });
}

fn refresh_pull(ui: &Ui, id: NodeId, dx: f64, dy: f64) -> f64 {
    match ui.get_i64(id, p::PULL_DIRECTION) {
        1 => -dy,
        2 => dx,
        3 => -dx,
        _ => dy,
    }
    .max(0.0)
}

fn refresh_layout(ui: &mut Ui, id: NodeId) {
    let Some(v) = part(ui, id, "PART_RefreshVisualizer") else {
        return;
    };
    let (h, vert) = match ui.get_i64(id, p::PULL_DIRECTION) {
        1 => (1, 2),
        2 => (0, 1),
        3 => (2, 1),
        _ => (1, 0),
    };
    set_if_changed(ui, v, p::HORIZONTAL_ALIGNMENT, Value::Int(h));
    set_if_changed(ui, v, p::VERTICAL_ALIGNMENT, Value::Int(vert));
}

fn refresh_visual(ui: &mut Ui, id: NodeId, pull: f64) {
    let Some(v) = part(ui, id, "PART_RefreshVisualizer") else {
        return;
    };
    let shown = pull > 0.0;
    set_if_changed(ui, v, p::IS_VISIBLE, Value::Bool(shown));
    let travel = pull.min(PULL_THRESHOLD) * 0.6;
    let margin = match ui.get_i64(id, p::PULL_DIRECTION) {
        1 => Thickness::new(0.0, 0.0, 0.0, travel),
        2 => Thickness::new(travel, 0.0, 0.0, 0.0),
        3 => Thickness::new(0.0, 0.0, travel, 0.0),
        _ => Thickness::new(0.0, travel, 0.0, 0.0),
    };
    ui.set(v, p::MARGIN, Value::Thickness(margin));
    if let Some(arc) = part(ui, id, "PART_Arc") {
        let sweep = (pull / PULL_THRESHOLD).min(1.0) * 300.0;
        ui.set(arc, p::SWEEP_ANGLE, Value::Double(sweep));
        ui.set(
            arc,
            p::OPACITY,
            Value::Double((pull / PULL_THRESHOLD).clamp(0.3, 1.0)),
        );
    }
}

/// `RefreshContainer.RequestRefresh()`: shows the spinning indicator and
/// raises `RefreshRequested`; [`refresh_completed`] ends it.
pub fn request_refresh(ui: &mut Ui, id: NodeId) {
    if REFRESHING.with(|r| r.borrow().contains_key(&id)) {
        return;
    }
    refresh_visual(ui, id, PULL_THRESHOLD);
    let mut spin = None;
    if let Some(arc) = part(ui, id, "PART_Arc") {
        ui.set(arc, p::SWEEP_ANGLE, Value::Double(270.0));
        let animation = anim::Animation {
            duration: 0.8,
            iterations: None,
            keyframes: vec![
                anim::KeyFrame {
                    cue: 0.0,
                    setters: vec![(
                        p::START_ANGLE,
                        crate::style::SetterValue::Value(Value::Double(0.0)),
                    )],
                },
                anim::KeyFrame {
                    cue: 1.0,
                    setters: vec![(
                        p::START_ANGLE,
                        crate::style::SetterValue::Value(Value::Double(360.0)),
                    )],
                },
            ],
            ..anim::Animation::default()
        };
        spin = Some(anim::run_animation(ui, arc, Rc::new(animation)));
    }
    REFRESHING.with(|r| r.borrow_mut().insert(id, spin.unwrap_or(0)));
    ui.raise(id, "RefreshRequested", EventArgs::None);
    // Handlers run synchronously and take no deferral: finish once the
    // indicator has been seen.
    anim::after(0.6, Box::new(move |ui| refresh_completed(ui, id)));
}

/// Completes the refresh `RefreshRequested` started (its deferral).
pub fn refresh_completed(ui: &mut Ui, id: NodeId) {
    if let Some(spin) = REFRESHING.with(|r| r.borrow_mut().remove(&id)) {
        if spin != 0 {
            anim::stop(ui, spin);
        }
    }
    if ui.exists(id) {
        refresh_visual(ui, id, 0.0);
    }
}

// ----- Notifications ------------------------------------------------------------------------

/// Callbacks of a shown notification.
#[derive(Default)]
pub struct NotificationCallbacks {
    pub on_click: Option<Box<dyn Fn()>>,
    pub on_close: Option<Box<dyn Fn()>>,
}

fn card_setup(ui: &mut Ui, id: NodeId) {
    if let Some(b) = part(ui, id, "PART_CloseButton") {
        on_click(ui, b, move |ui| close_notification(ui, id));
    }
    on(ui, id, "Tapped", move |ui, e| {
        if e.handled {
            return;
        }
        let callbacks =
            NOTIFICATIONS.with(|n| n.borrow_mut().get_mut(&id).and_then(|c| c.on_click.take()));
        if let Some(f) = callbacks {
            ui.defer(f);
            close_notification(ui, id);
        }
    });
    card_type(ui, id);
}

fn card_type(ui: &mut Ui, id: NodeId) {
    let t = ui.get_i64(id, p::NOTIFICATION_TYPE);
    for (i, name) in ["information", "success", "warning", "error"]
        .iter()
        .enumerate()
    {
        set_pseudo_named(ui, id, name, t == i as i64);
    }
}

/// Closes a notification card: fades it out, then removes it.
pub fn close_notification(ui: &mut Ui, card: NodeId) {
    if !ui.exists(card) || ui.get_bool(card, p::IS_CLOSING) || ui.get_bool(card, p::IS_CLOSED) {
        return;
    }
    ui.set(card, p::IS_CLOSING, Value::Bool(true));
    anim::tween(
        ui,
        card,
        p::OPACITY,
        Value::Double(1.0),
        Value::Double(0.0),
        0.15,
        anim::Easing::Linear,
    );
    anim::after(
        0.16,
        Box::new(move |ui| {
            if !ui.exists(card) {
                return;
            }
            ui.set(card, p::IS_CLOSED, Value::Bool(true));
            if let Some(cb) = NOTIFICATIONS.with(|n| n.borrow_mut().remove(&card)) {
                if let Some(f) = cb.on_close {
                    ui.defer(f);
                }
            }
            ui.detach(card);
        }),
    );
}

fn manager_layout(ui: &mut Ui, id: NodeId) {
    let (h, v) = match ui.get_i64(id, p::POSITION) {
        0 => (0, 0),
        2 => (0, 2),
        3 => (2, 2),
        4 => (1, 0),
        5 => (1, 2),
        _ => (2, 0),
    };
    set_if_changed(ui, id, p::HORIZONTAL_ALIGNMENT, Value::Int(h));
    set_if_changed(ui, id, p::VERTICAL_ALIGNMENT, Value::Int(v));
}

/// Places a notification manager without a parent in the overlay of
/// `window` (or the first window).
pub fn attach_manager(ui: &mut Ui, manager: NodeId, window: Option<NodeId>) {
    if ui.parent(manager).is_some() {
        return;
    }
    let Some(window) = window.or_else(|| ui.windows.first().copied()) else {
        return;
    };
    super::ensure_overlay_pub(ui, window);
    if let Some(overlay) = super::overlay_of(ui, window) {
        ui.add_child(overlay, manager);
        ui.node_mut(manager).inheritance_parent = Some(window);
        ui.node_mut(manager).logical_parent = Some(window);
        ui.mark_subtree_style_dirty(manager);
    }
}

/// `WindowNotificationManager.Show`: a card with a title and message;
/// `expiration` in seconds (0 keeps it until closed). Returns the card.
#[allow(clippy::too_many_arguments)]
pub fn show_notification(
    ui: &mut Ui,
    manager: NodeId,
    title: &str,
    message: &str,
    kind: i64,
    expiration: f64,
    callbacks: NotificationCallbacks,
) -> Option<NodeId> {
    let content = ui.create("StackPanel");
    if !title.is_empty() {
        let t = ui.create("TextBlock");
        ui.add_class(t, "notificationTitle");
        ui.set(t, p::TEXT, Value::str(title));
        ui.add_child(content, t);
    }
    if !message.is_empty() {
        let m = ui.create("TextBlock");
        ui.add_class(m, "notificationMessage");
        ui.set(m, p::TEXT, Value::str(message));
        ui.add_child(content, m);
    }
    let card = show_content(ui, manager, Value::Node(content), kind, expiration)?;
    NOTIFICATIONS.with(|n| n.borrow_mut().insert(card, callbacks));
    Some(card)
}

/// Shows arbitrary content as a notification card.
pub fn show_content(
    ui: &mut Ui,
    manager: NodeId,
    content: Value,
    kind: i64,
    expiration: f64,
) -> Option<NodeId> {
    attach_manager(ui, manager, None);
    let host = part(ui, manager, "PART_Items").unwrap_or(manager);
    let card = if let Value::Node(n) = content.clone() {
        if is(ui, n, "NotificationCard") {
            n
        } else {
            let c = ui.create("NotificationCard");
            ui.set(c, p::CONTENT, content);
            c
        }
    } else {
        let c = ui.create("NotificationCard");
        ui.set(c, p::CONTENT, content);
        c
    };
    ui.set(card, p::NOTIFICATION_TYPE, Value::Int(kind));
    let top = matches!(ui.get_i64(manager, p::POSITION), 0 | 1 | 4);
    if top {
        ui.insert_child(host, 0, card);
    } else {
        ui.add_child(host, card);
    }
    ui.node_mut(card).logical_parent = Some(manager);
    // Too many: close the oldest.
    let max = ui.get_i64(manager, p::MAX_ITEMS).max(1) as usize;
    let open: Vec<NodeId> = ui
        .children(host)
        .iter()
        .copied()
        .filter(|c| !ui.get_bool(*c, p::IS_CLOSING))
        .collect();
    if open.len() > max {
        let excess = open.len() - max;
        let oldest: Vec<NodeId> = if top {
            open[open.len() - excess..].to_vec()
        } else {
            open[..excess].to_vec()
        };
        for c in oldest {
            close_notification(ui, c);
        }
    }
    anim::tween(
        ui,
        card,
        p::OPACITY,
        Value::Double(0.0),
        Value::Double(1.0),
        0.2,
        anim::Easing::parse("CubicEaseOut"),
    );
    if expiration > 0.0 {
        anim::after(expiration, Box::new(move |ui| close_notification(ui, card)));
    }
    Some(card)
}

/// Closes every card of `manager`.
pub fn close_all_notifications(ui: &mut Ui, manager: NodeId) {
    let host = part(ui, manager, "PART_Items").unwrap_or(manager);
    for c in ui.children(host).to_vec() {
        close_notification(ui, c);
    }
}

// ----- TransitioningContentControl ----------------------------------------------------------

fn transition_content(ui: &mut Ui, id: NodeId, old: &Value) {
    let (Some(main), Some(second)) = (
        part(ui, id, "PART_ContentPresenter"),
        part(ui, id, "PART_ContentPresenter2"),
    ) else {
        return;
    };
    let transition = match ui.get(id, p::PAGE_TRANSITION) {
        Value::Null if !ui.has_local(id, p::PAGE_TRANSITION) => {
            Some(Rc::new(anim::PageTransition::CrossFade {
                duration: 0.125,
                easing: anim::Easing::Linear,
            }))
        }
        v => anim::page_transition_of(&v),
    };
    let Some(t) = transition else {
        ui.raise(id, "TransitionCompleted", EventArgs::None);
        return;
    };
    let extent = ui.node(id).bounds.size();
    if extent.width <= 0.0 {
        return;
    }
    // Old data content can be shown again; old controls have moved.
    let from = match old {
        Value::Node(_) | Value::Null => None,
        v => {
            ui.set_layer(second, p::CONTENT, Layer::Local, Some(v.clone()));
            ui.set(second, p::IS_VISIBLE, Value::Bool(true));
            Some(second)
        }
    };
    let forward = !ui.get_bool(id, p::IS_TRANSITION_REVERSED);
    anim::run_page_transition(
        ui,
        &t,
        from,
        Some(main),
        extent,
        forward,
        Box::new(move |ui| {
            if ui.exists(second) {
                ui.set(second, p::IS_VISIBLE, Value::Bool(false));
                ui.clear(second, p::CONTENT);
            }
            if ui.exists(id) {
                ui.raise(id, "TransitionCompleted", EventArgs::None);
            }
        }),
    );
}

// ----- MaskedTextBox ------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum MaskSlot {
    Literal(char),
    /// (accepts, required)
    Edit(fn(char) -> bool, bool),
}

fn mask_slots(mask: &str) -> Vec<(MaskSlot, i8)> {
    let mut out = Vec::new();
    let mut case = 0i8;
    let mut chars = mask.chars();
    while let Some(c) = chars.next() {
        let slot = match c {
            '0' => MaskSlot::Edit(|c| c.is_ascii_digit(), true),
            '9' => MaskSlot::Edit(|c| c.is_ascii_digit() || c == ' ', false),
            '#' => MaskSlot::Edit(|c| c.is_ascii_digit() || " +-".contains(c), false),
            'L' => MaskSlot::Edit(char::is_alphabetic, true),
            '?' => MaskSlot::Edit(char::is_alphabetic, false),
            '&' => MaskSlot::Edit(|c| !c.is_control(), true),
            'C' => MaskSlot::Edit(|c| !c.is_control(), false),
            'A' => MaskSlot::Edit(char::is_alphanumeric, true),
            'a' => MaskSlot::Edit(char::is_alphanumeric, false),
            '<' => {
                case = -1;
                continue;
            }
            '>' => {
                case = 1;
                continue;
            }
            '|' => {
                case = 0;
                continue;
            }
            '\\' => MaskSlot::Literal(chars.next().unwrap_or('\\')),
            other => MaskSlot::Literal(other),
        };
        out.push((slot, case));
    }
    out
}

fn mask_of(ui: &Ui, tb: NodeId) -> Option<Vec<(MaskSlot, i8)>> {
    if !is(ui, tb, "MaskedTextBox") {
        return None;
    }
    let mask = ui.get_string(tb, p::MASK);
    (!mask.is_empty()).then(|| mask_slots(&mask))
}

fn prompt_char(ui: &Ui, tb: NodeId) -> char {
    ui.get_string(tb, p::PROMPT_CHAR)
        .chars()
        .next()
        .unwrap_or('_')
}

/// Rebuilds the text from the mask, keeping what fits of the current text.
fn mask_reset(ui: &mut Ui, tb: NodeId) {
    let Some(slots) = mask_of(ui, tb) else {
        return;
    };
    let prompt = prompt_char(ui, tb);
    let old: Vec<char> = ui.get_string(tb, p::TEXT).chars().collect();
    let mut typed = old
        .iter()
        .copied()
        .filter(|c| *c != prompt)
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    let mut text = String::new();
    for (slot, case) in &slots {
        match slot {
            MaskSlot::Literal(l) => {
                if typed.peek() == Some(l) {
                    typed.next();
                }
                text.push(*l);
            }
            MaskSlot::Edit(accepts, _) => {
                let mut put = prompt;
                while let Some(c) = typed.next() {
                    if accepts(c) {
                        put = apply_case(c, *case);
                        break;
                    }
                }
                text.push(put);
            }
        }
    }
    if ui.get_string(tb, p::TEXT) != text {
        ui.set(tb, p::TEXT, Value::from(text));
    }
}

fn apply_case(c: char, case: i8) -> char {
    match case {
        1 => c.to_uppercase().next().unwrap_or(c),
        -1 => c.to_lowercase().next().unwrap_or(c),
        _ => c,
    }
}

/// Typed text in a masked text box; returns false when the box has no mask.
pub fn mask_input(ui: &mut Ui, tb: NodeId, s: &str) -> bool {
    let Some(slots) = mask_of(ui, tb) else {
        return false;
    };
    let prompt = prompt_char(ui, tb);
    let mut text: Vec<char> = ui.get_string(tb, p::TEXT).chars().collect();
    if text.len() != slots.len() {
        mask_reset(ui, tb);
        text = ui.get_string(tb, p::TEXT).chars().collect();
    }
    let ascii_only = ui.get_bool(tb, p::ASCII_ONLY);
    let st = &ui.node(tb).state;
    let (mut pos, sel_end) = match st.selection_anchor.filter(|a| *a != st.caret) {
        Some(a) => (a.min(st.caret), a.max(st.caret)),
        None => (st.caret, st.caret),
    };
    for i in pos..sel_end.min(slots.len()) {
        if let MaskSlot::Edit(..) = slots[i].0 {
            text[i] = prompt;
        }
    }
    // `ResetOnSpace` / `ResetOnPrompt`: a space or the prompt character
    // clears the position it lands on (or only the selection, when there
    // is one) instead of being rejected.
    let resets = |c: char| {
        (c == ' ' && ui.get_bool(tb, p::RESET_ON_SPACE))
            || (c == prompt && ui.get_bool(tb, p::RESET_ON_PROMPT))
    };
    let had_selection = sel_end > pos;
    let mut rejected = false;
    for c in s.chars() {
        if resets(c) {
            if had_selection {
                continue;
            }
            while let Some(MaskSlot::Literal(_)) = slots.get(pos).map(|s| s.0) {
                pos += 1;
            }
            match slots.get(pos) {
                Some((MaskSlot::Edit(accepts, _), _)) if c == ' ' && accepts(c) => {
                    text[pos] = c;
                    pos += 1;
                }
                Some(_) => {
                    text[pos] = prompt;
                    pos += 1;
                }
                None => rejected = true,
            }
            continue;
        }
        if ascii_only && !c.is_ascii() {
            rejected = true;
            continue;
        }
        // Typing a literal jumps past it.
        if let Some(MaskSlot::Literal(l)) = slots.get(pos).map(|s| s.0) {
            if l == c {
                pos += 1;
                continue;
            }
        }
        while let Some(MaskSlot::Literal(_)) = slots.get(pos).map(|s| s.0) {
            pos += 1;
        }
        match slots.get(pos) {
            Some((MaskSlot::Edit(accepts, _), case)) if accepts(c) => {
                text[pos] = apply_case(c, *case);
                pos += 1;
            }
            Some(_) => rejected = true,
            None => rejected = true,
        }
    }
    while let Some(MaskSlot::Literal(_)) = slots.get(pos).map(|s| s.0) {
        pos += 1;
    }
    let new: String = text.into_iter().collect();
    ui.set_from_ui(tb, p::TEXT, Value::from(new));
    let st = &mut ui.node_mut(tb).state;
    st.caret = pos.min(slots.len());
    st.selection_anchor = None;
    if rejected {
        ui.raise(tb, "MaskInputRejected", EventArgs::None);
    }
    true
}

fn mask_key(ui: &mut Ui, tb: NodeId, key: i32, _mods: u32) -> bool {
    use crate::input::key as k;
    if key != k::BACK && key != k::DELETE {
        return false;
    }
    let Some(slots) = mask_of(ui, tb) else {
        return false;
    };
    if ui.get_bool(tb, p::IS_READ_ONLY) {
        return true;
    }
    let prompt = prompt_char(ui, tb);
    let mut text: Vec<char> = ui.get_string(tb, p::TEXT).chars().collect();
    if text.len() != slots.len() {
        return false;
    }
    let st = &ui.node(tb).state;
    let caret = st.caret.min(slots.len());
    let (a, b) = match st.selection_anchor.filter(|a| *a != st.caret) {
        Some(x) => (x.min(caret), x.max(caret).min(slots.len())),
        None if key == k::BACK => {
            let mut i = caret;
            while i > 0 {
                i -= 1;
                if let MaskSlot::Edit(..) = slots[i].0 {
                    break;
                }
            }
            (i, (i + 1).min(caret.max(i + 1)))
        }
        None => (caret, (caret + 1).min(slots.len())),
    };
    for i in a..b {
        if let MaskSlot::Edit(..) = slots[i].0 {
            text[i] = prompt;
        }
    }
    let new: String = text.into_iter().collect();
    ui.set_from_ui(tb, p::TEXT, Value::from(new));
    let st = &mut ui.node_mut(tb).state;
    st.caret = a;
    st.selection_anchor = None;
    true
}

/// `MaskedTextBox.HidePromptOnLeave`: unfocused, the prompt characters
/// show as spaces; focused again, the empty positions show the prompt.
pub fn mask_focus_changed(ui: &mut Ui, tb: NodeId, focused: bool) {
    if !ui.get_bool(tb, p::HIDE_PROMPT_ON_LEAVE) {
        return;
    }
    let Some(slots) = mask_of(ui, tb) else {
        return;
    };
    let prompt = prompt_char(ui, tb);
    let mut text: Vec<char> = ui.get_string(tb, p::TEXT).chars().collect();
    if text.len() != slots.len() {
        return;
    }
    for (i, (slot, _)) in slots.iter().enumerate() {
        if let MaskSlot::Edit(..) = slot {
            if focused && text[i] == ' ' {
                text[i] = prompt;
            } else if !focused && text[i] == prompt {
                text[i] = ' ';
            }
        }
    }
    let new: String = text.into_iter().collect();
    if ui.get_string(tb, p::TEXT) != new {
        ui.set_from_ui(tb, p::TEXT, Value::from(new));
    }
}

/// `MaskedTextBox.MaskCompleted`: every required position is filled.
pub fn mask_completed(ui: &Ui, tb: NodeId) -> bool {
    let Some(slots) = mask_of(ui, tb) else {
        return true;
    };
    let prompt = prompt_char(ui, tb);
    let text: Vec<char> = ui.get_string(tb, p::TEXT).chars().collect();
    slots.iter().enumerate().all(|(i, (s, _))| match s {
        MaskSlot::Edit(_, true) => text.get(i).is_some_and(|c| *c != prompt),
        _ => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_modes() {
        assert!(filter_matches(1, "ap", "Apple"));
        assert!(!filter_matches(2, "ap", "Apple"));
        assert!(filter_matches(5, "pl", "Apple"));
        assert!(filter_matches(9, "apple", "Apple"));
        assert!(!filter_matches(10, "apple", "Apple"));
    }

    #[test]
    fn mask_slots_parse_literals_and_escapes() {
        let s = mask_slots("(000) \\0>L");
        assert_eq!(s.len(), 8);
        assert!(matches!(s[0].0, MaskSlot::Literal('(')));
        assert!(matches!(s[6].0, MaskSlot::Literal('0')));
        assert_eq!(s[7].1, 1);
    }
}
