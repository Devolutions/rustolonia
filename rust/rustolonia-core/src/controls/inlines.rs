//! A `TextBlock`'s document inlines: `Run`, `Span` (and `Bold`, `Italic`,
//! `Underline`), `LineBreak` and `InlineUIContainer`.
//!
//! Inlines are not visuals: they hang off their owner's `Inlines` list and
//! reach it through their logical parent, which is how they inherit the
//! block's font. The block lays them out as rich text runs, and the
//! controls `InlineUIContainer`s hold become its visual children, placed
//! where their placeholders fall in the text.

use crate::geom::Size;
use crate::props::p;
use crate::text::{self, RunStyle};
use crate::tree::{NodeId, Ui};
use crate::types::Kind;
use crate::value::Value;

/// The inlines in `owner`'s `Inlines` (a `TextBlock` or a `Span`).
pub fn inlines_of(ui: &Ui, owner: NodeId) -> Vec<NodeId> {
    match ui.get(owner, p::INLINES) {
        Value::List(list) => (0..list.len())
            .filter_map(|i| match list.get(i) {
                Value::Node(n) if ui.exists(n) => Some(n),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether `id` is a `TextBlock` whose content is its `Inlines`: its
/// `Text` is null and it holds inlines (Avalonia's `HasComplexContent`).
pub fn has_complex_content(ui: &Ui, id: NodeId) -> bool {
    ui.kind(id) == Kind::TextBlock
        && ui.get(id, p::TEXT).is_null()
        && !inlines_of(ui, id).is_empty()
}

/// The text of `owner`'s inlines, as Avalonia's `InlineCollection.Text`:
/// a line break is a new line and an embedded control U+FFFC.
pub fn text_of(ui: &Ui, owner: NodeId) -> String {
    let mut out = String::new();
    for n in inlines_of(ui, owner) {
        append_text(ui, n, &mut out);
    }
    out
}

fn append_text(ui: &Ui, n: NodeId, out: &mut String) {
    match ui.type_name(n) {
        "LineBreak" => out.push('\n'),
        "InlineUIContainer" => out.push('\u{FFFC}'),
        "Run" => out.push_str(&ui.get_string(n, p::TEXT)),
        _ => {
            for c in inlines_of(ui, n) {
                append_text(ui, c, out);
            }
        }
    }
}

/// The text block (or other host) `inline` belongs to: the first logical
/// ancestor that is not an inline.
pub fn host_of(ui: &Ui, inline: NodeId) -> Option<NodeId> {
    let mut cur = ui.logical_parent(inline);
    while let Some(c) = cur {
        if ui.kind(c) != Kind::Inline {
            return Some(c);
        }
        cur = ui.logical_parent(c);
    }
    None
}

/// The controls the `InlineUIContainer`s below `owner` hold, in order.
pub fn embedded_controls(ui: &Ui, owner: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    for n in inlines_of(ui, owner) {
        if ui.type_name(n) == "InlineUIContainer" {
            if let Value::Node(c) = ui.get(n, p::CHILD) {
                if ui.exists(c) {
                    out.push(c);
                }
            }
        } else {
            out.extend(embedded_controls(ui, n));
        }
    }
    out
}

/// Makes the embedded controls of `block`'s inlines its visual children,
/// and drops children no inline holds any more.
pub fn sync_embedded(ui: &mut Ui, block: NodeId) {
    let wanted = if has_complex_content(ui, block) {
        embedded_controls(ui, block)
    } else {
        Vec::new()
    };
    for c in ui.children(block).to_vec() {
        if !wanted.contains(&c) {
            ui.detach(c);
        }
    }
    for c in wanted {
        if ui.parent(c) != Some(block) {
            ui.add_child(block, c);
        }
    }
}

/// `prop` as an inline or one of its inline ancestors sets it, below the
/// block: what a run draws differently from the block.
fn own_value(ui: &Ui, inline: NodeId, prop: crate::props::Prop) -> Option<Value> {
    let mut cur = Some(inline);
    while let Some(c) = cur {
        if ui.kind(c) != Kind::Inline {
            return None;
        }
        if let Some(v) = ui.get_set_value(c, prop) {
            return Some(v);
        }
        cur = ui.logical_parent(c);
    }
    None
}

/// `TextDecorations` text ("Underline, Strikethrough") as
/// `text::DECORATION_*` bits.
pub fn decoration_bits(value: &Value) -> u8 {
    let mut bits = 0;
    let text = match value {
        Value::Str(s) => s.to_string(),
        // A decoration set as Avalonia's `TextDecorationLocation`.
        Value::Int(i) => match i {
            0 => "Underline".into(),
            1 => "Overline".into(),
            2 => "Strikethrough".into(),
            3 => "Baseline".into(),
            _ => String::new(),
        },
        _ => return 0,
    };
    for name in text.split(|c: char| c == ',' || c.is_whitespace()) {
        bits |= match name.trim().to_ascii_lowercase().as_str() {
            "underline" | "0" => text::DECORATION_UNDERLINE,
            "overline" | "1" => text::DECORATION_OVERLINE,
            "strikethrough" | "2" => text::DECORATION_STRIKETHROUGH,
            "baseline" | "3" => text::DECORATION_BASELINE,
            _ => 0,
        };
    }
    bits
}

fn run_style(ui: &Ui, inline: NodeId) -> RunStyle {
    let mut run = RunStyle::new(crate::layout::text_style(ui, inline));
    let color = |v: Option<Value>| v.and_then(|v| v.as_brush()).map(|b| b.approx_color());
    run.foreground = color(own_value(ui, inline, p::FOREGROUND));
    run.background = color(own_value(ui, inline, p::BACKGROUND));
    run.decorations = decoration_bits(&ui.get(inline, p::TEXT_DECORATIONS));
    run.baseline = ui
        .get(inline, p::BASELINE_ALIGNMENT)
        .as_i64()
        .unwrap_or(text::BASELINE_ALIGNMENT_BASELINE as i64)
        .clamp(0, 7) as u8;
    run
}

/// `block`'s inlines as rich text runs. An embedded control's run keeps
/// room for the size it measured to.
pub fn rich_runs(ui: &Ui, block: NodeId) -> Vec<(String, RunStyle)> {
    let mut out = Vec::new();
    for n in inlines_of(ui, block) {
        collect_runs(ui, n, &mut out);
    }
    out
}

fn collect_runs(ui: &Ui, n: NodeId, out: &mut Vec<(String, RunStyle)>) {
    match ui.type_name(n) {
        "Run" => {
            let text = ui.get_string(n, p::TEXT);
            if !text.is_empty() {
                out.push((text, run_style(ui, n)));
            }
        }
        "LineBreak" => out.push(("\n".into(), run_style(ui, n))),
        "InlineUIContainer" => {
            if let Value::Node(c) = ui.get(n, p::CHILD) {
                if ui.exists(c) {
                    let mut run = run_style(ui, n);
                    let d = ui.node(c).desired;
                    run.object = Some(Size::new(d.width.max(0.0), d.height.max(0.0)));
                    out.push((text::OBJECT_PLACEHOLDER.into(), run));
                }
            }
        }
        _ => {
            for c in inlines_of(ui, n) {
                collect_runs(ui, c, out);
            }
        }
    }
}

/// The embedded control of run `index` in `block`'s runs.
pub fn control_of_run(ui: &Ui, block: NodeId, index: usize) -> Option<NodeId> {
    let mut i = 0;
    let mut found = None;
    for n in inlines_of(ui, block) {
        if find_run(ui, n, index, &mut i, &mut found) {
            break;
        }
    }
    found
}

fn find_run(ui: &Ui, n: NodeId, index: usize, i: &mut usize, found: &mut Option<NodeId>) -> bool {
    match ui.type_name(n) {
        "Run" => {
            if !ui.get_string(n, p::TEXT).is_empty() {
                *i += 1;
            }
        }
        "LineBreak" => *i += 1,
        "InlineUIContainer" => {
            if let Value::Node(c) = ui.get(n, p::CHILD) {
                if ui.exists(c) {
                    if *i == index {
                        *found = Some(c);
                        return true;
                    }
                    *i += 1;
                }
            }
        }
        _ => {
            for c in inlines_of(ui, n) {
                if find_run(ui, c, index, i, found) {
                    return true;
                }
            }
        }
    }
    false
}

/// What creating an inline sets, as Avalonia's constructors do with
/// `SetCurrentValue`.
pub fn on_created(ui: &mut Ui, id: NodeId) {
    match ui.type_name(id) {
        "Bold" => ui.set(id, p::FONT_WEIGHT, Value::Int(700)),
        "Italic" => ui.set(id, p::FONT_STYLE, Value::Int(1)),
        "Underline" => ui.set(id, p::TEXT_DECORATIONS, Value::from("Underline")),
        _ => {}
    }
}

/// Setting a block's `Text` replaces inline content, as Avalonia's
/// `TextBlock` clears its `Inlines`.
pub fn on_text_changed(ui: &mut Ui, block: NodeId, new: &Value) {
    if new.is_null() {
        return;
    }
    if let Value::List(list) = ui.get(block, p::INLINES) {
        if list.len() == 0 {
            return;
        }
        for i in 0..list.len() {
            if let Value::Node(n) = list.get(i) {
                if ui.exists(n) && ui.node(n).logical_parent == Some(block) {
                    ui.node_mut(n).logical_parent = None;
                }
            }
        }
        ui.set(block, p::INLINES, Value::List(crate::data::VecList::new()));
        sync_embedded(ui, block);
    }
}
