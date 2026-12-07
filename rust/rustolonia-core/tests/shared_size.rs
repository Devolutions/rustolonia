//! `Grid.IsSharedSizeScope` and `SharedSizeGroup`: tracks in one group
//! take the largest member's size across the grids of the scope.

use rustolonia_core::controls;
use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::value::GridLength;
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, layout, Value};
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

fn named(w: NodeId, n: &str) -> NodeId {
    with_ui(|ui| ui.find_name(w, n).unwrap())
}

fn x(n: NodeId) -> f64 {
    with_ui(|ui| ui.node(n).bounds.x)
}

#[test]
fn shared_size_groups_align_columns_across_grids() {
    let w = load(
        r#"<StackPanel Name="S" Grid.IsSharedSizeScope="True">
  <Grid>
    <Grid.ColumnDefinitions>
      <ColumnDefinition Width="Auto" SharedSizeGroup="Label"/>
      <ColumnDefinition Width="*"/>
    </Grid.ColumnDefinitions>
    <Border Width="40" Height="10"/>
    <Border Name="A" Grid.Column="1" Height="10"/>
  </Grid>
  <Grid>
    <Grid.ColumnDefinitions>
      <ColumnDefinition Width="Auto" SharedSizeGroup="Label"/>
      <ColumnDefinition Width="*"/>
    </Grid.ColumnDefinitions>
    <Border Width="120" Height="10"/>
    <Border Name="B" Grid.Column="1" Height="10"/>
  </Grid>
  <Grid>
    <Grid.ColumnDefinitions>
      <ColumnDefinition Width="Auto"/>
      <ColumnDefinition Width="*"/>
    </Grid.ColumnDefinitions>
    <Border Width="40" Height="10"/>
    <Border Name="C" Grid.Column="1" Height="10"/>
  </Grid>
</StackPanel>"#,
    );
    settle(w);
    let (a, b, c) = (named(w, "A"), named(w, "B"), named(w, "C"));
    assert_eq!(x(a), 120.0);
    assert_eq!(x(b), 120.0);
    assert_eq!(x(c), 40.0);
    // Outside a scope the groups are independent.
    let s = named(w, "S");
    with_ui(|ui| ui.set(s, p::IS_SHARED_SIZE_SCOPE, Value::Bool(false)));
    settle(w);
    assert_eq!(x(a), 40.0);
    assert_eq!(x(b), 120.0);
}

#[test]
fn track_strings_carry_the_group() {
    let l = GridLength::parse_list("Auto@Label,*,100@Wide").unwrap();
    assert_eq!(
        Value::GridLengths(Rc::new(l)).display_string(),
        "Auto@Label,1*,100@Wide"
    );
}
