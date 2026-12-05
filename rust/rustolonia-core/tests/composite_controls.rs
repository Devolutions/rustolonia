//! The composite controls: templates load, parts are wired, and their
//! behaviour works without a host.

use rustolonia_core::controls::composite::{self, part};
use rustolonia_core::geom::Size;
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId, RoutedEvent};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, input, layout, Value};
use std::cell::Cell;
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

fn named(window: NodeId, name: &str) -> NodeId {
    with_ui(|ui| {
        ui.find_name(window, name)
            .unwrap_or_else(|| panic!("no {name}"))
    })
}

fn part_of(id: NodeId, name: &str) -> NodeId {
    with_ui(|ui| part(ui, id, name).unwrap_or_else(|| panic!("no part {name}")))
}

fn click(window: NodeId, id: NodeId) {
    with_ui(|ui| input::click(ui, id));
    settle(window);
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

#[test]
fn calendar_shows_month_and_selects_a_day() {
    anim::set_clock(Some(0.0));
    let w = load(r#"<Calendar Name="C" DisplayDate="2026-12-01"/>"#);
    settle(w);
    let cal = named(w, "C");
    let header = part_of(cal, "PART_HeaderButton");
    let text = with_ui(|ui| ui.get(header, p::CONTENT).display_string());
    assert_eq!(text, "December 2026");
    let days = part_of(cal, "PART_Days");
    let cells = with_ui(|ui| ui.children(days).to_vec());
    assert_eq!(cells.len(), 42);
    // December 1st 2026 is a Tuesday: the grid starts on Sunday Nov 29.
    let first = with_ui(|ui| ui.get(cells[0], p::TAG).display_string());
    assert_eq!(first, "2026-11-29");
    let changed = counter(cal, "SelectedDatesChanged");
    click(w, cells[10]);
    let selected = with_ui(|ui| ui.get(cal, p::SELECTED_DATE).display_string());
    assert_eq!(selected, "2026-12-09");
    assert_eq!(changed.get(), 1);
    assert!(with_ui(|ui| ui.node(cells[10]).has_class("selected")));
    // Next month, then zoom out to the year view.
    click(w, part_of(cal, "PART_NextButton"));
    let text = with_ui(|ui| ui.get(header, p::CONTENT).display_string());
    assert_eq!(text, "January 2027");
    click(w, header);
    assert_eq!(with_ui(|ui| ui.get_i64(cal, p::DISPLAY_MODE)), 1);
    let visible = with_ui(|ui| {
        ui.children(days)
            .iter()
            .filter(|c| ui.get_bool(**c, p::IS_VISIBLE))
            .count()
    });
    assert_eq!(visible, 12);
}

#[test]
fn split_buttons_click_and_toggle() {
    let w = load(
        r#"<StackPanel>
             <SplitButton Name="S" Content="Go"/>
             <ToggleSplitButton Name="T" Content="Bold"/>
           </StackPanel>"#,
    );
    settle(w);
    let s = named(w, "S");
    let clicks = counter(s, "Click");
    click(w, part_of(s, "PART_PrimaryButton"));
    assert_eq!(clicks.get(), 1);
    click(w, part_of(s, "PART_SecondaryButton"));
    assert_eq!(clicks.get(), 1, "the drop-down part does not click");
    let t = named(w, "T");
    click(w, part_of(t, "PART_PrimaryButton"));
    assert_eq!(with_ui(|ui| ui.get(t, p::IS_CHECKED).as_bool()), Some(true));
}

#[test]
fn auto_complete_filters_and_commits() {
    let w = load(
        r#"<AutoCompleteBox Name="A" FilterMode="StartsWith">
             <AutoCompleteBox.ItemsSource>
               <x:Array Type="x:String">
                 <x:String>Apple</x:String>
                 <x:String>Apricot</x:String>
                 <x:String>Banana</x:String>
               </x:Array>
             </AutoCompleteBox.ItemsSource>
           </AutoCompleteBox>"#,
    );
    settle(w);
    let a = named(w, "A");
    let tb = part_of(a, "PART_TextBox");
    with_ui(|ui| {
        input::set_focus(ui, Some(tb));
        input::insert_text(ui, tb, "ap");
    });
    settle(w);
    assert!(with_ui(|ui| ui.get_bool(a, p::IS_DROP_DOWN_OPEN)));
    let list = part_of(a, "PART_SelectingItemsControl");
    let count = with_ui(|ui| controls::items::item_count(ui, list));
    assert_eq!(count, 2);
    // Down selects the first match into the text; Enter commits.
    with_ui(|ui| composite::key_down(ui, tb, input::key::DOWN, 0));
    settle(w);
    with_ui(|ui| composite::key_down(ui, tb, input::key::ENTER, 0));
    settle(w);
    assert_eq!(with_ui(|ui| ui.get_string(a, p::TEXT)), "Apple");
    assert_eq!(
        with_ui(|ui| ui.get(a, p::SELECTED_ITEM).display_string()),
        "Apple"
    );
    assert!(!with_ui(|ui| ui.get_bool(a, p::IS_DROP_DOWN_OPEN)));
}

#[test]
fn date_and_time_pickers_accept_the_selection() {
    let w = load(
        r#"<StackPanel>
             <DatePicker Name="D"/>
             <TimePicker Name="T" ClockIdentifier="24HourClock"/>
           </StackPanel>"#,
    );
    settle(w);
    let d = named(w, "D");
    let month_text = part_of(d, "PART_MonthTextBlock");
    assert_eq!(with_ui(|ui| ui.get_string(month_text, p::TEXT)), "month");
    click(w, part_of(d, "PART_FlyoutButton"));
    assert!(with_ui(|ui| ui.get_bool(d, p::IS_DROP_DOWN_OPEN)));
    let months = part_of(d, "PART_MonthSelector");
    let years = part_of(d, "PART_YearSelector");
    let days = part_of(d, "PART_DaySelector");
    with_ui(|ui| {
        ui.set(months, p::SELECTED_INDEX, Value::Int(1));
        ui.set(days, p::SELECTED_INDEX, Value::Int(30));
        let y2024 = 2024 - (rustolonia_core::date::Date::today().year - 100);
        ui.set(years, p::SELECTED_INDEX, Value::Int(y2024 as i64));
    });
    click(w, part_of(d, "PART_AcceptButton"));
    let date = with_ui(|ui| rustolonia_core::date::date_of(&ui.get(d, p::SELECTED_DATE)));
    assert_eq!(
        date.map(|d| d.iso()).as_deref(),
        Some("2024-02-29"),
        "day clamped to February"
    );
    assert_eq!(with_ui(|ui| ui.get_string(month_text, p::TEXT)), "February");

    let t = named(w, "T");
    let period = part_of(t, "PART_PeriodTextBlock");
    assert!(
        !with_ui(|ui| ui.get_bool(period, p::IS_VISIBLE)),
        "24h clock has no AM/PM"
    );
    click(w, part_of(t, "PART_FlyoutButton"));
    with_ui(|ui| {
        ui.set(
            part(ui, t, "PART_HourSelector").unwrap(),
            p::SELECTED_INDEX,
            Value::Int(14),
        );
        ui.set(
            part(ui, t, "PART_MinuteSelector").unwrap(),
            p::SELECTED_INDEX,
            Value::Int(5),
        );
    });
    click(w, part_of(t, "PART_AcceptButton"));
    assert_eq!(with_ui(|ui| ui.get_string(t, p::SELECTED_TIME)), "14:05:00");
}

#[test]
fn pips_pager_windows_its_pips() {
    let w = load(r#"<PipsPager Name="P" NumberOfPages="10" MaxVisiblePips="5"/>"#);
    settle(w);
    let pager = named(w, "P");
    let list = part_of(pager, "PART_PipsPagerList");
    let shown = with_ui(|ui| {
        ui.children(list)
            .iter()
            .filter(|c| ui.get_bool(**c, p::IS_VISIBLE))
            .count()
    });
    assert_eq!(shown, 5);
    let prev = part_of(pager, "PART_PreviousButton");
    assert!(!with_ui(|ui| ui.get_bool(prev, p::IS_ENABLED)));
    click(w, part_of(pager, "PART_NextButton"));
    assert_eq!(with_ui(|ui| ui.get_i64(pager, p::SELECTED_PAGE_INDEX)), 1);
    with_ui(|ui| ui.set(pager, p::SELECTED_PAGE_INDEX, Value::Int(9)));
    settle(w);
    let last = with_ui(|ui| ui.children(list)[4]);
    assert_eq!(with_ui(|ui| ui.get_i64(last, p::TAG)), 9);
    assert!(with_ui(|ui| ui.node(last).has_class("selected")));
}

#[test]
fn flex_panel_grows_and_justifies() {
    let w = load(
        r#"<FlexPanel Name="F" Width="300" Height="100" HorizontalAlignment="Left" VerticalAlignment="Top"
                      JustifyContent="SpaceBetween" AlignItems="Center">
             <Border Name="A" Width="50" Height="20"/>
             <Border Name="B" Height="40" Flex.Grow="1" MinWidth="10"/>
             <Border Name="C" Width="50" Height="20"/>
           </FlexPanel>"#,
    );
    settle(w);
    let bounds = |n: &str| {
        let id = named(w, n);
        with_ui(|ui| ui.node(id).bounds)
    };
    let (a, b, c) = (bounds("A"), bounds("B"), bounds("C"));
    assert_eq!(a.x, 0.0);
    assert_eq!(c.x, 250.0);
    assert!(
        (b.x - 50.0).abs() < 0.5 && (b.width - 200.0).abs() < 0.5,
        "{b:?}"
    );
    assert!((a.y - 40.0).abs() < 0.5, "centered cross axis: {a:?}");
}

#[test]
fn flex_panel_wraps_columns() {
    let w = load(
        r#"<FlexPanel Name="F" Width="120" Height="200" HorizontalAlignment="Left" VerticalAlignment="Top"
                      Wrap="Wrap" ColumnSpacing="10" RowSpacing="5" AlignContent="FlexStart" AlignItems="FlexStart">
             <Border Name="A" Width="50" Height="20"/>
             <Border Name="B" Width="50" Height="20"/>
             <Border Name="C" Width="50" Height="20"/>
           </FlexPanel>"#,
    );
    settle(w);
    let (c, b) = (named(w, "C"), named(w, "B"));
    let c = with_ui(|ui| ui.node(c).bounds);
    assert_eq!((c.x, c.y), (0.0, 25.0));
    let b = with_ui(|ui| ui.node(b).bounds);
    assert_eq!(b.x, 60.0);
}

#[test]
fn masked_text_box_fills_the_mask() {
    let w = load(r#"<MaskedTextBox Name="M" Mask="(000) 000-0000"/>"#);
    settle(w);
    let m = named(w, "M");
    assert_eq!(with_ui(|ui| ui.get_string(m, p::TEXT)), "(___) ___-____");
    with_ui(|ui| {
        ui.node_mut(m).state.caret = 0;
        input::insert_text(ui, m, "555x1234567");
    });
    assert_eq!(with_ui(|ui| ui.get_string(m, p::TEXT)), "(555) 123-4567");
    assert!(with_ui(|ui| composite::mask_completed(ui, m)));
    with_ui(|ui| {
        input::set_focus(ui, Some(m));
        input::key_down(
            ui,
            w,
            rustolonia_core::tree::KeyArgs {
                key: input::key::BACK,
                ..Default::default()
            },
        )
    });
    assert_eq!(with_ui(|ui| ui.get_string(m, p::TEXT)), "(555) 123-456_");
}

#[test]
fn notifications_show_and_expire() {
    anim::set_clock(Some(100.0));
    let w = load(r#"<WindowNotificationManager Name="N" Position="BottomRight" MaxItems="2"/>"#);
    settle(w);
    let n = named(w, "N");
    let closed = Rc::new(Cell::new(false));
    let c2 = closed.clone();
    let card = with_ui(|ui| {
        composite::show_notification(
            ui,
            n,
            "Saved",
            "Your file was saved.",
            1,
            2.0,
            composite::NotificationCallbacks {
                on_click: None,
                on_close: Some(Box::new(move || c2.set(true))),
            },
        )
        .unwrap()
    });
    settle(w);
    assert!(with_ui(|ui| ui.parent(card).is_some()));
    let bit = with_ui(|ui| ui.pseudo_bit_lookup("success").unwrap());
    assert!(with_ui(|ui| ui.has_pseudo(card, bit)));
    anim::set_clock(Some(102.5));
    settle(w);
    assert!(with_ui(|ui| ui.get_bool(card, p::IS_CLOSING)));
    anim::set_clock(Some(103.0));
    settle(w);
    assert!(with_ui(|ui| ui.get_bool(card, p::IS_CLOSED)));
    assert!(with_ui(|ui| ui.parent(card).is_none()));
    assert!(closed.get());
}

#[test]
fn carousel_shows_one_page() {
    let w = load(
        r#"<Carousel Name="C" Width="200" Height="100">
             <Border Background="Red"/>
             <Border Background="Green"/>
             <Border Background="Blue"/>
           </Carousel>"#,
    );
    settle(w);
    let c = named(w, "C");
    let visible = || {
        with_ui(|ui| {
            controls::items::containers(ui, c)
                .into_iter()
                .map(|x| ui.get_bool(x, p::IS_VISIBLE))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(visible(), vec![true, false, false]);
    with_ui(|ui| composite::carousel_step(ui, c, 1));
    settle(w);
    assert_eq!(visible(), vec![false, true, false]);
}

#[test]
fn command_bar_places_commands() {
    let w = load(
        r#"<CommandBar Name="B">
             <CommandBar.PrimaryCommands>
               <CommandBarButton Name="Add" Label="Add"/>
               <CommandBarSeparator/>
               <CommandBarToggleButton Name="Pin" Label="Pin"/>
             </CommandBar.PrimaryCommands>
             <CommandBar.SecondaryCommands>
               <CommandBarButton Name="Settings" Label="Settings"/>
             </CommandBar.SecondaryCommands>
           </CommandBar>"#,
    );
    settle(w);
    let bar = named(w, "B");
    let primary = part_of(bar, "PART_PrimaryItemsHost");
    assert_eq!(with_ui(|ui| ui.children(primary).len()), 3);
    let settings = named(w, "Settings");
    assert!(with_ui(|ui| ui.get_bool(settings, p::IS_IN_OVERFLOW)));
    let overflow = part_of(bar, "PART_OverflowButton");
    assert!(with_ui(|ui| ui.get_bool(overflow, p::IS_VISIBLE)));
    click(w, overflow);
    assert!(with_ui(|ui| ui.get_bool(bar, p::IS_OPEN)));
    click(w, settings);
    assert!(
        !with_ui(|ui| ui.get_bool(bar, p::IS_OPEN)),
        "clicking an overflow item closes it"
    );
}

#[test]
fn hyperlink_marks_visited_and_spinner_spins() {
    let w = load(
        r#"<StackPanel>
             <HyperlinkButton Name="H" Content="Docs"/>
             <ButtonSpinner Name="S" Content="3" ValidSpinDirection="Increase"/>
           </StackPanel>"#,
    );
    settle(w);
    let h = named(w, "H");
    click(w, h);
    assert!(with_ui(|ui| ui.get_bool(h, p::IS_VISITED)));
    let s = named(w, "S");
    let spins = counter(s, "Spin");
    let dec = part_of(s, "PART_DecreaseButton");
    assert!(!with_ui(|ui| ui.get_bool(dec, p::IS_ENABLED)));
    click(w, part_of(s, "PART_IncreaseButton"));
    assert_eq!(spins.get(), 1);
}

#[test]
fn calendar_date_picker_opens_and_parses() {
    let w = load(r#"<CalendarDatePicker Name="P"/>"#);
    settle(w);
    let picker = named(w, "P");
    let tb = part_of(picker, "PART_TextBox");
    with_ui(|ui| ui.set(tb, p::TEXT, Value::str("2026-03-14")));
    with_ui(|ui| composite::key_down(ui, tb, input::key::ENTER, 0));
    settle(w);
    assert_eq!(
        with_ui(|ui| ui.get_string(picker, p::SELECTED_DATE)),
        "2026-03-14"
    );
    assert_eq!(with_ui(|ui| ui.get_string(tb, p::TEXT)), "3/14/2026");
    click(w, part_of(picker, "PART_Button"));
    let cal = part_of(picker, "PART_Calendar");
    assert_eq!(
        with_ui(|ui| ui.get_string(cal, p::DISPLAY_DATE)),
        "2026-03-01"
    );
    assert!(
        with_ui(|ui| ui.parent(cal).is_some()),
        "calendar shown in the popup"
    );
    // Picking a day sets the date and closes the drop-down.
    let days = part_of(cal, "PART_Days");
    let day = with_ui(|ui| {
        ui.children(days)
            .iter()
            .copied()
            .find(|c| ui.get_string(*c, p::TAG) == "2026-03-20")
            .unwrap()
    });
    click(w, day);
    assert_eq!(
        with_ui(|ui| ui.get_string(picker, p::SELECTED_DATE)),
        "2026-03-20"
    );
    assert!(!with_ui(|ui| ui.get_bool(picker, p::IS_DROP_DOWN_OPEN)));
    assert!(with_ui(|ui| ui.window_of(cal).is_none()), "popup closed");
}

#[test]
fn layout_transform_swaps_a_quarter_turn() {
    let w = load(
        r#"<StackPanel Orientation="Horizontal" VerticalAlignment="Top" HorizontalAlignment="Left">
             <LayoutTransformControl Name="L">
               <LayoutTransformControl.LayoutTransform>
                 <RotateTransform Angle="90"/>
               </LayoutTransformControl.LayoutTransform>
               <Border Width="100" Height="20" Background="Red"/>
             </LayoutTransformControl>
             <Border Name="After" Width="10" Height="10"/>
           </StackPanel>"#,
    );
    settle(w);
    let l = named(w, "L");
    let b = with_ui(|ui| ui.node(l).bounds);
    assert_eq!((b.width, b.height), (20.0, 100.0));
    let after = named(w, "After");
    assert_eq!(with_ui(|ui| ui.node(after).bounds.x), 20.0);
}

#[test]
fn selectable_text_block_selects_and_reports() {
    let w = load(r#"<SelectableTextBlock Name="S" Text="Hello world"/>"#);
    settle(w);
    let s = named(w, "S");
    with_ui(|ui| {
        input::set_focus(ui, Some(s));
        composite::key_down(
            ui,
            s,
            input::key::A,
            rustolonia_core::tree::modifiers::CONTROL,
        )
    });
    assert_eq!(with_ui(|ui| ui.get_i64(s, p::SELECTION_END)), 11);
    with_ui(|ui| {
        ui.set(s, p::SELECTION_START, Value::Int(6));
        ui.set(s, p::SELECTION_END, Value::Int(11));
    });
    assert_eq!(with_ui(|ui| input::block_selected_text(ui, s)), "world");
}

#[test]
fn tray_icon_control_mirrors_its_tray_and_clicks() {
    use rustolonia_core::props;
    use rustolonia_core::tray::{self, TrayEvent};
    let icon = with_ui(|ui| {
        let icon = ui.create("TrayIcon");
        ui.set(icon, props::prop("ToolTipText"), Value::str("Status"));
        icon
    });
    let clicked = counter(icon, "Clicked");
    let t = tray::tray_of(icon).expect("a tray for the control");
    assert_eq!(tray::state_of(t), Some(("Status".into(), true, None)));
    with_ui(|ui| ui.set(icon, props::prop("IsVisible"), Value::Bool(false)));
    assert_eq!(tray::state_of(t).map(|s| s.1), Some(false));
    tray::dispatch(t, TrayEvent::Activate);
    flush_effects();
    assert_eq!(clicked.get(), 1);
    tray::node_destroyed(icon);
    assert!(tray::state_of(t).is_none());
}

#[test]
fn ime_composition_shows_then_commits() {
    let w = load(r#"<TextBox x:Name="tb" Text="ab" Width="200"/>"#);
    settle(w);
    let tb = named(w, "tb");
    with_ui(|ui| {
        input::set_focus(ui, Some(tb));
        ui.node_mut(tb).state.caret = 1;
        input::set_preedit(ui, "かな", Some((3, 3)));
        assert_eq!(layout::display_text(ui, tb), "aかなb");
        assert_eq!(ui.get_string(tb, p::TEXT), "ab");
        assert!(input::caret_rect(ui, tb).is_some());
        input::text_input(ui, w, "仮名");
        assert!(ui.node(tb).state.preedit.is_none());
    });
    settle(w);
    with_ui(|ui| assert_eq!(ui.get_string(tb, p::TEXT), "a仮名b"));
}

#[test]
fn drag_and_drop_between_controls() {
    use rustolonia_core::dnd::{self, effects, DataObject};
    use rustolonia_core::geom::Point;
    use rustolonia_core::tree::EventArgs;
    let w = load(
        r#"<StackPanel>
             <Border x:Name="src" Height="50" Background="Red"/>
             <Border x:Name="dst" Height="50" Background="Blue" DragDrop.AllowDrop="True"/>
           </StackPanel>"#,
    );
    settle(w);
    let (src, dst) = (named(w, "src"), named(w, "dst"));
    let dropped = Rc::new(std::cell::RefCell::new(String::new()));
    let d = dropped.clone();
    with_ui(|ui| {
        ui.add_handler(
            dst,
            "Drop",
            Rc::new(move |e: &mut RoutedEvent| {
                if let EventArgs::Drag(a) = &mut e.args {
                    *d.borrow_mut() = a.data.text.clone().unwrap_or_default();
                    a.effect = effects::COPY;
                }
            }),
        )
    });
    let entered = counter(dst, "DragEnter");
    let result = Rc::new(Cell::new(-1));
    let r = result.clone();
    with_ui(|ui| {
        dnd::do_drag_drop(
            ui,
            src,
            DataObject::text("hello"),
            effects::COPY | effects::MOVE,
            move |e| r.set(e),
        );
        input::pointer_moved(ui, w, Point::new(20.0, 70.0), 0);
    });
    flush_effects();
    assert_eq!(entered.get(), 1);
    assert_eq!(dnd::current_effect(), Some(effects::MOVE));
    with_ui(|ui| input::pointer_released(ui, w, Point::new(20.0, 70.0), 0, 0));
    flush_effects();
    assert_eq!(*dropped.borrow(), "hello");
    assert_eq!(result.get(), effects::COPY);
    assert!(!dnd::is_dragging());

    // Dropping where nothing accepts it completes with no effect.
    let r = result.clone();
    with_ui(|ui| {
        dnd::do_drag_drop(ui, src, DataObject::text("x"), effects::COPY, move |e| {
            r.set(e)
        });
        input::pointer_moved(ui, w, Point::new(20.0, 20.0), 0);
        input::pointer_released(ui, w, Point::new(20.0, 20.0), 0, 0);
    });
    flush_effects();
    assert_eq!(result.get(), effects::NONE);
}

#[test]
fn overflowing_popup_gets_its_own_window() {
    use rustolonia_core::geom::Rect;
    let w = load(
        r#"<Canvas>
             <ComboBox x:Name="cb" Canvas.Left="10" Canvas.Top="570" Width="120">
               <ComboBoxItem>One</ComboBoxItem><ComboBoxItem>Two</ComboBoxItem>
               <ComboBoxItem>Three</ComboBoxItem><ComboBoxItem>Four</ComboBoxItem>
             </ComboBox>
           </Canvas>"#,
    );
    settle(w);
    let cb = named(w, "cb");
    // The screen extends well past the window, as on a desktop.
    layout::set_screen_area(Some(Rect::new(-200.0, -200.0, 1600.0, 1400.0)));
    with_ui(|ui| ui.set(cb, p::IS_DROP_DOWN_OPEN, Value::Bool(true)));
    settle(w);
    let (os, bounds) = with_ui(|ui| {
        let overlay = controls::overlay_of(ui, w).expect("overlay");
        let root = *ui.children(overlay).last().expect("popup root");
        (ui.node(root).state.os_popup, ui.node(root).bounds)
    });
    layout::set_screen_area(None);
    assert!(os, "the drop-down leaves the window");
    assert!(
        bounds.bottom() > 600.0,
        "not clamped to the window: {bounds:?}"
    );
}

#[test]
fn accessibility_tree_names_roles_and_acts() {
    use accesskit::{Action, ActionRequest, Role, Toggled};
    use rustolonia_core::a11y;
    let w = load(
        r#"<StackPanel>
             <TextBlock Text="Settings"/>
             <Button x:Name="ok">OK</Button>
             <CheckBox x:Name="cb">Remember me</CheckBox>
             <TextBox x:Name="tb" Text="abc" Watermark="Name"/>
           </StackPanel>"#,
    );
    settle(w);
    let (ok, cb, tb) = (named(w, "ok"), named(w, "cb"), named(w, "tb"));
    let update = with_ui(|ui| a11y::build(ui, w, 2.0));
    let find = |id: NodeId| {
        update
            .nodes
            .iter()
            .find(|(n, _)| *n == a11y::ak_id(id))
            .map(|(_, n)| n.clone())
            .expect("node in the tree")
    };
    let root = find(w);
    assert_eq!(root.role(), Role::Window);
    assert_eq!(root.children().len(), 4, "panels are flattened");
    let label = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Label)
        .map(|(_, n)| n.value().unwrap_or_default().to_string());
    assert_eq!(label.as_deref(), Some("Settings"));
    assert_eq!(find(ok).role(), Role::Button);
    assert_eq!(find(ok).label(), Some("OK"));
    assert!(find(ok).children().is_empty(), "button content is its name");
    assert_eq!(find(cb).toggled(), Some(Toggled::False));
    assert_eq!(find(tb).role(), Role::TextInput);
    assert_eq!(find(tb).value(), Some("abc"));
    assert_eq!(find(tb).placeholder(), Some("Name"));
    with_ui(|ui| {
        a11y::perform(
            ui,
            ActionRequest {
                action: Action::Click,
                target: a11y::ak_id(cb),
                data: None,
            },
        )
    });
    settle(w);
    let update = with_ui(|ui| a11y::build(ui, w, 1.0));
    let toggled = update
        .nodes
        .iter()
        .find(|(n, _)| *n == a11y::ak_id(cb))
        .and_then(|(_, n)| n.toggled());
    assert_eq!(toggled, Some(Toggled::True));
}
