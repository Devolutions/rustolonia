//! Notification-area (tray) icons.
//!
//! A tray is kept as plain state on the UI thread; [`sync`] (called from the
//! event loop) creates and updates the operating-system icon, so trays made
//! before the loop starts appear once it runs. Clicks and menu choices arrive
//! on the UI thread as [`TrayEvent`]s.
//!
//! `TrayIcon` controls use the same machinery: [`node_changed`] mirrors their
//! `Icon`, `ToolTipText` and `IsVisible` and raises `Clicked` (and runs
//! `Command`) when the icon is clicked.
//!
//! Icons are shown on Windows and macOS; elsewhere [`supported`] is false and
//! trays only keep their state.

use crate::props::{self, Prop};
use crate::tree::{EventArgs, NodeId, Ui};
use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// What happened to a tray icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// The icon was clicked (left button).
    Activate,
    /// A menu item was chosen.
    MenuItem(i32),
}

/// Menu item kinds, as `IAvnShellTray.AddMenuItem` numbers them.
pub mod kind {
    pub const COMMAND: i32 = 0;
    pub const CHECK_BOX: i32 = 1;
    pub const SEPARATOR: i32 = 2;
    pub const SUBMENU: i32 = 3;
}

/// Menu item flags.
pub mod flags {
    pub const CHECKED: i32 = 1;
    pub const DISABLED: i32 = 2;
}

#[derive(Clone, Debug, PartialEq)]
struct MenuItem {
    parent: i32,
    id: i32,
    kind: i32,
    header: String,
    flags: i32,
}

struct Tray {
    icon: Option<String>,
    tool_tip: String,
    visible: bool,
    menu: Vec<MenuItem>,
    handler: Rc<dyn Fn(TrayEvent)>,
    /// What changed since the last [`sync`].
    dirty_icon: bool,
    dirty_tool_tip: bool,
    dirty_visible: bool,
    dirty_menu: bool,
    #[cfg(all(feature = "windowing", any(windows, target_os = "macos")))]
    os: Option<tray_icon::TrayIcon>,
}

thread_local! {
    static TRAYS: RefCell<HashMap<u64, Tray>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
    /// `TrayIcon` controls and their trays.
    static NODES: RefCell<HashMap<NodeId, u64>> = RefCell::new(HashMap::new());
}

/// True where trays show an operating-system icon.
pub fn supported() -> bool {
    cfg!(all(
        feature = "windowing",
        any(windows, target_os = "macos")
    ))
}

fn update(tray: u64, f: impl FnOnce(&mut Tray)) -> bool {
    let found = TRAYS.with(|t| t.borrow_mut().get_mut(&tray).map(f).is_some());
    if found {
        crate::platform::request_update();
    }
    found
}

/// Creates a tray, visible with no icon, tooltip or menu. `handler` runs on
/// the UI thread, outside any UI borrow.
pub fn create(handler: Rc<dyn Fn(TrayEvent)>) -> u64 {
    let id = NEXT.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    TRAYS.with(|t| {
        t.borrow_mut().insert(
            id,
            Tray {
                icon: None,
                tool_tip: String::new(),
                visible: true,
                menu: Vec::new(),
                handler,
                dirty_icon: true,
                dirty_tool_tip: true,
                dirty_visible: true,
                dirty_menu: true,
                #[cfg(all(feature = "windowing", any(windows, target_os = "macos")))]
                os: None,
            },
        )
    });
    crate::platform::request_update();
    id
}

/// Sets the image: a file path, `avares://` or `data:` URI; `None` clears it.
pub fn set_icon(tray: u64, source: Option<&str>) -> bool {
    let source = source.filter(|s| !s.trim().is_empty()).map(str::to_string);
    update(tray, |t| {
        if t.icon != source {
            t.icon = source;
            t.dirty_icon = true;
        }
    })
}

pub fn set_tool_tip(tray: u64, text: &str) -> bool {
    update(tray, |t| {
        if t.tool_tip != text {
            t.tool_tip = text.to_string();
            t.dirty_tool_tip = true;
        }
    })
}

pub fn set_visible(tray: u64, visible: bool) -> bool {
    update(tray, |t| {
        if t.visible != visible {
            t.visible = visible;
            t.dirty_visible = true;
        }
    })
}

pub fn clear_menu(tray: u64) -> bool {
    update(tray, |t| {
        t.menu.clear();
        t.dirty_menu = true;
    })
}

/// Adds a menu item under `parent` (0 for the top level, else a submenu's
/// id). Errors name what is wrong.
pub fn add_menu_item(
    tray: u64,
    parent: i32,
    id: i32,
    item_kind: i32,
    header: &str,
    item_flags: i32,
) -> Result<(), &'static str> {
    if id <= 0 || !(kind::COMMAND..=kind::SUBMENU).contains(&item_kind) {
        return Err("invalid menu item id or kind");
    }
    let mut result = Ok(());
    let found = update(tray, |t| {
        if t.menu.iter().any(|m| m.id == id) {
            result = Err("a menu item with this id exists");
            return;
        }
        if parent != 0
            && !t
                .menu
                .iter()
                .any(|m| m.id == parent && m.kind == kind::SUBMENU)
        {
            result = Err("the parent is not a submenu");
            return;
        }
        t.menu.push(MenuItem {
            parent,
            id,
            kind: item_kind,
            header: header.to_string(),
            flags: item_flags & (flags::CHECKED | flags::DISABLED),
        });
        t.dirty_menu = true;
    });
    if !found {
        return Err("the tray was removed");
    }
    result
}

/// Changes a menu item's header (when `Some`) and flags.
pub fn update_menu_item(tray: u64, id: i32, header: Option<&str>, item_flags: i32) -> bool {
    update(tray, |t| {
        if let Some(m) = t.menu.iter_mut().find(|m| m.id == id) {
            if let Some(h) = header {
                m.header = h.to_string();
            }
            m.flags = item_flags & (flags::CHECKED | flags::DISABLED);
            t.dirty_menu = true;
        }
    })
}

/// Removes the tray and its icon.
pub fn remove(tray: u64) {
    // Dropping the OS icon removes it from the notification area.
    let removed = TRAYS.with(|t| t.borrow_mut().remove(&tray));
    drop(removed);
}

/// The menu items of a tray (for tests): `(parent, id, kind, header, flags)`.
pub fn menu_of(tray: u64) -> Vec<(i32, i32, i32, String, i32)> {
    TRAYS.with(|t| {
        t.borrow()
            .get(&tray)
            .map(|t| {
                t.menu
                    .iter()
                    .map(|m| (m.parent, m.id, m.kind, m.header.clone(), m.flags))
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// The tooltip, visibility and icon source of a tray (for tests).
pub fn state_of(tray: u64) -> Option<(String, bool, Option<String>)> {
    TRAYS.with(|t| {
        t.borrow()
            .get(&tray)
            .map(|t| (t.tool_tip.clone(), t.visible, t.icon.clone()))
    })
}

/// Delivers an event to a tray's handler (the OS callbacks post here).
pub fn dispatch(tray: u64, event: TrayEvent) {
    let handler = TRAYS.with(|t| t.borrow().get(&tray).map(|t| t.handler.clone()));
    if let Some(h) = handler {
        h(event);
        crate::tree::flush_effects();
    }
}

// ----- TrayIcon controls ----------------------------------------------------------------------

fn tray_props() -> [Prop; 3] {
    [
        props::prop("Icon"),
        props::prop("ToolTipText"),
        props::prop("IsVisible"),
    ]
}

/// Mirrors a `TrayIcon` control's properties into its tray, creating it on
/// first use.
pub fn node_changed(ui: &mut Ui, id: NodeId, prop: Prop) {
    let [icon, tip, visible] = tray_props();
    if prop != icon && prop != tip && prop != visible {
        return;
    }
    let tray = NODES.with(|n| n.borrow().get(&id).copied());
    let tray = match tray {
        Some(t) => t,
        None => {
            let t = create(Rc::new(move |e| {
                if e == TrayEvent::Activate {
                    crate::tree::with_ui(|ui| node_clicked(ui, id));
                }
            }));
            NODES.with(|n| n.borrow_mut().insert(id, t));
            t
        }
    };
    let source = match ui.get(id, icon) {
        Value::Str(s) => Some(s.to_string()),
        Value::Null => None,
        other => Some(other.display_string()),
    };
    set_icon(tray, source.as_deref());
    set_tool_tip(tray, &ui.get_string(id, tip));
    set_visible(tray, ui.get(id, visible).as_bool() != Some(false));
}

fn node_clicked(ui: &mut Ui, id: NodeId) {
    if !ui.exists(id) {
        return;
    }
    ui.raise(id, "Clicked", EventArgs::None);
    if let Value::Command(cmd) = ui.get(id, props::prop("Command")) {
        let parameter = ui.get(id, props::prop("CommandParameter"));
        ui.defer(move || {
            if cmd.can_execute(&parameter) {
                cmd.execute(parameter);
            }
        });
    }
}

/// Removes the tray of a destroyed `TrayIcon` control.
pub fn node_destroyed(id: NodeId) {
    if let Some(t) = NODES.with(|n| n.borrow_mut().remove(&id)) {
        remove(t);
    }
}

/// The tray of a `TrayIcon` control, once it has one.
pub fn tray_of(id: NodeId) -> Option<u64> {
    NODES.with(|n| n.borrow().get(&id).copied())
}

// ----- operating-system icons -----------------------------------------------------------------

/// Applies pending changes to the operating-system icons. Called from the
/// event loop.
pub fn sync() {
    #[cfg(all(feature = "windowing", any(windows, target_os = "macos")))]
    os::sync();
}

#[cfg(all(feature = "windowing", any(windows, target_os = "macos")))]
mod os {
    use super::*;
    use tray_icon::menu::{
        CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem as OsItem, PredefinedMenuItem,
        Submenu,
    };
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent, TrayIconId,
    };

    thread_local! {
        static HANDLERS_SET: Cell<bool> = const { Cell::new(false) };
    }

    fn tray_id(id: &TrayIconId) -> Option<u64> {
        id.0.parse().ok()
    }

    /// Routes OS events (raised on any thread) to the UI thread.
    fn install_handlers() {
        if HANDLERS_SET.with(|h| h.replace(true)) {
            return;
        }
        TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                id,
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                if let Some(t) = tray_id(&id) {
                    crate::platform::post(Box::new(move || dispatch(t, TrayEvent::Activate)));
                }
            }
        }));
        MenuEvent::set_event_handler(Some(|e: MenuEvent| {
            // Menu ids are "<tray>:<item>".
            let Some((t, item)) = e.id.0.split_once(':') else {
                return;
            };
            if let (Ok(t), Ok(item)) = (t.parse::<u64>(), item.parse::<i32>()) {
                crate::platform::post(Box::new(move || dispatch(t, TrayEvent::MenuItem(item))));
            }
        }));
    }

    fn load_icon(source: &str) -> Option<Icon> {
        let bitmap = crate::resources::load_image(source)?;
        let mut rgba = Vec::with_capacity((bitmap.width * bitmap.height * 4) as usize);
        for p in bitmap.pixmap.pixels() {
            let c = p.demultiply();
            rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        Icon::from_rgba(rgba, bitmap.width, bitmap.height).ok()
    }

    fn build_menu(tray: u64, items: &[MenuItem]) -> Option<Menu> {
        if items.is_empty() {
            return None;
        }
        let menu = Menu::new();
        let mut append = |item: &dyn IsMenuItem| {
            let _ = menu.append(item);
        };
        fill(tray, items, 0, &mut append);
        Some(menu)
    }

    fn fill(tray: u64, items: &[MenuItem], parent: i32, append: &mut dyn FnMut(&dyn IsMenuItem)) {
        for m in items.iter().filter(|m| m.parent == parent) {
            let id = MenuId::new(format!("{tray}:{}", m.id));
            let enabled = m.flags & flags::DISABLED == 0;
            match m.kind {
                kind::SEPARATOR => append(&PredefinedMenuItem::separator()),
                kind::CHECK_BOX => append(&CheckMenuItem::with_id(
                    id,
                    &m.header,
                    enabled,
                    m.flags & flags::CHECKED != 0,
                    None,
                )),
                kind::SUBMENU => {
                    let sub = Submenu::with_id(id, &m.header, enabled);
                    let mut add = |item: &dyn IsMenuItem| {
                        let _ = sub.append(item);
                    };
                    fill(tray, items, m.id, &mut add);
                    append(&sub);
                }
                _ => append(&OsItem::with_id(id, &m.header, enabled, None)),
            }
        }
    }

    pub fn sync() {
        let ids: Vec<u64> = TRAYS.with(|t| t.borrow().keys().copied().collect());
        if ids.is_empty() {
            return;
        }
        install_handlers();
        for id in ids {
            TRAYS.with(|t| {
                let mut trays = t.borrow_mut();
                let Some(t) = trays.get_mut(&id) else {
                    return;
                };
                if t.os.is_none() {
                    if !t.visible {
                        return;
                    }
                    let mut b = TrayIconBuilder::new()
                        .with_id(id.to_string())
                        .with_menu_on_left_click(false);
                    if !t.tool_tip.is_empty() {
                        b = b.with_tooltip(&t.tool_tip);
                    }
                    if let Some(icon) = t.icon.as_deref().and_then(load_icon) {
                        b = b.with_icon(icon);
                    }
                    if let Some(menu) = build_menu(id, &t.menu) {
                        b = b.with_menu(Box::new(menu));
                    }
                    match b.build() {
                        Ok(os) => t.os = Some(os),
                        Err(e) => {
                            crate::xaml::log_warn(&format!("tray icon failed: {e}"));
                            // Do not retry every frame.
                            t.visible = false;
                        }
                    }
                    t.dirty_icon = false;
                    t.dirty_tool_tip = false;
                    t.dirty_visible = false;
                    t.dirty_menu = false;
                    return;
                }
                let os = t.os.as_ref().unwrap();
                if std::mem::take(&mut t.dirty_icon) {
                    let _ = os.set_icon(t.icon.as_deref().and_then(load_icon));
                }
                if std::mem::take(&mut t.dirty_tool_tip) {
                    let _ = os.set_tooltip((!t.tool_tip.is_empty()).then_some(&t.tool_tip));
                }
                if std::mem::take(&mut t.dirty_menu) {
                    os.set_menu(build_menu(id, &t.menu).map(|m| Box::new(m) as _));
                }
                if std::mem::take(&mut t.dirty_visible) {
                    let _ = os.set_visible(t.visible);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_state_is_kept() {
        let t = create(Rc::new(|_| {}));
        assert!(set_tool_tip(t, "Hello"));
        add_menu_item(t, 0, 1, kind::COMMAND, "Open", 0).unwrap();
        add_menu_item(t, 0, 2, kind::SUBMENU, "More", 0).unwrap();
        add_menu_item(t, 2, 3, kind::CHECK_BOX, "Pin", flags::CHECKED).unwrap();
        assert!(add_menu_item(t, 1, 4, kind::COMMAND, "Bad", 0).is_err());
        assert!(add_menu_item(t, 0, 1, kind::COMMAND, "Dup", 0).is_err());
        update_menu_item(t, 3, None, 0);
        assert_eq!(menu_of(t)[2], (2, 3, kind::CHECK_BOX, "Pin".into(), 0));
        assert_eq!(state_of(t), Some(("Hello".into(), true, None)));
        remove(t);
        assert!(state_of(t).is_none());
    }

    #[test]
    fn events_reach_the_handler() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        let t = create(Rc::new(move |e| s.borrow_mut().push(e)));
        dispatch(t, TrayEvent::Activate);
        dispatch(t, TrayEvent::MenuItem(7));
        assert_eq!(
            *seen.borrow(),
            vec![TrayEvent::Activate, TrayEvent::MenuItem(7)]
        );
        remove(t);
    }
}
