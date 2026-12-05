//! Items controls: container generation from `Items`/`ItemsSource`, item
//! panels, and single selection.

use super::{find_data_template, set_template_value};
use crate::data::ListSource;
use crate::props::{p, Prop};
use crate::template::TemplateKind;
use crate::tree::{EventArgs, NodeId, Ui};
use crate::types::Kind;
use crate::value::Value;
use std::rc::Rc;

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
    for (i, (item, c)) in containers.iter().enumerate() {
        let i = i + first;
        let selected = if kind == Kind::TreeView {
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
            let selected = !selected_item.is_null()
                && (item.same(&selected_item)
                    || data.same(&selected_item)
                    || Value::Node(c).same(&selected_item));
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
pub fn on_selection_property(ui: &mut Ui, id: NodeId, prop: Prop, _old: &Value, new: &Value) {
    let kind = ui.kind(id);
    if !is_selecting(kind) {
        return;
    }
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
        let value = selected_value_of(ui, id, &item);
        if !ui.get(id, p::SELECTED_VALUE).same(&value) {
            ui.set(id, p::SELECTED_VALUE, value);
        }
    }
    if prop == p::SELECTED_INDEX || kind == Kind::TreeView {
        ui.raise_bubbling(id, "SelectionChanged", EventArgs::None);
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

/// The combo box selection box: shows the selected item (or placeholder).
pub fn update_combo(ui: &mut Ui, combo: NodeId) -> bool {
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

/// Text of a `TextBlock`'s `Inlines` (runs and line breaks).
pub fn text_of_inlines(ui: &Ui, id: NodeId) -> String {
    let mut out = String::new();
    if let Value::List(l) = ui.get(id, p::INLINES) {
        for i in 0..l.len() {
            match l.get(i) {
                Value::Node(n) if ui.exists(n) => {
                    if ui.type_name(n) == "LineBreak" {
                        out.push('\n');
                    } else {
                        out.push_str(&ui.get_string(n, p::TEXT));
                    }
                }
                Value::Str(s) => out.push_str(&s),
                _ => {}
            }
        }
    }
    out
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
            Value::Node(n) if ui.exists(*n) => text_of(ui, *n),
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

/// The text an item shows (for an editable combo box): its
/// `DisplayMemberBinding` member, or the text of a control item.
pub fn item_text(ui: &Ui, owner: NodeId, item: &Value) -> String {
    match item {
        Value::Null => String::new(),
        Value::Node(n) if ui.exists(*n) => text_of(ui, *n),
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
