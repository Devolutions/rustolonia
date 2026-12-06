//! `IAvnApplication.DescribeVisualTree` and `CaptureWindow`: the laid-out
//! visual tree as JSON and the rendered window as a PNG, in the same shape
//! the .NET host writes them (`host/Com/AvnApplication.Diagnostics.cs`), so
//! the parity scene tools (rust/PARITY.md) can compare the two cores.

use rustolonia_core::props;
use rustolonia_core::tree::NodeId;
use rustolonia_core::Ui;
use serde_json::{json, Map, Value};

/// Types whose `Text` both hosts report.
const TEXT_TYPES: &[&str] = &[
    "TextBlock",
    "AccessText",
    "SelectableTextBlock",
    "TextPresenter",
];

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Lays `window` out at its current size, so the tree and pixels are current.
fn settle(ui: &mut Ui, window: NodeId) {
    let size = ui.node(window).bounds.size();
    rustolonia_core::layout::update_layout(ui, window, size);
}

pub fn describe(ui: &mut Ui, window: NodeId) -> String {
    settle(ui, window);
    let size = ui.node(window).bounds.size();
    let mut root = node(ui, window, window);
    // The window's own bounds are its client area at the origin, as in .NET.
    root["bounds"] = json!([0.0, 0.0, round(size.width), round(size.height)]);
    serde_json::to_string(&root).unwrap_or_default()
}

fn node(ui: &Ui, id: NodeId, window: NodeId) -> Value {
    let n = ui.node(id);
    let b = rustolonia_core::layout::absolute_bounds(ui, id);
    let mut out = Map::new();
    out.insert("type".into(), json!(ui.type_name(id)));
    let name = ui.get(id, props::prop("Name"));
    out.insert(
        "name".into(),
        name.as_str()
            .filter(|s| !s.is_empty())
            .map_or(Value::Null, |s| json!(s)),
    );
    let mut classes: Vec<&str> = n.classes.iter().map(|c| &**c).collect();
    classes.sort_unstable();
    out.insert("classes".into(), json!(classes));
    let mut pseudo: Vec<String> = ui
        .pseudo_classes(id)
        .iter()
        .map(|p| format!(":{p}"))
        .collect();
    pseudo.sort_unstable();
    out.insert("pseudo".into(), json!(pseudo));
    out.insert(
        "bounds".into(),
        json!([round(b.x), round(b.y), round(b.width), round(b.height)]),
    );
    out.insert(
        "visible".into(),
        json!(ui
            .get(id, props::prop("IsVisible"))
            .as_bool()
            .unwrap_or(true)),
    );
    out.insert(
        "opacity".into(),
        json!(round(
            ui.get(id, props::prop("Opacity")).as_f64().unwrap_or(1.0)
        )),
    );
    // The window's content: the tools compare from here, since the window
    // chrome around it differs between the cores.
    if ui.get(window, props::prop("Content")).as_node() == Some(id) {
        out.insert("content".into(), json!(true));
    }
    if TEXT_TYPES.contains(&ui.type_name(id)) {
        let text = ui.get(id, props::prop("Text"));
        if let Some(text) = text.as_str() {
            out.insert("text".into(), json!(text));
        }
    }
    let children: Vec<Value> = ui
        .children(id)
        .iter()
        .map(|&c| node(ui, c, window))
        .collect();
    out.insert("children".into(), Value::Array(children));
    Value::Object(out)
}

/// Renders `window` at scale 1 without a caret and writes it as a PNG.
pub fn capture(ui: &mut Ui, window: NodeId, path: &std::path::Path) -> Result<(), String> {
    settle(ui, window);
    let b = ui.node(window).bounds;
    let (width, height) = (
        b.width.round().max(1.0) as u32,
        b.height.round().max(1.0) as u32,
    );
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or_else(|| "empty window".to_string())?;
    rustolonia_core::render::render_window(ui, window, &mut pixmap, 1.0, false);
    pixmap.save_png(path).map_err(|e| e.to_string())
}
