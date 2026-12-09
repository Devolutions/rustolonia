//! Renders a small toolbar in memory, as an embedder would, and reports
//! what each kind of change costs:
//! `cargo run --release -p rustolonia-core --no-default-features --example offscreen -- [width height scale] [out.png]`.

use rustolonia_core::offscreen::{OffscreenView, PointerButton};
use rustolonia_core::props::p;
use rustolonia_core::tree::with_ui;
use rustolonia_core::Value;
use std::time::Instant;

const TOOLBAR: &str = r##"<Window xmlns="https://github.com/avaloniaui" Background="#F3F3F3">
  <DockPanel Margin="8" LastChildFill="True">
    <Button Name="Back" DockPanel.Dock="Left" Content="Back" Margin="0,0,4,0"/>
    <Button Name="Reload" DockPanel.Dock="Left" Content="Reload" Margin="0,0,8,0"/>
    <TextBlock Name="Status" DockPanel.Dock="Right" VerticalAlignment="Center" Text="Ready" Margin="8,0,0,0"/>
    <TextBox Name="Address" Text="https://example.com/"/>
  </DockPanel>
</Window>"##;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let width: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(1280);
    let height: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(48);
    let scale: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let out = args.get(3).cloned();

    let started = Instant::now();
    with_ui(rustolonia_theme_fluent::install);
    let mut view = OffscreenView::from_xaml(TOOLBAR, width, height, scale).unwrap();
    let stride = width as usize * 4;
    let mut pixels = vec![0u8; stride * height as usize];
    let damage = view.render(&mut pixels, stride);
    println!("first render: {:?} ({damage:?})", started.elapsed());

    let mut measure =
        |label: &str, view: &mut OffscreenView, change: &dyn Fn(&mut OffscreenView)| {
            const RUNS: u32 = 50;
            let mut total = std::time::Duration::ZERO;
            let mut damage = Vec::new();
            for i in 0..RUNS {
                change(view);
                let t = Instant::now();
                damage = view.render(&mut pixels, stride);
                total += t.elapsed();
                if i % 2 == 0 {
                    // Undo, so every run changes something.
                    change(view);
                    view.render(&mut pixels, stride);
                }
            }
            let area: u32 = damage.iter().map(|r| r.width * r.height).sum();
            println!(
                "{label}: {:?} per render, {} rect(s), {area} px",
                total / RUNS,
                damage.len()
            );
        };

    let status = view.find("Status").unwrap();
    let flip = std::cell::Cell::new(false);
    measure("nothing changed", &mut view, &|_| {});
    measure("status text", &mut view, &|_| {
        flip.set(!flip.get());
        let text = if flip.get() { "Loading" } else { "Ready" };
        with_ui(|ui| ui.set(status, p::TEXT, Value::from(text)));
    });
    let back = view.find("Back").unwrap();
    let back_center = with_ui(|ui| {
        let b = rustolonia_core::layout::absolute_bounds(ui, back);
        (
            (b.x + b.width / 2.0) * scale,
            (b.y + b.height / 2.0) * scale,
        )
    });
    let hover = std::cell::Cell::new(false);
    measure("hover", &mut view, &|v| {
        hover.set(!hover.get());
        if hover.get() {
            v.pointer_move(back_center.0, back_center.1);
        } else {
            v.pointer_leave();
        }
    });
    view.pointer_button(back_center.0, back_center.1, PointerButton::Left, true);
    view.pointer_button(back_center.0, back_center.1, PointerButton::Left, false);
    view.render(&mut pixels, stride);

    if let Some(out) = out {
        let mut rgba = view.frame_rgba().unwrap().to_vec();
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let pm =
            tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(width, height).unwrap())
                .unwrap();
        pm.save_png(&out).unwrap();
        println!("wrote {out}");
    }
}
