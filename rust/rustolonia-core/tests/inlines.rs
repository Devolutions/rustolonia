//! A `TextBlock`'s inlines: runs, spans and line breaks lay out as rich
//! text in their own fonts, and an `InlineUIContainer`'s control is placed
//! where its run falls in the line.

use rustolonia_core::controls::inlines;
use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::text;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout, Value};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn load(body: &str) -> NodeId {
    let text = format!("<Window {NS} Width=\"800\" Height=\"600\">{body}</Window>");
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

fn settle(window: NodeId) {
    for _ in 0..6 {
        flush_effects();
        with_ui(|ui| {
            anim::tick(ui);
            controls::reconcile(ui);
            layout::update_layout(ui, window, Size::new(800.0, 600.0));
        });
    }
    flush_effects();
}

fn named(name: &str) -> NodeId {
    with_ui(|ui| {
        let root = ui.windows[0];
        ui.find_name(root, name).expect(name)
    })
}

#[test]
fn xaml_inlines_build_runs_in_their_own_styles() {
    let window = load(
        r#"<TextBlock x:Name="t" FontSize="20">Plain <Bold>bold</Bold> <Italic>it</Italic><LineBreak/><Run Foreground="Red" TextDecorations="Underline">red</Run></TextBlock>"#,
    );
    settle(window);
    let t = named("t");
    with_ui(|ui| {
        assert!(ui.get(t, p::TEXT).is_null());
        assert_eq!(inlines::text_of(ui, t), "Plain bold it\nred");
        let runs = inlines::rich_runs(ui, t);
        let texts: Vec<&str> = runs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(texts, ["Plain ", "bold", " ", "it", "\n", "red"]);
        // Inherited from the block, overridden by the spans.
        assert_eq!(runs[0].1.style.size, 20.0);
        assert_eq!(runs[0].1.style.weight, 400);
        assert_eq!(runs[1].1.style.weight, 700);
        assert!(runs[3].1.style.italic);
        let red = &runs[5].1;
        assert_eq!(red.foreground.map(|c| (c.r, c.g, c.b)), Some((255, 0, 0)));
        assert_eq!(red.decorations, text::DECORATION_UNDERLINE);
        assert_eq!(runs[0].1.foreground, None);
        // Two lines, sized by the text.
        let layout = layout::text_layout(ui, t, 800.0);
        assert_eq!(layout.lines.len(), 2);
        assert!(ui.node(t).desired.height > 40.0);
    });
}

#[test]
fn setting_text_replaces_inline_content() {
    let window = load(r#"<TextBlock x:Name="t">a <Bold>b</Bold></TextBlock>"#);
    settle(window);
    let t = named("t");
    with_ui(|ui| {
        assert!(inlines::has_complex_content(ui, t));
        ui.set(t, p::TEXT, Value::from("plain"));
        assert!(inlines::inlines_of(ui, t).is_empty());
        assert!(!inlines::has_complex_content(ui, t));
    });
}

#[test]
fn an_embedded_control_sits_where_its_run_falls() {
    let window = load(
        r#"<StackPanel><TextBlock x:Name="t">Before <InlineUIContainer><Border x:Name="b" Width="30" Height="10"/></InlineUIContainer> after</TextBlock></StackPanel>"#,
    );
    settle(window);
    let (t, b) = (named("t"), named("b"));
    with_ui(|ui| {
        assert_eq!(ui.parent(b), Some(t));
        let bounds = ui.node(b).bounds;
        assert_eq!((bounds.width, bounds.height), (30.0, 10.0));
        // After "Before " and before " after".
        assert!(bounds.x > 20.0, "{bounds:?}");
        let layout = layout::text_layout(ui, t, 800.0);
        assert!(
            layout.size.width > bounds.x + 30.0 + 20.0,
            "{:?}",
            layout.size
        );
    });
}
