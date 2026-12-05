//! `InnerLeftContent` / `InnerRightContent`: inside the border, beside the
//! padded text.

use rustolonia_core::geom::{Rect, Size};
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout};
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

fn bounds(w: NodeId, name: &str) -> Rect {
    with_ui(|ui| {
        let n = ui.find_name(w, name).unwrap();
        layout::absolute_bounds(ui, n)
    })
}

#[test]
fn text_box_inner_content_flanks_the_text() {
    let w = load(
        r#"<StackPanel>
  <TextBox Name="T" Width="300" BorderThickness="1" Padding="10,5" Text="hi">
    <TextBox.InnerLeftContent><Border Name="L" Width="20" Height="10"/></TextBox.InnerLeftContent>
    <TextBox.InnerRightContent><Border Name="R" Width="30" Height="10"/></TextBox.InnerRightContent>
  </TextBox>
</StackPanel>"#,
    );
    settle(w);
    let t = bounds(w, "T");
    let l = bounds(w, "L");
    let r = bounds(w, "R");
    assert_eq!(l.x, t.x + 1.0, "left content inside the border");
    assert_eq!(
        r.right(),
        t.right() - 1.0,
        "right content inside the border"
    );
    let area = with_ui(|ui| {
        let tb = ui.find_name(w, "T").unwrap();
        layout::text_box_text_area(ui, tb, t.size())
    });
    assert_eq!(
        area.x,
        1.0 + 20.0 + 10.0,
        "text after the left content and padding"
    );
    assert_eq!(area.width, 300.0 - 2.0 - 20.0 - 30.0 - 20.0);
}

#[test]
fn numeric_up_down_inner_content_sits_before_the_spinner() {
    let w = load(
        r#"<StackPanel>
  <NumericUpDown Name="N" Width="200" BorderThickness="1" ButtonSpinnerLocation="Right">
    <NumericUpDown.InnerRightContent><Border Name="R" Width="16" Height="10"/></NumericUpDown.InnerRightContent>
  </NumericUpDown>
</StackPanel>"#,
    );
    settle(w);
    let n = bounds(w, "N");
    let r = bounds(w, "R");
    assert_eq!(r.right(), n.right() - 1.0 - 32.0);
}
