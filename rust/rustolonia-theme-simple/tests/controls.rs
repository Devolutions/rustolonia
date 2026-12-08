//! The Simple theme's control templates run on the core: the parts are
//! built, bound to the control and laid out as Avalonia lays them out.

use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId, Ui};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn load(body: &str) -> NodeId {
    let text = format!("<Window {NS} Width=\"400\" Height=\"300\">{body}</Window>");
    with_ui(|ui| {
        rustolonia_theme_simple::install(ui);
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
            layout::update_layout(ui, window, Size::new(400.0, 300.0));
        });
    }
    flush_effects();
}

/// The template part of `owner` named `name`.
fn part(ui: &Ui, owner: NodeId, name: &str) -> NodeId {
    *ui.node(owner)
        .state
        .parts
        .get(name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn named(ui: &Ui, root: NodeId, name: &str) -> Option<NodeId> {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if ui.get(n, p::NAME).as_str() == Some(name) {
            return Some(n);
        }
        stack.extend(ui.children(n).iter().copied());
    }
    None
}

/// The template binds its drop-down's `PlacementTarget` with a bare
/// `{TemplateBinding}`.
#[test]
fn the_combo_box_is_templated() {
    let w = load(r#"<ComboBox Name="C" Width="200"/>"#);
    settle(w);
    with_ui(|ui| {
        let combo = ui.find_name(w, "C").unwrap();
        assert!(ui.node(combo).state.template_root.is_some());
        part(ui, combo, "PART_Popup");
    });
}

/// The template's track takes the slider's range and value from style
/// setters (`{TemplateBinding Value, Mode=TwoWay}`).
#[test]
fn the_slider_thumb_follows_the_value() {
    let w = load(r#"<Slider Name="S" Width="220" Value="25" HorizontalAlignment="Left"/>"#);
    settle(w);
    let (slider, thumb_x) = with_ui(|ui| {
        let slider = ui.find_name(w, "S").unwrap();
        let track = part(ui, slider, "PART_Track");
        assert_eq!(ui.get_f64(track, p::VALUE), 25.0);
        let thumb = named(ui, slider, "thumb").expect("no thumb");
        (slider, ui.node(thumb).bounds.x)
    });
    // A quarter of the 200 px the 20 px thumb travels.
    assert_eq!(thumb_x, 50.0);
    with_ui(|ui| ui.set(slider, p::VALUE, 100.0));
    settle(w);
    with_ui(|ui| {
        let thumb = named(ui, slider, "thumb").unwrap();
        assert_eq!(ui.node(thumb).bounds.x, 200.0);
    });
}

/// `PART_Indicator` spans the value's share of the bar, and the progress
/// text is formatted with `ProgressTextFormat`.
#[test]
fn the_progress_bar_indicator_spans_the_value() {
    let w = load(
        r#"<ProgressBar Name="P" Width="200" Value="30" ShowProgressText="True" HorizontalAlignment="Left"/>"#,
    );
    settle(w);
    let bar = with_ui(|ui| {
        let bar = ui.find_name(w, "P").unwrap();
        let indicator = part(ui, bar, "PART_Indicator");
        assert_eq!(ui.node(indicator).bounds.width, 60.0);
        bar
    });
    with_ui(|ui| ui.set(bar, p::VALUE, 75.0));
    settle(w);
    with_ui(|ui| {
        let indicator = part(ui, bar, "PART_Indicator");
        assert_eq!(ui.node(indicator).bounds.width, 150.0);
        let text = part(ui, bar, "PART_LayoutTransformControl");
        let mut stack = vec![text];
        let mut shown = None;
        while let Some(n) = stack.pop() {
            if ui.type_name(n) == "TextBlock" {
                shown = ui.get(n, p::TEXT).as_str().map(str::to_string);
            }
            stack.extend(ui.children(n).iter().copied());
        }
        assert_eq!(shown.as_deref(), Some("75%"));
    });
}

/// The placeholder shows while the box is empty.
#[test]
fn the_text_box_placeholder_shows_while_empty() {
    let w = load(r#"<TextBox Name="T" PlaceholderText="Search"/>"#);
    settle(w);
    with_ui(|ui| {
        let tb = ui.find_name(w, "T").unwrap();
        let placeholder = named(ui, tb, "placeholder").expect("no placeholder");
        assert!(ui.get_bool(placeholder, p::IS_VISIBLE));
    });
}
