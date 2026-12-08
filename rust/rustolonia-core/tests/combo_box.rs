//! The combo box selection box shows the selected item, also when the items
//! are `ComboBoxItem` controls whose content is itself a control.

use rustolonia_core::controls::items;
use rustolonia_core::data::VecList;
use rustolonia_core::geom::{Point, Size};
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, input, layout, Value};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn load(body: &str) -> NodeId {
    let text = format!("<Window {NS} Width=\"800\" Height=\"600\">{body}</Window>");
    with_ui(|ui| {
        rustolonia_theme_fluent::install(ui);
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

/// The text of the Fluent template's selection box.
fn shown(combo: NodeId) -> String {
    with_ui(|ui| {
        let header = ui
            .find_descendant(combo, |ui, n| {
                ui.type_name(n) == "ContentControl"
                    && ui.get_string(n, p::NAME) == "ContentPresenter"
            })
            .expect("selection box");
        items::text_of(ui, header)
    })
}

/// A `ComboBoxItem` whose content is a `TextBlock`, as an app builds it.
fn item(label: &str) -> Value {
    with_ui(|ui| {
        let tb = ui.create("TextBlock");
        ui.set(tb, p::TEXT, Value::from(label.to_string()));
        let it = ui.create("ComboBoxItem");
        ui.set(it, p::CONTENT, Value::Node(tb));
        Value::Node(it)
    })
}

#[test]
fn selection_box_shows_control_content_of_a_refilled_list() {
    let w = load(r#"<ComboBox Name="C" Width="160"/>"#);
    let combo = with_ui(|ui| ui.find_name(w, "C").unwrap());
    let list = VecList::from_vec(Vec::new());
    with_ui(|ui| ui.set(combo, p::ITEMS, Value::List(list.clone())));
    settle(w);
    for round in 0..2 {
        with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(-1)));
        list.clear();
        for label in ["One", "Two", "Three"] {
            list.push(item(&format!("{label}{round}")));
        }
        rustolonia_core::data::notify_data_changed();
        with_ui(|ui| ui.set(combo, p::SELECTED_INDEX, Value::Int(1)));
        settle(w);
        assert_eq!(shown(combo), format!("Two{round}"));
    }
}

/// The open drop-down: the overlay's last popup root.
fn drop_down(w: NodeId) -> Option<NodeId> {
    with_ui(|ui| {
        let overlay = controls::overlay_of(ui, w)?;
        ui.children(overlay).last().copied()
    })
}

fn open(combo: NodeId) -> bool {
    with_ui(|ui| ui.get_bool(combo, p::IS_DROP_DOWN_OPEN))
}

fn centre(n: NodeId) -> Point {
    let r = with_ui(|ui| layout::absolute_bounds(ui, n));
    Point::new(r.x + r.width / 2.0, r.y + r.height / 2.0)
}

fn click(w: NodeId, at: Point) {
    with_ui(|ui| {
        input::pointer_pressed(ui, w, at, 0, 0, 1);
        input::pointer_released(ui, w, at, 0, 0);
    });
    settle(w);
}

#[test]
fn the_template_opens_selects_and_closes() {
    let w = load(
        r#"<ComboBox Name="C" Width="200" PlaceholderText="Pick one">
             <ComboBoxItem Name="A">Alpha</ComboBoxItem>
             <ComboBoxItem Name="B">Beta</ComboBoxItem>
           </ComboBox>"#,
    );
    settle(w);
    let combo = with_ui(|ui| ui.find_name(w, "C").unwrap());
    // Nothing selected: the placeholder shows.
    let placeholder = with_ui(|ui| {
        ui.find_descendant(combo, |ui, n| {
            ui.get_string(n, p::NAME) == "PlaceholderTextBlock"
        })
        .unwrap()
    });
    assert!(with_ui(|ui| ui.get_bool(placeholder, p::IS_VISIBLE)));
    assert_eq!(
        with_ui(|ui| ui.get_string(placeholder, p::TEXT)),
        "Pick one"
    );
    // A click on the box opens the template's popup.
    click(w, centre(combo));
    assert!(open(combo));
    let root = drop_down(w).expect("drop-down");
    let beta = with_ui(|ui| ui.find_name(w, "B").unwrap());
    assert!(with_ui(|ui| ui.is_ancestor_or_self(root, beta)));
    // Picking an item selects it and closes the drop-down.
    click(w, centre(beta));
    assert!(!open(combo));
    assert_eq!(with_ui(|ui| ui.get_i64(combo, p::SELECTED_INDEX)), 1);
    assert_eq!(shown(combo), "Beta");
    assert!(!with_ui(|ui| ui.get_bool(placeholder, p::IS_VISIBLE)));
    // Light dismiss closes it, and it opens again after.
    click(w, centre(combo));
    assert!(open(combo));
    click(w, Point::new(700.0, 500.0));
    assert!(!open(combo), "light dismiss writes back IsDropDownOpen");
    click(w, centre(combo));
    assert!(open(combo));
}

/// The Fluent template binds its popup's `MinWidth` to the combo box's
/// width; a popup takes no room in layout (`Popup.MeasureCore`), so the
/// combo box keeps its own width instead of growing on every layout pass.
#[test]
fn the_template_popup_does_not_widen_the_combo_box() {
    let w = load(
        r#"<StackPanel Orientation="Horizontal">
             <ComboBox Name="C"><ComboBoxItem>Alpha</ComboBoxItem></ComboBox>
           </StackPanel>"#,
    );
    let combo = with_ui(|ui| ui.find_name(w, "C").unwrap());
    let width = || with_ui(|ui| layout::absolute_bounds(ui, combo).width);
    settle(w);
    let first = width();
    settle(w);
    assert!(first > 0.0 && first < 400.0, "combo box width {first}");
    assert_eq!(width(), first);
    // A settled layout pass changes nothing, so nothing needs drawing.
    let redraw = with_ui(|ui| {
        ui.render_dirty = false;
        layout::update_layout(ui, w, Size::new(800.0, 600.0));
        ui.render_dirty
    });
    assert!(!redraw, "layout keeps changing");
}

/// `{TemplateBinding}` without a property binds to the templated parent
/// itself, as the Simple theme's drop-down `PlacementTarget` does.
#[test]
fn a_bare_template_binding_is_the_templated_parent() {
    let w = load(
        r#"<ComboBox Name="C" Width="200">
             <ComboBox.Template>
               <ControlTemplate>
                 <Panel>
                   <Popup Name="PART_Popup" PlacementTarget="{TemplateBinding}"/>
                 </Panel>
               </ControlTemplate>
             </ComboBox.Template>
           </ComboBox>"#,
    );
    settle(w);
    with_ui(|ui| {
        let combo = ui.find_name(w, "C").unwrap();
        let root = ui
            .node(combo)
            .state
            .template_root
            .expect("the template was not built");
        let popup = ui.children(root)[0];
        assert!(matches!(ui.get(popup, p::PLACEMENT_TARGET), Value::Node(n) if n == combo));
    });
}
