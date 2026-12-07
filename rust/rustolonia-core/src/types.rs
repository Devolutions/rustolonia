//! Control types: Avalonia type names, their base types (for `:is()` and
//! `x:DataType` checks) and the behavior kind that drives layout, rendering,
//! templating and input.

use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Control,
    Panel,
    StackPanel,
    DockPanel,
    Grid,
    WrapPanel,
    Canvas,
    UniformGrid,
    RelativePanel,
    Border,
    Decorator,
    ContentControl,
    ContentPresenter,
    ItemsPresenter,
    TextBlock,
    TextBox,
    Button,
    ToggleButton,
    CheckBox,
    RadioButton,
    RepeatButton,
    ScrollViewer,
    ScrollContentPresenter,
    ScrollBar,
    ItemsControl,
    ListBox,
    ListBoxItem,
    ComboBox,
    ComboBoxItem,
    TreeView,
    TreeViewItem,
    ProgressBar,
    Slider,
    Image,
    Rectangle,
    Ellipse,
    Line,
    Path,
    Polygon,
    Polyline,
    Separator,
    Window,
    UserControl,
    Menu,
    MenuItem,
    NativeMenuBar,
    PixelSurface,
    Expander,
    TabControl,
    TabItem,
    ToggleSwitch,
    GridSplitter,
    Viewbox,
    LayoutTransform,
    ToolTip,
    Popup,
    ContextMenu,
    NumericUpDown,
    Label,
    HeaderedContentControl,
    Thumb,
    TableView,
    TableViewRow,
    TableViewCell,
    TableViewColumn,
    TableViewHeader,
    SplitView,
    Spinner,
    PathIcon,
    OverlayLayer,
    Flyout,
    /// A templated control whose parts `controls::composite` wires (Calendar,
    /// pickers, AutoCompleteBox, PipsPager, notification manager).
    Composite,
    /// A templated content control wired by `controls::composite`
    /// (SplitButton, ButtonSpinner, CommandBar, RefreshContainer, ...).
    CompositeContent,
    Carousel,
    FlexPanel,
    Arc,
    Sector,
    /// A document inline (`Run`, `Span`, `LineBreak`, ...): not a visual,
    /// it lives in a `TextBlock`'s `Inlines`.
    Inline,
    /// `Track`: lays out a range control's decrease button, thumb and increase
    /// button by its value.
    Track,
    /// `TickBar`: draws a slider's ticks.
    TickBar,
    /// `TextPresenter`: draws its text box's text, selection and caret.
    TextPresenter,
}

#[derive(Debug)]
pub struct TypeInfo {
    pub name: &'static str,
    pub base: Option<&'static str>,
    pub kind: Kind,
}

macro_rules! types {
    ($( $name:literal : $base:expr => $kind:ident ),* $(,)?) => {
        static BUILTIN_TYPES: &[TypeInfo] = &[ $( TypeInfo { name: $name, base: $base, kind: Kind::$kind } ),* ];
    };
}

types! {
    "AvaloniaObject": None => Control,
    "StyledElement": Some("AvaloniaObject") => Control,
    "Visual": Some("StyledElement") => Control,
    "Layoutable": Some("Visual") => Control,
    "InputElement": Some("Layoutable") => Control,
    "Interactive": Some("InputElement") => Control,
    "Control": Some("InputElement") => Control,
    "TemplatedControl": Some("Control") => Control,
    "Panel": Some("Control") => Panel,
    "StackPanel": Some("Panel") => StackPanel,
    "DockPanel": Some("Panel") => DockPanel,
    "Grid": Some("Panel") => Grid,
    "FormGrid": Some("Grid") => Grid,
    "WrapPanel": Some("Panel") => WrapPanel,
    "Canvas": Some("Panel") => Canvas,
    "UniformGrid": Some("Panel") => UniformGrid,
    "RelativePanel": Some("Panel") => RelativePanel,
    "VirtualizingStackPanel": Some("StackPanel") => StackPanel,
    "FlexPanel": Some("Panel") => FlexPanel,
    "Decorator": Some("Control") => Decorator,
    "Border": Some("Decorator") => Border,
    "ContentControl": Some("TemplatedControl") => ContentControl,
    "ContentPresenter": Some("Control") => ContentPresenter,
    "ItemsPresenter": Some("Control") => ItemsPresenter,
    "TextElement": Some("StyledElement") => Inline,
    "Inline": Some("TextElement") => Inline,
    "Span": Some("Inline") => Inline,
    "Bold": Some("Span") => Inline,
    "Italic": Some("Span") => Inline,
    "Underline": Some("Span") => Inline,
    "Run": Some("Inline") => Inline,
    "LineBreak": Some("Inline") => Inline,
    "InlineUIContainer": Some("Inline") => Inline,
    "TextBlock": Some("Control") => TextBlock,
    "SelectableTextBlock": Some("TextBlock") => TextBlock,
    "AccessText": Some("TextBlock") => TextBlock,
    "TextBox": Some("TemplatedControl") => TextBox,
    "MaskedTextBox": Some("TextBox") => TextBox,
    "AutoCompleteBox": Some("TemplatedControl") => Composite,
    "Button": Some("ContentControl") => Button,
    "ToggleButton": Some("Button") => ToggleButton,
    "CheckBox": Some("ToggleButton") => CheckBox,
    "RadioButton": Some("ToggleButton") => RadioButton,
    "RepeatButton": Some("Button") => RepeatButton,
    "HyperlinkButton": Some("Button") => Button,
    "DropDownButton": Some("Button") => Button,
    "SplitButton": Some("ContentControl") => CompositeContent,
    "ToggleSplitButton": Some("SplitButton") => CompositeContent,
    "ScrollViewer": Some("ContentControl") => ScrollViewer,
    "ScrollContentPresenter": Some("ContentPresenter") => ScrollContentPresenter,
    "ScrollBar": Some("TemplatedControl") => ScrollBar,
    "ItemsControl": Some("TemplatedControl") => ItemsControl,
    "SelectingItemsControl": Some("ItemsControl") => ListBox,
    "ListBox": Some("SelectingItemsControl") => ListBox,
    "ListBoxItem": Some("ContentControl") => ListBoxItem,
    "ComboBox": Some("SelectingItemsControl") => ComboBox,
    "ComboBoxItem": Some("ListBoxItem") => ComboBoxItem,
    "TreeView": Some("ItemsControl") => TreeView,
    "TreeViewItem": Some("HeaderedItemsControl") => TreeViewItem,
    "HeaderedItemsControl": Some("ItemsControl") => ItemsControl,
    "HeaderedSelectingItemsControl": Some("SelectingItemsControl") => ListBox,
    "RangeBase": Some("TemplatedControl") => ProgressBar,
    "ProgressBar": Some("RangeBase") => ProgressBar,
    "Slider": Some("RangeBase") => Slider,
    "Image": Some("Control") => Image,
    "Shape": Some("Control") => Rectangle,
    "Rectangle": Some("Shape") => Rectangle,
    "Ellipse": Some("Shape") => Ellipse,
    "Line": Some("Shape") => Line,
    "Path": Some("Shape") => Path,
    "Polygon": Some("Shape") => Polygon,
    "Polyline": Some("Shape") => Polyline,
    "Arc": Some("Shape") => Arc,
    "Sector": Some("Shape") => Sector,
    "Separator": Some("TemplatedControl") => Separator,
    "TopLevel": Some("ContentControl") => Window,
    "WindowBase": Some("TopLevel") => Window,
    "Window": Some("WindowBase") => Window,
    "UserControl": Some("ContentControl") => UserControl,
    "MenuBase": Some("SelectingItemsControl") => Menu,
    "Menu": Some("MenuBase") => Menu,
    "MenuItem": Some("HeaderedSelectingItemsControl") => MenuItem,
    "NativeMenuBar": Some("TemplatedControl") => NativeMenuBar,
    "PixelSurface": Some("Control") => PixelSurface,
    "Expander": Some("HeaderedContentControl") => Expander,
    "HeaderedContentControl": Some("ContentControl") => HeaderedContentControl,
    "GroupBox": Some("HeaderedContentControl") => HeaderedContentControl,
    "TabControl": Some("SelectingItemsControl") => TabControl,
    "TabItem": Some("HeaderedContentControl") => TabItem,
    "ToggleSwitch": Some("ToggleButton") => ToggleSwitch,
    "GridSplitter": Some("Thumb") => GridSplitter,
    "Thumb": Some("TemplatedControl") => Thumb,
    "Track": Some("Control") => Track,
    "TickBar": Some("Control") => TickBar,
    "TextPresenter": Some("Control") => TextPresenter,
    "DataValidationErrors": Some("ContentControl") => ContentControl,
    "Viewbox": Some("Control") => Viewbox,
    "LayoutTransformControl": Some("Decorator") => LayoutTransform,
    // Avalonia's internal Viewbox child, which the Viewbox scales.
    "ViewboxContainer": Some("Control") => Decorator,
    "ToolTip": Some("ContentControl") => ToolTip,
    "Popup": Some("Control") => Popup,
    "ContextMenu": Some("MenuBase") => ContextMenu,
    "FlyoutBase": Some("AvaloniaObject") => Flyout,
    "PopupFlyoutBase": Some("FlyoutBase") => Flyout,
    "Flyout": Some("PopupFlyoutBase") => Flyout,
    "MenuFlyout": Some("PopupFlyoutBase") => Flyout,
    "NumericUpDown": Some("TemplatedControl") => NumericUpDown,
    "ButtonSpinner": Some("ContentControl") => CompositeContent,
    "Spinner": Some("ContentControl") => Spinner,
    "Label": Some("ContentControl") => Label,
    "TableView": Some("ListBox") => TableView,
    "TableViewRow": Some("ListBoxItem") => TableViewRow,
    "TableViewHeader": Some("Panel") => TableViewHeader,
    "TableViewCell": Some("ContentControl") => TableViewCell,
    "TableViewColumn": Some("AvaloniaObject") => TableViewColumn,
    "SplitView": Some("ContentControl") => SplitView,
    "PathIcon": Some("TemplatedControl") => PathIcon,
    "IconElement": Some("TemplatedControl") => PathIcon,
    "TransitioningContentControl": Some("ContentControl") => CompositeContent,
    "ThemeVariantScope": Some("Decorator") => Decorator,
    "Carousel": Some("SelectingItemsControl") => Carousel,
    "OverlayLayer": Some("Panel") => OverlayLayer,
    "VisualLayerManager": Some("Decorator") => Decorator,
    "RefreshContainer": Some("ContentControl") => CompositeContent,
    "Calendar": Some("TemplatedControl") => Composite,
    "CalendarDatePicker": Some("TemplatedControl") => Composite,
    "DatePicker": Some("TemplatedControl") => Composite,
    "TimePicker": Some("TemplatedControl") => Composite,
    "CommandBar": Some("ContentControl") => CompositeContent,
    "CommandBarButton": Some("Button") => Button,
    "CommandBarToggleButton": Some("ToggleButton") => ToggleButton,
    "CommandBarSeparator": Some("Separator") => Separator,
    "PipsPager": Some("TemplatedControl") => Composite,
    "NotificationCard": Some("ContentControl") => CompositeContent,
    "WindowNotificationManager": Some("TemplatedControl") => Composite,
    "TrayIcon": Some("AvaloniaObject") => Control,
}

thread_local! {
    static DYNAMIC: RefCell<HashMap<String, &'static TypeInfo>> = RefCell::new(HashMap::new());
}

pub fn lookup(name: &str) -> Option<&'static TypeInfo> {
    let name = name.rsplit(':').next().unwrap_or(name);
    if let Some(t) = BUILTIN_TYPES.iter().find(|t| t.name == name) {
        return Some(t);
    }
    DYNAMIC.with(|d| d.borrow().get(name).copied())
}

/// Registers an application type (a user control or custom control) deriving
/// from `base`.
pub fn register(name: &str, base: &str) -> &'static TypeInfo {
    if let Some(t) = lookup(name) {
        return t;
    }
    let base_info = lookup(base).unwrap_or_else(|| lookup("UserControl").unwrap());
    let info: &'static TypeInfo = Box::leak(Box::new(TypeInfo {
        name: Box::leak(name.to_string().into_boxed_str()),
        base: Some(base_info.name),
        kind: base_info.kind,
    }));
    DYNAMIC.with(|d| d.borrow_mut().insert(name.to_string(), info));
    info
}

pub fn is_dynamic(name: &str) -> bool {
    !BUILTIN_TYPES.iter().any(|t| t.name == name)
}

pub fn get(name: &str) -> &'static TypeInfo {
    lookup(name).unwrap_or_else(|| register(name, "UserControl"))
}

/// Whether `ty` is `base` or derives from it.
pub fn is_a(ty: &TypeInfo, base: &str) -> bool {
    let mut current = Some(ty);
    while let Some(t) = current {
        if t.name == base {
            return true;
        }
        current = t.base.and_then(lookup);
    }
    false
}

impl Kind {
    pub fn is_panel(self) -> bool {
        matches!(
            self,
            Kind::Panel
                | Kind::StackPanel
                | Kind::DockPanel
                | Kind::Grid
                | Kind::WrapPanel
                | Kind::Canvas
                | Kind::UniformGrid
                | Kind::RelativePanel
                | Kind::OverlayLayer
                | Kind::FlexPanel
        )
    }

    /// Has a theme template (a `TemplatedControl`).
    pub fn is_templated(self) -> bool {
        matches!(
            self,
            Kind::ContentControl
                | Kind::Button
                | Kind::ToggleButton
                | Kind::CheckBox
                | Kind::RadioButton
                | Kind::RepeatButton
                | Kind::ScrollViewer
                | Kind::ScrollBar
                | Kind::ItemsControl
                | Kind::ListBox
                | Kind::ListBoxItem
                | Kind::ComboBox
                | Kind::ComboBoxItem
                | Kind::TreeView
                | Kind::TreeViewItem
                | Kind::ProgressBar
                | Kind::Slider
                | Kind::Separator
                | Kind::Window
                | Kind::UserControl
                | Kind::Menu
                | Kind::MenuItem
                | Kind::Expander
                | Kind::TabControl
                | Kind::TabItem
                | Kind::ToggleSwitch
                | Kind::GridSplitter
                | Kind::ToolTip
                | Kind::ContextMenu
                | Kind::NumericUpDown
                | Kind::Label
                | Kind::HeaderedContentControl
                | Kind::Thumb
                | Kind::TextBox
                | Kind::NativeMenuBar
                | Kind::TableView
                | Kind::TableViewRow
                | Kind::TableViewCell
                | Kind::SplitView
                | Kind::Spinner
                | Kind::PathIcon
                | Kind::Composite
                | Kind::CompositeContent
                | Kind::Carousel
        )
    }

    pub fn is_items_control(self) -> bool {
        matches!(
            self,
            Kind::ItemsControl
                | Kind::ListBox
                | Kind::TableView
                | Kind::ComboBox
                | Kind::TreeView
                | Kind::TreeViewItem
                | Kind::Menu
                | Kind::MenuItem
                | Kind::TabControl
                | Kind::ContextMenu
                | Kind::Carousel
        )
    }

    pub fn is_content_control(self) -> bool {
        matches!(
            self,
            Kind::ContentControl
                | Kind::Button
                | Kind::ToggleButton
                | Kind::CheckBox
                | Kind::RadioButton
                | Kind::RepeatButton
                | Kind::ScrollViewer
                | Kind::ListBoxItem
                | Kind::ComboBoxItem
                | Kind::Window
                | Kind::UserControl
                | Kind::Expander
                | Kind::TabItem
                | Kind::ToggleSwitch
                | Kind::ToolTip
                | Kind::Label
                | Kind::HeaderedContentControl
                | Kind::TableViewCell
                | Kind::SplitView
                | Kind::Spinner
                | Kind::CompositeContent
        )
    }

    pub fn is_button(self) -> bool {
        matches!(
            self,
            Kind::Button
                | Kind::ToggleButton
                | Kind::CheckBox
                | Kind::RadioButton
                | Kind::RepeatButton
                | Kind::ToggleSwitch
        )
    }

    pub fn is_shape(self) -> bool {
        matches!(
            self,
            Kind::Rectangle
                | Kind::Ellipse
                | Kind::Line
                | Kind::Path
                | Kind::Polygon
                | Kind::Polyline
                | Kind::Arc
                | Kind::Sector
        )
    }

    /// Focusable by default.
    pub fn default_focusable(self) -> bool {
        self.is_button()
            || matches!(
                self,
                Kind::TextBox
                    | Kind::ListBoxItem
                    | Kind::ComboBoxItem
                    | Kind::TableViewRow
                    | Kind::ComboBox
                    | Kind::TreeViewItem
                    | Kind::Slider
                    | Kind::TabItem
                    | Kind::MenuItem
                    | Kind::NumericUpDown
            )
    }
}
