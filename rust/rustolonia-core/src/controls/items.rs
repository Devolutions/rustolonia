//! Items controls: container generation from `Items`/`ItemsSource`, item
//! panels, and single selection.

use super::{find_data_template, set_template_value};
use crate::data::{ListSource, VecList};
use crate::props::{p, Prop};
use crate::template::TemplateKind;
use crate::tree::{EventArgs, NodeId, Ui};
use crate::types::Kind;
use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    /// Each selecting control's `SelectedItems` list, the list version last
    /// applied and the selection it held then.
    static SELECTED: RefCell<HashMap<NodeId, (Rc<VecList>, u64, Vec<Value>)>> =
        RefCell::new(HashMap::new());
    /// Set while the selection is being applied, so the index and item
    /// changes it makes do not reset the list.
    static SYNCING: Cell<bool> = const { Cell::new(false) };
}

/// `SelectionMode` flags.
pub mod mode {
    pub const MULTIPLE: i64 = 1;
    pub const TOGGLE: i64 = 2;
    pub const ALWAYS_SELECTED: i64 = 4;
}

pub fn selection_mode(ui: &Ui, owner: NodeId) -> i64 {
    ui.get_i64(owner, p::SELECTION_MODE)
}

fn is_multiple(ui: &Ui, owner: NodeId) -> bool {
    selection_mode(ui, owner) & mode::MULTIPLE != 0
}

/// The `SelectedItems` list of `owner` if one was made and is still the
/// property's value.
fn existing_selected_items(ui: &Ui, owner: NodeId) -> Option<Rc<VecList>> {
    let list = SELECTED.with(|s| s.borrow().get(&owner).map(|e| e.0.clone()))?;
    match ui.get(owner, p::SELECTED_ITEMS) {
        Value::List(cur) if std::ptr::addr_eq(Rc::as_ptr(&cur), Rc::as_ptr(&list)) => Some(list),
        _ => None,
    }
}

/// The `SelectedItems` list of `owner`, made on first use (from the
/// property's list or the current selection) and shared with the hosts:
/// changing it changes the selection.
pub fn selected_items(ui: &mut Ui, owner: NodeId) -> Rc<VecList> {
    if let Some(list) = existing_selected_items(ui, owner) {
        return list;
    }
    let seed: Vec<Value> = match ui.get(owner, p::SELECTED_ITEMS) {
        Value::List(l) => (0..l.len()).map(|i| l.get(i)).collect(),
        _ => {
            let item = ui.get(owner, p::SELECTED_ITEM);
            if item.is_null() {
                Vec::new()
            } else {
                vec![item]
            }
        }
    };
    let list = VecList::from_vec(seed.clone());
    // The seed is the selection already applied, unless it came from a
    // list the app set: then the next reconcile applies it.
    let applied = if matches!(ui.get(owner, p::SELECTED_ITEMS), Value::List(_)) {
        0
    } else {
        list.version()
    };
    SELECTED.with(|s| {
        s.borrow_mut()
            .insert(owner, (list.clone(), applied, seed.clone()))
    });
    SYNCING.with(|s| s.set(true));
    ui.set(owner, p::SELECTED_ITEMS, Value::List(list.clone()));
    SYNCING.with(|s| s.set(false));
    list
}

fn contains(items: &[Value], v: &Value) -> bool {
    items.iter().any(|i| i.same(v))
}

/// Makes `items` the selection of `owner`. `primary` becomes
/// `SelectedIndex` / `SelectedItem` while it stays selected (else the
/// first item does), and `SelectionChanged` reports what was added and
/// removed.
pub fn apply_selection(
    ui: &mut Ui,
    owner: NodeId,
    items: Vec<Value>,
    primary: Option<Value>,
    from_ui: bool,
) {
    let list = selected_items(ui, owner);
    let before = SELECTED.with(|s| {
        s.borrow()
            .get(&owner)
            .map(|e| e.2.clone())
            .unwrap_or_default()
    });
    let added: Vec<Value> = items
        .iter()
        .filter(|v| !contains(&before, v))
        .cloned()
        .collect();
    let removed: Vec<Value> = before
        .iter()
        .filter(|v| !contains(&items, v))
        .cloned()
        .collect();
    if list.to_vec().len() != items.len()
        || !list.to_vec().iter().zip(&items).all(|(a, b)| a.same(b))
    {
        list.set_all(items.clone());
    }
    SELECTED.with(|s| {
        if let Some(e) = s.borrow_mut().get_mut(&owner) {
            e.1 = list.version();
            e.2 = items.clone();
        }
    });
    let primary = primary
        .filter(|p| contains(&items, p))
        .or_else(|| items.first().cloned())
        .unwrap_or(Value::Null);
    SYNCING.with(|s| s.set(true));
    let set = |ui: &mut Ui, prop: Prop, v: Value| {
        if !ui.get(owner, prop).same(&v) {
            if from_ui {
                ui.set_from_ui(owner, prop, v);
            } else {
                ui.set(owner, prop, v);
            }
        }
    };
    if ui.kind(owner) != Kind::TreeView {
        let index = items_of(ui, owner)
            .and_then(|l| {
                let current = ui.get_i64(owner, p::SELECTED_INDEX);
                if current >= 0
                    && (current as usize) < l.len()
                    && l.get(current as usize).same(&primary)
                {
                    return Some(current);
                }
                (0..l.len())
                    .find(|i| !primary.is_null() && l.get(*i).same(&primary))
                    .map(|i| i as i64)
            })
            .unwrap_or(-1);
        set(ui, p::SELECTED_INDEX, Value::Int(index));
    }
    set(ui, p::SELECTED_ITEM, primary);
    SYNCING.with(|s| s.set(false));
    sync_selection(ui, owner);
    if !added.is_empty() || !removed.is_empty() {
        ui.raise_bubbling(
            owner,
            "SelectionChanged",
            EventArgs::Selection { added, removed },
        );
    }
}

/// Applies changes the app made to the `SelectedItems` list (or a list it
/// set); called on every reconcile.
pub fn poll_selected_items(ui: &mut Ui, owner: NodeId) {
    if !is_selecting(ui.kind(owner)) {
        return;
    }
    let tracked = SELECTED.with(|s| s.borrow().get(&owner).map(|e| (e.0.clone(), e.1)));
    let list = match (tracked, existing_selected_items(ui, owner)) {
        (Some((list, seen)), Some(_)) => {
            if list.version() == seen {
                return;
            }
            list
        }
        // The app set a list of its own: adopt its items.
        _ if matches!(ui.get(owner, p::SELECTED_ITEMS), Value::List(_)) => {
            SELECTED.with(|s| s.borrow_mut().remove(&owner));
            selected_items(ui, owner)
        }
        _ => return,
    };
    let mut items = list.to_vec();
    if !is_multiple(ui, owner) {
        items.truncate(1);
    }
    let primary = ui.get(owner, p::SELECTED_ITEM);
    apply_selection(ui, owner, items, Some(primary), false);
}

/// The items `owner` can select, in order (a tree view's realized items).
fn selectable_items(ui: &Ui, owner: NodeId) -> Vec<Value> {
    if ui.kind(owner) == Kind::TreeView {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = containers(ui, owner).into_iter().rev().collect();
        while let Some(c) = stack.pop() {
            out.push(tree_item_value(ui, c));
            if ui.get_bool(c, p::IS_EXPANDED) {
                stack.extend(containers(ui, c).into_iter().rev());
            }
        }
        return out;
    }
    items_of(ui, owner)
        .map(|l| (0..l.len()).map(|i| l.get(i)).collect())
        .unwrap_or_default()
}

/// The value a tree view item stands for in its tree's selection.
fn tree_item_value(ui: &Ui, container: NodeId) -> Value {
    let item = ui.get(container, p::DATA_CONTEXT);
    let item = if item.is_null() {
        Value::Node(container)
    } else {
        item
    };
    let header = ui.get(container, p::HEADER);
    if matches!(header, Value::Node(_)) || header.is_null() {
        item
    } else {
        header
    }
}

/// The selection value of `container` in `owner`.
fn container_value(ui: &Ui, owner: NodeId, container: NodeId) -> Option<Value> {
    if ui.kind(owner) == Kind::TreeView {
        return Some(tree_item_value(ui, container));
    }
    let index = container_index(ui, owner, container)?;
    let first = ui.node(owner).state.virt_first;
    Some(ui.node(owner).state.containers[index - first].0.clone())
}

/// A click on `container`: `SelectionMode` and the modifiers decide.
/// Single mode selects it (Ctrl deselects a selected one); Multiple
/// toggles with Ctrl and selects a range from the anchor with Shift;
/// Toggle toggles; AlwaysSelected keeps the last item selected.
pub fn click_select(ui: &mut Ui, owner: NodeId, container: NodeId, mods: u32) {
    use crate::tree::modifiers;
    let Some(value) = container_value(ui, owner, container) else {
        return;
    };
    let m = selection_mode(ui, owner);
    let multiple = m & mode::MULTIPLE != 0;
    let toggle = m & mode::TOGGLE != 0 || mods & (modifiers::CONTROL | modifiers::META) != 0;
    let range = multiple && mods & modifiers::SHIFT != 0;
    let always = m & mode::ALWAYS_SELECTED != 0;
    let current = selected_items(ui, owner).to_vec();
    let all = selectable_items(ui, owner);
    let at = all.iter().position(|v| v.same(&value));
    let selected = contains(&current, &value);
    let st = &ui.node(owner).state;
    let anchor = st.selection_anchor;
    let (items, primary) = if range && anchor.is_some() && at.is_some() {
        let (a, b) = (
            anchor.unwrap().min(all.len().saturating_sub(1)),
            at.unwrap(),
        );
        let span: Vec<Value> = all[a.min(b)..=a.max(b)].to_vec();
        let items = if toggle {
            let mut items = current.clone();
            items.extend(span.into_iter().filter(|v| !contains(&current, v)));
            items
        } else {
            span
        };
        let primary = ui.get(owner, p::SELECTED_ITEM);
        (items, Some(primary))
    } else if toggle && selected {
        if always && current.len() <= 1 {
            return;
        }
        let items: Vec<Value> = current.into_iter().filter(|v| !v.same(&value)).collect();
        let primary = ui.get(owner, p::SELECTED_ITEM);
        (items, Some(primary))
    } else if toggle && multiple {
        let mut items = current;
        items.push(value.clone());
        let primary = ui.get(owner, p::SELECTED_ITEM);
        (items, Some(primary))
    } else {
        (vec![value.clone()], Some(value.clone()))
    };
    if !range {
        ui.node_mut(owner).state.selection_anchor = at;
    }
    ui.node_mut(owner).state.caret = at.unwrap_or(0);
    apply_selection(ui, owner, items, primary, true);
}

/// Keyboard selection of item `index`: with Shift in Multiple mode the
/// range from the anchor, else that item alone.
pub fn key_select(ui: &mut Ui, owner: NodeId, index: i64, mods: u32) {
    use crate::tree::modifiers;
    let all = selectable_items(ui, owner);
    if all.is_empty() {
        return;
    }
    let index = index.clamp(0, all.len() as i64 - 1) as usize;
    if is_multiple(ui, owner) && mods & modifiers::SHIFT != 0 {
        let anchor = ui
            .node(owner)
            .state
            .selection_anchor
            .unwrap_or(index)
            .min(all.len() - 1);
        let span = all[anchor.min(index)..=anchor.max(index)].to_vec();
        ui.node_mut(owner).state.caret = index;
        let primary = ui.get(owner, p::SELECTED_ITEM);
        apply_selection(ui, owner, span, Some(primary), true);
        return;
    }
    let st = &mut ui.node_mut(owner).state;
    st.selection_anchor = Some(index);
    st.caret = index;
    select_index(ui, owner, index as i64);
}

/// The item keyboard navigation moves from: the last clicked or keyed
/// item while several are selected, else `SelectedIndex`.
pub fn key_cursor(ui: &Ui, owner: NodeId) -> i64 {
    if is_multiple(ui, owner) && ui.node(owner).state.selection_anchor.is_some() {
        ui.node(owner).state.caret as i64
    } else {
        ui.get_i64(owner, p::SELECTED_INDEX)
    }
}

/// `SelectAll()`: every item in Multiple mode, the first otherwise.
pub fn select_all(ui: &mut Ui, owner: NodeId) {
    let all = selectable_items(ui, owner);
    let items = if is_multiple(ui, owner) {
        all
    } else {
        all.into_iter().take(1).collect()
    };
    let primary = ui.get(owner, p::SELECTED_ITEM);
    apply_selection(ui, owner, items, Some(primary), false);
}

/// `AlwaysSelected`: a selecting control with items and no selection
/// selects its first item.
pub fn ensure_always_selected(ui: &mut Ui, owner: NodeId) {
    if selection_mode(ui, owner) & mode::ALWAYS_SELECTED == 0 || !is_selecting(ui.kind(owner)) {
        return;
    }
    if !ui.get(owner, p::SELECTED_ITEM).is_null() {
        return;
    }
    if let Some(first) = selectable_items(ui, owner).into_iter().next() {
        apply_selection(ui, owner, vec![first.clone()], Some(first), false);
    }
}

/// The effective item list of `owner`.
pub fn items_of(ui: &Ui, owner: NodeId) -> Option<Rc<dyn ListSource>> {
    match ui.get(owner, p::ITEMS_SOURCE) {
        Value::List(l) => return Some(l),
        Value::Object(o) => return o.items(),
        Value::Strings(s) => {
            return Some(crate::data::VecList::from_vec(
                s.iter().map(|x| Value::str(x)).collect(),
            ))
        }
        _ => {}
    }
    match ui.get(owner, p::ITEMS) {
        Value::List(l) => Some(l),
        _ => None,
    }
}

pub fn item_count(ui: &Ui, owner: NodeId) -> usize {
    items_of(ui, owner).map(|l| l.len()).unwrap_or(0)
}

pub fn is_selecting(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::ListBox | Kind::ComboBox | Kind::TabControl | Kind::TableView | Kind::TreeView
    )
}

fn container_type(owner_kind: Kind) -> &'static str {
    match owner_kind {
        Kind::ListBox => "ListBoxItem",
        Kind::TableView => "TableViewRow",
        Kind::ComboBox => "ComboBoxItem",
        Kind::TreeView | Kind::TreeViewItem => "TreeViewItem",
        Kind::Menu | Kind::MenuItem | Kind::ContextMenu | Kind::NativeMenuBar => "MenuItem",
        Kind::TabControl => "TabItem",
        _ => "ContentPresenter",
    }
}

fn is_own_container(ui: &Ui, owner_kind: Kind, item: NodeId) -> bool {
    let k = ui.kind(item);
    match owner_kind {
        Kind::ListBox => matches!(k, Kind::ListBoxItem | Kind::TableViewRow),
        Kind::ComboBox => matches!(k, Kind::ComboBoxItem | Kind::ListBoxItem),
        Kind::TreeView | Kind::TreeViewItem => k == Kind::TreeViewItem,
        Kind::Menu | Kind::MenuItem | Kind::ContextMenu | Kind::NativeMenuBar => {
            matches!(k, Kind::MenuItem | Kind::Separator)
        }
        Kind::TabControl => k == Kind::TabItem,
        Kind::TableView => k == Kind::TableViewRow,
        _ => true,
    }
}

/// The items control that generated `container`.
pub fn owner_of_container(ui: &Ui, container: NodeId) -> Option<NodeId> {
    let mut cur = ui.logical_parent(container);
    while let Some(c) = cur {
        if ui
            .try_node(c)
            .is_some_and(|n| n.state.containers.iter().any(|(_, x)| *x == container))
        {
            return Some(c);
        }
        if ui.kind(c).is_items_control() || ui.kind(c) == Kind::TableView {
            return Some(c);
        }
        cur = ui.logical_parent(c);
    }
    None
}

pub fn container_index(ui: &Ui, owner: NodeId, container: NodeId) -> Option<usize> {
    let st = &ui.node(owner).state;
    st.containers
        .iter()
        .position(|(_, c)| *c == container)
        .map(|i| i + st.virt_first)
}

/// The realized container of item `index`, if any.
pub fn container_at(ui: &Ui, owner: NodeId, index: usize) -> Option<NodeId> {
    let st = &ui.node(owner).state;
    let i = index.checked_sub(st.virt_first)?;
    st.containers
        .get(i)
        .map(|(_, c)| *c)
        .filter(|c| ui.exists(*c))
}

/// Items lists longer than this are virtualized by list boxes and tables.
const VIRTUALIZE_ABOVE: usize = 100;
/// Extra items realized before and after the viewport.
const VIRTUAL_BUFFER: usize = 8;

/// Whether `owner` realizes only its visible items into `panel`.
fn virtualizes(ui: &Ui, owner: NodeId, panel: NodeId, len: usize) -> bool {
    if ui.kind(panel) != Kind::StackPanel || ui.get_i64(panel, p::ORIENTATION) == 0 {
        return false;
    }
    let virtualizing_panel = ui.type_name(panel) == "VirtualizingStackPanel";
    let virtualizing_owner = matches!(ui.kind(owner), Kind::ListBox | Kind::TableView);
    (virtualizing_panel || virtualizing_owner)
        && len > VIRTUALIZE_ABOVE
        && scroll_owner(ui, panel, owner).is_some()
}

/// The scroll viewer between `panel` and `owner`.
fn scroll_owner(ui: &Ui, panel: NodeId, owner: NodeId) -> Option<NodeId> {
    let mut cur = ui.parent(panel);
    while let Some(c) = cur {
        if ui.kind(c) == Kind::ScrollViewer {
            return Some(c);
        }
        if c == owner {
            return None;
        }
        cur = ui.parent(c);
    }
    None
}

/// The items to realize: those in the scroll viewer's viewport, plus a buffer.
fn visible_range(ui: &Ui, owner: NodeId, panel: NodeId, len: usize) -> std::ops::Range<usize> {
    let extent = ui
        .node(panel)
        .state
        .virt
        .map(|v| v.item_extent)
        .filter(|e| *e > 0.0)
        .unwrap_or(24.0);
    let (offset, viewport) = match scroll_owner(ui, panel, owner) {
        Some(sv) => {
            let st = &ui.node(sv).state;
            let vp = if st.viewport.height > 0.0 {
                st.viewport.height
            } else {
                ui.node(sv).bounds.height
            };
            (st.offset.y, if vp > 0.0 { vp } else { 800.0 })
        }
        None => (0.0, 800.0),
    };
    let first = ((offset / extent).floor().max(0.0) as usize)
        .saturating_sub(VIRTUAL_BUFFER)
        .min(len);
    let count = (viewport / extent).ceil() as usize + 2 * VIRTUAL_BUFFER + 1;
    first..(first + count).min(len)
}

/// Scrolls a virtualized `owner` so item `index` is realized, when it is not.
pub fn scroll_index_into_view(ui: &mut Ui, owner: NodeId, index: usize) {
    if container_at(ui, owner, index).is_some() {
        return;
    }
    let Some(panel) = ui.node(owner).state.panel else {
        return;
    };
    let Some(v) = ui.try_node(panel).and_then(|n| n.state.virt) else {
        return;
    };
    let Some(sv) = scroll_owner(ui, panel, owner) else {
        return;
    };
    let mut off = ui.node(sv).state.offset;
    off.y = index as f64 * v.item_extent;
    crate::layout::set_scroll_offset(ui, sv, off);
}

pub fn containers(ui: &Ui, owner: NodeId) -> Vec<NodeId> {
    ui.node(owner)
        .state
        .containers
        .iter()
        .map(|(_, c)| *c)
        .filter(|c| ui.exists(*c))
        .collect()
}

/// Avalonia's `TabControl.IndicatorTemplate`: given to each tab item that
/// does not set its own.
pub fn apply_indicator_template(ui: &mut Ui, owner: NodeId, container: NodeId) {
    if ui.kind(owner) != Kind::TabControl
        || ui.kind(container) != Kind::TabItem
        || ui.has_local(container, p::INDICATOR_TEMPLATE)
    {
        return;
    }
    let t = ui.get(owner, p::INDICATOR_TEMPLATE);
    ui.set_layer(
        container,
        p::INDICATOR_TEMPLATE,
        crate::tree::Layer::Template,
        (!t.is_null()).then_some(t),
    );
}

fn create_container(ui: &mut Ui, owner: NodeId, item: &Value) -> (NodeId, bool) {
    let owner_kind = ui.kind(owner);
    if let Value::Node(n) = item {
        if ui.exists(*n) && is_own_container(ui, owner_kind, *n) {
            ui.node_mut(*n).logical_parent = Some(owner);
            apply_indicator_template(ui, owner, *n);
            return (*n, false);
        }
    }
    let ty = container_type(owner_kind);
    let c = ui.create(ty);
    ui.node_mut(c).logical_parent = Some(owner);
    apply_indicator_template(ui, owner, c);
    let item_template = ui.get(owner, p::ITEM_TEMPLATE);
    let template = find_data_template(ui, owner, &item_template, item);
    if !matches!(item, Value::Node(_)) {
        set_template_value(ui, c, p::DATA_CONTEXT, item.clone());
    }
    let tv = template.clone().map(Value::Template).unwrap_or_default();
    // `DisplayMemberBinding` (without a template): show that member.
    let display = ui.get(owner, p::DISPLAY_MEMBER_BINDING);
    let shown = if tv.is_null() && !display.is_null() && !matches!(item, Value::Node(_)) {
        crate::binding::member_value(ui, &display, item)
    } else {
        item.clone()
    };
    let item = &shown;
    match ty {
        "TreeViewItem" => {
            set_template_value(ui, c, p::HEADER, item.clone());
            if !tv.is_null() {
                set_template_value(ui, c, p::HEADER_TEMPLATE, tv.clone());
                // Propagate the template to nested levels.
                set_template_value(ui, c, p::ITEM_TEMPLATE, tv);
            }
            if let Some(t) = &template {
                if t.kind() == TemplateKind::TreeData {
                    let children = t.children_of(ui, c, item);
                    if !children.is_null() {
                        set_template_value(ui, c, p::ITEMS_SOURCE, children);
                    }
                }
            }
        }
        "MenuItem" => {
            set_template_value(ui, c, p::HEADER, item.clone());
            if !tv.is_null() {
                set_template_value(ui, c, p::HEADER_TEMPLATE, tv);
            }
        }
        "TabItem" => {
            set_template_value(ui, c, p::HEADER, item.clone());
            if !tv.is_null() {
                set_template_value(ui, c, p::HEADER_TEMPLATE, tv);
            }
        }
        "TableViewRow" => {
            set_template_value(ui, c, p::CONTENT, item.clone());
        }
        _ => {
            set_template_value(ui, c, p::CONTENT, item.clone());
            if !tv.is_null() {
                set_template_value(ui, c, p::CONTENT_TEMPLATE, tv);
            }
        }
    }
    (c, true)
}

fn default_panel(ui: &mut Ui, owner: NodeId) -> NodeId {
    if let Value::Template(t) = ui.get(owner, p::ITEMS_PANEL) {
        if let Some(n) = t.build(ui, Some(owner), &Value::Null) {
            return n;
        }
    }
    let kind = ui.kind(owner);
    let panel = ui.create("StackPanel");
    match kind {
        Kind::Menu | Kind::NativeMenuBar => ui.set(panel, p::ORIENTATION, Value::Int(0)),
        Kind::TabControl => {
            let placement = ui.get_i64(owner, p::TAB_STRIP_PLACEMENT);
            // Dock: Left=0, Top=1, Right=2, Bottom=3
            let vertical = placement == 0 || placement == 2;
            ui.set(
                panel,
                p::ORIENTATION,
                Value::Int(if vertical { 1 } else { 0 }),
            );
        }
        _ => {}
    }
    panel
}

/// `ItemsPresenter` inside a template or popup: realizes its owner's items.
pub fn update_items_presenter(ui: &mut Ui, presenter: NodeId) -> bool {
    let owner = ui
        .node(presenter)
        .templated_parent
        .or_else(|| ui.logical_parent(presenter));
    let Some(owner) = owner else {
        return false;
    };
    realize(ui, owner, presenter)
}

/// An untemplated items control hosting its panel directly.
pub fn update_items_host(ui: &mut Ui, owner: NodeId) -> bool {
    let kind = ui.kind(owner);
    if matches!(kind, Kind::ComboBox | Kind::ContextMenu) {
        return false;
    }
    if kind == Kind::TreeViewItem && !ui.get_bool(owner, p::IS_EXPANDED) {
        // Collapsed: keep containers but hide the panel.
        if let Some(panel) = ui.node(owner).state.panel {
            if ui.exists(panel) && ui.get_bool(panel, p::IS_VISIBLE) {
                ui.set(panel, p::IS_VISIBLE, Value::Bool(false));
            }
        }
        if ui.node(owner).state.panel.is_none() {
            return false;
        }
    } else if kind == Kind::TreeViewItem {
        if let Some(panel) = ui.node(owner).state.panel {
            if ui.exists(panel) && !ui.get_bool(panel, p::IS_VISIBLE) {
                ui.set(panel, p::IS_VISIBLE, Value::Bool(true));
            }
        }
    }
    realize(ui, owner, owner)
}

/// Generates containers for `owner`'s items into a panel hosted by `host`.
pub fn realize(ui: &mut Ui, owner: NodeId, host: NodeId) -> bool {
    let mut changed = false;
    let panel = match ui.node(host).state.panel.filter(|p| ui.exists(*p)) {
        Some(p) if ui.parent(p) == Some(host) => p,
        Some(p) => {
            ui.add_child(host, p);
            changed = true;
            p
        }
        None => {
            let p = default_panel(ui, owner);
            ui.node_mut(p).templated_parent = Some(owner);
            ui.node_mut(p).logical_parent = Some(owner);
            ui.node_mut(host).state.panel = Some(p);
            ui.add_child(host, p);
            changed = true;
            p
        }
    };
    let list = items_of(ui, owner);
    let (ptr, version) = match &list {
        Some(l) => (Rc::as_ptr(l) as *const u8 as usize, l.version()),
        None => (0, 0),
    };
    let len = list.as_ref().map_or(0, |l| l.len());
    let virt = virtualizes(ui, owner, panel, len);
    let range = if virt {
        visible_range(ui, owner, panel, len)
    } else {
        0..len
    };
    let st = &ui.node(owner).state;
    let up_to_date = st.items_source_ptr == ptr
        && st.items_version == version
        && st.virt_first == range.start
        && st.containers.len() == range.len()
        && st.containers.iter().all(|(_, c)| ui.exists(*c))
        && ui.children(panel).len() == st.containers.len()
        && !changed;
    if up_to_date {
        return false;
    }
    let items: Vec<Value> = match &list {
        Some(l) => range.clone().map(|i| l.get(i)).collect(),
        None => Vec::new(),
    };
    let old_first = ui.node(owner).state.virt_first;
    let mut old: Vec<Option<(Value, NodeId)>> =
        std::mem::take(&mut ui.node_mut(owner).state.containers)
            .into_iter()
            .map(Some)
            .collect();
    let mut new: Vec<(Value, NodeId)> = Vec::with_capacity(items.len());
    for (i, item) in items.into_iter().enumerate() {
        let matches = |o: &Option<(Value, NodeId)>| {
            o.as_ref()
                .is_some_and(|(v, c)| v.same(&item) && ui.exists(*c))
        };
        // The container that held this index before is the likely match.
        let same_slot = (range.start + i)
            .checked_sub(old_first)
            .filter(|j| old.get(*j).is_some_and(matches));
        let reuse = same_slot.or_else(|| old.iter().position(matches));
        let entry = match reuse.and_then(|j| old[j].take()) {
            Some(e) => e,
            None => {
                let (c, _) = create_container(ui, owner, &item);
                (item, c)
            }
        };
        new.push(entry);
    }
    // Remove stale containers.
    for (item, c) in old.into_iter().flatten() {
        if !ui.exists(c) {
            continue;
        }
        ui.detach(c);
        let generated = !matches!(item, Value::Node(n) if n == c);
        if generated {
            ui.destroy(c);
        }
    }
    // Order the panel's children like the items.
    let desired: Vec<NodeId> = new.iter().map(|(_, c)| *c).collect();
    if ui.children(panel) != desired.as_slice() {
        let wanted: std::collections::HashSet<NodeId> = desired.iter().copied().collect();
        let current: Vec<NodeId> = ui.children(panel).to_vec();
        for c in current {
            if !wanted.contains(&c) {
                ui.detach(c);
            }
        }
        for (i, c) in desired.iter().enumerate() {
            if ui.parent(*c) != Some(panel) {
                ui.insert_child(panel, i, *c);
            }
        }
        // Fix the order in place (all desired nodes are now children).
        ui.node_mut(panel).children = desired.clone();
        ui.invalidate_measure(panel);
    }
    for (i, c) in desired.iter().enumerate() {
        ui.set_layer(
            *c,
            p::INDEX,
            crate::tree::Layer::Template,
            Some(Value::Int((range.start + i) as i64)),
        );
    }
    let layout = virt.then(|| crate::tree::VirtLayout {
        first: range.start,
        total: len,
        item_extent: ui.node(panel).state.virt.map_or(0.0, |v| v.item_extent),
    });
    if ui.node(panel).state.virt != layout {
        ui.node_mut(panel).state.virt = layout;
        ui.invalidate_measure(panel);
    }
    let st = &mut ui.node_mut(owner).state;
    st.virt_first = range.start;
    st.containers = new;
    st.items_source_ptr = ptr;
    st.items_version = version;
    sync_selection(ui, owner);
    ui.raise(owner, "ItemsChanged", EventArgs::None);
    true
}

/// Applies `SelectedIndex` to the containers' `IsSelected`.
pub fn sync_selection(ui: &mut Ui, owner: NodeId) {
    let kind = ui.kind(owner);
    if !is_selecting(kind) {
        return;
    }
    let selected_item = ui.get(owner, p::SELECTED_ITEM);
    let index = ui.get_i64(owner, p::SELECTED_INDEX);
    let containers: Vec<(Value, NodeId)> = ui.node(owner).state.containers.clone();
    let first = ui.node(owner).state.virt_first;
    // Several selected (`SelectedItems`): selection is membership.
    let several = existing_selected_items(ui, owner)
        .map(|l| l.to_vec())
        .filter(|l| l.len() > 1);
    for (i, (item, c)) in containers.iter().enumerate() {
        let i = i + first;
        let selected = if let Some(all) = &several {
            contains(all, item)
        } else if kind == Kind::TreeView {
            !selected_item.is_null() && item.same(&selected_item)
        } else {
            i as i64 == index
        };
        if ui.get_bool(*c, p::IS_SELECTED) != selected {
            ui.set_layer(
                *c,
                p::IS_SELECTED,
                crate::tree::Layer::Template,
                Some(Value::Bool(selected)),
            );
        }
    }
    if kind == Kind::TreeView {
        // Nested tree items.
        let all = tree_items(ui, owner);
        for c in all {
            let item = ui.get(c, p::HEADER);
            let data = ui.get(c, p::DATA_CONTEXT);
            let is = |v: &Value| {
                !v.is_null() && (item.same(v) || data.same(v) || Value::Node(c).same(v))
            };
            let selected = match &several {
                Some(all) => all.iter().any(is),
                None => is(&selected_item),
            };
            if ui.get_bool(c, p::IS_SELECTED) != selected {
                ui.set_layer(
                    c,
                    p::IS_SELECTED,
                    crate::tree::Layer::Template,
                    Some(Value::Bool(selected)),
                );
            }
        }
    }
}

/// All realized `TreeViewItem`s under a tree view.
pub fn tree_items(ui: &Ui, tree: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = containers(ui, tree);
    while let Some(c) = stack.pop() {
        out.push(c);
        stack.extend(containers(ui, c));
    }
    out
}

/// Reacts to `SelectedIndex`/`SelectedItem` changes.
pub fn on_selection_property(ui: &mut Ui, id: NodeId, prop: Prop, old: &Value, new: &Value) {
    let kind = ui.kind(id);
    if !is_selecting(kind) {
        return;
    }
    let syncing = SYNCING.with(|s| s.get());
    // The item selected before (for `SelectionChanged`'s removed items).
    let old_item = if prop == p::SELECTED_ITEM {
        old.clone()
    } else {
        ui.get(id, p::SELECTED_ITEM)
    };
    if kind != Kind::TreeView {
        let list = items_of(ui, id);
        if prop == p::SELECTED_INDEX {
            let index = new.as_i64().unwrap_or(-1);
            let item = match &list {
                Some(l) if index >= 0 && (index as usize) < l.len() => l.get(index as usize),
                _ => Value::Null,
            };
            if !ui.get(id, p::SELECTED_ITEM).same(&item) {
                ui.set(id, p::SELECTED_ITEM, item);
            }
        } else {
            // The selected index usually already points at the item: only
            // search (reading every item) when it does not.
            let current = ui.get_i64(id, p::SELECTED_INDEX);
            let at_current = match &list {
                Some(l) if current >= 0 && (current as usize) < l.len() => {
                    l.get(current as usize).same(new)
                }
                _ => false,
            };
            let index = match &list {
                _ if at_current => current,
                Some(l) if !new.is_null() => (0..l.len())
                    .find(|i| l.get(*i).same(new))
                    .map(|i| i as i64)
                    .unwrap_or(-1),
                _ => -1,
            };
            if ui.get_i64(id, p::SELECTED_INDEX) != index {
                ui.set(id, p::SELECTED_INDEX, Value::Int(index));
            }
        }
    }
    sync_selection(ui, id);
    if prop == p::SELECTED_ITEM || kind != Kind::TreeView {
        let item = ui.get(id, p::SELECTED_ITEM);
        // An item that is not among the items selects nothing yet, so
        // `SelectedValue` keeps its value.
        let selected =
            kind == Kind::TreeView || item.is_null() || ui.get_i64(id, p::SELECTED_INDEX) >= 0;
        let value = selected_value_of(ui, id, &item);
        if selected && !ui.get(id, p::SELECTED_VALUE).same(&value) {
            ui.set(id, p::SELECTED_VALUE, value);
        }
    }
    if (prop == p::SELECTED_INDEX || kind == Kind::TreeView) && !syncing {
        // Set directly: the selection becomes that one item.
        let item = ui.get(id, p::SELECTED_ITEM);
        let before = SELECTED.with(|s| s.borrow().get(&id).map(|e| e.2.clone()));
        let before = before.unwrap_or_else(|| {
            if old_item.is_null() {
                Vec::new()
            } else {
                vec![old_item.clone()]
            }
        });
        let now: Vec<Value> = if item.is_null() {
            Vec::new()
        } else {
            vec![item]
        };
        if let Some(list) = existing_selected_items(ui, id) {
            list.set_all(now.clone());
            SELECTED.with(|s| {
                if let Some(e) = s.borrow_mut().get_mut(&id) {
                    e.1 = list.version();
                    e.2 = now.clone();
                }
            });
            if before.len() > 1 {
                sync_selection(ui, id);
            }
        }
        let added: Vec<Value> = now
            .iter()
            .filter(|v| !contains(&before, v))
            .cloned()
            .collect();
        let removed: Vec<Value> = before
            .iter()
            .filter(|v| !contains(&now, v))
            .cloned()
            .collect();
        ui.raise_bubbling(
            id,
            "SelectionChanged",
            EventArgs::Selection { added, removed },
        );
    }
    // `AutoScrollToSelectedItem`: the new selection scrolls into view.
    if prop == p::SELECTED_INDEX
        && kind != Kind::TreeView
        && ui.get_bool(id, p::AUTO_SCROLL_TO_SELECTED_ITEM)
    {
        if let Ok(index) = usize::try_from(new.as_i64().unwrap_or(-1)) {
            scroll_index_into_view(ui, id, index);
            if let Some(c) = container_at(ui, id, index) {
                if ui.window_of(c).is_some() {
                    crate::layout::bring_into_view(ui, c);
                }
            }
        }
    }
    if kind == Kind::ComboBox {
        ui.node_mut(id).state.header_key = None;
        on_combo_selection(ui, id);
    }
}

/// Selects `container` in `owner` (user interaction when `from_ui`).
pub fn select_container(ui: &mut Ui, owner: NodeId, container: NodeId, from_ui: bool) {
    let kind = ui.kind(owner);
    if kind == Kind::TreeView {
        let item = ui.get(container, p::DATA_CONTEXT);
        let item = if item.is_null() {
            Value::Node(container)
        } else {
            item
        };
        let header = ui.get(container, p::HEADER);
        let item = if matches!(header, Value::Node(_)) || header.is_null() {
            item
        } else {
            header
        };
        if from_ui {
            ui.set_from_ui(owner, p::SELECTED_ITEM, item);
        } else {
            ui.set(owner, p::SELECTED_ITEM, item);
        }
        return;
    }
    let Some(index) = container_index(ui, owner, container) else {
        return;
    };
    let first = ui.node(owner).state.virt_first;
    let item = ui.node(owner).state.containers[index - first].0.clone();
    if from_ui {
        ui.set_from_ui(owner, p::SELECTED_INDEX, Value::Int(index as i64));
        ui.set_from_ui(owner, p::SELECTED_ITEM, item);
    } else {
        ui.set(owner, p::SELECTED_INDEX, Value::Int(index as i64));
    }
}

/// Selects by index from keyboard navigation.
pub fn select_index(ui: &mut Ui, owner: NodeId, index: i64) {
    let count = item_count(ui, owner) as i64;
    if count == 0 {
        return;
    }
    let index = index.clamp(0, count - 1);
    ui.set_from_ui(owner, p::SELECTED_INDEX, Value::Int(index));
    let item = items_of(ui, owner)
        .map(|l| l.get(index as usize))
        .unwrap_or_default();
    ui.set_from_ui(owner, p::SELECTED_ITEM, item);
}

/// Avalonia's `ComboBox.UpdateSelectionBoxItem`: what the template's
/// selection box shows. An item container shows its content; without a
/// `SelectionBoxItemTemplate` (which falls back to the item template) a
/// control shows its text and a data item its `DisplayMemberBinding`.
fn update_selection_box_item(ui: &mut Ui, combo: NodeId) -> bool {
    // `SelectionBoxItemTemplate` is coerced to the item template.
    let item_template = ui.get(combo, p::ITEM_TEMPLATE);
    let own_template = ui
        .get_set_value(combo, p::SELECTION_BOX_ITEM_TEMPLATE)
        .is_some_and(|t| !t.is_null());
    if !own_template {
        let current = ui.get(combo, p::SELECTION_BOX_ITEM_TEMPLATE);
        if !current.same(&item_template) {
            super::set_template_value(ui, combo, p::SELECTION_BOX_ITEM_TEMPLATE, item_template);
        }
    }
    let template = ui.get(combo, p::SELECTION_BOX_ITEM_TEMPLATE);
    let mut item = ui.get(combo, p::SELECTED_ITEM);
    if let Value::Node(n) = item {
        if ui.exists(n) && crate::types::is_a(ui.node(n).ty, "ContentControl") {
            item = ui.get(n, p::CONTENT);
        }
    }
    let value = match item {
        Value::Null => Value::Null,
        item if !template.is_null() => item,
        Value::Node(n) if ui.exists(n) => Value::from(text_of(ui, n)),
        item => {
            let member = ui.get(combo, p::DISPLAY_MEMBER_BINDING);
            if member.is_null() {
                item
            } else {
                crate::binding::member_value(ui, &member, &item)
            }
        }
    };
    if ui.get(combo, p::SELECTION_BOX_ITEM).same(&value) {
        return false;
    }
    ui.set(combo, p::SELECTION_BOX_ITEM, value);
    true
}

/// The combo box selection box: shows the selected item (or placeholder).
pub fn update_combo(ui: &mut Ui, combo: NodeId) -> bool {
    if ui.node(combo).state.template_root.is_some() {
        // The Fluent template shows `SelectionBoxItem` and edits `Text`.
        let mut changed = false;
        if let Some(old) = ui.node_mut(combo).state.header_child.take() {
            if ui.exists(old) {
                ui.detach(old);
                ui.destroy(old);
            }
            ui.node_mut(combo).state.header_key = None;
            changed = true;
        }
        return update_selection_box_item(ui, combo) || changed;
    }
    if ui.get_bool(combo, p::IS_EDITABLE) {
        return update_editable_combo(ui, combo);
    }
    let selected = ui.get(combo, p::SELECTED_ITEM);
    let st = &ui.node(combo).state;
    if st
        .header_child
        .is_some_and(|c| ui.exists(c) && ui.kind(c) == Kind::TextBox)
    {
        // Was editable: rebuild.
        ui.node_mut(combo).state.header_key = None;
    }
    let st = &ui.node(combo).state;
    if st.header_key.as_ref().is_some_and(|k| k.same(&selected))
        && st
            .header_child
            .is_none_or(|c| ui.exists(c) && ui.parent(c) == Some(combo))
    {
        return false;
    }
    if let Some(old) = ui.node_mut(combo).state.header_child.take() {
        if ui.exists(old) {
            ui.detach(old);
            ui.destroy(old);
        }
    }
    ui.node_mut(combo).state.header_key = Some(selected.clone());
    let child = if selected.is_null() {
        let text = ui.get(combo, p::WATERMARK);
        let tb = ui.create("TextBlock");
        ui.add_class(tb, "placeholder");
        ui.set(tb, p::TEXT, Value::from(text.display_string()));
        ui.set(tb, p::OPACITY, Value::Double(0.6));
        if let Some(b) = ui.get_brush(combo, p::PLACEHOLDER_FOREGROUND) {
            ui.set(tb, p::FOREGROUND, Value::Brush(b));
        }
        tb
    } else {
        let cp = ui.create("ContentPresenter");
        // `SelectionBoxItemTemplate` replaces the item template here.
        let item_template = match ui.get(combo, p::SELECTION_BOX_ITEM_TEMPLATE) {
            Value::Null => ui.get(combo, p::ITEM_TEMPLATE),
            t => t,
        };
        // Node items (ComboBoxItem) show their content.
        let content = match &selected {
            Value::Node(n) if ui.exists(*n) => {
                let c = ui.get(*n, p::CONTENT);
                match c {
                    Value::Node(_) => Value::from(text_of(ui, *n)),
                    other => other,
                }
            }
            other if item_template.is_null() => {
                crate::binding::member_value(ui, &ui.get(combo, p::DISPLAY_MEMBER_BINDING), other)
            }
            other => other.clone(),
        };
        ui.set(cp, p::CONTENT, content.clone());
        if let Some(t) = find_data_template(ui, combo, &item_template, &content) {
            ui.set(cp, p::CONTENT_TEMPLATE, Value::Template(t));
        }
        ui.set(cp, p::VERTICAL_ALIGNMENT, Value::Int(1));
        cp
    };
    ui.node_mut(child).logical_parent = Some(combo);
    ui.insert_child(combo, 0, child);
    ui.node_mut(combo).state.header_child = Some(child);
    true
}

/// Concatenated text of a subtree (for node items shown as text).
pub fn text_of(ui: &Ui, id: NodeId) -> String {
    let mut out = String::new();
    let mut stack = vec![id];
    while let Some(n) = stack.pop() {
        if ui.kind(n) == Kind::TextBlock {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&ui.get_string(n, p::TEXT));
        }
        match ui.get(n, p::CONTENT) {
            // Its presented children only repeat the string.
            Value::Str(s) => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&s);
                continue;
            }
            // Content not presented yet (an unrealized item container).
            Value::Node(c) if ui.exists(c) && !ui.is_ancestor_or_self(n, c) => stack.push(c),
            _ => {}
        }
        stack.extend(ui.children(n).iter().rev().copied());
    }
    out
}

/// `TabControl`: shows the selected tab's content below the strip.
pub fn update_tab_content(ui: &mut Ui, tabs: NodeId) -> bool {
    let index = ui.get_i64(tabs, p::SELECTED_INDEX);
    let containers = ui.node(tabs).state.containers.clone();
    if index < 0 && !containers.is_empty() {
        ui.set(tabs, p::SELECTED_INDEX, Value::Int(0));
        return true;
    }
    let selected = containers.get(index.max(0) as usize).cloned();
    let (content, template) = match &selected {
        Some((item, c)) => {
            let content = ui.get(*c, p::CONTENT);
            if content.is_null() && !matches!(item, Value::Node(_)) {
                (item.clone(), ui.get(tabs, p::CONTENT_TEMPLATE))
            } else {
                (content, ui.get(*c, p::CONTENT_TEMPLATE))
            }
        }
        None => (Value::Null, Value::Null),
    };
    let st = &ui.node(tabs).state;
    if st.content_key.as_ref().is_some_and(|k| k.same(&content))
        && st
            .content_child
            .is_none_or(|c| ui.exists(c) && ui.parent(c) == Some(tabs))
    {
        return false;
    }
    if let Some(old) = ui.node_mut(tabs).state.content_child.take() {
        if ui.exists(old) {
            let generated = ui.node(tabs).state.content_generated;
            ui.detach(old);
            if generated {
                ui.destroy(old);
            }
        }
    }
    ui.node_mut(tabs).state.content_key = Some(content.clone());
    let presenter = ui.create("ContentPresenter");
    ui.add_class(presenter, "tabcontent");
    ui.node_mut(presenter).logical_parent = Some(tabs);
    if let Some((_, c)) = &selected {
        ui.node_mut(presenter).inheritance_parent = Some(*c);
    }
    ui.set(presenter, p::CONTENT, content);
    if !template.is_null() {
        ui.set(presenter, p::CONTENT_TEMPLATE, template);
    }
    ui.add_child(tabs, presenter);
    let st = &mut ui.node_mut(tabs).state;
    st.content_child = Some(presenter);
    st.content_generated = true;
    true
}

/// Text of a `TextBlock`'s `Inlines` (runs, spans and line breaks).
pub fn text_of_inlines(ui: &Ui, id: NodeId) -> String {
    super::inlines::text_of(ui, id)
}

/// The tree view item showing `item` anywhere under `tree`, if realized.
pub fn tree_container_from_item(ui: &Ui, tree: NodeId, item: &Value) -> Option<NodeId> {
    let mut stack = vec![tree];
    while let Some(owner) = stack.pop() {
        for (it, c) in &ui.node(owner).state.containers {
            if !ui.exists(*c) {
                continue;
            }
            if it.same(item) || Value::Node(*c).same(item) {
                return Some(*c);
            }
            stack.push(*c);
        }
    }
    None
}

/// The item a tree view item under `tree` shows.
pub fn tree_item_from_container(ui: &Ui, tree: NodeId, container: NodeId) -> Option<Value> {
    let mut stack = vec![tree];
    while let Some(owner) = stack.pop() {
        for (it, c) in &ui.node(owner).state.containers {
            if *c == container {
                return Some(it.clone());
            }
            if ui.exists(*c) {
                stack.push(*c);
            }
        }
    }
    None
}

/// Expands or collapses `item` and every tree view item below it,
/// realizing children as they open.
pub fn set_sub_tree_expanded(ui: &mut Ui, item: NodeId, expanded: bool) {
    let mut stack = vec![item];
    while let Some(c) = stack.pop() {
        if !ui.exists(c) {
            continue;
        }
        ui.set(c, p::IS_EXPANDED, Value::Bool(expanded));
        if expanded {
            update_items_host(ui, c);
        }
        stack.extend(containers(ui, c));
    }
}

/// Clears the selection of a selecting items control.
pub fn unselect_all(ui: &mut Ui, owner: NodeId) {
    if existing_selected_items(ui, owner).is_some() {
        apply_selection(ui, owner, Vec::new(), None, false);
        return;
    }
    if ui.kind(owner) != Kind::TreeView {
        ui.set(owner, p::SELECTED_INDEX, Value::Int(-1));
    }
    ui.set(owner, p::SELECTED_ITEM, Value::Null);
    sync_selection(ui, owner);
}

/// The `SelectedValue` of `item`: its `SelectedValueBinding` member, or the
/// item itself.
pub fn selected_value_of(ui: &Ui, owner: NodeId, item: &Value) -> Value {
    if item.is_null() {
        return Value::Null;
    }
    crate::binding::member_value(ui, &ui.get(owner, p::SELECTED_VALUE_BINDING), item)
}

/// `SelectedValue` set: selects the first item with that value, or clears
/// the selection when none has it.
pub fn on_selected_value(ui: &mut Ui, owner: NodeId, value: &Value) {
    let current = ui.get(owner, p::SELECTED_ITEM);
    if selected_value_of(ui, owner, &current).same(value)
        && !(value.is_null() && !current.is_null())
    {
        return;
    }
    let found = items_of(ui, owner).and_then(|l| {
        (0..l.len())
            .map(|i| l.get(i))
            .find(|it| !value.is_null() && selected_value_of(ui, owner, it).same(value))
    });
    match found {
        Some(item) => ui.set(owner, p::SELECTED_ITEM, item),
        None => unselect_all(ui, owner),
    }
}

/// `TextSearch`: the first item whose text starts with `term` (case
/// insensitive), searching from the item after the selection.
pub fn text_search(ui: &mut Ui, owner: NodeId, term: &str) -> bool {
    let Some(list) = items_of(ui, owner) else {
        return false;
    };
    let count = list.len();
    if count == 0 || term.is_empty() {
        return false;
    }
    let term = term.to_lowercase();
    let display = ui.get(owner, p::DISPLAY_MEMBER_BINDING);
    let text_of_item = |ui: &Ui, item: &Value| -> String {
        match item {
            Value::Node(n) if ui.exists(*n) => search_text_of(ui, *n),
            other => crate::binding::member_value(ui, &display, other).display_string(),
        }
    };
    let current = ui.get_i64(owner, p::SELECTED_INDEX);
    // A repeated single letter cycles through the matches.
    let start = if term.chars().count() == 1 && current >= 0 {
        current as usize + 1
    } else {
        current.max(0) as usize
    };
    for k in 0..count {
        let i = (start + k) % count;
        let item = list.get(i);
        if text_of_item(ui, &item).to_lowercase().starts_with(&term) {
            select_index(ui, owner, i as i64);
            return true;
        }
    }
    false
}

thread_local! {
    /// Set while an editable combo box's text and selection update each
    /// other, so neither echoes back.
    static COMBO_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The text a control item stands for, as Avalonia's
/// `TextSearch.GetEffectiveText` reads it: its `TextSearch.Text` when that is
/// not empty, else the text of its content.
pub fn search_text_of(ui: &Ui, item: NodeId) -> String {
    let explicit = ui.get_string(item, p::TEXT_SEARCH_TEXT);
    if explicit.is_empty() {
        text_of(ui, item)
    } else {
        explicit
    }
}

/// The text an item shows (for an editable combo box): its
/// `DisplayMemberBinding` member, or the text of a control item.
pub fn item_text(ui: &Ui, owner: NodeId, item: &Value) -> String {
    match item {
        Value::Null => String::new(),
        Value::Node(n) if ui.exists(*n) => search_text_of(ui, *n),
        other => crate::binding::member_value(ui, &ui.get(owner, p::DISPLAY_MEMBER_BINDING), other)
            .display_string(),
    }
}

/// An editable combo box's selection box: a text box editing `Text`.
fn update_editable_combo(ui: &mut Ui, combo: NodeId) -> bool {
    let existing =
        ui.node(combo).state.header_child.filter(|c| {
            ui.exists(*c) && ui.kind(*c) == Kind::TextBox && ui.parent(*c) == Some(combo)
        });
    if let Some(tb) = existing {
        let text = ui.get_string(combo, p::TEXT);
        if ui.get_string(tb, p::TEXT) != text {
            ui.set(tb, p::TEXT, Value::from(text));
        }
        return false;
    }
    if let Some(old) = ui.node_mut(combo).state.header_child.take() {
        if ui.exists(old) {
            ui.detach(old);
            ui.destroy(old);
        }
    }
    ui.node_mut(combo).state.header_key = None;
    let tb = ui.create("TextBox");
    ui.set(tb, p::TEXT, Value::from(ui.get_string(combo, p::TEXT)));
    ui.set(tb, p::WATERMARK, ui.get(combo, p::WATERMARK));
    ui.set(
        tb,
        p::BORDER_THICKNESS,
        Value::Thickness(crate::geom::Thickness::default()),
    );
    ui.set(tb, p::BACKGROUND, Value::Null);
    ui.set(tb, p::VERTICAL_ALIGNMENT, Value::Int(2));
    ui.node_mut(tb).logical_parent = Some(combo);
    ui.insert_child(combo, 0, tb);
    ui.node_mut(combo).state.header_child = Some(tb);
    ui.add_handler(
        tb,
        "TextChanged",
        Rc::new(move |_e: &mut crate::tree::RoutedEvent| {
            crate::tree::with_ui(|ui| {
                if ui.exists(combo) && ui.exists(tb) {
                    let text = ui.get_string(tb, p::TEXT);
                    if ui.get_string(combo, p::TEXT) != text {
                        ui.set_from_ui(combo, p::TEXT, Value::from(text));
                    }
                }
            })
        }),
    );
    true
}

/// Avalonia's editable combo box: `Text` selects the item with that text
/// (ignoring case), or clears the selection.
pub fn on_combo_text(ui: &mut Ui, combo: NodeId, text: &str) {
    if !ui.get_bool(combo, p::IS_EDITABLE) || COMBO_SYNC.with(|c| c.get()) {
        return;
    }
    let found = items_of(ui, combo).and_then(|l| {
        let wanted = text.to_lowercase();
        (0..l.len()).find(|i| item_text(ui, combo, &l.get(*i)).to_lowercase() == wanted)
    });
    COMBO_SYNC.with(|c| c.set(true));
    ui.set(
        combo,
        p::SELECTED_INDEX,
        Value::Int(found.map_or(-1, |i| i as i64)),
    );
    COMBO_SYNC.with(|c| c.set(false));
}

/// An editable combo box shows the selected item's text.
pub fn on_combo_selection(ui: &mut Ui, combo: NodeId) {
    if !ui.get_bool(combo, p::IS_EDITABLE) || COMBO_SYNC.with(|c| c.get()) {
        return;
    }
    let item = ui.get(combo, p::SELECTED_ITEM);
    let text = item_text(ui, combo, &item);
    COMBO_SYNC.with(|c| c.set(true));
    ui.set(combo, p::TEXT, Value::from(text));
    COMBO_SYNC.with(|c| c.set(false));
}
