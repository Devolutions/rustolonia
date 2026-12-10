//! Access keys: `_File` shows as "File", Alt underlines it, and Alt+F (or
//! the key alone in an open menu) activates its element.

use rustolonia_core::controls::menu;
use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, modifiers, with_ui, KeyArgs, NodeId, RoutedEvent};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, input, layout, Value};
use std::cell::Cell;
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

fn named(window: NodeId, name: &str) -> NodeId {
    with_ui(|ui| {
        ui.find_name(window, name)
            .unwrap_or_else(|| panic!("no {name}"))
    })
}

fn counter(id: NodeId, event: &str) -> Rc<Cell<u32>> {
    let c = Rc::new(Cell::new(0));
    let c2 = c.clone();
    with_ui(|ui| {
        ui.add_handler(
            id,
            event,
            Rc::new(move |_e: &mut RoutedEvent| c2.set(c2.get() + 1)),
        )
    });
    c
}

fn key(window: NodeId, key: i32, mods: u32) -> bool {
    let handled = with_ui(|ui| {
        input::key_down(
            ui,
            window,
            KeyArgs {
                key,
                modifiers: mods,
                ..Default::default()
            },
        )
    });
    settle(window);
    handled
}

fn letter(c: char) -> i32 {
    input::key::A + (c as i32 - 'A' as i32)
}

#[test]
fn access_key_parsing() {
    assert_eq!(menu::access_key_of("_File"), Some('F'));
    assert_eq!(menu::access_key_of("E_xit"), Some('x'));
    assert_eq!(menu::access_key_of("A__B_c"), Some('c'));
    assert_eq!(menu::access_key_at("A__B_c"), Some((3, 'c')));
    assert_eq!(menu::access_key_of("Plain"), None);
    assert_eq!(menu::access_key_of("Trailing_"), None);
    assert_eq!(menu::strip_access_key("A__B_c"), "A_Bc");
}

#[test]
fn access_text_shows_text_without_the_marker() {
    let w = load(
        r#"<StackPanel><AccessText Name="A" Text="Vi_deo"/><Button Name="B" Content="_OK"/></StackPanel>"#,
    );
    settle(w);
    let a = named(w, "A");
    assert_eq!(with_ui(|ui| layout::display_text(ui, a)), "Video");
    // A string button content is access text too.
    let b = named(w, "B");
    let shown = with_ui(|ui| {
        let t = ui
            .find_descendant(b, |ui, n| menu::is_access_text(ui, n))
            .expect("button content is access text");
        layout::display_text(ui, t)
    });
    assert_eq!(shown, "OK");
}

#[test]
fn alt_shows_access_keys_while_held() {
    let w = load(r#"<AccessText Name="A" Text="_Save"/>"#);
    settle(w);
    let a = named(w, "A");
    key(w, input::key::LEFT_ALT, modifiers::ALT);
    assert!(with_ui(|ui| ui.get_bool(a, p::SHOW_ACCESS_KEY)));
    with_ui(|ui| {
        input::key_up(
            ui,
            w,
            KeyArgs {
                key: input::key::LEFT_ALT,
                ..Default::default()
            },
        )
    });
    assert!(!with_ui(|ui| ui.get_bool(a, p::SHOW_ACCESS_KEY)));
}

#[test]
fn alt_key_clicks_a_button() {
    let w = load(
        r#"<StackPanel><Button Name="B" Content="_OK"/><Button Name="C" Content="_Cancel"/></StackPanel>"#,
    );
    settle(w);
    let ok = counter(named(w, "B"), "Click");
    let cancel = counter(named(w, "C"), "Click");
    assert!(key(w, letter('C'), modifiers::ALT));
    assert_eq!((ok.get(), cancel.get()), (0, 1));
    // Without Alt and no open menu, the letter is not an access key.
    assert!(!key(w, letter('O'), 0));
    assert_eq!(ok.get(), 0);
}

#[test]
fn alt_key_opens_a_menu_and_the_letter_picks_an_item() {
    let w = load(
        r#"<Menu><MenuItem Name="File" Header="_File"><MenuItem Name="Exit" Header="E_xit"/></MenuItem></Menu>"#,
    );
    settle(w);
    let file = named(w, "File");
    let exit = counter(named(w, "Exit"), "Click");
    assert!(key(w, letter('F'), modifiers::ALT));
    assert!(with_ui(|ui| ui.get_bool(file, p::IS_SUB_MENU_OPEN)));
    assert!(key(w, letter('X'), 0));
    assert_eq!(exit.get(), 1);
    assert!(!with_ui(|ui| ui.get_bool(file, p::IS_SUB_MENU_OPEN)));
}

#[test]
fn label_access_key_focuses_its_target() {
    let w =
        load(r#"<StackPanel><Label Name="L" Content="_Name"/><TextBox Name="T"/></StackPanel>"#);
    settle(w);
    let (l, t) = (named(w, "L"), named(w, "T"));
    with_ui(|ui| ui.set(l, p::TARGET, Value::Node(t)));
    assert!(key(w, letter('N'), modifiers::ALT));
    assert_eq!(with_ui(|ui| ui.focus), Some(t));
}

/// Text from Rust arrives as an `AccessText` element for content and headers
/// that recognize access keys; it works as string content does.
#[test]
fn access_text_elements_as_content_and_headers() {
    let w = load(
        r#"<StackPanel>
             <Menu><MenuItem Name="File"><MenuItem.Header><AccessText Text="_File"/></MenuItem.Header>
               <MenuItem Name="Exit" Header="E_xit"/></MenuItem></Menu>
             <Button Name="B"><AccessText Text="_Apply"/></Button>
             <Label Name="L"><AccessText Text="_Name"/></Label>
             <TextBox Name="T"/>
             <TabControl><TabItem Name="Tab"><TabItem.Header><AccessText Text="_General"/></TabItem.Header></TabItem></TabControl>
           </StackPanel>"#,
    );
    settle(w);
    let (file, l, t) = (named(w, "File"), named(w, "L"), named(w, "T"));
    let apply = counter(named(w, "B"), "Click");
    assert!(key(w, letter('A'), modifiers::ALT));
    assert_eq!(apply.get(), 1);
    with_ui(|ui| ui.set(l, p::TARGET, Value::Node(t)));
    assert!(key(w, letter('N'), modifiers::ALT));
    assert_eq!(with_ui(|ui| ui.focus), Some(t));
    assert!(key(w, letter('F'), modifiers::ALT));
    assert!(with_ui(|ui| ui.get_bool(file, p::IS_SUB_MENU_OPEN)));
}

/// Menu item and label names drop the `_` marker, as Avalonia's peers do,
/// whether the text is a string or an `AccessText` element. (Avalonia's
/// button peer reads the presented text as it is, marker included.)
#[test]
fn accessible_names_drop_the_access_key_marker() {
    use rustolonia_core::a11y;
    let w = load(
        r#"<StackPanel>
             <Menu><MenuItem Name="File" Header="_File"/>
               <MenuItem Name="Edit"><MenuItem.Header><AccessText Text="_Edit"/></MenuItem.Header></MenuItem></Menu>
             <Label Name="L1" Content="_User"/>
             <Label Name="L2"><AccessText Text="_Password"/></Label>
           </StackPanel>"#,
    );
    settle(w);
    let update = with_ui(|ui| a11y::build(ui, w, 1.0));
    let node = |name: &str| {
        let id = named(w, name);
        update
            .nodes
            .iter()
            .find(|(n, _)| *n == a11y::ak_id(id))
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| panic!("{name} in the tree"))
    };
    assert_eq!(node("File").label(), Some("File"));
    assert_eq!(node("Edit").label(), Some("Edit"));
    assert_eq!(node("L1").value(), Some("User"));
    assert_eq!(node("L2").value(), Some("Password"));
}
