//! Renders an AXAML window to a PNG without opening a window:
//! `cargo run -p rustolonia-core --example render_png -- in.axaml out.png [width height] [Dark]`.

use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use std::rc::Rc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let input = args.get(1).expect("input .axaml");
    let output = args.get(2).map(String::as_str).unwrap_or("out.png");
    let w: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(800.0);
    let h: f64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(600.0);
    let variant = args.get(5).cloned();
    let text = std::fs::read_to_string(input).expect("read input");
    let base = std::path::Path::new(input).parent().unwrap().to_path_buf();
    rustolonia_core::resources::add_asset_root(base.clone());
    rustolonia_theme_fluent::register();
    let root = with_ui(|ui| {
        if let Some(v) = &variant {
            ui.theme.variant = Rc::from(v.as_str());
        }
        let ctx = XamlContext::with_base(Rc::new(NoHooks), base);
        let mut root = xaml::load(ui, &ctx, &text).expect("load axaml");
        if ui.kind(root) != rustolonia_core::types::Kind::Window {
            let win = ui.create("Window");
            ui.set(win, p::CONTENT, rustolonia_core::Value::Node(root));
            root = win;
        }
        ui.windows.push(root);
        let n = ui.node_mut(root);
        n.is_root = true;
        n.window = Some(root);
        ui.mark_subtree_style_dirty(root);
        root
    });
    for _ in 0..6 {
        flush_effects();
        with_ui(|ui| {
            rustolonia_core::controls::reconcile(ui);
            rustolonia_core::layout::update_layout(ui, root, Size::new(w, h));
        });
    }
    flush_effects();
    let mut pixmap = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
    with_ui(|ui| rustolonia_core::render::render_window(ui, root, &mut pixmap, 1.0, true));
    pixmap.save_png(output).expect("save png");
    with_ui(|ui| println!("rendered {} nodes to {output}", ui.node_count()));
}
