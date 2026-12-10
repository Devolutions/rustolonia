//! Text content of an item container is also its `TextSearch.Text`, so an
//! editable `ComboBox` shows the selected item's text (not
//! `Avalonia.Controls.TextBlock`, the type name of the text block that
//! carries text content over the ABI) and typing an item's text selects it.
//! Runs on the compiled core: the Rust core in process, or the .NET core from
//! a desktop host (`RUSTOLONIA_HOST_LIB`); without a .NET host it reports
//! that it skipped.
//!
//! It runs without the test harness: the UI thread is the main thread, which
//! must outlive the host, so the process exits instead of returning.

use rustolonia::{
    App, Border, ComboBox, ComboBoxItem, ListBox, ListBoxItem, StackPanel, TextBlock,
};

fn main() {
    let Ok(app) = App::load_from_env() else {
        println!("combo_box_item_text: skipped, no host (set RUSTOLONIA_HOST_LIB)");
        std::process::exit(0);
    };
    let code = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(app))) {
        Ok(()) => {
            println!("combo_box_item_text: ok");
            0
        }
        Err(_) => 101,
    };
    std::process::exit(code);
}

fn run(app: App) {
    let session = app.start_offscreen().expect("start offscreen");

    let first = ComboBoxItem::new().unwrap();
    first.set_content_text("First").unwrap();
    let second = ComboBoxItem::new().unwrap();
    second.set_content("Second").unwrap();
    // A TextBlock the application builds itself is text content too.
    let third = ComboBoxItem::new().unwrap();
    let third_text = TextBlock::new().unwrap();
    third_text.set_text("Third").unwrap();
    third.set_content(&third_text).unwrap();
    // A TextSearch.Text the application set is kept when the content changes.
    let fourth = ComboBoxItem::new().unwrap();
    fourth.set_text_search_text("Fourth").unwrap();
    fourth.set_content("[4] Fourth item").unwrap();

    assert_eq!(first.text_search_text().unwrap().as_deref(), Some("First"));
    assert_eq!(
        second.text_search_text().unwrap().as_deref(),
        Some("Second")
    );
    assert_eq!(third.text_search_text().unwrap().as_deref(), Some("Third"));
    assert_eq!(
        fourth.text_search_text().unwrap().as_deref(),
        Some("Fourth")
    );

    let combo = ComboBox::new().unwrap();
    combo.set_editable(true).unwrap();
    let items = combo.items().unwrap();
    for item in [&first, &second, &third, &fourth] {
        items.add(item).unwrap();
    }
    let root = Border::new().unwrap();
    root.set_child(&combo).unwrap();
    let view = session.create_view(&root, 320, 120, 1.0).unwrap();
    view.update().unwrap();

    combo.set_selected_index(1).unwrap();
    assert_eq!(combo.text().unwrap().as_deref(), Some("Second"));
    combo.set_selected_index(0).unwrap();
    assert_eq!(combo.text().unwrap().as_deref(), Some("First"));
    combo.set_selected_index(3).unwrap();
    assert_eq!(combo.text().unwrap().as_deref(), Some("Fourth"));

    // Typing an item's text in the editable box selects it.
    combo.set_text("third").unwrap();
    assert_eq!(combo.selected_index().unwrap(), 2);

    // New text content replaces text that came from content; content that is
    // not text clears it.
    second.set_content_text("Second, renamed").unwrap();
    assert_eq!(
        second.text_search_text().unwrap().as_deref(),
        Some("Second, renamed")
    );
    second.set_content(&StackPanel::new().unwrap()).unwrap();
    assert_eq!(second.text_search_text().unwrap().unwrap_or_default(), "");
    // Neither touches a TextSearch.Text the application set.
    fourth.set_content(&StackPanel::new().unwrap()).unwrap();
    assert_eq!(
        fourth.text_search_text().unwrap().as_deref(),
        Some("Fourth")
    );

    // ListBoxItem behaves the same.
    let list = ListBox::new().unwrap();
    let list_item = ListBoxItem::new().unwrap();
    list_item.set_content_text("Listed").unwrap();
    list.items().unwrap().add(&list_item).unwrap();
    assert_eq!(
        list_item.text_search_text().unwrap().as_deref(),
        Some("Listed")
    );

    drop(view);
}
