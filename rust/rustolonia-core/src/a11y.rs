//! Accessibility: each window's controls as an AccessKit tree.
//!
//! The tree is flattened: layout panels, presenters and template parts are
//! left out and their accessible descendants hoisted, and simple controls
//! (buttons, text boxes, items) are leaves named after their content, as
//! Avalonia's automation peers present them. [`build`] makes a full tree for
//! a window; [`perform`] carries out an assistive technology's request.

use crate::controls;
use crate::props::{self, p};
use crate::tree::{NodeId, Ui};
use crate::types::Kind;
use crate::value::Value;
use accesskit::{
    Action, ActionData, ActionRequest, Affine, Node, NodeId as AkId, Rect as AkRect, Role, Toggled,
    Tree, TreeUpdate,
};

/// The AccessKit id of a control.
pub fn ak_id(id: NodeId) -> AkId {
    AkId(id.to_u64())
}

fn node_of(id: AkId) -> NodeId {
    NodeId::from_u64(id.0)
}

fn prop(name: &str) -> crate::props::Prop {
    props::prop(name)
}

/// The role a control has in the tree; `None` leaves it out (its accessible
/// descendants take its place).
pub fn role_of(ui: &Ui, id: NodeId) -> Option<Role> {
    if let Some(r) = controls::composite::role(ui, id) {
        match r {
            "HyperlinkButton" => return Some(Role::Link),
            "CalendarDatePicker" | "DatePicker" | "TimePicker" => return Some(Role::ComboBox),
            "AutoCompleteBox" => return Some(Role::ComboBox),
            "Calendar" => return Some(Role::Group),
            "NotificationCard" => return Some(Role::Alert),
            "SelectableTextBlock" => return Some(Role::Label),
            _ => {}
        }
    }
    Some(match ui.kind(id) {
        Kind::Window => Role::Window,
        Kind::Button | Kind::RepeatButton | Kind::ToggleButton => Role::Button,
        Kind::CheckBox => Role::CheckBox,
        Kind::RadioButton => Role::RadioButton,
        Kind::ToggleSwitch => Role::Switch,
        Kind::TextBox => {
            if ui
                .get(id, p::PASSWORD_CHAR)
                .as_str()
                .is_some_and(|s| !s.is_empty())
            {
                Role::PasswordInput
            } else if ui.get_bool(id, p::ACCEPTS_RETURN) {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            }
        }
        Kind::TextBlock | Kind::Label => {
            // Text inside a templated control belongs to that control.
            if ui.node(id).templated_parent.is_some() {
                return None;
            }
            Role::Label
        }
        Kind::ComboBox => Role::ComboBox,
        Kind::ComboBoxItem | Kind::ListBoxItem => Role::ListBoxOption,
        Kind::ListBox => Role::ListBox,
        Kind::Slider => Role::Slider,
        Kind::ProgressBar => Role::ProgressIndicator,
        Kind::NumericUpDown => Role::SpinButton,
        Kind::Image if !ui.get(id, p::AUTOMATION_NAME).is_null() => Role::Image,
        Kind::Menu | Kind::NativeMenuBar => Role::MenuBar,
        Kind::ContextMenu => Role::Menu,
        Kind::MenuItem => Role::MenuItem,
        Kind::TabControl => Role::TabList,
        Kind::TabItem => Role::Tab,
        Kind::TreeView => Role::Tree,
        Kind::TreeViewItem => Role::TreeItem,
        Kind::Expander => Role::Group,
        Kind::ToolTip => Role::Tooltip,
        Kind::TableView => Role::Table,
        Kind::TableViewRow => Role::Row,
        Kind::TableViewCell => Role::Cell,
        Kind::TableViewHeader => Role::ColumnHeader,
        _ if !ui.get(id, p::AUTOMATION_NAME).is_null() => Role::Group,
        _ => return None,
    })
}

/// Roles whose control is presented whole, without children.
fn is_leaf(role: Role) -> bool {
    !matches!(
        role,
        Role::Window
            | Role::ListBox
            | Role::MenuBar
            | Role::Menu
            | Role::TabList
            | Role::Tree
            | Role::TreeItem
            | Role::Group
            | Role::Table
            | Role::Row
            | Role::Alert
    )
}

/// The accessible name: `AutomationProperties.Name`, else the content text.
fn name_of(ui: &Ui, id: NodeId, role: Role) -> Option<String> {
    if let Value::Str(s) = ui.get(id, p::AUTOMATION_NAME) {
        return Some(s.to_string());
    }
    let text = match role {
        Role::TextInput | Role::MultilineTextInput | Role::PasswordInput | Role::Label => {
            return None
        }
        Role::Window => ui.get_string(id, prop("Title")),
        Role::Group | Role::TreeItem | Role::Tab => header_text(ui, id),
        // Avalonia names a menu item after its header without the `_`
        // access key marker.
        Role::MenuItem => controls::menu::strip_access_key(&header_text(ui, id)),
        _ => match ui.get(id, p::CONTENT) {
            Value::Null => controls::items::text_of(ui, id),
            Value::Node(n) => controls::items::text_of(ui, n),
            v => v.display_string(),
        },
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn header_text(ui: &Ui, id: NodeId) -> String {
    match ui.get(id, prop("Header")) {
        Value::Null => controls::items::text_of(ui, id),
        Value::Node(n) => controls::items::text_of(ui, n),
        v => v.display_string(),
    }
}

/// A `Label` control's text: its content's, without the `_` access key
/// marker, as Avalonia's `LabelAutomationPeer` reads it. Its template's text
/// block belongs to it and is not described on its own.
fn label_text(ui: &Ui, id: NodeId) -> String {
    let text = match ui.get(id, p::CONTENT) {
        Value::Null => String::new(),
        Value::Node(n) => controls::items::text_of(ui, n),
        v => v.display_string(),
    };
    controls::menu::strip_access_key(text.trim())
}

fn describe(ui: &Ui, id: NodeId, role: Role) -> Node {
    let mut node = Node::new(role);
    let b = crate::layout::absolute_bounds(ui, id);
    node.set_bounds(AkRect::new(b.x, b.y, b.x + b.width, b.y + b.height));
    if let Some(name) = name_of(ui, id, role) {
        node.set_label(name);
    }
    if let Value::Str(help) = ui.get(id, p::AUTOMATION_HELP_TEXT) {
        node.set_description(help.to_string());
    }
    if let Value::Str(aid) = ui.get(id, p::AUTOMATION_ID) {
        node.set_author_id(aid.to_string());
    }
    match ui.get_i64(id, p::LIVE_SETTING) {
        1 => node.set_live(accesskit::Live::Polite),
        2 => node.set_live(accesskit::Live::Assertive),
        _ => {}
    }
    // `IsOffscreenBehavior`: Offscreen always, FromClip when clipped away.
    let offscreen = match ui.get_i64(id, p::IS_OFFSCREEN_BEHAVIOR) {
        2 => true,
        3 => {
            let window = ui.window_of(id).map(|w| ui.node(w).bounds.size());
            window.is_some_and(|w| {
                b.right() <= 0.0 || b.bottom() <= 0.0 || b.x >= w.width || b.y >= w.height
            })
        }
        _ => false,
    };
    if offscreen {
        node.set_hidden();
    }
    if !controls::is_effectively_enabled(ui, id) {
        node.set_disabled();
    }
    if ui.get_bool(id, p::FOCUSABLE) {
        node.add_action(Action::Focus);
    }
    match role {
        Role::Label if ui.kind(id) == Kind::Label => node.set_value(label_text(ui, id)),
        Role::Label => node.set_value(crate::layout::display_text(ui, id)),
        Role::TextInput | Role::MultilineTextInput | Role::PasswordInput => {
            node.set_value(crate::layout::display_text(ui, id));
            if let Value::Str(w) = ui.get(id, p::WATERMARK) {
                node.set_placeholder(w.to_string());
            }
            if !ui.get_bool(id, p::IS_READ_ONLY) {
                node.add_action(Action::SetValue);
            }
        }
        Role::Button | Role::Link | Role::MenuItem => node.add_action(Action::Click),
        Role::CheckBox | Role::RadioButton | Role::Switch => node.add_action(Action::Click),
        Role::ListBoxOption | Role::Tab | Role::TreeItem => {
            node.add_action(Action::Click);
            node.set_selected(ui.get_bool(id, p::IS_SELECTED));
        }
        Role::Slider | Role::ProgressIndicator | Role::SpinButton => {
            let value = |n: &str| ui.get(id, prop(n)).as_f64();
            if let Some(v) = value("Value") {
                node.set_numeric_value(v);
            }
            if let Some(v) = value("Minimum") {
                node.set_min_numeric_value(v);
            }
            if let Some(v) = value("Maximum") {
                node.set_max_numeric_value(v);
            }
            if role != Role::ProgressIndicator {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
                node.add_action(Action::SetValue);
            }
        }
        Role::ComboBox => {
            let text = match ui.kind(id) {
                Kind::ComboBox => match ui.get(id, p::SELECTED_ITEM) {
                    Value::Node(n) => controls::items::text_of(ui, n),
                    Value::Null => String::new(),
                    v => v.display_string(),
                },
                _ => controls::items::text_of(ui, id),
            };
            if !text.trim().is_empty() {
                node.set_value(text.trim().to_string());
            }
        }
        _ => {}
    }
    // Toggle state.
    if matches!(
        ui.kind(id),
        Kind::CheckBox | Kind::RadioButton | Kind::ToggleButton | Kind::ToggleSwitch
    ) {
        node.set_toggled(match ui.get(id, p::IS_CHECKED) {
            Value::Bool(true) => Toggled::True,
            Value::Null => Toggled::Mixed,
            _ => Toggled::False,
        });
    }
    // Expansion.
    let expanded = match ui.kind(id) {
        Kind::Expander | Kind::TreeViewItem => Some(ui.get_bool(id, prop("IsExpanded"))),
        Kind::ComboBox => Some(ui.get_bool(id, p::IS_DROP_DOWN_OPEN)),
        Kind::MenuItem if controls::items::item_count(ui, id) > 0 => {
            Some(ui.get_bool(id, prop("IsSubMenuOpen")))
        }
        _ => None,
    };
    if let Some(e) = expanded {
        node.set_expanded(e);
        node.add_action(if e { Action::Collapse } else { Action::Expand });
    }
    node
}

fn collect(ui: &Ui, id: NodeId, nodes: &mut Vec<(AkId, Node)>) -> Vec<AkId> {
    let mut out = Vec::new();
    for &c in ui.children(id) {
        if !ui.get_bool(c, p::IS_VISIBLE) {
            continue;
        }
        // `AccessibilityView`: Raw leaves the control out; Control and
        // Content keep one that has no role of its own.
        let role = match ui.get_i64(c, p::ACCESSIBILITY_VIEW) {
            1 => None,
            2 | 3 => role_of(ui, c).or(Some(Role::Group)),
            _ => role_of(ui, c),
        };
        match role.filter(|r| *r != Role::Window) {
            Some(role) => {
                let mut node = describe(ui, c, role);
                if !is_leaf(role) {
                    node.set_children(collect(ui, c, nodes));
                }
                nodes.push((ak_id(c), node));
                out.push(ak_id(c));
            }
            None => out.extend(collect(ui, c, nodes)),
        }
    }
    out
}

/// A full tree for `window`, its coordinates scaled by `scale` (physical
/// pixels per logical pixel).
pub fn build(ui: &Ui, window: NodeId, scale: f64) -> TreeUpdate {
    let mut nodes = Vec::new();
    let mut root = Node::new(Role::Window);
    root.set_transform(Affine::scale(scale));
    if let Some(name) = name_of(ui, window, Role::Window) {
        root.set_label(name);
    }
    root.set_children(collect(ui, window, &mut nodes));
    nodes.push((ak_id(window), root));
    // Focus on the nearest presented control.
    let focus = ui
        .focus
        .filter(|f| ui.exists(*f) && ui.window_of(*f) == Some(window))
        .and_then(|f| {
            std::iter::once(f)
                .chain(ui.ancestors(f))
                .map(ak_id)
                .find(|a| nodes.iter().any(|(n, _)| n == a))
        })
        .unwrap_or(ak_id(window));
    let mut tree = Tree::new(ak_id(window));
    tree.toolkit_name = Some("Rustolonia".into());
    tree.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
    TreeUpdate {
        nodes,
        tree: Some(tree),
        focus,
    }
}

/// Carries out an assistive technology's request.
pub fn perform(ui: &mut Ui, request: ActionRequest) {
    let id = node_of(request.target);
    if !ui.exists(id) {
        return;
    }
    let kind = ui.kind(id);
    match request.action {
        Action::Focus => crate::input::set_focus(ui, Some(id)),
        Action::Click => match kind {
            Kind::ListBoxItem | Kind::ComboBoxItem | Kind::TabItem | Kind::TreeViewItem => {
                ui.set_from_ui(id, p::IS_SELECTED, Value::Bool(true));
            }
            _ => crate::input::click(ui, id),
        },
        Action::Expand | Action::Collapse => {
            let open = Value::Bool(request.action == Action::Expand);
            match kind {
                Kind::ComboBox => ui.set_from_ui(id, p::IS_DROP_DOWN_OPEN, open),
                Kind::MenuItem => ui.set_from_ui(id, prop("IsSubMenuOpen"), open),
                _ => ui.set_from_ui(id, prop("IsExpanded"), open),
            }
        }
        Action::SetValue => match request.data {
            Some(ActionData::Value(v)) if kind == Kind::TextBox => {
                ui.set_from_ui(id, p::TEXT, Value::from(v.to_string()));
            }
            Some(ActionData::NumericValue(v)) => {
                ui.set_from_ui(id, prop("Value"), Value::Double(v))
            }
            _ => {}
        },
        Action::Increment | Action::Decrement => {
            let value = ui.get(id, prop("Value")).as_f64().unwrap_or(0.0);
            let step = match ui.get(id, prop("SmallChange")).as_f64() {
                Some(s) if s > 0.0 => s,
                _ => ui
                    .get(id, prop("Increment"))
                    .as_f64()
                    .filter(|s| *s > 0.0)
                    .unwrap_or(1.0),
            };
            let max = ui.get(id, prop("Maximum")).as_f64().unwrap_or(f64::MAX);
            let min = ui.get(id, prop("Minimum")).as_f64().unwrap_or(f64::MIN);
            let next = if request.action == Action::Increment {
                value + step
            } else {
                value - step
            };
            ui.set_from_ui(id, prop("Value"), Value::Double(next.clamp(min, max)));
        }
        _ => {}
    }
    ui.render_dirty = true;
}
