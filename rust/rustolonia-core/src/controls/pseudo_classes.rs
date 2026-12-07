//! Avalonia's pseudo-classes as its `Classes` collection lists them: the
//! input states every element has, and those each control sets from its
//! properties (its `UpdatePseudoClasses`). The core styles with its own
//! pseudo-class bits; this is what `Classes` reports through the ABI.

use crate::props::p;
use crate::tree::{pseudo, NodeId, Ui};
use crate::types::is_a;
use crate::value::Value;

fn named<'a>(names: &[&'a str], i: i64) -> Option<&'a str> {
    usize::try_from(i).ok().and_then(|i| names.get(i).copied())
}

/// The pseudo-classes Avalonia's `Classes` holds for `id`, with their `:`.
pub fn avalonia_pseudo_classes(ui: &Ui, id: NodeId) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let ty = ui.node(id).ty;
    let is = |base: &str| is_a(ty, base);
    let flag = |prop| ui.get_bool(id, prop);
    let mut push = |on: bool, name: &'static str| {
        if on && !out.contains(&name) {
            out.push(name);
        }
    };
    // Set in constructors and on property changes.
    // `TransitioningContentControl` keeps the one its constructor set (its
    // content changes go through its presenters); `CommandBar` has none.
    if is("TransitioningContentControl") {
        push(true, ":empty");
    } else if is("ContentControl") && !is("CommandBar") {
        push(ui.get(id, p::CONTENT).is_null(), ":empty");
    }
    if is("ItemsControl") {
        let n = super::items::item_count(ui, id);
        push(n == 0, ":empty");
        push(n == 1, ":singleitem");
    }
    if is("TextBox") {
        push(ui.get_string(id, p::TEXT).is_empty(), ":empty");
    }
    if is("ToggleButton") {
        let checked = ui.get(id, p::IS_CHECKED).as_bool();
        push(checked == Some(true), ":checked");
        push(checked == Some(false), ":unchecked");
        push(checked.is_none(), ":indeterminate");
    }
    if is("Expander") {
        let dir = named(
            &[":down", ":up", ":left", ":right"],
            ui.get_i64(id, p::EXPAND_DIRECTION),
        );
        if let Some(d) = dir {
            push(true, d);
        }
        push(flag(p::IS_EXPANDED), ":expanded");
    }
    if is("ButtonSpinner") {
        let at = named(
            &[":left", ":right"],
            ui.get_i64(id, p::BUTTON_SPINNER_LOCATION),
        );
        if let Some(a) = at {
            push(true, a);
        }
    }
    if is("NotificationCard") {
        let kind = named(
            &[":information", ":success", ":warning", ":error"],
            ui.get_i64(id, p::NOTIFICATION_TYPE),
        );
        if let Some(k) = kind {
            push(true, k);
        }
    }
    if is("WindowNotificationManager") {
        let at = named(
            &[
                ":topleft",
                ":topright",
                ":bottomleft",
                ":bottomright",
                ":topcenter",
                ":bottomcenter",
            ],
            ui.get_i64(id, p::POSITION),
        );
        if let Some(a) = at {
            push(true, a);
        }
    }
    if is("DatePicker") {
        push(ui.get(id, p::SELECTED_DATE).is_null(), ":hasnodate");
    }
    if is("TimePicker") {
        push(ui.get(id, p::SELECTED_TIME).is_null(), ":hasnotime");
    }
    if is("PipsPager") {
        let index = ui.get_i64(id, p::SELECTED_PAGE_INDEX);
        let pages = ui.get_i64(id, p::NUMBER_OF_PAGES);
        push(pages > 0 && index == 0, ":first-page");
        push(pages > 0 && index >= pages - 1, ":last-page");
        let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
        push(!horizontal, ":vertical");
        push(horizontal, ":horizontal");
    }
    if is("ProgressBar") || is("Slider") || is("ScrollBar") {
        if is("ProgressBar") {
            push(flag(p::IS_INDETERMINATE), ":indeterminate");
        }
        let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
        push(!horizontal, ":vertical");
        push(horizontal, ":horizontal");
    }
    if is("SplitView") {
        // Set when the template is applied or the property changes.
        let templated = ui.node(id).state.template_root.is_some();
        let explicit = |prop| templated || ui.get_set_value(id, prop).is_some();
        if explicit(p::DISPLAY_MODE) {
            let mode = named(
                &[":inline", ":compactinline", ":overlay", ":compactoverlay"],
                ui.get_i64(id, p::DISPLAY_MODE),
            );
            if let Some(m) = mode {
                push(true, m);
            }
        }
        if explicit(p::PANE_PLACEMENT) {
            let at = named(
                &[":left", ":right", ":top", ":bottom"],
                ui.get_i64(id, p::PANE_PLACEMENT),
            );
            if let Some(a) = at {
                push(true, a);
            }
        }
        if explicit(p::IS_PANE_OPEN) {
            let open = flag(p::IS_PANE_OPEN);
            push(open, ":open");
            push(!open, ":closed");
        }
        push(flag(p::USE_LIGHT_DISMISS_OVERLAY_MODE), ":lightDismiss");
    }
    if is("MenuItem") {
        let toggle = ui.get_i64(id, p::TOGGLE_TYPE);
        push(toggle == 2, ":radio");
        push(toggle == 1, ":toggle");
        push(flag(p::IS_CHECKED), ":checked");
        push(
            matches!(ui.get(id, p::HEADER), Value::Str(ref s) if &**s == "-"),
            ":separator",
        );
        push(!ui.get(id, p::ICON).is_null(), ":icon");
        push(flag(p::IS_SUB_MENU_OPEN), ":open");
    }
    if is("ListBoxItem") || is("TabItem") || is("TreeViewItem") || is("MenuItem") {
        push(flag(p::IS_SELECTED), ":selected");
    }
    // Set from the template's expander state.
    if is("TreeViewItem") && ui.node(id).state.template_root.is_some() {
        push(flag(p::IS_EXPANDED), ":expanded");
    }
    if is("ComboBox") || is("AutoCompleteBox") {
        push(flag(p::IS_DROP_DOWN_OPEN), ":dropdownopen");
    }
    if is("HyperlinkButton") {
        push(flag(p::IS_VISITED), ":visited");
    }
    if is("ToolTip") {
        push(flag(p::IS_OPEN), ":open");
    }
    if is("ToggleSplitButton") {
        push(flag(p::IS_CHECKED), ":checked");
    }
    if is("Button") || is("SplitButton") || is("CalendarDatePicker") {
        let flyout_open = match ui.get(id, p::FLYOUT) {
            Value::Node(f) => ui.exists(f) && ui.get_bool(f, p::IS_OPEN),
            _ => false,
        };
        push(flyout_open, ":flyout-open");
    }
    if is("Button") || is("ComboBox") || is("Thumb") || is("SplitButton") || is("Slider") {
        push(ui.has_pseudo(id, pseudo::PRESSED), ":pressed");
    }
    // `InputElement`'s.
    let disabled = !ui.get_bool(id, p::IS_ENABLED) || ui.has_pseudo(id, pseudo::DISABLED);
    push(disabled, ":disabled");
    push(ui.has_pseudo(id, pseudo::FOCUS_WITHIN), ":focus-within");
    push(ui.has_pseudo(id, pseudo::FOCUS), ":focus");
    push(ui.has_pseudo(id, pseudo::FOCUS_VISIBLE), ":focus-visible");
    push(ui.has_pseudo(id, pseudo::POINTEROVER), ":pointerover");
    out
}
