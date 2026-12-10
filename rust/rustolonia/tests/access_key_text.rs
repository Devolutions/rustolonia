//! Text set as the content or header of a control whose template recognizes
//! access keys (buttons, labels, menu items, tab headers) crosses the ABI as
//! an `AccessText`, so `"_File"` shows `File` with `F` as its access key, as
//! Avalonia's presenters do with string content. Other text stays a
//! `TextBlock`. Runs on the compiled core: the Rust core in process, or the
//! .NET core from a desktop host (`RUSTOLONIA_HOST_LIB`); without a .NET host
//! it reports that it skipped.
//!
//! It runs without the test harness: the UI thread is the main thread, which
//! must outlive the host, so the process exits instead of returning.

use rustolonia::{
    AccessText, App, Border, Button, CheckBox, ComboBoxItem, ContentControl, Control, Label, Menu,
    MenuItem, Signal, StackPanel, TabControl, TabItem, TextBlock,
};

fn main() {
    let Ok(app) = App::load_from_env() else {
        println!("access_key_text: skipped, no host (set RUSTOLONIA_HOST_LIB)");
        std::process::exit(0);
    };
    let code = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(app))) {
        Ok(()) => {
            println!("access_key_text: ok");
            0
        }
        Err(_) => 101,
    };
    std::process::exit(code);
}

/// The text of `control` when it is an `AccessText`; `None` when it is any
/// other control (a plain `TextBlock` included).
fn access_text(control: Option<Control>) -> Option<String> {
    let control = control.expect("content");
    control
        .cast::<AccessText>()
        .map(|text| text.text().unwrap().unwrap_or_default())
}

fn plain_text(control: Option<Control>) -> String {
    let control = control.expect("content");
    assert!(control.cast::<AccessText>().is_none(), "plain text block");
    let text = control.cast::<TextBlock>().expect("a text block");
    text.text().unwrap().unwrap_or_default()
}

fn run(app: App) {
    let session = app.start_offscreen().expect("start offscreen");
    let scope = session.scope();

    // Imperative setters.
    let button = Button::new().unwrap();
    button.set_content("_Apply").unwrap();
    assert_eq!(
        access_text(button.content().unwrap()).as_deref(),
        Some("_Apply")
    );
    let check = CheckBox::new().unwrap();
    check.set_content_text("_Remember me").unwrap();
    assert_eq!(
        access_text(check.content().unwrap()).as_deref(),
        Some("_Remember me")
    );
    let label = Label::new().unwrap();
    label.set_content(String::from("_Name")).unwrap();
    assert_eq!(
        access_text(label.content().unwrap()).as_deref(),
        Some("_Name")
    );
    let file = MenuItem::new().unwrap();
    file.set_header("_File").unwrap();
    assert_eq!(
        access_text(file.header().unwrap()).as_deref(),
        Some("_File")
    );
    let tab = TabItem::new().unwrap();
    tab.set_header_text("_General").unwrap();
    assert_eq!(
        access_text(tab.header().unwrap()).as_deref(),
        Some("_General")
    );
    // A control the application builds is passed as it is.
    let own = TextBlock::new().unwrap();
    own.set_text("_Literal").unwrap();
    let literal = Button::new().unwrap();
    literal.set_content(&own).unwrap();
    assert_eq!(plain_text(literal.content().unwrap()), "_Literal");
    // Templates that do not recognize access keys get a text block.
    let plain = ContentControl::new().unwrap();
    plain.set_content("_Plain").unwrap();
    assert_eq!(plain_text(plain.content().unwrap()), "_Plain");
    let item = ComboBoxItem::new().unwrap();
    item.set_content("_Item").unwrap();
    assert_eq!(plain_text(item.content().unwrap()), "_Item");
    assert_eq!(item.text_search_text().unwrap().as_deref(), Some("_Item"));

    // Declarative builders, static and reactive text.
    let caption = Signal::new(String::from("_Save"));
    let ok = Button::el().content("_OK").build(scope).unwrap();
    assert_eq!(access_text(ok.content().unwrap()).as_deref(), Some("_OK"));
    let save = Button::el().content(caption).build(scope).unwrap();
    assert_eq!(
        access_text(save.content().unwrap()).as_deref(),
        Some("_Save")
    );
    caption.set(String::from("Save _as"));
    assert_eq!(
        access_text(save.content().unwrap()).as_deref(),
        Some("Save _as")
    );
    let edit = MenuItem::el()
        .header(|| String::from("_Edit"))
        .build(scope)
        .unwrap();
    assert_eq!(
        access_text(edit.header().unwrap()).as_deref(),
        Some("_Edit")
    );
    let shown = ContentControl::el().content("_Shown").build(scope).unwrap();
    assert_eq!(plain_text(shown.content().unwrap()), "_Shown");

    // They lay out and draw.
    let menu = Menu::new().unwrap();
    menu.items().unwrap().add(&file).unwrap();
    menu.items().unwrap().add(&edit).unwrap();
    let tabs = TabControl::new().unwrap();
    tabs.items().unwrap().add(&tab).unwrap();
    let panel = StackPanel::new().unwrap();
    let children = panel.children().unwrap();
    children.add(&menu).unwrap();
    children.add(&button).unwrap();
    children.add(&check).unwrap();
    children.add(&label).unwrap();
    children.add(&ok).unwrap();
    children.add(&save).unwrap();
    children.add(&tabs).unwrap();
    let root = Border::new().unwrap();
    root.set_child(&panel).unwrap();
    let view = session.create_view(&root, 480, 480, 1.0).unwrap();
    view.update().unwrap();
}
