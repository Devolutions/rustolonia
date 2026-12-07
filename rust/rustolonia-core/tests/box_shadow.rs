//! `Border.BoxShadow`: outer shadows draw blurred outside the border,
//! offset and spread; inset shadows draw inside it.

use rustolonia_core::geom::Size;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout, render};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui""#;

fn load(body: &str) -> NodeId {
    let text =
        format!("<Window {NS} Width=\"200\" Height=\"200\" Background=\"White\">{body}</Window>");
    with_ui(|ui| {
        rustolonia_core::theme::ensure_installed(ui);
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(ui, &ctx, &text).unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        ui.mark_subtree_style_dirty(window);
        window
    })
}

fn draw(window: NodeId) -> tiny_skia::Pixmap {
    for _ in 0..4 {
        flush_effects();
        with_ui(|ui| {
            anim::tick(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(200.0, 200.0));
        });
    }
    let mut pixmap = tiny_skia::Pixmap::new(200, 200).unwrap();
    with_ui(|ui| render::render_window(ui, window, &mut pixmap, 1.0, false));
    pixmap
}

fn red_at(p: &tiny_skia::Pixmap, x: u32, y: u32) -> u8 {
    p.pixel(x, y).unwrap().demultiply().red()
}

fn green_at(p: &tiny_skia::Pixmap, x: u32, y: u32) -> u8 {
    p.pixel(x, y).unwrap().demultiply().green()
}

#[test]
fn outer_shadow_is_offset_blurred_and_kept_outside() {
    // A white 100x100 border at (50,50) with a black shadow moved 10 right.
    let w = load(
        r##"<Border Width="100" Height="100" Background="White"
                   BoxShadow="10 0 8 0 Black"/>"##,
    );
    let p = draw(w);
    // Right of the border, inside the offset: dark.
    assert!(red_at(&p, 155, 100) < 128, "shadow right of the border");
    // Left of the border, the shadow is offset away: still white.
    assert!(red_at(&p, 45, 100) > 240, "no shadow on the left");
    // Inside the border: the background, not the shadow.
    assert!(red_at(&p, 140, 100) > 250, "shadow stays outside");
    // The blur fades it out past the offset.
    let near = red_at(&p, 152, 100);
    let far = red_at(&p, 166, 100);
    assert!(far > near, "blur fades with distance ({near} -> {far})");
}

#[test]
fn inset_shadow_draws_inside_the_border() {
    let w = load(
        r##"<Border Width="100" Height="100" Background="White"
                   BoxShadow="inset 0 0 0 10 #00FF00"/>"##,
    );
    let p = draw(w);
    // Within the 10 pixel spread along the inner edge: green, not red.
    assert!(green_at(&p, 55, 100) > 200 && red_at(&p, 55, 100) < 60);
    // The middle and the outside stay white.
    assert!(red_at(&p, 100, 100) > 250);
    assert!(red_at(&p, 45, 100) > 250);
}

#[test]
fn none_and_invalid_draw_nothing() {
    for value in ["none", "Probe text"] {
        let w = load(&format!(
            r##"<Border Width="100" Height="100" Background="White" BoxShadow="{value}"/>"##
        ));
        let p = draw(w);
        assert!(red_at(&p, 155, 100) > 250, "{value}");
    }
}
