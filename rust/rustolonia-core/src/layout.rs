//! Measure/arrange (Avalonia `Layoutable` semantics) for every control kind.
//! Bounds are stored relative to the visual parent.

use crate::controls::{items, table};
use crate::geom::*;
use crate::props::{p, Prop};
use crate::text::{self, TextLayout, TextStyle, Trimming};
use crate::tree::{EventArgs, NodeId, Ui};
use crate::types::Kind;
use crate::value::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    /// `UseLayoutRounding` of the control being measured or arranged.
    static ROUNDING: Cell<bool> = const { Cell::new(true) };
}

/// Rounds as `id` has it (`UseLayoutRounding`, inherited) until
/// [`restore_rounding`] puts back the returned mode of the caller.
fn enter_rounding(ui: &Ui, id: NodeId) -> bool {
    ROUNDING.with(|r| r.replace(ui.get_bool(id, p::USE_LAYOUT_ROUNDING)))
}

fn restore_rounding(prev: bool) {
    ROUNDING.with(|r| r.set(prev));
}

fn rounding() -> bool {
    ROUNDING.with(|r| r.get())
}

/// Sets the device scale used for layout rounding.
pub fn set_scale(scale: f64) {
    SCALE.with(|s| s.set(scale.max(0.25)));
}

/// `LayoutHelper.RoundLayoutValue`: to the nearest device pixel, halves to
/// even as .NET's `Math.Round` does.
fn round(v: f64) -> f64 {
    if !rounding() {
        return v;
    }
    let s = SCALE.with(|s| s.get());
    (v * s).round_ties_even() / s
}

/// `LayoutHelper.RoundLayoutValueUp`: up to the next device pixel, ignoring
/// floating-point noise past 8 decimals.
fn round_up(v: f64) -> f64 {
    if !v.is_finite() || !rounding() {
        return v;
    }
    let s = SCALE.with(|s| s.get());
    let v = (v * 1e8).trunc() / 1e8;
    (v * s).ceil() / s
}

/// Layout rounding as a node has it, for drawing code that places parts of
/// a control's template itself.
#[derive(Clone, Copy, Debug)]
pub struct Snap {
    on: bool,
    scale: f64,
}

impl Snap {
    /// To the nearest device pixel ([`round`]).
    pub fn round(self, v: f64) -> f64 {
        if self.on {
            (v * self.scale).round_ties_even() / self.scale
        } else {
            v
        }
    }

    /// Up to the next device pixel ([`round_up`]).
    pub fn round_up(self, v: f64) -> f64 {
        if self.on && v.is_finite() {
            ((v * 1e8).trunc() / 1e8 * self.scale).ceil() / self.scale
        } else {
            v
        }
    }
}

/// The layout rounding `id` uses (`UseLayoutRounding`, inherited).
pub fn snap(ui: &Ui, id: NodeId) -> Snap {
    Snap {
        on: ui.get_bool(id, p::USE_LAYOUT_ROUNDING),
        scale: SCALE.with(|s| s.get()),
    }
}

fn round_up_size(s: Size) -> Size {
    Size::new(round_up(s.width), round_up(s.height))
}

/// `LayoutHelper.RoundLayoutThickness`.
fn round_thickness(t: Thickness) -> Thickness {
    Thickness {
        left: round(t.left),
        top: round(t.top),
        right: round(t.right),
        bottom: round(t.bottom),
    }
}

const INF: f64 = f64::INFINITY;

/// Lays out `window` for a client area of `size`.
pub fn update_layout(ui: &mut Ui, window: NodeId, size: Size) {
    if !ui.exists(window) {
        return;
    }
    let node = ui.node(window);
    let dirty = ui.layout_dirty || !node.measure_valid || !node.arrange_valid;
    measure(ui, window, size);
    arrange_root(ui, window, Rect::from_size(size));
    // Bindings that read `Bounds` see the new layout, and lay out again.
    for _ in 0..3 {
        if !std::mem::take(&mut ui.bounds_moved) {
            break;
        }
        ui.bindings_dirty = true;
        crate::binding::update_bindings(ui);
        measure(ui, window, size);
        arrange_root(ui, window, Rect::from_size(size));
    }
    ui.layout_dirty = false;
    if dirty {
        ui.raise_layout_updated(window);
    }
}

fn arrange_root(ui: &mut Ui, id: NodeId, rect: Rect) {
    let n = ui.node(id);
    if n.arrange_valid && n.last_final == rect {
        return;
    }
    let n = ui.node_mut(id);
    let old_size = n.bounds.size();
    n.bounds = rect;
    n.last_final = rect;
    n.arrange_valid = true;
    arrange_override(ui, id, rect.size());
    // A window raises SizeChanged too, as when its client size changes.
    if old_size != rect.size() {
        ui.raise(id, "SizeChanged", EventArgs::None);
        ui.render_dirty = true;
    }
}

// ----- property helpers ---------------------------------------------------------

pub fn text_style(ui: &Ui, id: NodeId) -> TextStyle {
    let family = match ui.get(id, p::FONT_FAMILY) {
        Value::Str(s) => s,
        _ => Rc::from(""),
    };
    let size = ui
        .get(id, p::FONT_SIZE)
        .as_f64()
        .filter(|v| *v > 0.0)
        .unwrap_or(14.0);
    let mut style = TextStyle {
        family,
        size,
        weight: ui
            .get(id, p::FONT_WEIGHT)
            .as_i64()
            .unwrap_or(400)
            .clamp(1, 1000) as u16,
        italic: ui.get(id, p::FONT_STYLE).as_i64().unwrap_or(0) != 0,
        stretch: ui
            .get(id, p::FONT_STRETCH)
            .as_i64()
            .unwrap_or(5)
            .clamp(1, 9) as u16,
        features: match ui.get(id, p::FONT_FEATURES) {
            Value::Str(s) => s,
            _ => Rc::from(""),
        },
        line_height: ui.get(id, p::LINE_HEIGHT).as_f64().unwrap_or(f64::NAN),
        letter_spacing: ui.get(id, p::LETTER_SPACING).as_f64().unwrap_or(0.0),
    };
    if let Value::Str(v) = ui.get(id, p::FONT_VARIATIONS) {
        style.apply_variations(&v);
    }
    style
}

fn trimming(ui: &Ui, id: NodeId) -> Trimming {
    match ui.get(id, p::TEXT_TRIMMING).as_i64().unwrap_or(0) {
        0 => Trimming::None,
        2 => Trimming::Word,
        _ => Trimming::Character,
    }
}

/// The height of a text box's floating placeholder: shown above the text
/// (`UseFloatingPlaceholder`) once there is text.
pub fn floating_placeholder_height(ui: &Ui, id: NodeId, width: f64) -> f64 {
    if !ui.get_bool(id, p::USE_FLOATING_PLACEHOLDER) || display_text(ui, id).is_empty() {
        return 0.0;
    }
    match ui.get(id, p::WATERMARK) {
        Value::Str(w) => {
            text::layout(
                &w,
                &text_style(ui, id),
                width,
                false,
                Trimming::Character,
                0,
            )
            .size
            .height
        }
        _ => 0.0,
    }
}

/// The area of a text box (of `size`) its text is laid out in, below any
/// floating placeholder.
pub fn text_box_text_area(ui: &Ui, id: NodeId, size: Size) -> Rect {
    // A templated text box: where its `PART_TextPresenter` is.
    if let Some(tp) = text_presenter_of(ui, id) {
        let (b, own) = (absolute_bounds(ui, tp), absolute_bounds(ui, id));
        return Rect::new(b.x - own.x, b.y - own.y, b.width, b.height);
    }
    // Inside the border: `InnerLeftContent`, the padded text, then
    // `InnerRightContent`, as the Fluent template's three columns.
    let (lw, rw) = inner_content_widths(ui, id);
    let mut inner = Rect::from_size(size).deflate(border(ui, id));
    inner.x += lw;
    inner.width = (inner.width - lw - rw).max(0.0);
    let mut inner = inner.deflate(padding(ui, id));
    let floating = floating_placeholder_height(ui, id, inner.width);
    inner.y += floating;
    inner.height = (inner.height - floating).max(0.0);
    inner
}

/// A templated text box's `PART_TextPresenter`.
pub fn text_presenter_of(ui: &Ui, id: NodeId) -> Option<NodeId> {
    let st = &ui.node(id).state;
    st.template_root?;
    let mine = |n: NodeId| {
        ui.exists(n) && ui.kind(n) == Kind::TextPresenter && ui.node(n).templated_parent == Some(id)
    };
    if let Some(n) = st
        .parts
        .get("PART_TextPresenter")
        .copied()
        .filter(|n| mine(*n))
    {
        return Some(n);
    }
    ui.find_descendant(id, |ui, n| {
        ui.kind(n) == Kind::TextPresenter && ui.node(n).templated_parent == Some(id)
    })
}

/// The text box a text presenter shows: its templated parent (or itself).
pub fn text_presenter_owner(ui: &Ui, id: NodeId) -> NodeId {
    ui.node(id)
        .templated_parent
        .filter(|tp| matches!(ui.kind(*tp), Kind::TextBox))
        .unwrap_or(id)
}

/// Where a single line of a text box's text starts vertically in its text
/// area `inner`: Avalonia's text presenter, as high as the line rounded up
/// to device pixels, aligned by `VerticalContentAlignment` (a stretched
/// presenter draws its text at the top).
pub fn text_box_line_top(ui: &Ui, id: NodeId, inner: Rect, line_height: f64) -> f64 {
    let snap = snap(ui, id);
    let h = snap.round_up(line_height).min(inner.height.max(0.0));
    match ui.get_i64(id, p::VERTICAL_CONTENT_ALIGNMENT) {
        valign::CENTER => snap.round(inner.y + (inner.height - h) / 2.0),
        valign::BOTTOM => snap.round(inner.bottom() - h),
        _ => inner.y,
    }
}

/// A text box's (or numeric up-down's) `InnerLeftContent` and
/// `InnerRightContent` children.
fn inner_content(ui: &Ui, id: NodeId) -> (Option<NodeId>, Option<NodeId>) {
    let st = &ui.node(id).state;
    let mine = |c: Option<NodeId>| c.filter(|c| ui.exists(*c) && ui.parent(*c) == Some(id));
    (mine(st.content_child), mine(st.header_child))
}

/// The widths the inner left and right content take.
pub fn inner_content_widths(ui: &Ui, id: NodeId) -> (f64, f64) {
    let (l, r) = inner_content(ui, id);
    let w = |c: Option<NodeId>| c.map_or(0.0, |c| ui.node(c).desired.width);
    (w(l), w(r))
}

/// The text shown by a `TextBlock` (or `TextBox`, with password masking).
pub fn display_text(ui: &Ui, id: NodeId) -> String {
    let text = ui.get(id, p::TEXT);
    let mut s = match &text {
        Value::Null => String::new(),
        v => v.display_string(),
    };
    if crate::controls::menu::is_access_text(ui, id) {
        s = crate::controls::menu::strip_access_key(&s);
    }
    if ui.kind(id) == Kind::TextBox {
        if let Some(c) = ui
            .get(id, p::PASSWORD_CHAR)
            .as_str()
            .and_then(|s| s.chars().next())
            .filter(|_| !ui.get_bool(id, p::REVEAL_PASSWORD))
        {
            s = std::iter::repeat_n(c, s.chars().count()).collect();
        }
        if let Some((pre, _)) = &ui.node(id).state.preedit {
            let at = crate::text::byte_of_char(&s, ui.node(id).state.caret);
            s.insert_str(at.min(s.len()), pre);
        }
    }
    s
}

/// Layout of a text element's text for a content width.
pub fn text_layout(ui: &Ui, id: NodeId, width: f64) -> Rc<TextLayout> {
    let text = display_text(ui, id);
    let style = text_style(ui, id);
    let kind = ui.kind(id);
    let wrap = ui.get_i64(id, p::TEXT_WRAPPING) != 0
        || (kind == Kind::TextBox
            && ui.get_bool(id, p::ACCEPTS_RETURN)
            && ui.get_i64(id, p::TEXT_WRAPPING) != 0);
    let trim = if kind == Kind::TextBox {
        Trimming::None
    } else {
        trimming(ui, id)
    };
    let max_lines = ui.get_i64(id, p::MAX_LINES).max(0) as u32;
    if crate::controls::inlines::has_complex_content(ui, id) {
        let runs = crate::controls::inlines::rich_runs(ui, id);
        return text::layout_rich(&runs, &style, width, wrap, trim, max_lines);
    }
    text::layout(&text, &style, width, wrap, trim, max_lines)
}

/// The margin, rounded to device pixels as Avalonia's layout does.
fn margin(ui: &Ui, id: NodeId) -> Thickness {
    round_thickness(ui.get_thickness(id, p::MARGIN))
}

/// Avalonia rounds padding and border thickness to device pixels where
/// content is placed in a border (Border, ContentPresenter, the margins of
/// the text box template and the presenters the core draws natively); a
/// TextBlock keeps its exact padding.
fn rounds_insets(ui: &Ui, id: NodeId) -> bool {
    !matches!(ui.kind(id), Kind::TextBlock | Kind::Decorator)
}

fn padding(ui: &Ui, id: NodeId) -> Thickness {
    let t = ui.get_thickness(id, p::PADDING);
    if rounds_insets(ui, id) {
        round_thickness(t)
    } else {
        t
    }
}

/// The padding of `id`, rounded to device pixels as its layout rounds.
pub fn padding_of(ui: &Ui, id: NodeId) -> Thickness {
    let prev = enter_rounding(ui, id);
    let t = padding(ui, id);
    restore_rounding(prev);
    t
}

/// The border thickness a control draws: rounded to device pixels as its
/// layout rounds (Avalonia's `Border.LayoutThickness`), whatever it insets.
pub fn drawn_border(ui: &Ui, id: NodeId) -> Thickness {
    let prev = enter_rounding(ui, id);
    let t = round_thickness(ui.get_thickness(id, p::BORDER_THICKNESS));
    restore_rounding(prev);
    t
}

fn border(ui: &Ui, id: NodeId) -> Thickness {
    let t = ui.get_thickness(id, p::BORDER_THICKNESS);
    if rounds_insets(ui, id) {
        round_thickness(t)
    } else {
        t
    }
}

/// Avalonia's `MinMax`: the size limits, `Width`/`Height` included.
struct MinMax {
    min: Size,
    max: Size,
}

impl MinMax {
    /// `LayoutHelper.ApplyLayoutConstraints`.
    fn apply(&self, s: Size) -> Size {
        Size::new(
            s.width
                .max(self.min.width)
                .min(self.max.width.max(self.min.width)),
            s.height
                .max(self.min.height)
                .min(self.max.height.max(self.min.height)),
        )
    }
}

fn min_max(ui: &Ui, id: NodeId) -> MinMax {
    let axis = |len: Prop, min: Prop, max: Prop| {
        let l = f(ui, id, len);
        let min = f(ui, id, min);
        let min = if min.is_nan() { 0.0 } else { min };
        let max = f(ui, id, max);
        let max = if max.is_nan() { INF } else { max };
        let max = (if l.is_nan() { INF } else { l }).min(max).max(min);
        let min = max.min(if l.is_nan() { 0.0 } else { l }).max(min);
        (min, max)
    };
    let (min_w, max_w) = axis(p::WIDTH, p::MIN_WIDTH, p::MAX_WIDTH);
    let (min_h, max_h) = axis(p::HEIGHT, p::MIN_HEIGHT, p::MAX_HEIGHT);
    MinMax {
        min: Size::new(min_w, min_h),
        max: Size::new(max_w, max_h),
    }
}

fn f(ui: &Ui, id: NodeId, prop: Prop) -> f64 {
    ui.get(id, prop).as_f64().unwrap_or(f64::NAN)
}

fn visible_children(ui: &Ui, id: NodeId) -> Vec<NodeId> {
    ui.children(id)
        .iter()
        .copied()
        .filter(|c| ui.get_bool(*c, p::IS_VISIBLE))
        .collect()
}

fn desired(ui: &Ui, id: NodeId) -> Size {
    ui.node(id).desired
}

// ----- measure -------------------------------------------------------------------

pub fn measure(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    if !ui.exists(id) {
        return Size::default();
    }
    let prev = enter_rounding(ui, id);
    let size = measure_core(ui, id, avail);
    restore_rounding(prev);
    size
}

fn measure_core(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    {
        let n = ui.node(id);
        if n.measure_valid && n.last_available == avail {
            return n.desired;
        }
    }
    // Popup.MeasureCore: a popup takes no room where it is declared; its
    // child is laid out in the popup root. Its size constraints (the Fluent
    // ComboBox binds MinWidth to the combo box's width) do not apply.
    let result = if !ui.get_bool(id, p::IS_VISIBLE) || ui.kind(id) == Kind::Popup {
        Size::default()
    } else {
        let m = margin(ui, id);
        let (w, h) = (f(ui, id, p::WIDTH), f(ui, id, p::HEIGHT));
        let (min_w, max_w) = (f(ui, id, p::MIN_WIDTH).max(0.0), f(ui, id, p::MAX_WIDTH));
        let (min_h, max_h) = (f(ui, id, p::MIN_HEIGHT).max(0.0), f(ui, id, p::MAX_HEIGHT));
        let max_w = if max_w.is_nan() { INF } else { max_w };
        let max_h = if max_h.is_nan() { INF } else { max_h };
        let mut constrained = avail.deflate(m);
        constrained.width =
            if w.is_finite() { w } else { constrained.width }.clamp(min_w, max_w.max(min_w));
        constrained.height =
            if h.is_finite() { h } else { constrained.height }.clamp(min_h, max_h.max(min_h));
        let content = measure_override(ui, id, constrained);
        let mut width = if w.is_finite() { w } else { content.width };
        let mut height = if h.is_finite() { h } else { content.height };
        width = width.min(max_w).max(min_w);
        height = height.min(max_h).max(min_h);
        // Avalonia's MeasureCore: round up to device pixels, add the
        // (rounded) margin, never more than offered.
        let width = (round_up(width) + m.horizontal()).min(avail.width);
        let height = (round_up(height) + m.vertical()).min(avail.height);
        Size::new(width.max(0.0), height.max(0.0))
    };
    let n = ui.node_mut(id);
    let changed = n.desired != result;
    n.desired = result;
    n.measure_valid = true;
    n.last_available = avail;
    if changed {
        n.arrange_valid = false;
    }
    result
}

fn measure_children_max(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let mut s = Size::default();
    for c in visible_children(ui, id) {
        let d = measure(ui, c, avail);
        s.width = s.width.max(d.width);
        s.height = s.height.max(d.height);
    }
    s
}

fn measure_single_inset(ui: &mut Ui, id: NodeId, avail: Size, inset: Thickness) -> Size {
    let inner = avail.deflate(inset);
    let mut s = Size::default();
    for c in visible_children(ui, id) {
        let d = measure(ui, c, inner);
        s.width = s.width.max(d.width);
        s.height = s.height.max(d.height);
    }
    s.inflate(inset)
}

fn measure_override(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let kind = ui.kind(id);
    let has_template = ui.node(id).state.template_root.is_some();
    if has_template && !matches!(kind, Kind::Window) {
        return measure_children_max(ui, id, avail);
    }
    match kind {
        Kind::SplitView => split_view(ui, id, avail, false),
        Kind::StackPanel => measure_stack(ui, id, avail),
        Kind::DockPanel => measure_dock(ui, id, avail),
        Kind::Grid => grid(ui, id, avail, false),
        Kind::WrapPanel => wrap(ui, id, avail, false),
        Kind::FlexPanel => flex(ui, id, avail, false),
        Kind::UniformGrid => uniform(ui, id, avail, false),
        Kind::Canvas => {
            for c in visible_children(ui, id) {
                measure(ui, c, Size::new(INF, INF));
            }
            Size::default()
        }
        Kind::OverlayLayer => {
            for c in ui.children(id).to_vec() {
                measure(ui, c, Size::new(avail.width, avail.height));
            }
            Size::default()
        }
        Kind::RelativePanel => {
            for c in visible_children(ui, id) {
                measure(ui, c, avail);
            }
            let w = if avail.width.is_finite() {
                avail.width
            } else {
                0.0
            };
            let h = if avail.height.is_finite() {
                avail.height
            } else {
                0.0
            };
            let rects = relative_panel_rects(ui, id, Size::new(w, h));
            let mut s = Size::default();
            for (_, r) in rects {
                s.width = s.width.max(r.right()).max(r.width);
                s.height = s.height.max(r.bottom()).max(r.height);
            }
            s
        }
        Kind::Panel if carousel_panel(ui, id).is_some() => {
            let (_, f) = carousel_panel(ui, id).unwrap();
            let item = Size::new(avail.width * f, avail.height);
            let mut s = Size::default();
            for c in ui.children(id).to_vec() {
                let d = measure(ui, c, item);
                s.width = s.width.max(d.width);
                s.height = s.height.max(d.height);
            }
            if avail.width.is_finite() {
                s.width = avail.width;
            }
            s
        }
        Kind::Panel | Kind::Control | Kind::ItemsPresenter => measure_children_max(ui, id, avail),
        Kind::LayoutTransform => measure_layout_transform(ui, id, avail),
        Kind::Border | Kind::Decorator => {
            let inset = padding(ui, id).add(border(ui, id));
            measure_single_inset(ui, id, avail, inset)
        }
        Kind::ContentPresenter
        | Kind::ContentControl
        | Kind::UserControl
        | Kind::Label
        | Kind::ListBoxItem
        | Kind::ComboBoxItem
        | Kind::TableViewCell
        | Kind::ToolTip
        | Kind::Button
        | Kind::ToggleButton
        | Kind::RepeatButton
        | Kind::CheckBox
        | Kind::RadioButton
        | Kind::HeaderedContentControl
        | Kind::Spinner
        | Kind::Flyout
        | Kind::Popup
        | Kind::ScrollContentPresenter => {
            let inset = padding(ui, id).add(border(ui, id));
            measure_single_inset(ui, id, avail, inset)
        }
        Kind::Window => {
            let mut s = Size::default();
            let overlay = ui.node(id).state.panel;
            for c in visible_children(ui, id) {
                let d = measure(ui, c, avail);
                // Popups and drawn decorations do not size the window.
                if Some(c) != overlay && !crate::controls::chrome::is_chrome(c) {
                    s.width = s.width.max(d.width);
                    s.height = s.height.max(d.height);
                }
            }
            s
        }
        Kind::TextBlock => {
            let pad = padding(ui, id);
            let inner = avail.deflate(pad);
            // Embedded controls measure first: their runs keep their room.
            crate::controls::inlines::sync_embedded(ui, id);
            for c in ui.children(id).to_vec() {
                measure(ui, c, Size::new(INF, INF));
            }
            let layout = text_layout(ui, id, inner.width);
            layout.size.inflate(pad)
        }
        Kind::TextPresenter => {
            // Avalonia's TextPresenter: its text box's text laid out in the
            // width offered, at least `MinLines` high.
            let owner = text_presenter_owner(ui, id);
            let layout = text_layout(ui, owner, avail.width);
            let min_lines = ui.get_i64(owner, p::MIN_LINES).max(1) as f64;
            Size::new(
                layout.size.width,
                layout.size.height.max(layout.line_height * min_lines),
            )
        }
        Kind::TextBox => {
            let bt = border(ui, id);
            let (left, right) = inner_content(ui, id);
            let mut sides = Size::default();
            for c in [left, right].into_iter().flatten() {
                let d = measure(ui, c, Size::new(INF, avail.deflate(bt).height));
                sides.width += d.width;
                sides.height = sides.height.max(d.height);
            }
            let inset = padding(ui, id).add(bt);
            let mut inner = avail.deflate(inset);
            inner.width = (inner.width - sides.width).max(0.0);
            let layout = text_layout(ui, id, inner.width);
            let mut s = layout.size;
            let min_lines = ui.get_i64(id, p::MIN_LINES).max(1) as f64;
            s.height = s.height.max(layout.line_height * min_lines);
            s.height += floating_placeholder_height(ui, id, inner.width);
            s.width = s.width.max(8.0);
            if display_text(ui, id).is_empty() {
                let wm = ui.get(id, p::WATERMARK);
                if let Value::Str(w) = wm {
                    let l = text::layout(
                        &w,
                        &text_style(ui, id),
                        inner.width,
                        false,
                        Trimming::Character,
                        0,
                    );
                    s.width = s.width.max(l.size.width);
                }
            }
            s.width += 2.0;
            let mut s = s.inflate(inset);
            s.width += sides.width;
            s.height = s.height.max(sides.height + bt.top + bt.bottom);
            s
        }
        Kind::Image => measure_image(ui, id, avail),
        Kind::PixelSurface => crate::pixel::desired(id),
        Kind::Rectangle | Kind::Ellipse | Kind::Arc | Kind::Sector => Size::default(),
        Kind::Path | Kind::Polygon | Kind::Polyline | Kind::Line | Kind::PathIcon => {
            if kind == Kind::PathIcon {
                return Size::new(16.0, 16.0);
            }
            if !has_geometry(ui, id) {
                return Size::default();
            }
            // Avalonia measures the defining geometry alone: the stroke may
            // overhang the shape's bounds.
            shape_stretch(shape_bounds(ui, id), ui.get_i64(id, p::STRETCH), avail).0
        }
        Kind::ScrollViewer => measure_scroll(ui, id, avail),
        Kind::ScrollBar => Size::new(12.0, 12.0),
        Kind::ProgressBar => {
            let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
            let mut s = if horizontal {
                Size::new(100.0, 4.0)
            } else {
                Size::new(4.0, 100.0)
            };
            if ui.get_bool(id, p::SHOW_PROGRESS_TEXT) {
                s.height = s.height.max(text_style(ui, id).size * 1.4);
            }
            s
        }
        Kind::Slider => {
            // Fluent's template: 15 above the 20-high thumb and 15 below
            // (SliderPreContentMargin, SliderPostContentMargin).
            if ui.get_i64(id, p::ORIENTATION) == 0 {
                Size::new(64.0, 50.0)
            } else {
                Size::new(50.0, 64.0)
            }
        }
        Kind::ToggleSwitch => {
            // `Content` is a header above; `On/OffContent` beside the knob.
            let (state_content, header) = header_and_content(ui, id);
            let header_size = match header {
                Some(h) if ui.get_bool(h, p::IS_VISIBLE) => measure(ui, h, avail),
                _ => Size::default(),
            };
            let side = match state_content {
                Some(c) if ui.get_bool(c, p::IS_VISIBLE) => measure(
                    ui,
                    c,
                    Size::new((avail.width - 52.0).max(0.0), avail.height),
                ),
                _ => Size::default(),
            };
            let header_h = toggle_switch_header_height(header_size);
            Size::new(
                header_size.width.max(
                    40.0 + if side.width > 0.0 {
                        12.0 + side.width
                    } else {
                        0.0
                    },
                ),
                header_h + side.height.max(32.0),
            )
        }
        Kind::Separator => {
            let in_menu = in_menu_popup(ui, id);
            if in_menu {
                Size::new(0.0, 1.0)
            } else if is_vertical_context(ui, id) {
                Size::new(1.0, 0.0)
            } else {
                Size::new(0.0, 1.0)
            }
        }
        Kind::GridSplitter | Kind::Thumb => Size::default(),
        Kind::TickBar => Size::default(),
        Kind::Track => {
            // Avalonia's Track measures the thumb only; the buttons take
            // what is left beside it.
            let mut desired = Size::default();
            for c in visible_children(ui, id) {
                let d = measure(ui, c, avail);
                if ui.get(id, p::THUMB).as_node() == Some(c) {
                    desired = d;
                }
            }
            desired
        }
        Kind::ComboBox => {
            // Fluent lays the border over the content (siblings in one Grid):
            // only the padding and the glyph's 32 wide column inset it.
            let inset = padding(ui, id);
            let inner = Size::new(
                (avail.width - inset.horizontal() - 32.0).max(0.0),
                avail.height - inset.vertical(),
            );
            let mut s = Size::default();
            // Size to the widest item text so the box does not jump.
            for c in visible_children(ui, id) {
                let d = measure(ui, c, inner);
                s.width = s.width.max(d.width);
                s.height = s.height.max(d.height);
            }
            Size::new(
                s.width + inset.horizontal() + 32.0,
                (s.height + inset.vertical()).max(32.0),
            )
        }
        Kind::Menu | Kind::NativeMenuBar => measure_children_max(ui, id, avail),
        Kind::MenuItem => measure_menu_item(ui, id, avail),
        Kind::ContextMenu => Size::default(),
        Kind::Expander if ui.get_i64(id, p::EXPAND_DIRECTION) >= 2 => {
            // Left / Right: the header is a column beside the content.
            let (header, content) = header_and_content(ui, id);
            let pad = padding(ui, id);
            let inner = avail.deflate(pad);
            let hd = header.map_or(Size::default(), |hc| {
                measure(ui, hc, Size::new(INF, inner.height))
            });
            let hw = expander_header_width(hd);
            let mut w = hw;
            let mut h = hd.height.max(32.0);
            if let Some(cc) = content {
                let d = measure(ui, cc, Size::new((inner.width - hw).max(0.0), inner.height));
                if ui.get_bool(id, p::IS_EXPANDED) {
                    w += d.width;
                    h = h.max(d.height);
                }
            }
            Size::new(w, h).inflate(pad)
        }
        Kind::Expander => {
            let (header, content) = header_and_content(ui, id);
            let pad = padding(ui, id);
            let inner = avail.deflate(pad);
            let mut h = 0.0f64;
            let mut w = 0.0f64;
            if let Some(hc) = header {
                let d = measure(ui, hc, Size::new((inner.width - 36.0).max(0.0), INF));
                w = w.max(d.width + 36.0);
                h += d.height.max(32.0);
            } else {
                h += 32.0;
            }
            if let Some(cc) = content {
                if ui.get_bool(id, p::IS_EXPANDED) {
                    let d = measure(ui, cc, Size::new(inner.width, (inner.height - h).max(0.0)));
                    w = w.max(d.width);
                    h += d.height;
                } else {
                    measure(ui, cc, Size::new(inner.width, INF));
                }
            }
            Size::new(w, h).inflate(pad)
        }
        Kind::TabControl => {
            let children = visible_children(ui, id);
            let mut w = 0.0f64;
            let mut h = 0.0f64;
            for c in children {
                let d = measure(ui, c, Size::new(avail.width, (avail.height - h).max(0.0)));
                w = w.max(d.width);
                h += d.height;
            }
            Size::new(w, h)
        }
        Kind::TabItem => {
            let pad = padding(ui, id);
            let pad = if pad.is_zero() {
                Thickness::new(12.0, 8.0, 12.0, 8.0)
            } else {
                pad
            };
            let s = measure_single_inset(ui, id, avail, pad);
            Size::new(s.width, s.height.max(32.0))
        }
        Kind::TreeView | Kind::ListBox | Kind::ItemsControl => {
            let inset = padding(ui, id).add(border(ui, id));
            measure_single_inset(ui, id, avail, inset)
        }
        Kind::TreeViewItem => measure_tree_item(ui, id, avail),
        Kind::TableView => measure_table(ui, id, avail),
        Kind::TableViewHeader => {
            let table = table::table_of(ui, id);
            let widths = table
                .map(|t| table::column_widths(ui, t))
                .unwrap_or_default();
            let mut h = 0.0f64;
            let children = ui.children(id).to_vec();
            let mut ci = 0;
            for c in children {
                if ui.kind(c) == Kind::Thumb {
                    measure(ui, c, Size::new(6.0, INF));
                    continue;
                }
                let w = widths.get(ci).copied().unwrap_or(100.0);
                let d = measure(ui, c, Size::new(w, INF));
                h = h.max(d.height);
                ci += 1;
            }
            Size::new(widths.iter().sum(), h)
        }
        Kind::TableViewRow => {
            let table = table::table_of(ui, id);
            let widths = table
                .map(|t| table::column_widths(ui, t))
                .unwrap_or_default();
            let mut h = 0.0f64;
            let pad = padding(ui, id);
            for (i, c) in ui.children(id).to_vec().into_iter().enumerate() {
                let w = widths.get(i).copied().unwrap_or(100.0);
                let d = measure(ui, c, Size::new(w, INF));
                h = h.max(d.height);
            }
            Size::new(widths.iter().sum::<f64>(), h).inflate(pad)
        }
        Kind::Viewbox => {
            let mut child = Size::default();
            for c in visible_children(ui, id) {
                child = measure(ui, c, Size::new(INF, INF));
            }
            let scale = viewbox_scale(ui, id, child, avail);
            Size::new(child.width * scale.0, child.height * scale.1)
        }
        Kind::NumericUpDown => {
            let inset = padding(ui, id).add(border(ui, id));
            let style = text_style(ui, id);
            let l = text::layout(&numeric_text(ui, id), &style, INF, false, Trimming::None, 0);
            // The spin buttons, unless `ShowButtonSpinner` is off.
            let spinner = if ui.get_bool(id, p::SHOW_BUTTON_SPINNER) {
                40.0
            } else {
                0.0
            };
            let mut sides = Size::default();
            let (left, right) = inner_content(ui, id);
            for c in [left, right].into_iter().flatten() {
                let d = measure(ui, c, Size::new(INF, avail.deflate(border(ui, id)).height));
                sides.width += d.width;
                sides.height = sides.height.max(d.height);
            }
            let s = Size::new(
                l.size.width.max(40.0) + spinner + sides.width,
                l.line_height,
            )
            .inflate(inset);
            Size::new(
                s.width,
                s.height.max(sides.height + inset.top + inset.bottom),
            )
        }
        _ => measure_children_max(ui, id, avail),
    }
}

pub fn numeric_text(ui: &Ui, id: NodeId) -> String {
    let v = ui.get(id, p::VALUE);
    let fmt = ui.get(id, props_format());
    match (&v, fmt.as_str()) {
        (Value::Null, _) => String::new(),
        (v, Some(f)) if !f.is_empty() => crate::binding::format_value(v, f),
        (v, _) => v.display_string(),
    }
}

fn props_format() -> Prop {
    crate::props::prop("FormatString")
}

fn in_menu_popup(ui: &Ui, id: NodeId) -> bool {
    ui.logical_parent(id)
        .is_some_and(|o| matches!(ui.kind(o), Kind::MenuItem | Kind::ContextMenu))
        || ui.parent(id).is_some_and(|pnl| {
            ui.node(pnl)
                .templated_parent
                .is_some_and(|o| matches!(ui.kind(o), Kind::MenuItem | Kind::ContextMenu))
        })
}

fn is_vertical_context(ui: &Ui, id: NodeId) -> bool {
    ui.parent(id).is_some_and(|pnl| {
        (ui.kind(pnl) == Kind::StackPanel && ui.get_i64(pnl, p::ORIENTATION) == 0)
            || ui.kind(pnl) == Kind::Menu
    })
}

/// Places the children of a `RelativePanel` of `size`: each edge from
/// `RelativePanel.Align*WithPanel`, or from a sibling it is `LeftOf`,
/// `RightOf`, `Above`, `Below` or `Align*With` (by name or reference),
/// else at the top left. Siblings are placed first; a cycle falls back to
/// the panel.
fn relative_panel_rects(ui: &Ui, panel: NodeId, size: Size) -> Vec<(NodeId, Rect)> {
    use crate::props::prop;
    let children = visible_children(ui, panel);
    let sibling = |c: NodeId, name: &str| -> Option<NodeId> {
        match ui.get(c, prop(name)) {
            Value::Node(n) => children.contains(&n).then_some(n),
            Value::Str(s) if !s.is_empty() => children
                .iter()
                .copied()
                .find(|k| ui.get_string(*k, p::NAME) == *s),
            _ => None,
        }
    };
    let mut placed: std::collections::HashMap<NodeId, Rect> = std::collections::HashMap::new();
    fn place(
        ui: &Ui,
        c: NodeId,
        size: Size,
        sibling: &dyn Fn(NodeId, &str) -> Option<NodeId>,
        placed: &mut std::collections::HashMap<NodeId, Rect>,
        visiting: &mut Vec<NodeId>,
    ) -> Rect {
        if let Some(r) = placed.get(&c) {
            return *r;
        }
        let d = ui.node(c).desired;
        if visiting.contains(&c) {
            return Rect::new(0.0, 0.0, d.width, d.height);
        }
        visiting.push(c);
        let mut of = |name: &str| -> Option<Rect> {
            let s = sibling(c, name)?;
            Some(place(ui, s, size, sibling, placed, visiting))
        };
        // Horizontal: left and right edges, or a centre.
        let mut left: Option<f64> = None;
        let mut right: Option<f64> = None;
        let mut hcenter: Option<f64> = None;
        if ui.get_bool(c, p::ALIGN_LEFT_WITH_PANEL) {
            left = Some(0.0);
        }
        if ui.get_bool(c, p::ALIGN_RIGHT_WITH_PANEL) {
            right = Some(size.width);
        }
        if ui.get_bool(c, p::ALIGN_HORIZONTAL_CENTER_WITH_PANEL) {
            hcenter = Some(size.width / 2.0);
        }
        if let Some(r) = of("RelativePanel.RightOf") {
            left = Some(r.right());
        }
        if let Some(r) = of("RelativePanel.LeftOf") {
            right = Some(r.x);
        }
        if let Some(r) = of("RelativePanel.AlignLeftWith") {
            left = Some(r.x);
        }
        if let Some(r) = of("RelativePanel.AlignRightWith") {
            right = Some(r.right());
        }
        if let Some(r) = of("RelativePanel.AlignHorizontalCenterWith") {
            hcenter = Some(r.x + r.width / 2.0);
        }
        let mut top: Option<f64> = None;
        let mut bottom: Option<f64> = None;
        let mut vcenter: Option<f64> = None;
        if ui.get_bool(c, p::ALIGN_TOP_WITH_PANEL) {
            top = Some(0.0);
        }
        if ui.get_bool(c, p::ALIGN_BOTTOM_WITH_PANEL) {
            bottom = Some(size.height);
        }
        if ui.get_bool(c, p::ALIGN_VERTICAL_CENTER_WITH_PANEL) {
            vcenter = Some(size.height / 2.0);
        }
        if let Some(r) = of("RelativePanel.Below") {
            top = Some(r.bottom());
        }
        if let Some(r) = of("RelativePanel.Above") {
            bottom = Some(r.y);
        }
        if let Some(r) = of("RelativePanel.AlignTopWith") {
            top = Some(r.y);
        }
        if let Some(r) = of("RelativePanel.AlignBottomWith") {
            bottom = Some(r.bottom());
        }
        if let Some(r) = of("RelativePanel.AlignVerticalCenterWith") {
            vcenter = Some(r.y + r.height / 2.0);
        }
        let span = |a: Option<f64>, b: Option<f64>, center: Option<f64>, len: f64| match (a, b) {
            (Some(a), Some(b)) => (a, (b - a).max(0.0)),
            (Some(a), None) => (a, len),
            (None, Some(b)) => (b - len, len),
            (None, None) => match center {
                Some(m) => (m - len / 2.0, len),
                None => (0.0, len),
            },
        };
        let (x, w) = span(left, right, hcenter, d.width);
        let (y, h) = span(top, bottom, vcenter, d.height);
        let r = Rect::new(x, y, w, h);
        visiting.pop();
        placed.insert(c, r);
        r
    }
    let mut out = Vec::with_capacity(children.len());
    for c in &children {
        let mut visiting = Vec::new();
        let r = place(ui, *c, size, &sibling, &mut placed, &mut visiting);
        out.push((*c, r));
    }
    out
}

fn expander_header_width(header: Size) -> f64 {
    if header.width > 0.0 {
        header.width + 36.0 + 8.0
    } else {
        36.0
    }
}

/// The carousel whose items panel `panel` is, with its viewport fraction,
/// when that is not 1.
fn carousel_panel(ui: &Ui, panel: NodeId) -> Option<(NodeId, f64)> {
    let first = *ui.children(panel).first()?;
    let owner = items::owner_of_container(ui, first)?;
    if ui.kind(owner) != Kind::Carousel {
        return None;
    }
    let f = crate::controls::composite::carousel_viewport_fraction(ui, owner)?;
    Some((owner, f))
}

/// The toggle area of an Expander of `size`, by `ExpandDirection`.
pub fn expander_header_rect(ui: &Ui, id: NodeId, size: Size) -> Rect {
    let r = Rect::from_size(size).deflate(padding(ui, id));
    let header = ui
        .node(id)
        .state
        .header_child
        .filter(|c| ui.parent(*c) == Some(id))
        .map_or(Size::default(), |c| ui.node(c).desired);
    match ui.get_i64(id, p::EXPAND_DIRECTION) {
        1 => {
            let hh = header.height.max(32.0);
            Rect::new(r.x, r.bottom() - hh, r.width, hh)
        }
        2 => {
            let hw = expander_header_width(header).min(r.width);
            Rect::new(r.right() - hw, r.y, hw, r.height)
        }
        3 => Rect::new(
            r.x,
            r.y,
            expander_header_width(header).min(r.width),
            r.height,
        ),
        _ => Rect::new(r.x, r.y, r.width, header.height.max(32.0)),
    }
}

/// A toggle switch's header row: the header and the 6px under it.
fn toggle_switch_header_height(header: Size) -> f64 {
    if header.height > 0.0 {
        header.height + 6.0
    } else {
        0.0
    }
}

/// The y of a toggle switch's knob row (below its `Content` header).
pub fn toggle_switch_row_top(ui: &Ui, id: NodeId) -> f64 {
    ui.node(id)
        .state
        .content_child
        .filter(|c| ui.parent(*c) == Some(id) && ui.get_bool(*c, p::IS_VISIBLE))
        .map_or(0.0, |c| {
            toggle_switch_header_height(ui.node(c).bounds.size())
        })
}

fn header_and_content(ui: &Ui, id: NodeId) -> (Option<NodeId>, Option<NodeId>) {
    let st = &ui.node(id).state;
    let header = st.header_child.filter(|c| ui.parent(*c) == Some(id));
    let content = st.content_child.filter(|c| ui.parent(*c) == Some(id));
    (header, content)
}

fn measure_stack(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    if let Some(v) = ui.node(id).state.virt {
        return measure_virtual_stack(ui, id, avail, v);
    }
    let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
    let spacing = f(ui, id, p::SPACING);
    let spacing = if spacing.is_finite() { spacing } else { 0.0 };
    let children = visible_children(ui, id);
    let child_avail = if horizontal {
        Size::new(INF, avail.height)
    } else {
        Size::new(avail.width, INF)
    };
    let mut main = 0.0;
    let mut cross = 0.0f64;
    for (i, c) in children.iter().enumerate() {
        let d = measure(ui, *c, child_avail);
        if i > 0 {
            main += spacing;
        }
        if horizontal {
            main += d.width;
            cross = cross.max(d.height);
        } else {
            main += d.height;
            cross = cross.max(d.width);
        }
    }
    if horizontal {
        Size::new(main, cross)
    } else {
        Size::new(cross, main)
    }
}

/// A vertical stack showing items `first..` of `total`: unrealized items
/// take the average height of the realized ones.
fn measure_virtual_stack(ui: &mut Ui, id: NodeId, avail: Size, v: crate::tree::VirtLayout) -> Size {
    let spacing = f(ui, id, p::SPACING);
    let spacing = if spacing.is_finite() { spacing } else { 0.0 };
    let children = visible_children(ui, id);
    let mut height = 0.0;
    let mut width = 0.0f64;
    for c in &children {
        let d = measure(ui, *c, Size::new(avail.width, INF));
        height += d.height + spacing;
        width = width.max(d.width);
    }
    let extent = if children.is_empty() {
        if v.item_extent > 0.0 {
            v.item_extent
        } else {
            24.0
        }
    } else {
        height / children.len() as f64
    };
    if (extent - v.item_extent).abs() > 0.5 {
        ui.node_mut(id).state.virt = Some(crate::tree::VirtLayout {
            item_extent: extent,
            ..v
        });
        // The visible range depends on the extent: realize again.
        ui.defer(|| {});
    }
    let unrealized = v.total.saturating_sub(children.len());
    Size::new(
        width,
        (height + unrealized as f64 * extent - spacing).max(0.0),
    )
}

fn dock_of(ui: &Ui, id: NodeId) -> i64 {
    ui.get(id, p::DOCK).as_i64().unwrap_or(0)
}

fn measure_dock(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let children = visible_children(ui, id);
    let last_fill = ui.get_bool(id, p::LAST_CHILD_FILL);
    let hs = f(ui, id, p::HORIZONTAL_SPACING).max(0.0);
    let vs = f(ui, id, p::VERTICAL_SPACING).max(0.0);
    let (mut used_w, mut used_h, mut max_w, mut max_h) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let n = children.len();
    for (i, c) in children.into_iter().enumerate() {
        let remaining = Size::new(
            (avail.width - used_w).max(0.0),
            (avail.height - used_h).max(0.0),
        );
        let d = measure(ui, c, remaining);
        let is_fill = last_fill && i + 1 == n;
        if is_fill {
            max_w = max_w.max(used_w + d.width);
            max_h = max_h.max(used_h + d.height);
            continue;
        }
        match dock_of(ui, c) {
            0 | 2 => {
                max_h = max_h.max(used_h + d.height);
                used_w += d.width + hs;
            }
            _ => {
                max_w = max_w.max(used_w + d.width);
                used_h += d.height + vs;
            }
        }
    }
    Size::new(max_w.max(used_w), max_h.max(used_h))
}

fn arrange_dock(ui: &mut Ui, id: NodeId, size: Size) {
    let children = visible_children(ui, id);
    let last_fill = ui.get_bool(id, p::LAST_CHILD_FILL);
    let hs = f(ui, id, p::HORIZONTAL_SPACING).max(0.0);
    let vs = f(ui, id, p::VERTICAL_SPACING).max(0.0);
    let mut rect = Rect::from_size(size);
    let n = children.len();
    for (i, c) in children.into_iter().enumerate() {
        let d = desired(ui, c);
        if last_fill && i + 1 == n {
            arrange(ui, c, rect);
            continue;
        }
        match dock_of(ui, c) {
            0 => {
                let w = d.width.min(rect.width);
                arrange(ui, c, Rect::new(rect.x, rect.y, w, rect.height));
                rect.x += w + hs;
                rect.width = (rect.width - w - hs).max(0.0);
            }
            2 => {
                let w = d.width.min(rect.width);
                arrange(ui, c, Rect::new(rect.right() - w, rect.y, w, rect.height));
                rect.width = (rect.width - w - hs).max(0.0);
            }
            3 => {
                let h = d.height.min(rect.height);
                arrange(ui, c, Rect::new(rect.x, rect.y, rect.width, h));
                rect.y += h + vs;
                rect.height = (rect.height - h - vs).max(0.0);
            }
            _ => {
                let h = d.height.min(rect.height);
                arrange(ui, c, Rect::new(rect.x, rect.bottom() - h, rect.width, h));
                rect.height = (rect.height - h - vs).max(0.0);
            }
        }
    }
}

// ----- grid ---------------------------------------------------------------------

fn defs(ui: &Ui, id: NodeId, prop: Prop) -> Vec<GridLength> {
    match ui.get(id, prop) {
        Value::GridLengths(l) if !l.is_empty() => (*l).clone(),
        _ => vec![GridLength::star(1.0)],
    }
}

fn cell_of(ui: &Ui, c: NodeId, rows: usize, cols: usize) -> (usize, usize, usize, usize) {
    let r = (ui.get(c, p::GRID_ROW).as_i64().unwrap_or(0).max(0) as usize).min(rows - 1);
    let col = (ui.get(c, p::GRID_COLUMN).as_i64().unwrap_or(0).max(0) as usize).min(cols - 1);
    let rs = (ui.get(c, p::GRID_ROW_SPAN).as_i64().unwrap_or(1).max(1) as usize).min(rows - r);
    let cs = (ui.get(c, p::GRID_COLUMN_SPAN).as_i64().unwrap_or(1).max(1) as usize).min(cols - col);
    (r, col, rs, cs)
}

/// Resolves track sizes for one axis.
fn resolve_tracks(
    defs: &[GridLength],
    content: &[f64],
    star_content: &[f64],
    available: f64,
    spacing: f64,
) -> Vec<f64> {
    let n = defs.len();
    let mut sizes = vec![0.0; n];
    let mut fixed = spacing * (n.saturating_sub(1)) as f64;
    let mut star_total = 0.0;
    for (i, d) in defs.iter().enumerate() {
        match d.unit {
            GridUnit::Pixel => sizes[i] = d.value.clamp(d.min, d.max),
            GridUnit::Auto => sizes[i] = content[i].clamp(d.min, d.max),
            GridUnit::Star => {
                star_total += d.value;
                continue;
            }
        }
        fixed += sizes[i];
    }
    if star_total > 0.0 {
        if available.is_finite() {
            // Distribute, honoring min/max (iterate to settle clamped tracks).
            let mut remaining = (available - fixed).max(0.0);
            let mut active: Vec<usize> =
                (0..n).filter(|i| defs[*i].unit == GridUnit::Star).collect();
            let mut weight: f64 = active.iter().map(|i| defs[*i].value).sum();
            loop {
                let mut clamped = false;
                for &i in &active.clone() {
                    let share = if weight > 0.0 {
                        remaining * defs[i].value / weight
                    } else {
                        0.0
                    };
                    if share < defs[i].min || share > defs[i].max {
                        sizes[i] = share.clamp(defs[i].min, defs[i].max);
                        remaining = (remaining - sizes[i]).max(0.0);
                        weight -= defs[i].value;
                        active.retain(|x| *x != i);
                        clamped = true;
                    }
                }
                if !clamped {
                    break;
                }
            }
            for i in active {
                sizes[i] = if weight > 0.0 {
                    remaining * defs[i].value / weight
                } else {
                    0.0
                };
            }
        } else {
            // Size to content, keeping proportions.
            let mut unit: f64 = 0.0;
            for (i, d) in defs.iter().enumerate() {
                if d.unit == GridUnit::Star && d.value > 0.0 {
                    unit = unit.max(star_content[i] / d.value);
                }
            }
            for (i, d) in defs.iter().enumerate() {
                if d.unit == GridUnit::Star {
                    sizes[i] = (unit * d.value).clamp(d.min, d.max);
                }
            }
        }
    }
    sizes
}

/// The `Grid.IsSharedSizeScope` a grid's `SharedSizeGroup`s belong to:
/// itself or its nearest ancestor with the flag.
fn shared_size_scope(ui: &Ui, id: NodeId) -> Option<NodeId> {
    std::iter::once(id)
        .chain(ui.ancestors(id))
        .find(|n| ui.get_bool(*n, p::IS_SHARED_SIZE_SCOPE))
}

type SharedKey = (NodeId, u32);
type SharedEntry = (NodeId, bool, usize);

thread_local! {
    /// Each shared size group's members' own sizes, by scope and group.
    static SHARED_SIZES: RefCell<HashMap<SharedKey, HashMap<SharedEntry, f64>>> =
        RefCell::new(HashMap::new());
}

/// In a shared size scope, tracks with a `SharedSizeGroup` size as Auto
/// (Avalonia treats a shared star track as Auto).
fn shared_defs(defs: &mut [GridLength], scope: Option<NodeId>) -> Vec<f64> {
    let mut own = vec![f64::NAN; defs.len()];
    if scope.is_none() {
        return own;
    }
    for (i, d) in defs.iter_mut().enumerate() {
        if d.group != 0 {
            if d.unit == GridUnit::Pixel {
                own[i] = d.value;
            }
            d.unit = GridUnit::Auto;
        }
    }
    own
}

/// Records this grid's grouped track sizes and widens each to its group's
/// largest, re-measuring the other members when a group's size changes.
fn share_sizes(
    ui: &mut Ui,
    grid: NodeId,
    scope: Option<NodeId>,
    defs: &[GridLength],
    pixel: &[f64],
    rows: bool,
    content: &mut [f64],
) {
    let Some(scope) = scope else {
        return;
    };
    for (i, d) in defs.iter().enumerate() {
        if d.group == 0 {
            continue;
        }
        let own = if pixel[i].is_nan() {
            content[i]
        } else {
            pixel[i]
        }
        .clamp(d.min, d.max);
        let (shared, others) = SHARED_SIZES.with(|s| {
            let mut s = s.borrow_mut();
            let members = s.entry((scope, d.group)).or_default();
            members.retain(|(g, _, _), _| {
                *g == grid || (ui.exists(*g) && shared_size_scope(ui, *g) == Some(scope))
            });
            let before = members.values().copied().fold(0.0, f64::max);
            let previous = members.insert((grid, rows, i), own);
            let after = members.values().copied().fold(0.0, f64::max);
            let changed = before != after || previous.is_none();
            let others: Vec<NodeId> = if changed {
                members
                    .keys()
                    .map(|(g, _, _)| *g)
                    .filter(|g| *g != grid)
                    .collect()
            } else {
                Vec::new()
            };
            (after, others)
        });
        content[i] = shared;
        for g in others {
            ui.invalidate_measure(g);
        }
    }
}

fn grid(ui: &mut Ui, id: NodeId, size: Size, arranging: bool) -> Size {
    let mut cols = defs(ui, id, p::COLUMN_DEFINITIONS);
    let mut rows = defs(ui, id, p::ROW_DEFINITIONS);
    // `SharedSizeGroup` tracks in a `Grid.IsSharedSizeScope`.
    let scope = if cols.iter().chain(&rows).any(|d| d.group != 0) {
        shared_size_scope(ui, id)
    } else {
        None
    };
    let col_pixels = shared_defs(&mut cols, scope);
    let row_pixels = shared_defs(&mut rows, scope);
    let cs = f(ui, id, p::COLUMN_SPACING);
    let rsp = f(ui, id, p::ROW_SPACING);
    let cs = if cs.is_finite() { cs } else { 0.0 };
    let rsp = if rsp.is_finite() { rsp } else { 0.0 };
    let children = visible_children(ui, id);
    let cells: Vec<(NodeId, (usize, usize, usize, usize))> = children
        .iter()
        .map(|c| (*c, cell_of(ui, *c, rows.len(), cols.len())))
        .collect();
    if arranging {
        let col_sizes = ui.node(id).state.grid_cols.clone();
        let row_sizes = ui.node(id).state.grid_rows.clone();
        let col_sizes = if col_sizes.len() == cols.len() {
            resolve_final(&cols, &col_sizes, size.width, cs)
        } else {
            vec![size.width / cols.len() as f64; cols.len()]
        };
        let row_sizes = if row_sizes.len() == rows.len() {
            resolve_final(&rows, &row_sizes, size.height, rsp)
        } else {
            vec![size.height / rows.len() as f64; rows.len()]
        };
        let col_pos = positions(&col_sizes, cs);
        let row_pos = positions(&row_sizes, rsp);
        ui.node_mut(id).state.grid_offsets = (col_pos.clone(), row_pos.clone());
        for (c, (r, col, rs, csn)) in cells {
            let x = col_pos[col];
            let y = row_pos[r];
            let w: f64 = col_sizes[col..col + csn].iter().sum::<f64>() + cs * (csn - 1) as f64;
            let h: f64 = row_sizes[r..r + rs].iter().sum::<f64>() + rsp * (rs - 1) as f64;
            arrange(ui, c, Rect::new(x, y, w, h));
        }
        return size;
    }
    // Measure: auto/pixel tracks first, then star tracks with the remainder.
    let inf_w = !size.width.is_finite();
    let inf_h = !size.height.is_finite();
    let mut col_content = vec![0.0f64; cols.len()];
    let mut row_content = vec![0.0f64; rows.len()];
    let px = |d: &GridLength| d.unit == GridUnit::Pixel;
    // Pass 1: children not spanning star tracks in the measured dimension.
    let mut deferred: Vec<(NodeId, (usize, usize, usize, usize))> = Vec::new();
    for &(c, (r, col, rs, csn)) in &cells {
        let col_star = cols[col..col + csn]
            .iter()
            .any(|d| d.unit == GridUnit::Star)
            && !inf_w;
        let row_star = rows[r..r + rs].iter().any(|d| d.unit == GridUnit::Star) && !inf_h;
        if col_star || row_star {
            deferred.push((c, (r, col, rs, csn)));
            continue;
        }
        let w = if cols[col..col + csn].iter().all(px) {
            cols[col..col + csn].iter().map(|d| d.value).sum::<f64>() + cs * (csn - 1) as f64
        } else {
            INF
        };
        let h = if rows[r..r + rs].iter().all(px) {
            rows[r..r + rs].iter().map(|d| d.value).sum::<f64>() + rsp * (rs - 1) as f64
        } else {
            INF
        };
        let d = measure(ui, c, Size::new(w, h));
        if csn == 1 {
            col_content[col] = col_content[col].max(d.width);
        } else {
            spread(
                &mut col_content[col..col + csn],
                &cols[col..col + csn],
                d.width - cs * (csn - 1) as f64,
            );
        }
        if rs == 1 {
            row_content[r] = row_content[r].max(d.height);
        } else {
            spread(
                &mut row_content[r..r + rs],
                &rows[r..r + rs],
                d.height - rsp * (rs - 1) as f64,
            );
        }
    }
    // Children that only span star rows size their (auto/pixel) columns like
    // pass 1 children, so measure them before resolving the star columns.
    let col_is_star = |col: usize, csn: usize| {
        cols[col..col + csn]
            .iter()
            .any(|d| d.unit == GridUnit::Star)
            && !inf_w
    };
    deferred.sort_by_key(|&(_, (_, col, _, csn))| col_is_star(col, csn));
    let mut col_sizes = resolve_tracks(&cols, &col_content, &col_content, size.width, cs);
    let mut resolved_for_stars = false;
    // Pass 2: star-spanning children measured with resolved column sizes.
    for &(c, (r, col, rs, csn)) in &deferred {
        let star_cols = col_is_star(col, csn);
        if star_cols && !resolved_for_stars {
            col_sizes = resolve_tracks(&cols, &col_content, &col_content, size.width, cs);
            resolved_for_stars = true;
        }
        let w = if star_cols {
            let w = col_sizes[col..col + csn].iter().sum::<f64>() + cs * (csn - 1) as f64;
            if cols[col..col + csn]
                .iter()
                .any(|d| d.unit == GridUnit::Auto)
            {
                w.max(0.0)
            } else {
                w
            }
        } else if cols[col..col + csn].iter().all(px) {
            cols[col..col + csn].iter().map(|d| d.value).sum::<f64>() + cs * (csn - 1) as f64
        } else {
            INF
        };
        let row_all_px = rows[r..r + rs].iter().all(px);
        let h = if row_all_px {
            rows[r..r + rs].iter().map(|d| d.value).sum::<f64>() + rsp * (rs - 1) as f64
        } else if rows[r..r + rs].iter().any(|d| d.unit == GridUnit::Star) && !inf_h {
            size.height
        } else {
            INF
        };
        let d = measure(ui, c, Size::new(w, h));
        if csn == 1 {
            col_content[col] = col_content[col].max(d.width);
        } else if !star_cols {
            spread(
                &mut col_content[col..col + csn],
                &cols[col..col + csn],
                d.width - cs * (csn - 1) as f64,
            );
        }
        if rs == 1 {
            row_content[r] = row_content[r].max(d.height);
        } else {
            spread(
                &mut row_content[r..r + rs],
                &rows[r..r + rs],
                d.height - rsp * (rs - 1) as f64,
            );
        }
    }
    share_sizes(ui, id, scope, &cols, &col_pixels, false, &mut col_content);
    share_sizes(ui, id, scope, &rows, &row_pixels, true, &mut row_content);
    let row_sizes = resolve_tracks(&rows, &row_content, &row_content, size.height, rsp);
    let col_sizes = resolve_tracks(&cols, &col_content, &col_content, size.width, cs);
    // Re-measure star-row children with their final row heights.
    if !inf_h {
        for &(c, (r, col, rs, csn)) in &deferred {
            if rows[r..r + rs].iter().any(|d| d.unit == GridUnit::Star) {
                let w = col_sizes[col..col + csn].iter().sum::<f64>() + cs * (csn - 1) as f64;
                let h = row_sizes[r..r + rs].iter().sum::<f64>() + rsp * (rs - 1) as f64;
                measure(ui, c, Size::new(w, h));
            }
        }
    }
    // Remember content sizes for arrange.
    ui.node_mut(id).state.grid_cols = col_content.clone();
    ui.node_mut(id).state.grid_rows = row_content.clone();
    // Desired: content-based sizes (stars at their content requirement).
    let desired_cols = resolve_tracks(&cols, &col_content, &col_content, INF, cs);
    let desired_rows = resolve_tracks(&rows, &row_content, &row_content, INF, rsp);
    let w = desired_cols.iter().sum::<f64>() + cs * (cols.len() - 1) as f64;
    let h = desired_rows.iter().sum::<f64>() + rsp * (rows.len() - 1) as f64;
    let _ = (col_sizes, row_sizes);
    Size::new(w, h)
}

fn spread(content: &mut [f64], defs: &[GridLength], total: f64) {
    let current: f64 = content.iter().sum();
    if total <= current {
        return;
    }
    let extra = total - current;
    let autos: Vec<usize> = (0..defs.len())
        .filter(|i| defs[*i].unit != GridUnit::Pixel)
        .collect();
    if autos.is_empty() {
        return;
    }
    for i in &autos {
        content[*i] += extra / autos.len() as f64;
    }
}

fn resolve_final(defs: &[GridLength], content: &[f64], available: f64, spacing: f64) -> Vec<f64> {
    let mut sizes = resolve_tracks(defs, content, content, available, spacing);
    if rounding() && available.is_finite() {
        let total = available - spacing * defs.len().saturating_sub(1) as f64;
        round_tracks(defs, content, &mut sizes, total);
    }
    sizes
}

/// Avalonia's `Grid.SetFinalSize` layout rounding: each track to the
/// nearest device pixel, then a pixel at a time back toward `total`, the
/// tracks rounded furthest first, never below a track's minimum (a pixel
/// track's own size, an auto track's content). Tracks that cannot shrink
/// keep the rounded total over `total`, as Avalonia's do.
fn round_tracks(defs: &[GridLength], content: &[f64], sizes: &mut [f64], total: f64) {
    let scale = SCALE.with(|s| s.get());
    let errors: Vec<f64> = sizes
        .iter_mut()
        .map(|s| {
            let r = round(*s);
            let e = r - *s;
            *s = r;
            e
        })
        .collect();
    let taken: f64 = sizes.iter().sum();
    if (taken - total).abs() < 1e-9 * taken.abs().max(1.0) {
        return;
    }
    let min_of = |i: usize| {
        let d = &defs[i];
        match d.unit {
            GridUnit::Pixel => d.value.clamp(d.min, d.max),
            GridUnit::Auto => content.get(i).copied().unwrap_or(0.0).clamp(d.min, d.max),
            GridUnit::Star => d.min,
        }
    };
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| errors[*a].total_cmp(&errors[*b]));
    let step = 1.0 / scale;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9 * a.abs().max(1.0);
    let mut adjusted = taken;
    if taken > total {
        for &i in order.iter().rev() {
            if adjusted <= total || close(adjusted, total) {
                break;
            }
            let next = (sizes[i] - step).max(min_of(i));
            if next < sizes[i] {
                adjusted -= step;
            }
            sizes[i] = next;
        }
    } else {
        for &i in &order {
            if adjusted >= total || close(adjusted, total) {
                break;
            }
            let next = (sizes[i] + step).max(min_of(i));
            if next > sizes[i] {
                adjusted += step;
            }
            sizes[i] = next;
        }
    }
}

fn positions(sizes: &[f64], spacing: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut x = 0.0;
    for s in sizes {
        out.push(x);
        x += s + spacing;
    }
    out
}

// ----- wrap / uniform ---------------------------------------------------------------

/// `id`'s `RenderTransform` about its `RenderTransformOrigin`, mapping its
/// own space to its parent's (before the offset of its bounds), as drawn.
pub fn render_transform(ui: &Ui, id: NodeId) -> Option<crate::geom::Matrix> {
    use crate::geom::Matrix;
    let size = ui.node(id).bounds.size();
    // Avalonia's mirror for `FlowDirection`, before the render transform.
    let mirror = has_mirror_transform(ui, id)
        .then(|| Matrix::scale(-1.0, 1.0).then(&Matrix::translation(size.width, 0.0)));
    let render = match ui.get(id, p::RENDER_TRANSFORM) {
        Value::Transform(t) => {
            let o = render_origin(ui, id, size);
            Some(
                Matrix::translation(-o.x, -o.y)
                    .then(&t.matrix())
                    .then(&Matrix::translation(o.x, o.y)),
            )
        }
        _ => None,
    };
    match (mirror, render) {
        (Some(m), Some(r)) => Some(m.then(&r)),
        (m, r) => m.or(r),
    }
}

/// Avalonia's `BypassFlowDirectionPolicies`: top levels, overlay layers,
/// text blocks and images are never mirrored themselves.
pub fn bypasses_flow_direction(ui: &Ui, id: NodeId) -> bool {
    ui.node(id).is_root
        || matches!(
            ui.kind(id),
            Kind::Window | Kind::OverlayLayer | Kind::TextBlock | Kind::Image
        )
}

/// Whether `id` lays out right to left in its window: `FlowDirection` is
/// RightToLeft and it does not bypass the policy.
pub fn is_right_to_left(ui: &Ui, id: NodeId) -> bool {
    ui.get_i64(id, p::FLOW_DIRECTION) == 1 && !bypasses_flow_direction(ui, id)
}

/// Avalonia's `HasMirrorTransform`: drawn mirrored when it lays out in
/// the other direction from its parent.
pub fn has_mirror_transform(ui: &Ui, id: NodeId) -> bool {
    let parent = if ui.node(id).is_root {
        None
    } else {
        ui.parent(id)
    };
    is_right_to_left(ui, id) != parent.is_some_and(|p| is_right_to_left(ui, p))
}

/// `TextAlignment` resolved to Left (0), Center (1) or Right (2) by the
/// control's `FlowDirection`: Start, End and Justify follow the paragraph
/// direction, DetectFromContent the text's first strong character.
pub fn text_alignment(ui: &Ui, id: NodeId, text: &str) -> i64 {
    let rtl = ui.get_i64(id, p::FLOW_DIRECTION) == 1;
    match ui.get_i64(id, p::TEXT_ALIGNMENT) {
        a @ 0..=2 => a,
        4 => {
            if rtl {
                0
            } else {
                2
            }
        }
        5 => {
            if text::starts_right_to_left(text) {
                2
            } else {
                0
            }
        }
        _ => {
            if rtl {
                2
            } else {
                0
            }
        }
    }
}

/// `RenderTransformOrigin` in pixels for a control of `size`: Avalonia's
/// `RelativePoint` ("50%,50%" is relative, "10,10" absolute; the centre
/// when unset). Points set by the core itself are relative.
pub fn render_origin(ui: &Ui, id: NodeId, size: Size) -> Point {
    match ui.get(id, p::RENDER_TRANSFORM_ORIGIN) {
        Value::Point(pt) => Point::new(pt.x * size.width, pt.y * size.height),
        Value::Str(s) => {
            let parts: Vec<&str> = s
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .collect();
            let parse = |t: &str| t.trim_end_matches('%').trim().parse::<f64>().ok();
            match parts.as_slice() {
                [x, y] if x.ends_with('%') && y.ends_with('%') => match (parse(x), parse(y)) {
                    (Some(a), Some(b)) => {
                        Point::new(a / 100.0 * size.width, b / 100.0 * size.height)
                    }
                    _ => Point::new(size.width / 2.0, size.height / 2.0),
                },
                [x, y] => match (parse(x), parse(y)) {
                    (Some(a), Some(b)) => Point::new(a, b),
                    _ => Point::new(size.width / 2.0, size.height / 2.0),
                },
                _ => Point::new(size.width / 2.0, size.height / 2.0),
            }
        }
        _ => Point::new(size.width / 2.0, size.height / 2.0),
    }
}

/// How a `LayoutTransformControl` maps its child's space to its own: the
/// transform, its transformed bounds moved to the origin.
pub fn layout_transform_children(ui: &Ui, id: NodeId) -> Option<crate::geom::Matrix> {
    let m = layout_transform(ui, id);
    if m.is_identity() {
        return None;
    }
    let child = ui
        .children(id)
        .first()
        .map(|c| ui.node(*c).bounds)
        .unwrap_or_default();
    let bb = m.transform_rect(&Rect::from_size(child.size()));
    Some(m.then(&crate::geom::Matrix::translation(-bb.x, -bb.y)))
}

/// The scale `id` is drawn at in its window (Avalonia's popup
/// `InheritsTransform` uses the X scale for both axes).
pub fn accumulated_scale(ui: &Ui, id: NodeId) -> f64 {
    let mut m = crate::geom::Matrix::IDENTITY;
    let mut cur = Some(id);
    while let Some(n) = cur {
        if ui.node(n).is_root {
            break;
        }
        if let Some(r) = render_transform(ui, n) {
            m = m.then(&r);
        }
        if let Some(parent) = ui.parent(n) {
            if ui.kind(parent) == Kind::LayoutTransform {
                m = m.then(&layout_transform(ui, parent));
            }
        }
        cur = ui.parent(n);
    }
    (m.m11 * m.m11 + m.m12 * m.m12).sqrt()
}

/// `LayoutTransformControl.LayoutTransform` as a matrix (identity if unset).
pub fn layout_transform(ui: &Ui, id: NodeId) -> crate::geom::Matrix {
    match ui.get(id, p::LAYOUT_TRANSFORM) {
        Value::Transform(t) => crate::geom::Matrix {
            dx: 0.0,
            dy: 0.0,
            ..t.matrix()
        },
        _ => crate::geom::Matrix::IDENTITY,
    }
}

/// The child's size before `m` for a final size `size`, when `m` keeps axes
/// aligned (scales, quarter turns); `None` otherwise.
fn child_space(m: &crate::geom::Matrix, size: Size) -> Option<Size> {
    let aligned =
        (m.m12.abs() < 1e-9 && m.m21.abs() < 1e-9) || (m.m11.abs() < 1e-9 && m.m22.abs() < 1e-9);
    if !aligned || !size.width.is_finite() || !size.height.is_finite() {
        return None;
    }
    let inv = m.invert()?;
    Some(inv.transform_rect(&Rect::from_size(size)).size())
}

/// Measures a `LayoutTransformControl`: the child in its own space, the
/// result as the bounds of the transformed child.
fn measure_layout_transform(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let m = layout_transform(ui, id);
    let inner = child_space(&m, avail).unwrap_or(Size::new(INF, INF));
    let mut out = Size::default();
    for c in visible_children(ui, id) {
        let d = measure(ui, c, inner);
        let r = m.transform_rect(&Rect::from_size(d));
        out.width = out.width.max(r.width);
        out.height = out.height.max(r.height);
    }
    out
}

/// A flex item's basis: `Flex.Basis` as pixels, a percentage of the main
/// extent, or `None` for auto (the desired size).
fn flex_basis(ui: &Ui, c: NodeId, limit: f64) -> Option<f64> {
    match ui.get(c, p::FLEX_BASIS) {
        Value::Double(v) if v.is_finite() => Some(v),
        Value::Int(v) => Some(v as f64),
        Value::Str(s) => {
            let s = s.trim();
            if let Some(pct) = s.strip_suffix('%') {
                let v: f64 = pct.trim().parse().ok()?;
                limit.is_finite().then(|| limit * v / 100.0)
            } else {
                s.parse().ok()
            }
        }
        _ => None,
    }
}

/// `FlexPanel`: CSS flexbox layout (direction, wrap, justify-content,
/// align-items/-content, per-item order, grow, shrink, basis, align-self).
fn flex(ui: &mut Ui, id: NodeId, size: Size, arranging: bool) -> Size {
    let direction = ui.get_i64(id, p::DIRECTION);
    let horizontal = direction < 2;
    let reverse = direction == 1 || direction == 3;
    let wrap_mode = ui.get_i64(id, p::WRAP);
    let justify = ui.get_i64(id, p::JUSTIFY_CONTENT);
    let align_items = ui.get_i64(id, p::ALIGN_ITEMS);
    let align_content = ui.get_i64(id, p::ALIGN_CONTENT);
    let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
    let col_gap = finite(f(ui, id, p::COLUMN_SPACING));
    let row_gap = finite(f(ui, id, p::ROW_SPACING));
    let (main_gap, cross_gap) = if horizontal {
        (col_gap, row_gap)
    } else {
        (row_gap, col_gap)
    };
    let (main_limit, cross_limit) = if horizontal {
        (size.width, size.height)
    } else {
        (size.height, size.width)
    };
    let mut children = visible_children(ui, id);
    children.sort_by_key(|c| ui.get_i64(*c, p::FLEX_ORDER));
    // (node, base main, cross, grow, shrink)
    let mut items: Vec<(NodeId, f64, f64, f64, f64)> = Vec::new();
    for c in children {
        let avail = if horizontal {
            Size::new(INF, size.height)
        } else {
            Size::new(size.width, INF)
        };
        let d = if arranging {
            desired(ui, c)
        } else {
            measure(ui, c, avail)
        };
        let (m, x) = if horizontal {
            (d.width, d.height)
        } else {
            (d.height, d.width)
        };
        let base = flex_basis(ui, c, main_limit).unwrap_or(m);
        let grow = finite(f(ui, c, p::FLEX_GROW)).max(0.0);
        let shrink = finite(f(ui, c, p::FLEX_SHRINK)).max(0.0);
        items.push((c, base, x, grow, shrink));
    }
    // Break into lines.
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut used = 0.0;
    for (i, it) in items.iter().enumerate() {
        let add = if cur.is_empty() {
            it.1
        } else {
            it.1 + main_gap
        };
        if wrap_mode != 0 && !cur.is_empty() && used + add > main_limit + 0.01 {
            lines.push(std::mem::take(&mut cur));
            used = it.1;
        } else {
            used += add;
        }
        cur.push(i);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    let line_main = |line: &[usize]| -> f64 {
        line.iter().map(|i| items[*i].1).sum::<f64>()
            + main_gap * line.len().saturating_sub(1) as f64
    };
    let line_cross =
        |line: &[usize]| -> f64 { line.iter().map(|i| items[*i].2).fold(0.0, f64::max) };
    if !arranging {
        let main = lines.iter().map(|l| line_main(l)).fold(0.0, f64::max);
        let cross = lines.iter().map(|l| line_cross(l)).sum::<f64>()
            + cross_gap * lines.len().saturating_sub(1) as f64;
        return if horizontal {
            Size::new(main, cross)
        } else {
            Size::new(cross, main)
        };
    }
    // Cross placement of lines (align-content).
    let mut crosses: Vec<f64> = lines.iter().map(|l| line_cross(l)).collect();
    if lines.len() == 1 && wrap_mode == 0 {
        crosses[0] = cross_limit;
    }
    let total_cross: f64 =
        crosses.iter().sum::<f64>() + cross_gap * lines.len().saturating_sub(1) as f64;
    let free_cross = (cross_limit - total_cross).max(0.0);
    let n = lines.len() as f64;
    let (mut cross_pos, cross_between) = match align_content {
        1 => (free_cross, 0.0),
        2 => (free_cross / 2.0, 0.0),
        4 if n > 1.0 => (0.0, free_cross / (n - 1.0)),
        5 => (free_cross / n / 2.0, free_cross / n),
        6 => (free_cross / (n + 1.0), free_cross / (n + 1.0)),
        _ => (0.0, 0.0),
    };
    if align_content == 3 && free_cross > 0.0 && !(lines.len() == 1 && wrap_mode == 0) {
        let extra = free_cross / n;
        for c in &mut crosses {
            *c += extra;
        }
    }
    let mut order: Vec<usize> = (0..lines.len()).collect();
    if wrap_mode == 2 {
        order.reverse();
        cross_pos = cross_limit - cross_pos;
    }
    for li in order {
        let line = &lines[li];
        let lc = crosses[li];
        let line_start = if wrap_mode == 2 {
            cross_pos - lc
        } else {
            cross_pos
        };
        // Main sizes after grow/shrink.
        let mut sizes: Vec<f64> = line.iter().map(|i| items[*i].1).collect();
        let free = main_limit - line_main(line);
        if free.is_finite() {
            if free > 0.0 {
                let grow: f64 = line.iter().map(|i| items[*i].3).sum();
                if grow > 0.0 {
                    for (k, i) in line.iter().enumerate() {
                        sizes[k] += free * items[*i].3 / grow;
                    }
                }
            } else if free < 0.0 {
                let weight: f64 = line.iter().map(|i| items[*i].4 * items[*i].1).sum();
                if weight > 0.0 {
                    for (k, i) in line.iter().enumerate() {
                        let w = items[*i].4 * items[*i].1 / weight;
                        sizes[k] = (sizes[k] + free * w).max(0.0);
                    }
                }
            }
        }
        let used: f64 = sizes.iter().sum::<f64>() + main_gap * line.len().saturating_sub(1) as f64;
        let free_main = if main_limit.is_finite() {
            (main_limit - used).max(0.0)
        } else {
            0.0
        };
        let count = line.len() as f64;
        let (mut pos, between) = match justify {
            1 => (free_main, 0.0),
            2 => (free_main / 2.0, 0.0),
            3 if count > 1.0 => (0.0, free_main / (count - 1.0)),
            4 => (free_main / count / 2.0, free_main / count),
            5 => (free_main / (count + 1.0), free_main / (count + 1.0)),
            _ => (0.0, 0.0),
        };
        for (k, i) in line.iter().enumerate() {
            let (c, _, x, _, _) = items[*i];
            let align = match ui.get(c, p::FLEX_ALIGN_SELF).as_i64() {
                Some(a) if a >= 0 => a,
                _ => align_items,
            };
            let (cross_size, cross_off) = match align {
                1 => (x, lc - x),
                2 => (x, (lc - x) / 2.0),
                3 => (lc, 0.0),
                _ => (x, 0.0),
            };
            let main_size = sizes[k];
            let main_off = if reverse {
                main_limit - pos - main_size
            } else {
                pos
            };
            let rect = if horizontal {
                Rect::new(main_off, line_start + cross_off, main_size, cross_size)
            } else {
                Rect::new(line_start + cross_off, main_off, cross_size, main_size)
            };
            arrange(ui, c, rect);
            pos += main_size + main_gap + between;
        }
        if wrap_mode == 2 {
            cross_pos -= lc + cross_gap + cross_between;
        } else {
            cross_pos += lc + cross_gap + cross_between;
        }
    }
    size
}

fn wrap(ui: &mut Ui, id: NodeId, size: Size, arranging: bool) -> Size {
    let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
    let item_w = f(ui, id, p::ITEM_WIDTH);
    let item_h = f(ui, id, p::ITEM_HEIGHT);
    let isp = {
        let a = f(ui, id, p::ITEM_SPACING);
        if a.is_finite() {
            a
        } else {
            0.0
        }
    };
    let lsp = {
        let a = f(ui, id, p::LINE_SPACING);
        if a.is_finite() {
            a
        } else {
            0.0
        }
    };
    let children = visible_children(ui, id);
    let limit = if horizontal { size.width } else { size.height };
    let mut lines: Vec<(Vec<NodeId>, f64, f64)> = Vec::new(); // (items, main, cross)
    let mut cur: (Vec<NodeId>, f64, f64) = (Vec::new(), 0.0, 0.0);
    for c in children {
        let avail = Size::new(
            if item_w.is_finite() {
                item_w
            } else if horizontal {
                INF
            } else {
                size.width
            },
            if item_h.is_finite() {
                item_h
            } else if horizontal {
                size.height
            } else {
                INF
            },
        );
        let d = if arranging {
            desired(ui, c)
        } else {
            measure(ui, c, avail)
        };
        let d = Size::new(
            if item_w.is_finite() { item_w } else { d.width },
            if item_h.is_finite() { item_h } else { d.height },
        );
        let (m, x) = if horizontal {
            (d.width, d.height)
        } else {
            (d.height, d.width)
        };
        let add = if cur.0.is_empty() { m } else { m + isp };
        if !cur.0.is_empty() && cur.1 + add > limit + 0.01 {
            lines.push(std::mem::take(&mut cur));
            cur = (Vec::new(), 0.0, 0.0);
            cur.0.push(c);
            cur.1 = m;
            cur.2 = x;
        } else {
            cur.0.push(c);
            cur.1 += add;
            cur.2 = cur.2.max(x);
        }
    }
    if !cur.0.is_empty() {
        lines.push(cur);
    }
    if arranging {
        let mut cross = 0.0;
        let alignment = ui.get_i64(id, p::ITEMS_ALIGNMENT);
        for (items, line_main, line_cross) in &lines {
            // `ItemsAlignment`: Start, Center or End of the line.
            let mut main = match alignment {
                1 => (limit - line_main) / 2.0,
                2 => limit - line_main,
                _ => 0.0,
            };
            for c in items {
                let d = desired(ui, *c);
                let d = Size::new(
                    if item_w.is_finite() { item_w } else { d.width },
                    if item_h.is_finite() { item_h } else { d.height },
                );
                let r = if horizontal {
                    Rect::new(main, cross, d.width, *line_cross)
                } else {
                    Rect::new(cross, main, *line_cross, d.height)
                };
                arrange(ui, *c, r);
                main += if horizontal { d.width } else { d.height } + isp;
            }
            cross += line_cross + lsp;
        }
        return size;
    }
    let main = lines.iter().map(|l| l.1).fold(0.0, f64::max);
    let cross = lines.iter().map(|l| l.2).sum::<f64>() + lsp * lines.len().saturating_sub(1) as f64;
    if horizontal {
        Size::new(main, cross)
    } else {
        Size::new(cross, main)
    }
}

fn uniform(ui: &mut Ui, id: NodeId, size: Size, arranging: bool) -> Size {
    let children = visible_children(ui, id);
    let n = children.len().max(1);
    let mut rows = ui.get_i64(id, p::ROWS).max(0) as usize;
    let mut cols = ui.get_i64(id, p::COLUMNS).max(0) as usize;
    let first = ui.get_i64(id, p::FIRST_COLUMN).max(0) as usize;
    if rows == 0 && cols == 0 {
        cols = (n as f64).sqrt().ceil() as usize;
        rows = n.div_ceil(cols);
    } else if rows == 0 {
        rows = (n + first).div_ceil(cols);
    } else if cols == 0 {
        cols = (n + first).div_ceil(rows);
    }
    let cols = cols.max(1);
    let rows = rows.max(1);
    let csp = f(ui, id, p::COLUMN_SPACING).max(0.0);
    let rsp = f(ui, id, p::ROW_SPACING).max(0.0);
    if arranging {
        let cw = ((size.width - csp * (cols - 1) as f64) / cols as f64).max(0.0);
        let rh = ((size.height - rsp * (rows - 1) as f64) / rows as f64).max(0.0);
        for (i, c) in children.into_iter().enumerate() {
            let k = i + first;
            let (r, col) = (k / cols, k % cols);
            arrange(
                ui,
                c,
                Rect::new(col as f64 * (cw + csp), r as f64 * (rh + rsp), cw, rh),
            );
        }
        return size;
    }
    let cell = Size::new(
        (size.width - csp * (cols - 1) as f64) / cols as f64,
        (size.height - rsp * (rows - 1) as f64) / rows as f64,
    );
    let mut m = Size::default();
    for c in children {
        let d = measure(ui, c, cell);
        m.width = m.width.max(d.width);
        m.height = m.height.max(d.height);
    }
    Size::new(
        m.width * cols as f64 + csp * (cols - 1) as f64,
        m.height * rows as f64 + rsp * (rows - 1) as f64,
    )
}

// ----- scroll viewer ------------------------------------------------------------------

fn scroll_visibility(ui: &Ui, id: NodeId, horizontal: bool) -> i64 {
    let (own, attached) = if horizontal {
        (
            p::HORIZONTAL_SCROLL_BAR_VISIBILITY,
            p::SV_HORIZONTAL_SCROLL_BAR_VISIBILITY,
        )
    } else {
        (
            p::VERTICAL_SCROLL_BAR_VISIBILITY,
            p::SV_VERTICAL_SCROLL_BAR_VISIBILITY,
        )
    };
    if !ui.has_local(id, own) {
        // The attached property on the templated parent (ListBox etc.) wins.
        if let Some(tp) = ui.node(id).templated_parent {
            if let Some(v) = ui.get_set_value(tp, attached).and_then(|v| v.as_i64()) {
                return v;
            }
        }
        if let Some(v) = ui.get_set_value(id, attached).and_then(|v| v.as_i64()) {
            return v;
        }
    }
    ui.get_i64(id, own)
}

fn measure_scroll(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let h_vis = scroll_visibility(ui, id, true);
    let v_vis = scroll_visibility(ui, id, false);
    let pad = padding(ui, id).add(border(ui, id));
    let inner = avail.deflate(pad);
    let child_avail = Size::new(
        if h_vis == 0 { inner.width } else { INF },
        if v_vis == 0 { inner.height } else { INF },
    );
    let mut extent = Size::default();
    for c in visible_children(ui, id) {
        let d = measure(ui, c, child_avail);
        extent.width = extent.width.max(d.width);
        extent.height = extent.height.max(d.height);
    }
    ui.node_mut(id).state.extent = extent;
    Size::new(
        extent.width.min(inner.width),
        extent.height.min(inner.height),
    )
    .inflate(pad)
}

fn arrange_scroll(ui: &mut Ui, id: NodeId, size: Size) {
    let h_vis = scroll_visibility(ui, id, true);
    let v_vis = scroll_visibility(ui, id, false);
    let pad = padding(ui, id).add(border(ui, id));
    let viewport = size.deflate(pad);
    let extent = ui.node(id).state.extent;
    let mut offset = ui.node(id).state.offset;
    let max_x = (extent.width - viewport.width).max(0.0);
    let max_y = (extent.height - viewport.height).max(0.0);
    offset.x = if h_vis == 0 {
        0.0
    } else {
        offset.x.clamp(0.0, max_x)
    };
    offset.y = if v_vis == 0 {
        0.0
    } else {
        offset.y.clamp(0.0, max_y)
    };
    let child_size = Size::new(
        if h_vis == 0 {
            viewport.width
        } else {
            extent.width.max(viewport.width)
        },
        if v_vis == 0 {
            viewport.height
        } else {
            extent.height.max(viewport.height)
        },
    );
    let place = |ui: &mut Ui, offset: Point| {
        for c in visible_children(ui, id) {
            arrange(
                ui,
                c,
                Rect::new(
                    pad.left - offset.x,
                    pad.top - offset.y,
                    child_size.width,
                    child_size.height,
                ),
            );
        }
    };
    place(ui, offset);
    // Scroll anchoring: keep the anchor where it was in the viewport when
    // content above it changes size (not at the start, as in Avalonia).
    if let Some((anchor, before)) = ui.node(id).state.anchor {
        if ui.exists(anchor) && ui.is_ancestor_or_self(id, anchor) && offset != Point::default() {
            let r = relative_bounds(ui, anchor, id);
            let now = Point::new(r.x + offset.x - pad.left, r.y + offset.y - pad.top);
            let (dx, dy) = (now.x - before.x, now.y - before.y);
            if dx != 0.0 || dy != 0.0 {
                let adjusted = Point::new(
                    if h_vis == 0 {
                        0.0
                    } else {
                        (offset.x + dx).clamp(0.0, max_x)
                    },
                    if v_vis == 0 {
                        0.0
                    } else {
                        (offset.y + dy).clamp(0.0, max_y)
                    },
                );
                if adjusted != offset {
                    offset = adjusted;
                    place(ui, offset);
                }
            }
        }
    }
    choose_anchor(ui, id, pad, offset, viewport);
    let st = &mut ui.node_mut(id).state;
    let changed = st.offset != offset || st.viewport != viewport;
    st.offset = offset;
    st.viewport = viewport;
    if changed {
        ui.set(id, p::OFFSET, Value::Point(offset));
        ui.set(id, p::VIEWPORT, Value::Size(viewport));
        ui.raise(
            id,
            "ScrollChanged",
            EventArgs::Scroll {
                offset,
                extent,
                viewport,
            },
        );
    }
    if !ui.get(id, p::EXTENT).same(&Value::Size(extent)) {
        ui.set(id, p::EXTENT, Value::Size(extent));
    }
}

/// Picks the registered anchor candidate nearest the top of the viewport
/// and remembers where it is in the content.
fn choose_anchor(ui: &mut Ui, sv: NodeId, pad: Thickness, offset: Point, viewport: Size) {
    let candidates = ui.node(sv).state.anchor_candidates.clone();
    let mut best: Option<(f64, NodeId, Point)> = None;
    for c in candidates {
        if !ui.exists(c) || c == sv || !ui.is_ancestor_or_self(sv, c) {
            continue;
        }
        let r = relative_bounds(ui, c, sv);
        let (top, left) = (r.y - pad.top, r.x - pad.left);
        let visible = top + r.height > 0.0
            && top < viewport.height
            && left + r.width > 0.0
            && left < viewport.width;
        if !visible {
            continue;
        }
        let distance = top.abs();
        if best.is_none_or(|(d, _, _)| distance < d) {
            best = Some((distance, c, Point::new(left + offset.x, top + offset.y)));
        }
    }
    ui.node_mut(sv).state.anchor = best.map(|(_, c, at)| (c, at));
}

/// `ScrollViewer.RegisterAnchorCandidate` / `UnregisterAnchorCandidate`.
pub fn set_anchor_candidate(ui: &mut Ui, sv: NodeId, element: NodeId, add: bool) {
    let st = &mut ui.node_mut(sv).state;
    st.anchor_candidates.retain(|c| *c != element);
    if add {
        st.anchor_candidates.push(element);
    } else if st.anchor.is_some_and(|(a, _)| a == element) {
        st.anchor = None;
    }
}

/// Scrolls `sv` by `delta` (logical px); returns true if the offset changed.
pub fn scroll_by(ui: &mut Ui, sv: NodeId, delta: Point) -> bool {
    let st = &ui.node(sv).state;
    let max_x = (st.extent.width - st.viewport.width).max(0.0);
    let max_y = (st.extent.height - st.viewport.height).max(0.0);
    let old = st.offset;
    let new = Point::new(
        (old.x + delta.x).clamp(0.0, max_x),
        (old.y + delta.y).clamp(0.0, max_y),
    );
    if new == old {
        return false;
    }
    set_scroll_offset(ui, sv, new);
    true
}

/// `scroll_by`, then moved to the scroll viewer's snap points
/// (`Horizontal/VerticalSnapPointsType` and `...Alignment`).
pub fn scroll_by_snapped(ui: &mut Ui, sv: NodeId, delta: Point) -> bool {
    let old = ui.node(sv).state.offset;
    let mut target = Point::new(old.x + delta.x, old.y + delta.y);
    for vertical in [false, true] {
        let (ty, d) = if vertical {
            (ui.get_i64(sv, p::VERTICAL_SNAP_POINTS_TYPE), delta.y)
        } else {
            (ui.get_i64(sv, p::HORIZONTAL_SNAP_POINTS_TYPE), delta.x)
        };
        if ty == 0 || d == 0.0 {
            continue;
        }
        let points = snap_points(ui, sv, vertical);
        let (from, to) = if vertical {
            (old.y, target.y)
        } else {
            (old.x, target.x)
        };
        let snapped = if ty == 2 {
            // MandatorySingle: the next point in the scroll direction.
            if d > 0.0 {
                points.iter().copied().find(|p| *p > from + 0.5)
            } else {
                points.iter().rev().copied().find(|p| *p < from - 0.5)
            }
        } else {
            // Mandatory: the nearest point.
            points
                .iter()
                .copied()
                .min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs()))
        };
        if let Some(s) = snapped {
            if vertical {
                target.y = s;
            } else {
                target.x = s;
            }
        }
    }
    scroll_by(ui, sv, Point::new(target.x - old.x, target.y - old.y))
}

/// The offsets the content of `sv` snaps to: the edges (by
/// `SnapPointsAlignment`) of the children of its items panel, or of its
/// first child repeated when the panel's snap points are regular.
fn snap_points(ui: &Ui, sv: NodeId, vertical: bool) -> Vec<f64> {
    // The panel: down through single-child wrappers.
    let mut panel = ui.children(sv).first().copied();
    while let Some(c) = panel {
        let kids = ui.children(c);
        if kids.len() == 1 && !ui.kind(c).is_panel() {
            panel = Some(kids[0]);
        } else {
            break;
        }
    }
    let Some(panel) = panel else {
        return Vec::new();
    };
    let offset = ui.node(sv).state.offset;
    let viewport = ui.node(sv).state.viewport;
    let (alignment, vp, off) = if vertical {
        (
            ui.get_i64(sv, p::VERTICAL_SNAP_POINTS_ALIGNMENT),
            viewport.height,
            offset.y,
        )
    } else {
        (
            ui.get_i64(sv, p::HORIZONTAL_SNAP_POINTS_ALIGNMENT),
            viewport.width,
            offset.x,
        )
    };
    let point = |r: Rect| -> f64 {
        let (start, len) = if vertical {
            (r.y + off, r.height)
        } else {
            (r.x + off, r.width)
        };
        match alignment {
            1 => start + len / 2.0 - vp / 2.0,
            2 => start + len - vp,
            _ => start,
        }
    };
    let children: Vec<NodeId> = ui.children(panel).to_vec();
    let regular = if vertical {
        ui.get_bool(panel, p::ARE_VERTICAL_SNAP_POINTS_REGULAR)
    } else {
        ui.get_bool(panel, p::ARE_HORIZONTAL_SNAP_POINTS_REGULAR)
    };
    let mut points: Vec<f64> = if regular && !children.is_empty() {
        let first = relative_bounds(ui, children[0], sv);
        let step = if vertical { first.height } else { first.width };
        let base = point(first);
        (0..children.len())
            .map(|i| base + i as f64 * step)
            .collect()
    } else {
        children
            .iter()
            .map(|c| point(relative_bounds(ui, *c, sv)))
            .collect()
    };
    points.retain(|p| p.is_finite());
    points.sort_by(f64::total_cmp);
    points
}

pub fn set_scroll_offset(ui: &mut Ui, sv: NodeId, offset: Point) {
    ui.node_mut(sv).state.offset = offset;
    ui.node_mut(sv).arrange_valid = false;
    ui.invalidate_arrange(sv);
}

/// Scrolls the nearest scroll viewer so that `target` is visible.
pub fn bring_into_view(ui: &mut Ui, target: NodeId) {
    let mut cur = ui.parent(target);
    while let Some(c) = cur {
        if ui.kind(c) == Kind::ScrollViewer {
            let r = relative_bounds(ui, target, c);
            let st = &ui.node(c).state;
            let mut off = st.offset;
            let vp = st.viewport;
            let top = r.y + off.y;
            let bottom = top + r.height;
            if top < off.y {
                off.y = top;
            } else if bottom > off.y + vp.height {
                off.y = bottom - vp.height;
            }
            let left = r.x + off.x;
            let right = left + r.width;
            if left < off.x {
                off.x = left;
            } else if right > off.x + vp.width {
                off.x = (right - vp.width).max(0.0);
            }
            if off != st.offset {
                set_scroll_offset(ui, c, off);
            }
            return;
        }
        cur = ui.parent(c);
    }
}

// ----- other kinds -----------------------------------------------------------------

fn measure_image(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let Value::Image(img) = ui.get(id, p::SOURCE) else {
        return Size::default();
    };
    let natural = Size::new(img.width as f64, img.height as f64);
    let (sx, sy) = stretch_scale(ui.get_i64(id, p::STRETCH), natural, avail);
    let (sx, sy) = stretch_direction(ui.get_i64(id, p::STRETCH_DIRECTION), sx, sy);
    Size::new(natural.width * sx, natural.height * sy)
}

/// `StretchDirection`: UpOnly (0) never shrinks, DownOnly (1) never grows,
/// Both (2) does either.
pub fn stretch_direction(direction: i64, sx: f64, sy: f64) -> (f64, f64) {
    match direction {
        0 => (sx.max(1.0), sy.max(1.0)),
        1 => (sx.min(1.0), sy.min(1.0)),
        _ => (sx, sy),
    }
}

pub fn stretch_scale(stretch: i64, natural: Size, avail: Size) -> (f64, f64) {
    if natural.width <= 0.0 || natural.height <= 0.0 {
        return (1.0, 1.0);
    }
    let sx = avail.width / natural.width;
    let sy = avail.height / natural.height;
    let (wf, hf) = (avail.width.is_finite(), avail.height.is_finite());
    match stretch {
        0 => (1.0, 1.0),
        1 => (if wf { sx } else { 1.0 }, if hf { sy } else { 1.0 }),
        3 => {
            let s = match (wf, hf) {
                (true, true) => sx.max(sy),
                (true, false) => sx,
                (false, true) => sy,
                _ => 1.0,
            };
            (s, s)
        }
        _ => {
            let s = match (wf, hf) {
                (true, true) => sx.min(sy),
                (true, false) => sx,
                (false, true) => sy,
                _ => 1.0,
            };
            (s, s)
        }
    }
}

fn viewbox_scale(ui: &Ui, id: NodeId, child: Size, avail: Size) -> (f64, f64) {
    let stretch = ui
        .get_set_value(id, p::STRETCH)
        .and_then(|v| v.as_i64())
        .unwrap_or(2);
    let (sx, sy) = stretch_scale(stretch, child, avail);
    stretch_direction(ui.get_i64(id, p::STRETCH_DIRECTION), sx, sy)
}

/// Whether a shape has a geometry to draw: a Path needs its `Data`.
fn has_geometry(ui: &Ui, id: NodeId) -> bool {
    ui.kind(id) != Kind::Path || matches!(ui.get(id, p::DATA), Value::Geometry(_))
}

/// Avalonia's `Shape.CalculateSizeAndTransform`: the geometry's `bounds`
/// stretched into `avail`. Returns the size, then the scale and the offset
/// that map the geometry onto it (offset first, then scale).
pub fn shape_stretch(bounds: Rect, stretch: i64, avail: Size) -> (Size, f64, f64, Point) {
    let (shape, offset) = if stretch == 0 {
        (Size::new(bounds.right(), bounds.bottom()), Point::default())
    } else {
        (bounds.size(), Point::new(-bounds.x, -bounds.y))
    };
    let (wi, hi) = (avail.width.is_infinite(), avail.height.is_infinite());
    let dx = if wi { shape.width } else { avail.width };
    let dy = if hi { shape.height } else { avail.height };
    let mut sx = if bounds.width > 0.0 {
        dx / shape.width
    } else {
        0.0
    };
    let mut sy = if bounds.height > 0.0 {
        dy / shape.height
    } else {
        0.0
    };
    if wi {
        sx = sy;
    }
    if hi {
        sy = sx;
    }
    match stretch {
        // Uniform, UniformToFill
        2 => {
            sx = sx.min(sy);
            sy = sx;
        }
        3 => {
            sx = sx.max(sy);
            sy = sx;
        }
        // Fill
        1 => {
            if wi {
                sx = 1.0;
            }
            if hi {
                sy = 1.0;
            }
        }
        _ => {
            sx = 1.0;
            sy = 1.0;
        }
    }
    (
        Size::new(shape.width * sx, shape.height * sy),
        sx,
        sy,
        offset,
    )
}

pub fn shape_bounds(ui: &Ui, id: NodeId) -> Rect {
    match ui.kind(id) {
        Kind::Path | Kind::PathIcon => match ui.get(id, p::DATA) {
            Value::Geometry(g) => g.bounds(),
            _ => Rect::default(),
        },
        Kind::Line => {
            let a = ui.get(id, p::START_POINT);
            let b = ui.get(id, p::END_POINT);
            let a = match a {
                Value::Point(p) => p,
                _ => Point::default(),
            };
            let b = match b {
                Value::Point(p) => p,
                _ => Point::default(),
            };
            Rect::new(
                a.x.min(b.x),
                a.y.min(b.y),
                (a.x - b.x).abs(),
                (a.y - b.y).abs(),
            )
        }
        Kind::Polygon | Kind::Polyline => match ui.get(id, p::POINTS) {
            Value::Any(a) => match a.downcast_ref::<Vec<Point>>() {
                Some(pts) if !pts.is_empty() => {
                    let mut r = Rect::new(pts[0].x, pts[0].y, 0.0, 0.0);
                    for pt in pts {
                        r = r.union(&Rect::new(pt.x, pt.y, 0.0, 0.0));
                    }
                    r
                }
                _ => Rect::default(),
            },
            _ => Rect::default(),
        },
        _ => Rect::default(),
    }
}

fn measure_menu_item(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let top = crate::controls::menu::is_top_level(ui, id);
    let pad = padding(ui, id);
    let header = ui
        .node(id)
        .state
        .header_child
        .filter(|c| ui.parent(*c) == Some(id));
    let d = match header {
        Some(h) => measure(ui, h, Size::new(INF, avail.height)),
        None => Size::default(),
    };
    if top {
        let pad = if pad.is_zero() {
            Thickness::new(10.0, 6.0, 10.0, 6.0)
        } else {
            pad
        };
        return d.inflate(pad);
    }
    let gesture = menu_gesture_text(ui, id);
    let gw = if gesture.is_empty() {
        0.0
    } else {
        text::layout(&gesture, &text_style(ui, id), INF, false, Trimming::None, 0)
            .size
            .width
            + 24.0
    };
    let arrow = if items::item_count(ui, id) > 0 {
        24.0
    } else {
        0.0
    };
    Size::new(
        32.0 + d.width + gw + arrow + 12.0,
        d.height.max(20.0) + 12.0,
    )
}

pub fn menu_gesture_text(ui: &Ui, id: NodeId) -> String {
    match ui.get(id, p::INPUT_GESTURE) {
        Value::Null => String::new(),
        v => crate::input::format_gesture(&v.display_string()),
    }
}

/// Depth of a tree view item (0 for top-level items).
pub fn tree_depth(ui: &Ui, id: NodeId) -> usize {
    let mut depth = 0;
    let mut cur = ui.logical_parent(id);
    while let Some(c) = cur {
        match ui.kind(c) {
            Kind::TreeViewItem => depth += 1,
            Kind::TreeView => break,
            _ => {}
        }
        cur = ui.logical_parent(c);
    }
    depth
}

fn measure_tree_item(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let indent = 16.0 * tree_depth(ui, id) as f64 + 24.0;
    let header = ui
        .node(id)
        .state
        .header_child
        .filter(|c| ui.parent(*c) == Some(id));
    let panel = ui
        .node(id)
        .state
        .panel
        .filter(|c| ui.parent(*c) == Some(id));
    let mut w = 0.0f64;
    let mut h = 0.0f64;
    let pad = padding(ui, id);
    if let Some(hc) = header {
        let d = measure(ui, hc, Size::new((avail.width - indent).max(0.0), INF));
        w = d.width + indent + pad.horizontal();
        h = (d.height + pad.vertical()).max(28.0);
    }
    if let Some(pnl) = panel {
        if ui.get_bool(id, p::IS_EXPANDED) {
            let d = measure(ui, pnl, Size::new(avail.width, INF));
            w = w.max(d.width);
            h += d.height;
        }
    }
    Size::new(w, h)
}

pub fn tree_header_height(ui: &Ui, id: NodeId) -> f64 {
    let pad = padding(ui, id);
    ui.node(id)
        .state
        .header_child
        .filter(|c| ui.parent(*c) == Some(id))
        .map(|hc| (desired(ui, hc).height + pad.vertical()).max(28.0))
        .unwrap_or(28.0)
}

fn measure_table(ui: &mut Ui, id: NodeId, avail: Size) -> Size {
    let inset = padding(ui, id).add(border(ui, id));
    let inner = avail.deflate(inset);
    let width = if inner.width.is_finite() {
        inner.width
    } else {
        600.0
    };
    let widths = table::compute_widths(ui, id, width);
    let header = ui.template_part(id, "PART_Header");
    let sv = ui.template_part(id, "PART_ScrollViewer");
    let mut h = 0.0;
    if let Some(hd) = header {
        h += measure(ui, hd, Size::new(inner.width, INF)).height;
    }
    let mut body = Size::default();
    if let Some(sv) = sv {
        body = measure(ui, sv, Size::new(inner.width, (inner.height - h).max(0.0)));
    }
    Size::new(widths.iter().sum::<f64>().max(body.width), h + body.height).inflate(inset)
}

// ----- arrange --------------------------------------------------------------------

/// Arranges `id` in `slot` (parent coordinates, margin included).
pub fn arrange(ui: &mut Ui, id: NodeId, slot: Rect) {
    if !ui.exists(id) {
        return;
    }
    let prev = enter_rounding(ui, id);
    arrange_core(ui, id, slot);
    restore_rounding(prev);
}

fn arrange_core(ui: &mut Ui, id: NodeId, slot: Rect) {
    if !ui.get_bool(id, p::IS_VISIBLE) {
        let bounds = Rect::new(slot.x, slot.y, 0.0, 0.0);
        let n = ui.node(id);
        if !(n.arrange_valid && n.last_final == slot && n.bounds == bounds) {
            let n = ui.node_mut(id);
            n.bounds = bounds;
            n.arrange_valid = true;
            n.last_final = slot;
        }
        return;
    }
    {
        let n = ui.node(id);
        if n.arrange_valid && n.last_final == slot && n.measure_valid {
            return;
        }
    }
    if !ui.node(id).measure_valid {
        let avail = ui.node(id).last_available;
        let avail = if avail.width < 0.0 {
            slot.size()
        } else {
            avail
        };
        measure(ui, id, avail);
    }
    let m = margin(ui, id);
    // Avalonia's ArrangeCore. The origin starts from the unrounded margin
    // (as Avalonia's does), the size from the rounded one.
    let raw_margin = ui.get_thickness(id, p::MARGIN);
    let origin = Point::new(slot.x + raw_margin.left, slot.y + raw_margin.top);
    let mut avail = Size::new(
        (slot.width - m.horizontal()).max(0.0),
        (slot.height - m.vertical()).max(0.0),
    );
    let ha = ui.get_i64(id, p::HORIZONTAL_ALIGNMENT);
    let va = ui.get_i64(id, p::VERTICAL_ALIGNMENT);
    let desired = ui.node(id).desired;
    let mut size = avail;
    if ha != halign::STRETCH {
        size.width = size.width.min(desired.width - m.horizontal());
    }
    if va != valign::STRETCH {
        size.height = size.height.min(desired.height - m.vertical());
    }
    let size = round_up_size(min_max(ui, id).apply(size));
    avail = round_up_size(avail);
    let place = |size: Size| {
        let x = match ha {
            halign::CENTER | halign::STRETCH => origin.x + (avail.width - size.width) / 2.0,
            halign::RIGHT => origin.x + avail.width - size.width,
            _ => origin.x,
        };
        let y = match va {
            valign::CENTER | valign::STRETCH => origin.y + (avail.height - size.height) / 2.0,
            valign::BOTTOM => origin.y + avail.height - size.height,
            _ => origin.y,
        };
        Rect::new(round(x), round(y), size.width, size.height)
    };
    let bounds = place(size);
    let old_bounds = ui.node(id).bounds;
    let old_size = old_bounds.size();
    {
        let n = ui.node_mut(id);
        n.bounds = bounds;
        n.last_final = slot;
        n.arrange_valid = true;
    }
    // A control may arrange itself smaller than offered (a Viewbox): it keeps
    // that size and is aligned again. Its children are placed relative to it.
    let arranged = arrange_override(ui, id, size);
    let arranged = Size::new(
        arranged.width.min(size.width),
        arranged.height.min(size.height),
    );
    let bounds = if arranged != size {
        let b = place(arranged);
        ui.node_mut(id).bounds = b;
        b
    } else {
        bounds
    };
    if ui.bounds_bindings && old_bounds != bounds {
        ui.bounds_moved = true;
    }
    if old_size != bounds.size() {
        ui.raise(id, "SizeChanged", EventArgs::None);
        ui.render_dirty = true;
    }
}

fn arrange_children_fill(ui: &mut Ui, id: NodeId, rect: Rect) {
    for c in visible_children(ui, id) {
        arrange(ui, c, rect);
    }
}

/// Arranges a single content child honoring `Horizontal/VerticalContentAlignment`.
/// A `SplitView` without a template: the pane (`header_child`) on the
/// `PanePlacement` side, `OpenPaneLength` wide when open and
/// `CompactPaneLength` (compact modes) or nothing when closed; the content
/// beside it in the inline modes, under it in the overlay modes. Measures
/// when `arrange` is false, else arranges in `avail`.
fn split_view(ui: &mut Ui, id: NodeId, avail: Size, arrange_now: bool) -> Size {
    let inset = padding(ui, id).add(border(ui, id));
    let inner = avail.deflate(inset);
    let open = ui.get_bool(id, p::IS_PANE_OPEN);
    let mode = ui.get_i64(id, p::DISPLAY_MODE);
    let compact = matches!(mode, 1 | 3);
    let len = |prop| {
        let v = ui.get_f64(id, prop);
        if v.is_finite() {
            v.max(0.0)
        } else {
            0.0
        }
    };
    let (open_len, compact_len) = (len(p::OPEN_PANE_LENGTH), len(p::COMPACT_PANE_LENGTH));
    let closed_len = if compact { compact_len } else { 0.0 };
    let pane_len = if open { open_len } else { closed_len };
    // Space the content gives up to the pane.
    let reserved = match mode {
        0 | 1 if open => open_len,
        _ => closed_len,
    };
    let placement = ui.get_i64(id, p::PANE_PLACEMENT);
    let vertical = matches!(placement, 2 | 3);
    let pane = ui
        .node(id)
        .state
        .header_child
        .filter(|c| ui.parent(*c) == Some(id));
    let main = if vertical { inner.height } else { inner.width };
    let reserved = reserved.min(main.max(0.0));
    let pane_len = pane_len.min(main.max(0.0));
    let content_rect = match placement {
        1 => Rect::new(0.0, 0.0, inner.width - reserved, inner.height),
        2 => Rect::new(0.0, reserved, inner.width, inner.height - reserved),
        3 => Rect::new(0.0, 0.0, inner.width, inner.height - reserved),
        _ => Rect::new(reserved, 0.0, inner.width - reserved, inner.height),
    };
    let pane_rect = match placement {
        1 => Rect::new(inner.width - pane_len, 0.0, pane_len, inner.height),
        2 => Rect::new(0.0, 0.0, inner.width, pane_len),
        3 => Rect::new(0.0, inner.height - pane_len, inner.width, pane_len),
        _ => Rect::new(0.0, 0.0, pane_len, inner.height),
    };
    let mut content_desired = Size::default();
    for c in visible_children(ui, id) {
        let is_pane = Some(c) == pane;
        let r = if is_pane { pane_rect } else { content_rect };
        let r = Rect::new(
            r.x + inset.left,
            r.y + inset.top,
            r.width.max(0.0),
            r.height.max(0.0),
        );
        if arrange_now {
            arrange(ui, c, r);
        } else {
            let d = measure(ui, c, r.size());
            if !is_pane {
                content_desired.width = content_desired.width.max(d.width);
                content_desired.height = content_desired.height.max(d.height);
            }
        }
    }
    if vertical {
        Size::new(content_desired.width, content_desired.height + reserved).inflate(inset)
    } else {
        Size::new(content_desired.width + reserved, content_desired.height).inflate(inset)
    }
}

fn arrange_content(ui: &mut Ui, id: NodeId, size: Size, inset: Thickness) {
    let rect = Rect::from_size(size).deflate(inset);
    let hca = ui
        .get(id, p::HORIZONTAL_CONTENT_ALIGNMENT)
        .as_i64()
        .unwrap_or(0);
    let vca = ui
        .get(id, p::VERTICAL_CONTENT_ALIGNMENT)
        .as_i64()
        .unwrap_or(0);
    for c in visible_children(ui, id) {
        let d = desired(ui, c);
        let w = if hca == halign::STRETCH {
            rect.width
        } else {
            d.width.min(rect.width)
        };
        let h = if vca == valign::STRETCH {
            rect.height
        } else {
            d.height.min(rect.height)
        };
        let x = match hca {
            halign::CENTER => rect.x + (rect.width - w) / 2.0,
            halign::RIGHT => rect.x + rect.width - w,
            _ => rect.x,
        };
        let y = match vca {
            valign::CENTER => rect.y + (rect.height - h) / 2.0,
            valign::BOTTOM => rect.y + rect.height - h,
            _ => rect.y,
        };
        arrange(ui, c, Rect::new(x, y, w, h));
    }
}

/// Avalonia's `Track.ArrangeOverride`: the decrease button, the thumb and
/// the increase button along the track, split by the value (the maximum at
/// the start when `IsDirectionReversed`; a vertical track grows upward).
fn arrange_track(ui: &mut Ui, id: NodeId, size: Size) {
    let vertical = ui.get_i64(id, p::ORIENTATION) == 1;
    let reversed = ui.get_bool(id, p::IS_DIRECTION_REVERSED);
    let part = |prop| ui.get(id, prop).as_node().filter(|n| ui.exists(*n));
    let (thumb, dec, inc) = (
        part(p::THUMB),
        part(p::DECREASE_BUTTON),
        part(p::INCREASE_BUTTON),
    );
    let (dec_len, thumb_len, inc_len) = track_lengths(ui, id, size);
    let along = |at: f64, len: f64| {
        if vertical {
            Rect::new(0.0, at, size.width, len)
        } else {
            Rect::new(at, 0.0, len, size.height)
        }
    };
    // The first piece from the left (or the top).
    let (first, first_len, last) = if vertical == reversed {
        (dec, dec_len, inc)
    } else {
        (inc, inc_len, dec)
    };
    let last_len = if vertical == reversed {
        inc_len
    } else {
        dec_len
    };
    if let Some(n) = first {
        arrange(ui, n, along(0.0, first_len));
    }
    if let Some(n) = thumb {
        arrange(ui, n, along(first_len, thumb_len));
    }
    if let Some(n) = last {
        arrange(ui, n, along(first_len + thumb_len, last_len));
    }
}

/// Avalonia's `Track.ComputeSliderLengths`: the decrease button, thumb and
/// increase button lengths of a track `size` long.
pub fn track_lengths(ui: &Ui, id: NodeId, size: Size) -> (f64, f64, f64) {
    let vertical = ui.get_i64(id, p::ORIENTATION) == 1;
    let min = ui.get_f64(id, p::MINIMUM);
    let range = (ui.get_f64(id, p::MAXIMUM) - min).max(0.0);
    let offset = range.min(ui.get_f64(id, p::VALUE) - min);
    let track = if vertical { size.height } else { size.width };
    let thumb = ui
        .get(id, p::THUMB)
        .as_node()
        .filter(|n| ui.exists(*n))
        .map(|n| {
            let d = ui.node(n).desired;
            if vertical {
                d.height
            } else {
                d.width
            }
        })
        .unwrap_or(0.0);
    let coerce = |len: f64, max: f64| {
        if len < 0.0 {
            0.0
        } else if len > max || len.is_nan() {
            max
        } else {
            len
        }
    };
    let thumb = coerce(thumb, track);
    let remaining = track - thumb;
    let dec = coerce(remaining * offset / range, remaining);
    let inc = coerce(remaining - dec, remaining);
    (dec, thumb, inc)
}

/// `ProgressBar.UpdateIndicator`: the template's `PART_Indicator` spans the
/// value's share of the panel that holds it, less its margin. Avalonia sets
/// it in code, after arranging. Returns whether the length changed.
fn update_progress_indicator(ui: &mut Ui, id: NodeId) -> bool {
    let Some(indicator) = ui.node(id).state.parts.get("PART_Indicator").copied() else {
        return false;
    };
    if !ui.exists(indicator) || ui.get_bool(id, p::IS_INDETERMINATE) {
        return false;
    }
    let bar = ui
        .parent(indicator)
        .map(|c| ui.node(c).bounds)
        .unwrap_or(ui.node(id).bounds);
    let (min, max) = (ui.get_f64(id, p::MINIMUM), ui.get_f64(id, p::MAXIMUM));
    let percent = if max == min {
        1.0
    } else {
        ((ui.get_f64(id, p::VALUE) - min) / (max - min)).clamp(0.0, 1.0)
    };
    let margin = ui.get_thickness(indicator, p::MARGIN);
    let (prop, length) = if ui.get_i64(id, p::ORIENTATION) == 0 {
        (
            p::WIDTH,
            (bar.width - margin.left - margin.right).max(0.0) * percent,
        )
    } else {
        (
            p::HEIGHT,
            (bar.height - margin.top - margin.bottom).max(0.0) * percent,
        )
    };
    if (ui.get_f64(indicator, prop) - length).abs() <= 1e-6 {
        return false;
    }
    ui.set(indicator, prop, Value::Double(length));
    true
}

fn arrange_override(ui: &mut Ui, id: NodeId, size: Size) -> Size {
    let kind = ui.kind(id);
    // Shape.ArrangeOverride: no geometry, no size.
    if matches!(kind, Kind::Path) && !has_geometry(ui, id) {
        return Size::default();
    }
    let has_template = ui.node(id).state.template_root.is_some();
    if has_template && kind != Kind::Window {
        arrange_children_fill(ui, id, Rect::from_size(size));
        // The indicator's new length lays the template out again.
        if kind == Kind::ProgressBar && update_progress_indicator(ui, id) {
            for c in visible_children(ui, id) {
                measure(ui, c, size);
            }
            arrange_children_fill(ui, id, Rect::from_size(size));
        }
        return size;
    }
    match kind {
        Kind::SplitView => {
            split_view(ui, id, size, true);
        }
        Kind::Track => arrange_track(ui, id, size),
        Kind::Panel if carousel_panel(ui, id).is_some() => {
            // `Carousel.ViewportFraction`: pages of `fraction` of the width,
            // the selected one centred (VirtualizingCarouselPanel).
            let (owner, f) = carousel_panel(ui, id).unwrap();
            let units = 1.0 / f;
            let item = size.width / units;
            let inset = (units - 1.0) / 2.0;
            let selected = crate::controls::composite::carousel_selected(ui, owner).max(0) as f64;
            for c in ui.children(id).to_vec() {
                let Some(i) = items::container_index(ui, owner, c) else {
                    continue;
                };
                let x = (inset + i as f64 - selected) * item;
                arrange(ui, c, Rect::new(x, 0.0, item, size.height));
            }
        }
        Kind::TextBox | Kind::NumericUpDown => {
            let mut r = Rect::from_size(size).deflate(border(ui, id));
            if kind == Kind::NumericUpDown && ui.get_bool(id, p::SHOW_BUTTON_SPINNER) {
                // The inner content sits between the text and the spinner.
                if ui.get_i64(id, p::BUTTON_SPINNER_LOCATION) == 0 {
                    r.x += 32.0;
                }
                r.width = (r.width - 32.0).max(0.0);
            }
            let (left, right) = inner_content(ui, id);
            if let Some(c) = left {
                let w = desired(ui, c).width.min(r.width);
                arrange(ui, c, Rect::new(r.x, r.y, w, r.height));
            }
            if let Some(c) = right {
                let w = desired(ui, c).width.min(r.width);
                arrange(ui, c, Rect::new(r.right() - w, r.y, w, r.height));
            }
        }
        Kind::RelativePanel => {
            for (c, r) in relative_panel_rects(ui, id, size) {
                arrange(ui, c, r);
            }
        }
        // Embedded controls sit on the baseline where their runs fall.
        Kind::TextBlock => {
            let inner = Rect::from_size(size).deflate(padding(ui, id));
            let layout = text_layout(ui, id, inner.width);
            let align = text_alignment(ui, id, &layout.text);
            let mut placed = Vec::new();
            for (run, li, x) in layout.object_positions() {
                let Some(c) = crate::controls::inlines::control_of_run(ui, id, run) else {
                    continue;
                };
                let line = &layout.lines[li];
                let x0 = match align {
                    1 => inner.x + (inner.width - line.width) / 2.0,
                    2 => inner.x + inner.width - line.width,
                    _ => inner.x,
                };
                let d = desired(ui, c);
                // Its baseline is its bottom, unless `TextBlock.BaselineOffset`
                // says how far down it is (Avalonia's `EmbeddedControlRun`).
                let offset = ui.get_f64(c, p::BASELINE_OFFSET);
                let baseline = if offset.is_finite() && offset != 0.0 {
                    offset
                } else {
                    d.height
                };
                let y = (inner.y + line.baseline - baseline).max(inner.y + line.top);
                arrange(ui, c, Rect::new(x0 + x, y, d.width, d.height));
                placed.push(c);
            }
            // A control whose run is cut off (trimmed, beyond MaxLines).
            for c in ui.children(id).to_vec() {
                if !placed.contains(&c) {
                    arrange(ui, c, Rect::new(inner.x, inner.y, 0.0, 0.0));
                }
            }
        }
        Kind::StackPanel => {
            let horizontal = ui.get_i64(id, p::ORIENTATION) == 0;
            let spacing = f(ui, id, p::SPACING);
            let spacing = if spacing.is_finite() { spacing } else { 0.0 };
            // A virtualizing stack starts at its first realized item.
            let mut pos = ui
                .node(id)
                .state
                .virt
                .map_or(0.0, |v| v.first as f64 * v.item_extent);
            for c in visible_children(ui, id) {
                let d = desired(ui, c);
                if horizontal {
                    arrange(ui, c, Rect::new(pos, 0.0, d.width, size.height));
                    pos += d.width + spacing;
                } else {
                    arrange(ui, c, Rect::new(0.0, pos, size.width, d.height));
                    pos += d.height + spacing;
                }
            }
        }
        Kind::DockPanel => arrange_dock(ui, id, size),
        Kind::Grid => {
            grid(ui, id, size, true);
        }
        Kind::WrapPanel => {
            wrap(ui, id, size, true);
        }
        Kind::FlexPanel => {
            flex(ui, id, size, true);
        }
        Kind::UniformGrid => {
            uniform(ui, id, size, true);
        }
        Kind::Canvas => {
            for c in visible_children(ui, id) {
                let d = desired(ui, c);
                let l = f(ui, c, p::CANVAS_LEFT);
                let t = f(ui, c, p::CANVAS_TOP);
                let r = f(ui, c, p::CANVAS_RIGHT);
                let b = f(ui, c, p::CANVAS_BOTTOM);
                let x = if l.is_finite() {
                    l
                } else if r.is_finite() {
                    size.width - r - d.width
                } else {
                    0.0
                };
                let y = if t.is_finite() {
                    t
                } else if b.is_finite() {
                    size.height - b - d.height
                } else {
                    0.0
                };
                arrange(ui, c, Rect::new(x, y, d.width, d.height));
            }
        }
        Kind::OverlayLayer => arrange_overlay(ui, id, size),
        Kind::LayoutTransform => {
            let m = layout_transform(ui, id);
            let child = child_space(&m, size).unwrap_or_else(|| {
                visible_children(ui, id)
                    .first()
                    .map(|c| desired(ui, *c))
                    .unwrap_or_default()
            });
            arrange_children_fill(ui, id, Rect::from_size(child));
        }
        Kind::Border | Kind::Decorator => {
            let inset = padding(ui, id).add(border(ui, id));
            arrange_children_fill(ui, id, Rect::from_size(size).deflate(inset));
        }
        Kind::ContentPresenter
        | Kind::ContentControl
        | Kind::UserControl
        | Kind::Label
        | Kind::ListBoxItem
        | Kind::ComboBoxItem
        | Kind::TableViewCell
        | Kind::ToolTip
        | Kind::Button
        | Kind::ToggleButton
        | Kind::RepeatButton
        | Kind::CheckBox
        | Kind::RadioButton
        | Kind::HeaderedContentControl
        | Kind::Spinner
        | Kind::Flyout
        | Kind::Popup
        | Kind::ScrollContentPresenter => {
            let inset = padding(ui, id).add(border(ui, id));
            arrange_content(ui, id, size, inset);
        }
        Kind::Window => {
            let overlay = ui.node(id).state.panel;
            for c in visible_children(ui, id) {
                if Some(c) == overlay {
                    arrange(ui, c, Rect::from_size(size));
                } else {
                    arrange(ui, c, Rect::from_size(size));
                }
            }
        }
        Kind::ScrollViewer => arrange_scroll(ui, id, size),
        Kind::ToggleSwitch => {
            let (state_content, header) = header_and_content(ui, id);
            let header_h = header
                .filter(|h| ui.get_bool(*h, p::IS_VISIBLE))
                .map_or(0.0, |h| toggle_switch_header_height(desired(ui, h)));
            if let Some(h) = header.filter(|h| ui.get_bool(*h, p::IS_VISIBLE)) {
                let d = desired(ui, h);
                arrange(ui, h, Rect::new(0.0, 0.0, size.width, d.height));
            }
            if let Some(c) = state_content.filter(|c| ui.get_bool(*c, p::IS_VISIBLE)) {
                let d = desired(ui, c);
                let row = size.height - header_h;
                arrange(
                    ui,
                    c,
                    Rect::new(
                        52.0,
                        header_h + (row - d.height) / 2.0,
                        (size.width - 52.0).max(0.0),
                        d.height,
                    ),
                );
            }
        }
        Kind::ComboBox => {
            let inset = padding(ui, id);
            let rect = Rect::from_size(size).deflate(inset);
            for c in visible_children(ui, id) {
                let d = desired(ui, c);
                let h = d.height.min(rect.height);
                arrange(
                    ui,
                    c,
                    Rect::new(
                        rect.x,
                        rect.y + (rect.height - h) / 2.0,
                        (rect.width - 32.0).max(0.0),
                        h,
                    ),
                );
            }
        }
        Kind::MenuItem => {
            let top = crate::controls::menu::is_top_level(ui, id);
            if let Some(h) = ui
                .node(id)
                .state
                .header_child
                .filter(|c| ui.parent(*c) == Some(id))
            {
                let d = desired(ui, h);
                if top {
                    let pad = padding(ui, id);
                    let pad = if pad.is_zero() {
                        Thickness::new(10.0, 6.0, 10.0, 6.0)
                    } else {
                        pad
                    };
                    let r = Rect::from_size(size).deflate(pad);
                    arrange(
                        ui,
                        h,
                        Rect::new(r.x, r.y + (r.height - d.height) / 2.0, d.width, d.height),
                    );
                } else {
                    arrange(
                        ui,
                        h,
                        Rect::new(32.0, (size.height - d.height) / 2.0, d.width, d.height),
                    );
                }
            }
        }
        Kind::Expander => {
            // `ExpandDirection`: the header above (Down), below (Up), left
            // (Right) or right (Left) of the content.
            let (header, content) = header_and_content(ui, id);
            let pad = padding(ui, id);
            let r = Rect::from_size(size).deflate(pad);
            let hr = expander_header_rect(ui, id, size);
            if let Some(hc) = header {
                let d = desired(ui, hc);
                let row = hr.height.min(32.0f64.max(d.height));
                arrange(
                    ui,
                    hc,
                    Rect::new(
                        hr.x + 36.0,
                        hr.y + (row - d.height) / 2.0,
                        (hr.width - 36.0).max(0.0),
                        d.height,
                    ),
                );
            }
            if let Some(cc) = content {
                let rest = match ui.get_i64(id, p::EXPAND_DIRECTION) {
                    1 => Rect::new(r.x, r.y, r.width, (hr.y - r.y).max(0.0)),
                    2 => Rect::new(r.x, r.y, (hr.x - r.x).max(0.0), r.height),
                    3 => Rect::new(hr.right(), r.y, (r.right() - hr.right()).max(0.0), r.height),
                    _ => Rect::new(
                        r.x,
                        hr.bottom(),
                        r.width,
                        (r.bottom() - hr.bottom()).max(0.0),
                    ),
                };
                if ui.get_bool(id, p::IS_EXPANDED) {
                    arrange(ui, cc, rest);
                } else {
                    let n = ui.node_mut(cc);
                    n.bounds = Rect::new(rest.x, rest.y, 0.0, 0.0);
                }
            }
        }
        Kind::TabControl => {
            let children = visible_children(ui, id);
            let mut y = 0.0;
            for c in children {
                let d = desired(ui, c);
                let is_content = ui.node(id).state.content_child == Some(c);
                let h = if is_content {
                    (size.height - y).max(0.0)
                } else {
                    d.height
                };
                arrange(ui, c, Rect::new(0.0, y, size.width, h));
                y += h;
            }
        }
        Kind::TabItem => {
            let pad = padding(ui, id);
            let pad = if pad.is_zero() {
                Thickness::new(12.0, 8.0, 12.0, 8.0)
            } else {
                pad
            };
            arrange_content(ui, id, size, pad);
        }
        Kind::TreeView | Kind::ListBox | Kind::ItemsControl => {
            let inset = padding(ui, id).add(border(ui, id));
            arrange_children_fill(ui, id, Rect::from_size(size).deflate(inset));
        }
        Kind::TreeViewItem => {
            let indent = 16.0 * tree_depth(ui, id) as f64 + 24.0;
            let pad = padding(ui, id);
            let hh = tree_header_height(ui, id);
            if let Some(hc) = ui
                .node(id)
                .state
                .header_child
                .filter(|c| ui.parent(*c) == Some(id))
            {
                let d = desired(ui, hc);
                arrange(
                    ui,
                    hc,
                    Rect::new(
                        indent + pad.left,
                        (hh - d.height) / 2.0,
                        (size.width - indent - pad.horizontal()).max(0.0),
                        d.height,
                    ),
                );
            }
            if let Some(pnl) = ui
                .node(id)
                .state
                .panel
                .filter(|c| ui.parent(*c) == Some(id))
            {
                if ui.get_bool(id, p::IS_EXPANDED) {
                    arrange(
                        ui,
                        pnl,
                        Rect::new(0.0, hh, size.width, (size.height - hh).max(0.0)),
                    );
                }
            }
        }
        Kind::TableView => {
            let inset = padding(ui, id).add(border(ui, id));
            let r = Rect::from_size(size).deflate(inset);
            let old = table::column_widths(ui, id);
            let widths = table::compute_widths(ui, id, r.width);
            if old != widths {
                // Rows depend on column widths.
                let rows = items::containers(ui, id);
                for row in rows {
                    ui.node_mut(row).measure_valid = false;
                    ui.node_mut(row).arrange_valid = false;
                }
                if let Some(h) = ui.template_part(id, "PART_Header") {
                    ui.node_mut(h).measure_valid = false;
                    ui.node_mut(h).arrange_valid = false;
                }
            }
            let mut y = r.y;
            if let Some(hd) = ui.template_part(id, "PART_Header") {
                let d = measure(ui, hd, Size::new(r.width, INF));
                arrange(ui, hd, Rect::new(r.x, y, r.width, d.height));
                y += d.height;
            }
            if let Some(sv) = ui.template_part(id, "PART_ScrollViewer") {
                measure(ui, sv, Size::new(r.width, (r.bottom() - y).max(0.0)));
                arrange(
                    ui,
                    sv,
                    Rect::new(r.x, y, r.width, (r.bottom() - y).max(0.0)),
                );
            }
        }
        Kind::TableViewHeader => {
            let widths = table::table_of(ui, id)
                .map(|t| table::column_widths(ui, t))
                .unwrap_or_default();
            let mut x = 0.0;
            let mut ci = 0;
            for c in ui.children(id).to_vec() {
                if ui.kind(c) == Kind::Thumb {
                    arrange(ui, c, Rect::new(x - 3.0, 0.0, 6.0, size.height));
                    continue;
                }
                let w = widths.get(ci).copied().unwrap_or(100.0);
                arrange(ui, c, Rect::new(x, 0.0, w, size.height));
                x += w;
                ci += 1;
            }
        }
        Kind::TableViewRow => {
            let widths = table::table_of(ui, id)
                .map(|t| table::column_widths(ui, t))
                .unwrap_or_default();
            let pad = padding(ui, id);
            let mut x = pad.left;
            for (i, c) in ui.children(id).to_vec().into_iter().enumerate() {
                let w = widths.get(i).copied().unwrap_or(100.0);
                arrange(
                    ui,
                    c,
                    Rect::new(x, pad.top, w, (size.height - pad.vertical()).max(0.0)),
                );
                x += w;
            }
        }
        Kind::Viewbox => {
            for c in visible_children(ui, id) {
                let d = desired(ui, c);
                let (sx, sy) = viewbox_scale(ui, id, d, size);
                let w = d.width * sx;
                let h = d.height * sy;
                // Child laid out at natural size; render applies the scale.
                arrange(ui, c, Rect::new(0.0, 0.0, d.width, d.height));
                ui.node_mut(id).state.offset = Point::new(sx, sy);
                ui.node_mut(id).state.viewport = Size::new(w, h);
                // Avalonia's Viewbox arranges to the scaled child's size.
                return Size::new(w, h);
            }
        }
        _ => arrange_children_fill(ui, id, Rect::from_size(size)),
    }
    size
}

thread_local! {
    static SCREEN_AREA: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
}

/// The monitor work area in the coordinates of the window being laid out,
/// when popups may leave the window (desktop windows). `None` keeps popups
/// inside the window.
pub fn set_screen_area(area: Option<Rect>) {
    SCREEN_AREA.with(|a| a.set(area));
}

/// Positions popup roots relative to their owners.
fn arrange_overlay(ui: &mut Ui, overlay: NodeId, size: Size) {
    let window_rect = Rect::from_size(size);
    let screen = SCREEN_AREA.with(|a| a.get());
    // Popups are kept inside this area: the screen when they can have
    // windows of their own, else the window.
    let area = screen.unwrap_or(window_rect);
    for root in ui.children(overlay).to_vec() {
        let Some(owner) = crate::controls::popup_owner(ui, root) else {
            arrange(ui, root, Rect::from_size(size));
            continue;
        };
        let d = measure(ui, root, Size::new(area.width, area.height));
        let anchor = if ui.window_of(owner).is_some() {
            absolute_bounds(ui, owner)
        } else {
            Rect::default()
        };
        let kind = ui.kind(owner);
        if !matches!(kind, Kind::ComboBox | Kind::MenuItem) {
            let w = if kind == Kind::ContextMenu {
                d.width.max(160.0)
            } else {
                d.width
            };
            // `InheritsTransform`: the popup takes its target's scale.
            let scale = popup_inherited_scale(ui, owner);
            let size = Size::new(w * scale, d.height.min(area.height) * scale);
            let r = place_popup(ui, owner, anchor, size, area);
            let inside = r.x >= window_rect.x - 0.5
                && r.y >= window_rect.y - 0.5
                && r.right() <= window_rect.right() + 0.5
                && r.bottom() <= window_rect.bottom() + 0.5;
            // `ShouldUseOverlayLayer` keeps it inside its window.
            let overlay_only = ui.get_bool(owner, p::SHOULD_USE_OVERLAY_LAYER);
            ui.node_mut(root).state.os_popup = screen.is_some() && !inside && !overlay_only;
            ui.node_mut(root).measure_valid = false;
            let unscaled = Size::new(r.width / scale, r.height / scale);
            measure(ui, root, unscaled);
            arrange(
                ui,
                root,
                Rect::new(r.x, r.y, unscaled.width, unscaled.height),
            );
            let transform = if (scale - 1.0).abs() > 1e-9 {
                Value::Transform(std::rc::Rc::new(crate::value::Transform::Scale {
                    x: scale,
                    y: scale,
                }))
            } else {
                Value::Null
            };
            if !ui.get(root, p::RENDER_TRANSFORM).same(&transform) {
                ui.set(
                    root,
                    p::RENDER_TRANSFORM_ORIGIN,
                    Value::Point(Point::new(0.0, 0.0)),
                );
                ui.set(root, p::RENDER_TRANSFORM, transform);
            }
            continue;
        }
        let (mut x, mut y, w) = match kind {
            Kind::ComboBox => (anchor.x, anchor.bottom() + 2.0, d.width.max(anchor.width)),
            Kind::MenuItem if crate::controls::menu::is_top_level(ui, owner) => {
                (anchor.x, anchor.bottom(), d.width.max(160.0))
            }
            Kind::MenuItem => (anchor.right() - 2.0, anchor.y - 4.0, d.width.max(160.0)),
            Kind::ContextMenu => {
                let o = ui.node(owner).state.offset;
                (o.x, o.y, d.width.max(160.0))
            }
            Kind::ToolTip => {
                let o = ui.node(owner).state.offset;
                (o.x, o.y + 20.0, d.width)
            }
            _ => {
                let target = ui
                    .get(owner, p::PLACEMENT_TARGET)
                    .as_node()
                    .filter(|t| ui.exists(*t));
                let anchor = target.map(|t| absolute_bounds(ui, t)).unwrap_or(anchor);
                match ui.get_i64(owner, p::PLACEMENT) {
                    2 => (anchor.right(), anchor.y, d.width),
                    3 => (anchor.x - d.width, anchor.y, d.width),
                    4 => (anchor.x, anchor.y - d.height, d.width),
                    5 => (
                        anchor.x + (anchor.width - d.width) / 2.0,
                        anchor.y + (anchor.height - d.height) / 2.0,
                        d.width,
                    ),
                    _ => (anchor.x, anchor.bottom(), d.width),
                }
            }
        };
        let h = d.height.min(area.height);
        if x + w > area.right() {
            x = if kind == Kind::MenuItem && !crate::controls::menu::is_top_level(ui, owner) {
                (anchor.x - w + 2.0).max(area.x)
            } else {
                (area.right() - w).max(area.x)
            };
        }
        if y + h > area.bottom() {
            y = if matches!(kind, Kind::ComboBox)
                || (kind == Kind::MenuItem && crate::controls::menu::is_top_level(ui, owner))
            {
                (anchor.y - h - 2.0).max(area.y)
            } else {
                (area.bottom() - h).max(area.y)
            };
        }
        let r = Rect::new(x.max(area.x), y.max(area.y), w.min(area.width), h);
        let inside = r.x >= window_rect.x - 0.5
            && r.y >= window_rect.y - 0.5
            && r.right() <= window_rect.right() + 0.5
            && r.bottom() <= window_rect.bottom() + 0.5;
        ui.node_mut(root).state.os_popup = screen.is_some() && !inside;
        // Popups use their measured size as is.
        ui.node_mut(root).measure_valid = false;
        measure(ui, root, r.size());
        arrange(ui, root, r);
    }
}

/// The scale a popup with `InheritsTransform` takes from its target.
fn popup_inherited_scale(ui: &Ui, owner: NodeId) -> f64 {
    if !ui.get_bool(owner, p::INHERITS_TRANSFORM) {
        return 1.0;
    }
    let target = ui
        .get(owner, p::PLACEMENT_TARGET)
        .as_node()
        .filter(|t| ui.exists(*t) && ui.window_of(*t).is_some())
        .or_else(|| {
            ui.logical_parent(owner)
                .filter(|t| ui.window_of(*t).is_some())
        });
    let s = target.map_or(1.0, |t| accumulated_scale(ui, t));
    if s.is_finite() && s > 1e-6 {
        s
    } else {
        1.0
    }
}

/// Positions a `Popup`, flyout, context menu or tool tip as Avalonia does,
/// from its `Placement`, `PlacementTarget`, `PlacementRect`,
/// `PlacementAnchor`, `PlacementGravity`, offsets, constraint adjustment
/// and `CustomPopupPlacementCallback`.
fn place_popup(ui: &Ui, owner: NodeId, owner_bounds: Rect, size: Size, area: Rect) -> Rect {
    let target = ui
        .get(owner, p::PLACEMENT_TARGET)
        .as_node()
        .filter(|t| ui.exists(*t) && ui.window_of(*t).is_some())
        .or_else(|| {
            ui.logical_parent(owner).filter(|t| {
                ui.window_of(*t).is_some()
                    && matches!(ui.kind(owner), Kind::ContextMenu | Kind::ToolTip)
            })
        });
    let target_bounds = target
        .map(|t| absolute_bounds(ui, t))
        .unwrap_or(owner_bounds);
    let mut anchor_rect = match ui.get(owner, p::PLACEMENT_RECT) {
        Value::Rect(r) => Rect::new(
            target_bounds.x + r.x,
            target_bounds.y + r.y,
            r.width,
            r.height,
        ),
        _ => target_bounds,
    };
    let mut offset = Point::new(
        ui.get_f64(owner, p::HORIZONTAL_OFFSET),
        ui.get_f64(owner, p::VERTICAL_OFFSET),
    );
    let mut constraint = ui.get_i64(owner, p::PLACEMENT_CONSTRAINT_ADJUSTMENT);
    let placement = if ui.node(owner).state.at_pointer {
        0
    } else {
        ui.get_i64(owner, p::PLACEMENT)
    };
    let (mut anchor, mut gravity) = match placement {
        // Pointer: below and right of the pointer.
        0 => {
            let at = ui.node(owner).state.offset;
            anchor_rect = Rect::new(at.x, at.y, 1.0, 1.0);
            (anchor::TOP | anchor::LEFT, anchor::BOTTOM | anchor::RIGHT)
        }
        2 => (anchor::RIGHT, anchor::RIGHT),
        3 => (anchor::LEFT, anchor::LEFT),
        4 => (anchor::TOP, anchor::TOP),
        5 => (0, 0),
        6 => (
            ui.get_i64(owner, p::PLACEMENT_ANCHOR),
            ui.get_i64(owner, p::PLACEMENT_GRAVITY),
        ),
        7 => (anchor::TOP | anchor::LEFT, anchor::TOP | anchor::RIGHT),
        8 => (anchor::TOP | anchor::RIGHT, anchor::TOP | anchor::LEFT),
        9 => (
            anchor::BOTTOM | anchor::LEFT,
            anchor::BOTTOM | anchor::RIGHT,
        ),
        10 => (
            anchor::BOTTOM | anchor::RIGHT,
            anchor::BOTTOM | anchor::LEFT,
        ),
        11 => (anchor::TOP | anchor::LEFT, anchor::BOTTOM | anchor::LEFT),
        12 => (anchor::BOTTOM | anchor::LEFT, anchor::TOP | anchor::LEFT),
        13 => (anchor::TOP | anchor::RIGHT, anchor::BOTTOM | anchor::RIGHT),
        14 => (anchor::BOTTOM | anchor::RIGHT, anchor::TOP | anchor::RIGHT),
        // Bottom, and Custom before its callback decides.
        _ => (anchor::BOTTOM, anchor::BOTTOM),
    };
    if placement == 15 {
        if let Value::Any(a) = ui.get(owner, p::CUSTOM_POPUP_PLACEMENT_CALLBACK) {
            if let Some(cb) = a.downcast_ref::<crate::controls::composite::PopupPlacementCallback>()
            {
                let local = Rect::new(
                    anchor_rect.x - target_bounds.x,
                    anchor_rect.y - target_bounds.y,
                    anchor_rect.width,
                    anchor_rect.height,
                );
                if let Some(c) = (cb.0)(size, local) {
                    anchor = c.anchor;
                    gravity = c.gravity;
                    offset = c.offset;
                    constraint = c.constraint;
                }
            }
        }
    }
    position_popup(anchor_rect, size, anchor, gravity, offset, constraint, area)
}

/// `PopupAnchor` / `PopupGravity` edges.
pub mod anchor {
    pub const TOP: i64 = 1;
    pub const BOTTOM: i64 = 2;
    pub const LEFT: i64 = 4;
    pub const RIGHT: i64 = 8;
}

/// Avalonia's managed popup positioner: the anchor point on
/// `anchor_rect` (`anchor` edges, centre where none), the popup placed
/// from it toward `gravity`, moved by `offset`, then kept inside `area` as
/// `constraint` allows: flip (4, 8), slide (1, 2), resize (16, 32).
pub fn position_popup(
    anchor_rect: Rect,
    size: Size,
    anchor_edges: i64,
    gravity: i64,
    offset: Point,
    constraint: i64,
    area: Rect,
) -> Rect {
    use anchor::*;
    let place = |a: i64, g: i64| -> Rect {
        let ax = if a & LEFT != 0 {
            anchor_rect.x
        } else if a & RIGHT != 0 {
            anchor_rect.right()
        } else {
            anchor_rect.x + anchor_rect.width / 2.0
        };
        let ay = if a & TOP != 0 {
            anchor_rect.y
        } else if a & BOTTOM != 0 {
            anchor_rect.bottom()
        } else {
            anchor_rect.y + anchor_rect.height / 2.0
        };
        let x = if g & LEFT != 0 {
            ax - size.width
        } else if g & RIGHT != 0 {
            ax
        } else {
            ax - size.width / 2.0
        };
        let y = if g & TOP != 0 {
            ay - size.height
        } else if g & BOTTOM != 0 {
            ay
        } else {
            ay - size.height / 2.0
        };
        Rect::new(x + offset.x, y + offset.y, size.width, size.height)
    };
    let flip_x = |v: i64| {
        (v & !(LEFT | RIGHT))
            | if v & LEFT != 0 { RIGHT } else { 0 }
            | if v & RIGHT != 0 { LEFT } else { 0 }
    };
    let flip_y = |v: i64| {
        (v & !(TOP | BOTTOM))
            | if v & TOP != 0 { BOTTOM } else { 0 }
            | if v & BOTTOM != 0 { TOP } else { 0 }
    };
    let fits_x = |r: &Rect| r.x >= area.x - 0.5 && r.right() <= area.right() + 0.5;
    let fits_y = |r: &Rect| r.y >= area.y - 0.5 && r.bottom() <= area.bottom() + 0.5;
    let mut r = place(anchor_edges, gravity);
    if !fits_x(&r) && constraint & 4 != 0 {
        let f = place(flip_x(anchor_edges), flip_x(gravity));
        if fits_x(&f) {
            r.x = f.x;
        }
    }
    if !fits_y(&r) && constraint & 8 != 0 {
        let f = place(flip_y(anchor_edges), flip_y(gravity));
        if fits_y(&f) {
            r.y = f.y;
        }
    }
    if !fits_x(&r) && constraint & 1 != 0 {
        if r.right() > area.right() {
            r.x = area.right() - r.width;
        }
        if r.x < area.x {
            r.x = area.x;
        }
    }
    if !fits_y(&r) && constraint & 2 != 0 {
        if r.bottom() > area.bottom() {
            r.y = area.bottom() - r.height;
        }
        if r.y < area.y {
            r.y = area.y;
        }
    }
    if constraint & 16 != 0 {
        let (l, rt) = (r.x.max(area.x), r.right().min(area.right()));
        r.x = l;
        r.width = (rt - l).max(0.0);
    }
    if constraint & 32 != 0 {
        let (t, b) = (r.y.max(area.y), r.bottom().min(area.bottom()));
        r.y = t;
        r.height = (b - t).max(0.0);
    }
    r
}

/// Bounds of `id` in window coordinates.
pub fn absolute_bounds(ui: &Ui, id: NodeId) -> Rect {
    let mut r = ui.node(id).bounds;
    let mut cur = ui.parent(id);
    while let Some(c) = cur {
        let n = ui.node(c);
        if n.is_root {
            break;
        }
        r.x += n.bounds.x;
        r.y += n.bounds.y;
        cur = n.parent;
    }
    r
}

/// Bounds of `id` relative to ancestor `ancestor`.
pub fn relative_bounds(ui: &Ui, id: NodeId, ancestor: NodeId) -> Rect {
    let mut r = ui.node(id).bounds;
    let mut cur = ui.parent(id);
    while let Some(c) = cur {
        if c == ancestor {
            break;
        }
        let n = ui.node(c);
        r.x += n.bounds.x;
        r.y += n.bounds.y;
        cur = n.parent;
    }
    r
}
