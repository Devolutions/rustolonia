//! Menus: `Menu`, `NativeMenuBar` (renders the window's native menu),
//! `ContextMenu` and `MenuItem` (header, gesture, check mark, submenu popup).

use super::items;
use crate::props::{self, p, Prop};
use crate::tree::{NodeId, Ui};
use crate::types::Kind;
use crate::value::Value;

/// Window property holding the native menu (a list of `MenuItem` nodes).
pub fn native_menu_prop() -> Prop {
    props::prop("NativeMenu.Menu")
}

pub fn update_menu_node(ui: &mut Ui, id: NodeId) -> bool {
    match ui.kind(id) {
        Kind::Menu => items::update_items_host(ui, id),
        Kind::NativeMenuBar => {
            let menu = ui
                .window_of(id)
                .map(|w| ui.get(w, native_menu_prop()))
                .unwrap_or_default();
            if !ui.get(id, p::ITEMS).same(&menu) {
                ui.set_layer(id, p::ITEMS, crate::tree::Layer::Template, Some(menu));
            }
            items::update_items_host(ui, id)
        }
        Kind::MenuItem => update_menu_item(ui, id),
        _ => false,
    }
}

/// Whether `item` is a top-level item of a menu bar.
pub fn is_top_level(ui: &Ui, item: NodeId) -> bool {
    items::owner_of_container(ui, item)
        .or_else(|| ui.logical_parent(item))
        .is_some_and(|o| matches!(ui.kind(o), Kind::Menu | Kind::NativeMenuBar))
}

fn update_menu_item(ui: &mut Ui, id: NodeId) -> bool {
    // Header presenter as the only visual child (icon, gesture and check mark
    // are drawn natively).
    let header = ui.get(id, p::HEADER);
    let template = ui.get(id, p::HEADER_TEMPLATE);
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
            ui.detach(old);
            if !matches!(ui.node(id).state.header_key, Some(Value::Node(_))) {
                ui.destroy(old);
            }
        }
    }
    ui.node_mut(id).state.header_key = Some(header.clone());
    let child = match &header {
        Value::Null => None,
        Value::Node(n) => Some(*n),
        Value::Str(s) => {
            let tb = ui.create("AccessText");
            ui.set(tb, p::TEXT, Value::Str(s.clone()));
            ui.set(tb, p::VERTICAL_ALIGNMENT, Value::Int(1));
            Some(tb)
        }
        data => {
            let t = super::find_data_template(ui, id, &template, data);
            match t {
                Some(t) => t.build(ui, Some(id), data),
                None => {
                    let tb = ui.create("AccessText");
                    ui.set(tb, p::TEXT, Value::from(data.display_string()));
                    Some(tb)
                }
            }
        }
    };
    if let Some(c) = child {
        ui.node_mut(c).logical_parent = Some(id);
        ui.insert_child(id, 0, c);
        ui.node_mut(id).state.header_child = Some(c);
    }
    true
}

/// The access key of an access text: the character after its first single
/// `_` (`E_xit` -> `x`); `__` is a literal underscore.
pub fn access_key_of(s: &str) -> Option<char> {
    access_key_at(s).map(|(_, c)| c)
}

/// The access key of `s` and its index (in characters) in the text shown,
/// [`strip_access_key`] of `s`.
pub fn access_key_at(s: &str) -> Option<(usize, char)> {
    let mut shown = 0;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            match chars.next() {
                Some('_') => shown += 1,
                Some(k) => return Some((shown, k)),
                None => return None,
            }
        } else {
            shown += 1;
        }
    }
    None
}

/// Whether `id` is an `AccessText`, whose `_` marks its access key.
pub fn is_access_text(ui: &Ui, id: NodeId) -> bool {
    crate::types::is_a(ui.node(id).ty, "AccessText")
}

/// Whether content (a string) of `owner` is shown as access text, as the
/// ContentPresenters of Avalonia's buttons, labels and menu items do.
pub fn recognizes_access_key(ui: &Ui, owner: NodeId) -> bool {
    let kind = ui.kind(owner);
    kind.is_button()
        || matches!(kind, Kind::MenuItem)
        || crate::types::is_a(ui.node(owner).ty, "Label")
}

/// Removes the `_` access-key marker (`_File` -> `File`, `__` -> `_`).
pub fn strip_access_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Opens the context menu of `target` (or an ancestor) at `position`, or
/// its `ContextFlyout` at the pointer (the menu wins when both are set).
pub fn open_context_menu(ui: &mut Ui, target: NodeId, position: crate::geom::Point) -> bool {
    let mut cur = Some(target);
    while let Some(c) = cur {
        let menu_set = ui
            .get(c, p::CONTEXT_MENU)
            .as_node()
            .is_some_and(|m| ui.exists(m));
        if !menu_set {
            if let Value::Node(flyout) = ui.get(c, p::CONTEXT_FLYOUT) {
                if ui.exists(flyout) {
                    ui.set(flyout, p::PLACEMENT_TARGET, Value::Node(c));
                    ui.node_mut(flyout).inheritance_parent = Some(c);
                    let state = &mut ui.node_mut(flyout).state;
                    state.at_pointer = true;
                    state.offset = position;
                    if ui.get_bool(flyout, p::IS_OPEN) {
                        ui.set(flyout, p::IS_OPEN, Value::Bool(false));
                        super::update_popup(ui, flyout);
                    }
                    ui.set(flyout, p::IS_OPEN, Value::Bool(true));
                    super::update_popup(ui, flyout);
                    return true;
                }
            }
        }
        if let Value::Node(menu) = ui.get(c, p::CONTEXT_MENU) {
            if ui.exists(menu) {
                ui.node_mut(menu).inheritance_parent = Some(c);
                ui.node_mut(menu).logical_parent = Some(c);
                ui.node_mut(menu).state.offset = position;
                if ui.get_bool(menu, p::IS_OPEN) {
                    ui.set(menu, p::IS_OPEN, Value::Bool(false));
                    super::update_popup(ui, menu);
                }
                ui.set(menu, p::IS_OPEN, Value::Bool(true));
                super::update_popup(ui, menu);
                return true;
            }
        }
        cur = ui.inheritance_parent(c);
    }
    false
}
