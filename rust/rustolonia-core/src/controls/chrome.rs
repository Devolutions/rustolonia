//! Avalonia's drawn window decorations (`WindowDrawnDecorations`) for a
//! window with `ExtendClientAreaToDecorationsHint`, as on Windows: the
//! client area covers the whole window, and the core draws the title bar.
//!
//! An underlay below the content holds the title bar background, which
//! drags the window (double click maximizes); an overlay above it holds
//! the title and the caption buttons. `WindowDecorationMargin` reports the
//! title bar height (`ExtendClientAreaTitleBarHeightHint`, or 30) so the
//! content can keep clear of it, and `IsExtendedIntoWindowDecorations`
//! reports the hint as applied.

use crate::geom::Thickness;
use crate::props::p;
use crate::tree::{EventArgs, NodeId, RoutedEvent, Ui};
use crate::value::Value;
use crate::xaml::{self, NoHooks, XamlContext};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Avalonia's Fluent `DefaultTitleBarHeight`.
pub const DEFAULT_TITLE_BAR_HEIGHT: f64 = 30.0;

const MAXIMIZE: &str = "M2048 2048v-2048h-2048v2048h2048zM1843 1843h-1638v-1638h1638v1638z";
const RESTORE: &str = "M2048 410h-410v-410h-1638v1638h410v410h1638v-1638zM1434 1434h-1229v-1229h1229v1229zM1843 1843h-1229v-205h1024v-1024h205v1229z";

const UNDERLAY: &str = r##"<Panel xmlns="https://github.com/avaloniaui">
  <Panel Name="PART_TitleBar" VerticalAlignment="Top"
         Background="{DynamicResource TitleBarBackgroundBrush}"/>
</Panel>"##;

const OVERLAY: &str = r##"<Panel xmlns="https://github.com/avaloniaui">
  <Panel Name="PART_TitleTextPanel" VerticalAlignment="Top" IsHitTestVisible="False">
    <TextBlock Name="PART_Title" VerticalAlignment="Center" Margin="12,0,0,0" FontSize="12"/>
  </Panel>
  <StackPanel Name="PART_OverlayPanel" VerticalAlignment="Top" HorizontalAlignment="Right"
              Orientation="Horizontal" Spacing="2">
    <Button Name="PART_MinimizeButton" Classes="captionButton">
      <Viewbox Width="11" Margin="2">
        <Path Stretch="UniformToFill" Fill="{DynamicResource CaptionButtonForeground}"
              Data="M2048 1229v-205h-2048v205h2048z"/>
      </Viewbox>
    </Button>
    <Button Name="PART_MaximizeButton" Classes="captionButton">
      <Viewbox Width="11" Margin="2">
        <Viewbox.RenderTransform>
          <RotateTransform Angle="-90"/>
        </Viewbox.RenderTransform>
        <Path Name="RestoreButtonPath" Stretch="UniformToFill"
              Fill="{DynamicResource CaptionButtonForeground}"/>
      </Viewbox>
    </Button>
    <Button Name="PART_CloseButton" Classes="captionButton captionClose">
      <Viewbox Width="11" Margin="2">
        <Path Stretch="UniformToFill" Fill="{DynamicResource CaptionButtonForeground}"
              Data="M1169 1024l879 -879l-145 -145l-879 879l-879 -879l-145 145l879 879l-879 879l145 145l879 -879l879 879l145 -145z"/>
      </Viewbox>
    </Button>
  </StackPanel>
</Panel>"##;

#[derive(Clone, Copy)]
struct Chrome {
    underlay: NodeId,
    overlay: NodeId,
}

thread_local! {
    static CHROME: RefCell<HashMap<NodeId, Chrome>> = RefCell::new(HashMap::new());
}

/// Whether `id` is one of a window's decoration layers.
pub fn is_chrome(id: NodeId) -> bool {
    CHROME.with(|c| {
        c.borrow()
            .values()
            .any(|ch| ch.underlay == id || ch.overlay == id)
    })
}

/// The title bar height a window's decorations take: the hint, else 30,
/// rounded to device pixels.
pub fn title_bar_height(ui: &Ui, window: NodeId, scale: f64) -> f64 {
    let hint = ui.get_f64(window, p::EXTEND_CLIENT_AREA_TITLE_BAR_HEIGHT_HINT);
    let h = if hint >= 0.0 {
        hint
    } else {
        DEFAULT_TITLE_BAR_HEIGHT
    };
    let scale = if scale > 0.0 { scale } else { 1.0 };
    (h * scale).round() / scale
}

fn named(ui: &Ui, root: NodeId, name: &str) -> Option<NodeId> {
    ui.find_name(root, name)
}

fn set_if_changed(ui: &mut Ui, id: NodeId, prop: crate::props::Prop, v: Value) {
    if !ui.get(id, prop).same(&v) {
        ui.set(id, prop, v);
    }
}

fn load(ui: &mut Ui, text: &str) -> Option<NodeId> {
    let ctx = XamlContext::new(Rc::new(NoHooks));
    xaml::load(ui, &ctx, text).ok()
}

fn on(ui: &mut Ui, node: NodeId, event: &str, f: impl Fn(&mut Ui, &mut RoutedEvent) + 'static) {
    ui.add_handler(
        node,
        event,
        Rc::new(move |e: &mut RoutedEvent| crate::tree::with_ui(|ui| f(ui, e))),
    );
}

fn create(ui: &mut Ui, window: NodeId) -> Option<Chrome> {
    let underlay = load(ui, UNDERLAY)?;
    let overlay = load(ui, OVERLAY)?;
    // Below the content and above it, under the popup layer.
    ui.insert_child(window, 0, underlay);
    let at = ui.children(window).len() - usize::from(super::overlay_of(ui, window).is_some());
    ui.insert_child(window, at, overlay);
    for n in [underlay, overlay] {
        ui.node_mut(n).logical_parent = Some(window);
        ui.mark_subtree_style_dirty(n);
    }
    if let Some(bar) = named(ui, underlay, "PART_TitleBar") {
        on(ui, bar, "PointerPressed", move |ui, e| {
            let EventArgs::Pointer(args) = &e.args else {
                return;
            };
            if !args.left {
                return;
            }
            e.handled = true;
            if args.click_count >= 2 {
                toggle_maximized(ui, window);
            } else {
                crate::platform::begin_move_drag(window);
            }
        });
    }
    if let Some(b) = named(ui, overlay, "PART_MinimizeButton") {
        on(ui, b, "Click", move |ui, _| {
            ui.set(window, p::WINDOW_STATE, Value::Int(1));
        });
    }
    if let Some(b) = named(ui, overlay, "PART_MaximizeButton") {
        on(ui, b, "Click", move |ui, _| toggle_maximized(ui, window));
    }
    if let Some(b) = named(ui, overlay, "PART_CloseButton") {
        on(ui, b, "Click", move |_, _| {
            crate::platform::close_window(window, false)
        });
    }
    Some(Chrome { underlay, overlay })
}

fn toggle_maximized(ui: &mut Ui, window: NodeId) {
    let state = ui.get_i64(window, p::WINDOW_STATE);
    if state == 2 {
        ui.set(window, p::WINDOW_STATE, Value::Int(0));
    } else if ui.get_bool(window, p::CAN_MAXIMIZE) && ui.get_bool(window, p::CAN_RESIZE) {
        ui.set(window, p::WINDOW_STATE, Value::Int(2));
    }
}

/// Updates `IsExtendedIntoWindowDecorations` and `WindowDecorationMargin`
/// from the window's hints, as Avalonia does when they change; returns the
/// title bar height (0 without a drawn title bar).
pub fn update_state(ui: &mut Ui, window: NodeId) -> f64 {
    let extended = ui.get_bool(window, p::EXTEND_CLIENT_AREA_TO_DECORATIONS_HINT);
    let state = ui.get_i64(window, p::WINDOW_STATE);
    // The title bar is drawn for full decorations, out of full screen.
    let title_bar = extended && ui.get_i64(window, p::WINDOW_DECORATIONS) == 2 && state != 3;
    set_if_changed(
        ui,
        window,
        p::IS_EXTENDED_INTO_WINDOW_DECORATIONS,
        Value::Bool(extended),
    );
    let scale = crate::platform::scale_or_primary(window);
    let height = if title_bar {
        title_bar_height(ui, window, scale)
    } else {
        0.0
    };
    set_if_changed(
        ui,
        window,
        p::WINDOW_DECORATION_MARGIN,
        Value::Thickness(Thickness::new(0.0, height, 0.0, 0.0)),
    );
    height
}

/// Creates, updates or removes `window`'s drawn decorations; returns
/// whether its children changed.
pub fn sync(ui: &mut Ui, window: NodeId) -> bool {
    let height = update_state(ui, window);
    let title_bar = height > 0.0;
    let state = ui.get_i64(window, p::WINDOW_STATE);
    let existing = CHROME.with(|c| c.borrow().get(&window).copied());
    let existing = existing.filter(|c| ui.exists(c.underlay) && ui.exists(c.overlay));
    if !title_bar {
        let Some(chrome) = existing else {
            return false;
        };
        CHROME.with(|c| c.borrow_mut().remove(&window));
        ui.destroy(chrome.underlay);
        ui.destroy(chrome.overlay);
        return true;
    }
    let (chrome, created) = match existing {
        Some(c) => (c, false),
        None => match create(ui, window) {
            Some(c) => {
                CHROME.with(|m| m.borrow_mut().insert(window, c));
                (c, true)
            }
            None => return false,
        },
    };
    // Keep the underlay below the content, and the overlay just under the
    // popup layer.
    let mut moved = false;
    if ui.children(window).first() != Some(&chrome.underlay) {
        ui.detach(chrome.underlay);
        ui.insert_child(window, 0, chrome.underlay);
        moved = true;
    }
    if let Some(popups) = super::overlay_of(ui, window) {
        let children = ui.children(window).to_vec();
        let at = children.iter().position(|c| *c == chrome.overlay);
        let popups_at = children.iter().position(|c| *c == popups);
        if let (Some(a), Some(b)) = (at, popups_at) {
            if a + 1 != b {
                ui.detach(chrome.overlay);
                let b = ui
                    .children(window)
                    .iter()
                    .position(|c| *c == popups)
                    .unwrap_or(0);
                ui.insert_child(window, b, chrome.overlay);
                moved = true;
            }
        }
    }
    let h = Value::Double(height);
    for (root, name) in [
        (chrome.underlay, "PART_TitleBar"),
        (chrome.overlay, "PART_TitleTextPanel"),
        (chrome.overlay, "PART_OverlayPanel"),
    ] {
        if let Some(n) = named(ui, root, name) {
            set_if_changed(ui, n, p::HEIGHT, h.clone());
        }
    }
    if let Some(t) = named(ui, chrome.overlay, "PART_Title") {
        let title = ui.get(window, p::TITLE);
        set_if_changed(ui, t, p::TEXT, title);
    }
    // `:has-minimize` / `:has-maximize`, and the restore glyph when
    // maximized.
    let can_resize = ui.get_bool(window, p::CAN_RESIZE);
    if let Some(b) = named(ui, chrome.overlay, "PART_MinimizeButton") {
        let can = ui.get_bool(window, p::CAN_MINIMIZE);
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(can));
    }
    if let Some(b) = named(ui, chrome.overlay, "PART_MaximizeButton") {
        let can = match state {
            2 | 3 => can_resize,
            0 => ui.get_bool(window, p::CAN_MAXIMIZE),
            _ => true,
        };
        set_if_changed(ui, b, p::IS_ENABLED, Value::Bool(can));
    }
    if let Some(path) = named(ui, chrome.overlay, "RestoreButtonPath") {
        let data = if state == 2 { RESTORE } else { MAXIMIZE };
        set_if_changed(ui, path, p::DATA, Value::Str(data.into()));
    }
    created || moved
}
