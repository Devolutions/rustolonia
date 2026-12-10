//! The property registry. Properties are identified by name (attached
//! properties as `Owner.Name`); well-known ones have constant ids and typed
//! metadata used to parse AXAML strings and coerce bound values.

use crate::geom::*;
use crate::value::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Prop(pub u16);

#[derive(Clone, Copy, Debug)]
pub enum PropType {
    Object,
    Bool,
    NullableBool,
    Double,
    Int,
    Str,
    Brush,
    Color,
    Thickness,
    CornerRadius,
    Enum(&'static EnumDef),
    GridLengths,
    Size,
    Point,
    Image,
    Geometry,
    Transform,
    Template,
    Command,
    List,
    Strings,
    Points,
    Doubles,
    Cursor,
}

#[derive(Clone, Copy, Debug)]
pub enum Def {
    Null,
    Bool(bool),
    F64(f64),
    Int(i64),
    Str(&'static str),
    Color(u32),
    Thickness,
}

impl Def {
    fn to_value(self) -> Value {
        match self {
            Def::Null => Value::Null,
            Def::Bool(b) => Value::Bool(b),
            Def::F64(f) => Value::Double(f),
            Def::Int(i) => Value::Int(i),
            Def::Str(s) => Value::str(s),
            Def::Color(c) => Value::Brush(Brush::solid(Color::from_u32(c))),
            Def::Thickness => Value::Thickness(Thickness::default()),
        }
    }
}

pub struct PropMeta {
    pub name: Rc<str>,
    pub ty: PropType,
    pub inherits: bool,
    pub default: Value,
}

macro_rules! props {
    ($( $id:ident = $name:literal : $ty:expr, $inh:literal, $def:expr; )*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u16)]
        enum PropIndex { $($id,)* __Count }
        pub mod p {
            use super::Prop;
            $( pub const $id: Prop = Prop(super::PropIndex::$id as u16); )*
        }
        fn builtin() -> Vec<PropMeta> {
            let _ = PropIndex::__Count;
            vec![ $( PropMeta { name: Rc::from($name), ty: $ty, inherits: $inh, default: Def::to_value($def) }, )* ]
        }
    };
}

use PropType as T;
const NAN: Def = Def::F64(f64::NAN);
const INF: Def = Def::F64(f64::INFINITY);

props! {
    NAME = "Name": T::Str, false, Def::Null;
    DATA_CONTEXT = "DataContext": T::Object, true, Def::Null;
    TAG = "Tag": T::Object, false, Def::Null;
    WIDTH = "Width": T::Double, false, NAN;
    HEIGHT = "Height": T::Double, false, NAN;
    MIN_WIDTH = "MinWidth": T::Double, false, Def::F64(0.0);
    MIN_HEIGHT = "MinHeight": T::Double, false, Def::F64(0.0);
    MAX_WIDTH = "MaxWidth": T::Double, false, INF;
    MAX_HEIGHT = "MaxHeight": T::Double, false, INF;
    MARGIN = "Margin": T::Thickness, false, Def::Thickness;
    HORIZONTAL_ALIGNMENT = "HorizontalAlignment": T::Enum(&HALIGN), false, Def::Int(0);
    VERTICAL_ALIGNMENT = "VerticalAlignment": T::Enum(&VALIGN), false, Def::Int(0);
    IS_VISIBLE = "IsVisible": T::Bool, false, Def::Bool(true);
    OPACITY = "Opacity": T::Double, false, Def::F64(1.0);
    CLIP_TO_BOUNDS = "ClipToBounds": T::Bool, false, Def::Bool(false);
    USE_LAYOUT_ROUNDING = "UseLayoutRounding": T::Bool, true, Def::Bool(true);
    IS_ENABLED = "IsEnabled": T::Bool, false, Def::Bool(true);
    IS_HIT_TEST_VISIBLE = "IsHitTestVisible": T::Bool, false, Def::Bool(true);
    FOCUSABLE = "Focusable": T::Bool, false, Def::Bool(false);
    IS_TAB_STOP = "IsTabStop": T::Bool, false, Def::Bool(true);
    TAB_INDEX = "TabIndex": T::Int, false, Def::Int(i32::MAX as i64);
    CURSOR = "Cursor": T::Cursor, false, Def::Null;
    RENDER_TRANSFORM = "RenderTransform": T::Transform, false, Def::Null;
    RENDER_TRANSFORM_ORIGIN = "RenderTransformOrigin": T::Object, false, Def::Null;
    ZINDEX = "ZIndex": T::Int, false, Def::Int(0);
    FLOW_DIRECTION = "FlowDirection": T::Enum(&FLOW_DIRECTION), true, Def::Int(0);
    THEME = "Theme": T::Object, false, Def::Null;
    TOOLTIP_TIP = "ToolTip.Tip": T::Object, false, Def::Null;
    CONTEXT_MENU = "ContextMenu": T::Object, false, Def::Null;
    CONTEXT_FLYOUT = "ContextFlyout": T::Object, false, Def::Null;
    FONT_FAMILY = "FontFamily": T::Str, true, Def::Str("$Default");
    FONT_SIZE = "FontSize": T::Double, true, Def::F64(12.0);
    FONT_WEIGHT = "FontWeight": T::Enum(&FONT_WEIGHT), true, Def::Int(400);
    FONT_STYLE = "FontStyle": T::Enum(&FONT_STYLE), true, Def::Int(0);
    FONT_STRETCH = "FontStretch": T::Int, true, Def::Int(5);
    FOREGROUND = "Foreground": T::Brush, true, Def::Color(0xFF000000);
    TEXT = "Text": T::Str, false, Def::Null;
    TEXT_WRAPPING = "TextWrapping": T::Enum(&TEXT_WRAPPING), false, Def::Int(0);
    TEXT_TRIMMING = "TextTrimming": T::Enum(&TEXT_TRIMMING), false, Def::Int(0);
    TEXT_ALIGNMENT = "TextAlignment": T::Enum(&TEXT_ALIGNMENT), true, Def::Int(3);
    // Avalonia's `TextDecorationCollection`, as the comma-separated
    // locations it parses ("Underline, Strikethrough"); inherited.
    TEXT_DECORATIONS = "TextDecorations": T::Str, true, Def::Null;
    BASELINE_ALIGNMENT = "BaselineAlignment": T::Enum(&BASELINE_ALIGNMENT), false, Def::Int(3);
    LINE_HEIGHT = "LineHeight": T::Double, false, NAN;
    LETTER_SPACING = "LetterSpacing": T::Double, true, Def::F64(0.0);
    MAX_LINES = "MaxLines": T::Int, false, Def::Int(0);
    BACKGROUND = "Background": T::Brush, false, Def::Null;
    BORDER_BRUSH = "BorderBrush": T::Brush, false, Def::Null;
    BORDER_THICKNESS = "BorderThickness": T::Thickness, false, Def::Thickness;
    CORNER_RADIUS = "CornerRadius": T::CornerRadius, false, Def::Null;
    PADDING = "Padding": T::Thickness, false, Def::Thickness;
    CHILD = "Child": T::Object, false, Def::Null;
    BOX_SHADOW = "BoxShadow": T::Object, false, Def::Str("none");
    TEMPLATE = "Template": T::Template, false, Def::Null;
    HORIZONTAL_CONTENT_ALIGNMENT = "HorizontalContentAlignment": T::Enum(&HALIGN), false, Def::Int(0);
    VERTICAL_CONTENT_ALIGNMENT = "VerticalContentAlignment": T::Enum(&VALIGN), false, Def::Int(0);
    CONTENT = "Content": T::Object, false, Def::Null;
    CONTENT_TEMPLATE = "ContentTemplate": T::Template, false, Def::Null;
    ORIENTATION = "Orientation": T::Enum(&ORIENTATION), false, Def::Int(1);
    SPACING = "Spacing": T::Double, false, Def::F64(0.0);
    ITEM_SPACING = "ItemSpacing": T::Double, false, Def::F64(0.0);
    LINE_SPACING = "LineSpacing": T::Double, false, Def::F64(0.0);
    ITEM_WIDTH = "ItemWidth": T::Double, false, NAN;
    ITEM_HEIGHT = "ItemHeight": T::Double, false, NAN;
    ITEMS_ALIGNMENT = "ItemsAlignment": T::Enum(&WRAP_ITEMS_ALIGNMENT), false, Def::Int(0);
    LAST_CHILD_FILL = "LastChildFill": T::Bool, false, Def::Bool(true);
    HORIZONTAL_SPACING = "HorizontalSpacing": T::Double, false, Def::F64(0.0);
    VERTICAL_SPACING = "VerticalSpacing": T::Double, false, Def::F64(0.0);
    DOCK = "DockPanel.Dock": T::Enum(&DOCK), false, Def::Int(0);
    GRID_ROW = "Grid.Row": T::Int, false, Def::Int(0);
    GRID_COLUMN = "Grid.Column": T::Int, false, Def::Int(0);
    GRID_ROW_SPAN = "Grid.RowSpan": T::Int, false, Def::Int(1);
    GRID_COLUMN_SPAN = "Grid.ColumnSpan": T::Int, false, Def::Int(1);
    ROW_DEFINITIONS = "RowDefinitions": T::GridLengths, false, Def::Null;
    COLUMN_DEFINITIONS = "ColumnDefinitions": T::GridLengths, false, Def::Null;
    ROW_SPACING = "RowSpacing": T::Double, false, Def::F64(0.0);
    COLUMN_SPACING = "ColumnSpacing": T::Double, false, Def::F64(0.0);
    CANVAS_LEFT = "Canvas.Left": T::Double, false, NAN;
    CANVAS_TOP = "Canvas.Top": T::Double, false, NAN;
    CANVAS_RIGHT = "Canvas.Right": T::Double, false, NAN;
    CANVAS_BOTTOM = "Canvas.Bottom": T::Double, false, NAN;
    ROWS = "Rows": T::Int, false, Def::Int(0);
    COLUMNS = "Columns": T::Int, false, Def::Int(0);
    FIRST_COLUMN = "FirstColumn": T::Int, false, Def::Int(0);
    COMMAND = "Command": T::Command, false, Def::Null;
    COMMAND_PARAMETER = "CommandParameter": T::Object, false, Def::Null;
    CLICK_MODE = "ClickMode": T::Enum(&CLICK_MODE), false, Def::Int(0);
    IS_PRESSED = "IsPressed": T::Bool, false, Def::Bool(false);
    IS_DEFAULT = "IsDefault": T::Bool, false, Def::Bool(false);
    IS_CANCEL = "IsCancel": T::Bool, false, Def::Bool(false);
    HOT_KEY = "HotKey": T::Str, false, Def::Null;
    FLYOUT = "Flyout": T::Object, false, Def::Null;
    IS_CHECKED = "IsChecked": T::NullableBool, false, Def::Bool(false);
    IS_THREE_STATE = "IsThreeState": T::Bool, false, Def::Bool(false);
    MINIMUM = "Minimum": T::Double, false, Def::F64(0.0);
    MAXIMUM = "Maximum": T::Double, false, Def::F64(100.0);
    VALUE = "Value": T::Double, false, Def::F64(0.0);
    SMALL_CHANGE = "SmallChange": T::Double, false, Def::F64(1.0);
    LARGE_CHANGE = "LargeChange": T::Double, false, Def::F64(10.0);
    INCREMENT = "Increment": T::Double, false, Def::F64(1.0);
    IS_INDETERMINATE = "IsIndeterminate": T::Bool, false, Def::Bool(false);
    SHOW_PROGRESS_TEXT = "ShowProgressText": T::Bool, false, Def::Bool(false);
    PROGRESS_TEXT_FORMAT = "ProgressTextFormat": T::Str, false, Def::Str("{1:0}%");
    TICK_FREQUENCY = "TickFrequency": T::Double, false, Def::F64(0.0);
    IS_SNAP_TO_TICK_ENABLED = "IsSnapToTickEnabled": T::Bool, false, Def::Bool(false);
    IS_DIRECTION_REVERSED = "IsDirectionReversed": T::Bool, false, Def::Bool(false);
    WATERMARK = "Watermark": T::Str, false, Def::Null;
    ACCEPTS_RETURN = "AcceptsReturn": T::Bool, false, Def::Bool(false);
    ACCEPTS_TAB = "AcceptsTab": T::Bool, false, Def::Bool(false);
    IS_READ_ONLY = "IsReadOnly": T::Bool, false, Def::Bool(false);
    MAX_LENGTH = "MaxLength": T::Int, false, Def::Int(0);
    PASSWORD_CHAR = "PasswordChar": T::Str, false, Def::Null;
    CARET_INDEX = "CaretIndex": T::Int, false, Def::Int(0);
    SELECTION_START = "SelectionStart": T::Int, false, Def::Int(0);
    SELECTION_END = "SelectionEnd": T::Int, false, Def::Int(0);
    CARET_BRUSH = "CaretBrush": T::Brush, false, Def::Null;
    SELECTION_BRUSH = "SelectionBrush": T::Brush, false, Def::Null;
    INNER_LEFT_CONTENT = "InnerLeftContent": T::Object, false, Def::Null;
    INNER_RIGHT_CONTENT = "InnerRightContent": T::Object, false, Def::Null;
    ITEMS_SOURCE = "ItemsSource": T::List, false, Def::Null;
    ITEMS = "Items": T::List, false, Def::Null;
    ITEM_TEMPLATE = "ItemTemplate": T::Template, false, Def::Null;
    ITEMS_PANEL = "ItemsPanel": T::Template, false, Def::Null;
    DISPLAY_MEMBER_BINDING = "DisplayMemberBinding": T::Object, false, Def::Null;
    SELECTED_INDEX = "SelectedIndex": T::Int, false, Def::Int(-1);
    SELECTED_ITEM = "SelectedItem": T::Object, false, Def::Null;
    SELECTED_ITEMS = "SelectedItems": T::List, false, Def::Null;
    SELECTION_MODE = "SelectionMode": T::Enum(&SELECTION_MODE), false, Def::Int(0);
    IS_SELECTED = "IsSelected": T::Bool, false, Def::Bool(false);
    IS_EXPANDED = "IsExpanded": T::Bool, false, Def::Bool(false);
    HEADER = "Header": T::Object, false, Def::Null;
    HEADER_TEMPLATE = "HeaderTemplate": T::Template, false, Def::Null;
    IS_DROP_DOWN_OPEN = "IsDropDownOpen": T::Bool, false, Def::Bool(false);
    MAX_DROP_DOWN_HEIGHT = "MaxDropDownHeight": T::Double, false, Def::F64(200.0);
    AUTO_SCROLL_TO_SELECTED_ITEM = "AutoScrollToSelectedItem": T::Bool, false, Def::Bool(true);
    HORIZONTAL_SCROLL_BAR_VISIBILITY = "HorizontalScrollBarVisibility": T::Enum(&SCROLLBAR_VISIBILITY), false, Def::Int(0);
    VERTICAL_SCROLL_BAR_VISIBILITY = "VerticalScrollBarVisibility": T::Enum(&SCROLLBAR_VISIBILITY), false, Def::Int(1);
    SV_HORIZONTAL_SCROLL_BAR_VISIBILITY = "ScrollViewer.HorizontalScrollBarVisibility": T::Enum(&SCROLLBAR_VISIBILITY), false, Def::Null;
    SV_VERTICAL_SCROLL_BAR_VISIBILITY = "ScrollViewer.VerticalScrollBarVisibility": T::Enum(&SCROLLBAR_VISIBILITY), false, Def::Null;
    OFFSET = "Offset": T::Point, false, Def::Null;
    EXTENT = "Extent": T::Size, false, Def::Null;
    VIEWPORT = "Viewport": T::Size, false, Def::Null;
    ALLOW_AUTO_HIDE = "AllowAutoHide": T::Bool, false, Def::Bool(true);
    SOURCE = "Source": T::Image, false, Def::Null;
    STRETCH = "Stretch": T::Enum(&STRETCH), false, Def::Int(2);
    STRETCH_DIRECTION = "StretchDirection": T::Enum(&STRETCH_DIRECTION), false, Def::Int(2);
    FILL = "Fill": T::Brush, false, Def::Null;
    STROKE = "Stroke": T::Brush, false, Def::Null;
    STROKE_THICKNESS = "StrokeThickness": T::Double, false, Def::F64(1.0);
    STROKE_DASH_ARRAY = "StrokeDashArray": T::Doubles, false, Def::Null;
    STROKE_LINE_CAP = "StrokeLineCap": T::Enum(&PEN_LINE_CAP), false, Def::Int(0);
    STROKE_JOIN = "StrokeJoin": T::Enum(&PEN_LINE_JOIN), false, Def::Int(1);
    DATA = "Data": T::Geometry, false, Def::Null;
    POINTS = "Points": T::Points, false, Def::Null;
    START_POINT = "StartPoint": T::Point, false, Def::Null;
    END_POINT = "EndPoint": T::Point, false, Def::Null;
    RADIUS_X = "RadiusX": T::Double, false, Def::F64(0.0);
    RADIUS_Y = "RadiusY": T::Double, false, Def::F64(0.0);
    TITLE = "Title": T::Str, false, Def::Null;
    ICON = "Icon": T::Object, false, Def::Null;
    SIZE_TO_CONTENT = "SizeToContent": T::Enum(&SIZE_TO_CONTENT), false, Def::Int(0);
    WINDOW_STARTUP_LOCATION = "WindowStartupLocation": T::Enum(&WINDOW_STARTUP_LOCATION), false, Def::Int(0);
    WINDOW_STATE = "WindowState": T::Enum(&WINDOW_STATE), false, Def::Int(0);
    CAN_RESIZE = "CanResize": T::Bool, false, Def::Bool(true);
    SHOW_IN_TASKBAR = "ShowInTaskbar": T::Bool, false, Def::Bool(true);
    TOPMOST = "Topmost": T::Bool, false, Def::Bool(false);
    REQUESTED_THEME_VARIANT = "RequestedThemeVariant": T::Str, false, Def::Null;
    ACTUAL_THEME_VARIANT = "ActualThemeVariant": T::Str, true, Def::Null;
    AUTOMATION_NAME = "AutomationProperties.Name": T::Str, false, Def::Null;
    IS_FOCUSED = "IsFocused": T::Bool, false, Def::Bool(false);
    IS_POINTER_OVER = "IsPointerOver": T::Bool, false, Def::Bool(false);
    EXPAND_DIRECTION = "ExpandDirection": T::Enum(&EXPAND_DIRECTION), false, Def::Int(0);
    TAB_STRIP_PLACEMENT = "TabStripPlacement": T::Enum(&DOCK), false, Def::Int(3);
    SELECTED_CONTENT = "SelectedContent": T::Object, false, Def::Null;
    INPUT_GESTURE = "InputGesture": T::Str, false, Def::Null;
    TOGGLE_TYPE = "ToggleType": T::Enum(&MENU_TOGGLE_TYPE), false, Def::Int(0);
    GROUP_NAME = "GroupName": T::Str, false, Def::Null;
    IS_SUB_MENU_OPEN = "IsSubMenuOpen": T::Bool, false, Def::Bool(false);
    RESIZE_DIRECTION = "ResizeDirection": T::Enum(&GRID_RESIZE_DIRECTION), false, Def::Int(0);
    ON_CONTENT = "OnContent": T::Object, false, Def::Str("On");
    OFF_CONTENT = "OffContent": T::Object, false, Def::Str("Off");
    KNOB_TRANSITIONS = "KnobTransitions": T::Object, false, Def::Null;
    RECOGNIZES_ACCESS_KEY = "RecognizesAccessKey": T::Bool, false, Def::Bool(false);
    THUMB = "Thumb": T::Object, false, Def::Null;
    DECREASE_BUTTON = "DecreaseButton": T::Object, false, Def::Null;
    INCREASE_BUTTON = "IncreaseButton": T::Object, false, Def::Null;
    RESERVED_SPACE = "ReservedSpace": T::Object, false, Def::Null;
    DATA_VALIDATION_HAS_ERRORS = "DataValidationErrors.HasErrors": T::Bool, false, Def::Bool(false);
    DATA_VALIDATION_OWNER = "Owner": T::Object, false, Def::Null;
    IS_OPEN = "IsOpen": T::Bool, false, Def::Bool(false);
    PLACEMENT = "Placement": T::Enum(&PLACEMENT_MODE), false, Def::Int(1);
    PLACEMENT_TARGET = "PlacementTarget": T::Object, false, Def::Null;
    IS_PANE_OPEN = "IsPaneOpen": T::Bool, false, Def::Bool(false);
    PANE = "Pane": T::Object, false, Def::Null;
    OPEN_PANE_LENGTH = "OpenPaneLength": T::Double, false, Def::F64(320.0);
    COMPACT_PANE_LENGTH = "CompactPaneLength": T::Double, false, Def::F64(48.0);
    DISPLAY_MODE = "DisplayMode": T::Enum(&SPLIT_VIEW_DISPLAY_MODE), false, Def::Int(2);
    TICK_PLACEMENT = "TickPlacement": T::Enum(&TICK_PLACEMENT), false, Def::Int(0);
    CLASSES = "Classes": T::Strings, false, Def::Null;
    STYLES = "Styles": T::Object, false, Def::Null;
    RESOURCES = "Resources": T::Object, false, Def::Null;
    IS_ACTIVE = "IsActive": T::Bool, false, Def::Bool(false);
    INDEX = "Index": T::Int, false, Def::Int(-1);
    DEPTH = "Depth": T::Int, false, Def::Int(0);
    // Avalonia's WindowDecorations: None (0), BorderOnly (1), Full (2).
    WINDOW_DECORATIONS = "WindowDecorations": T::Int, false, Def::Int(2);
    SHOW_ACTIVATED = "ShowActivated": T::Bool, false, Def::Bool(true);
    // Underlines access keys; set on a window while Alt is held.
    SHOW_ACCESS_KEY = "ShowAccessKey": T::Bool, true, Def::Bool(false);
    TARGET = "Target": T::Object, false, Def::Null;
    CLIENT_SIZE = "ClientSize": T::Size, false, Def::Null;
    // Painted under a window's background unless the window is transparent.
    TRANSPARENCY_BACKGROUND_FALLBACK = "TransparencyBackgroundFallback": T::Brush, false, Def::Color(0xFFFFFFFF);
    STRING_FORMAT = "StringFormat": T::Str, false, Def::Null;
    INLINES = "Inlines": T::Object, false, Def::Null;
    TEXT_INPUT_HINT = "TextInputHint": T::Str, false, Def::Null;
    // animations
    TRANSITIONS = "Transitions": T::Object, false, Def::Null;
    PAGE_TRANSITION = "PageTransition": T::Object, false, Def::Null;
    IS_TRANSITION_REVERSED = "IsTransitionReversed": T::Bool, false, Def::Bool(false);
    // dates and times
    SELECTED_DATE = "SelectedDate": T::Object, false, Def::Null;
    SELECTED_DATES = "SelectedDates": T::List, false, Def::Null;
    DISPLAY_DATE = "DisplayDate": T::Object, false, Def::Null;
    DISPLAY_DATE_START = "DisplayDateStart": T::Object, false, Def::Null;
    DISPLAY_DATE_END = "DisplayDateEnd": T::Object, false, Def::Null;
    FIRST_DAY_OF_WEEK = "FirstDayOfWeek": T::Enum(&DAY_OF_WEEK), false, Def::Int(0);
    WEEK_NUMBER_RULE = "WeekNumberRule": T::Enum(&CALENDAR_WEEK_RULE), false, Def::Int(0);
    IS_WEEK_NUMBER_VISIBLE = "IsWeekNumberVisible": T::Bool, false, Def::Bool(false);
    IS_TODAY_HIGHLIGHTED = "IsTodayHighlighted": T::Bool, false, Def::Bool(true);
    ALLOW_TAP_RANGE_SELECTION = "AllowTapRangeSelection": T::Bool, false, Def::Bool(true);
    HEADER_BACKGROUND = "HeaderBackground": T::Brush, false, Def::Null;
    SELECTED_DATE_FORMAT = "SelectedDateFormat": T::Enum(&DATE_PICKER_FORMAT), false, Def::Int(1);
    CUSTOM_DATE_FORMAT_STRING = "CustomDateFormatString": T::Str, false, Def::Str("d");
    DAY_FORMAT = "DayFormat": T::Str, false, Def::Str("%d");
    MONTH_FORMAT = "MonthFormat": T::Str, false, Def::Str("MMMM");
    YEAR_FORMAT = "YearFormat": T::Str, false, Def::Str("yyyy");
    DAY_VISIBLE = "DayVisible": T::Bool, false, Def::Bool(true);
    MONTH_VISIBLE = "MonthVisible": T::Bool, false, Def::Bool(true);
    YEAR_VISIBLE = "YearVisible": T::Bool, false, Def::Bool(true);
    MIN_YEAR = "MinYear": T::Object, false, Def::Null;
    MAX_YEAR = "MaxYear": T::Object, false, Def::Null;
    SELECTED_TIME = "SelectedTime": T::Object, false, Def::Null;
    CLOCK_IDENTIFIER = "ClockIdentifier": T::Str, false, Def::Str("12HourClock");
    MINUTE_INCREMENT = "MinuteIncrement": T::Int, false, Def::Int(1);
    SECOND_INCREMENT = "SecondIncrement": T::Int, false, Def::Int(1);
    USE_SECONDS = "UseSeconds": T::Bool, false, Def::Bool(false);
    // auto-complete and masked text
    FILTER_MODE = "FilterMode": T::Enum(&FILTER_MODE), false, Def::Int(1);
    MINIMUM_PREFIX_LENGTH = "MinimumPrefixLength": T::Int, false, Def::Int(1);
    MINIMUM_POPULATE_DELAY = "MinimumPopulateDelay": T::Object, false, Def::Null;
    IS_TEXT_COMPLETION_ENABLED = "IsTextCompletionEnabled": T::Bool, false, Def::Bool(false);
    ITEM_FILTER = "ItemFilter": T::Object, false, Def::Null;
    TEXT_FILTER = "TextFilter": T::Object, false, Def::Null;
    ITEM_SELECTOR = "ItemSelector": T::Object, false, Def::Null;
    TEXT_SELECTOR = "TextSelector": T::Object, false, Def::Null;
    ASYNC_POPULATOR = "AsyncPopulator": T::Object, false, Def::Null;
    VALUE_MEMBER_BINDING = "ValueMemberBinding": T::Object, false, Def::Null;
    SEARCH_TEXT = "SearchText": T::Str, false, Def::Str("");
    MASK = "Mask": T::Str, false, Def::Str("");
    PROMPT_CHAR = "PromptChar": T::Str, false, Def::Str("_");
    HIDE_PROMPT_ON_LEAVE = "HidePromptOnLeave": T::Bool, false, Def::Bool(false);
    RESET_ON_PROMPT = "ResetOnPrompt": T::Bool, false, Def::Bool(true);
    RESET_ON_SPACE = "ResetOnSpace": T::Bool, false, Def::Bool(true);
    ASCII_ONLY = "AsciiOnly": T::Bool, false, Def::Bool(false);
    // buttons and bars
    NAVIGATE_URI = "NavigateUri": T::Str, false, Def::Null;
    IS_VISITED = "IsVisited": T::Bool, false, Def::Bool(false);
    PRIMARY_COMMANDS = "PrimaryCommands": T::List, false, Def::Null;
    SECONDARY_COMMANDS = "SecondaryCommands": T::List, false, Def::Null;
    DEFAULT_LABEL_POSITION = "DefaultLabelPosition": T::Enum(&LABEL_POSITION), false, Def::Int(0);
    LABEL_POSITION = "LabelPosition": T::Enum(&LABEL_POSITION), false, Def::Int(0);
    LABEL = "Label": T::Str, false, Def::Null;
    IS_COMPACT = "IsCompact": T::Bool, false, Def::Bool(false);
    IS_IN_OVERFLOW = "IsInOverflow": T::Bool, false, Def::Bool(false);
    DYNAMIC_OVERFLOW_ORDER = "DynamicOverflowOrder": T::Int, false, Def::Int(0);
    OVERFLOW_BUTTON_VISIBILITY = "OverflowButtonVisibility": T::Enum(&OVERFLOW_VISIBILITY), false, Def::Int(0);
    IS_DYNAMIC_OVERFLOW_ENABLED = "IsDynamicOverflowEnabled": T::Bool, false, Def::Bool(false);
    IS_STICKY = "IsSticky": T::Bool, false, Def::Bool(false);
    ALLOW_SPIN = "AllowSpin": T::Bool, false, Def::Bool(true);
    SHOW_BUTTON_SPINNER = "ShowButtonSpinner": T::Bool, false, Def::Bool(true);
    BUTTON_SPINNER_LOCATION = "ButtonSpinnerLocation": T::Enum(&SPINNER_LOCATION), false, Def::Int(1);
    VALID_SPIN_DIRECTION = "ValidSpinDirection": T::Enum(&VALID_SPIN_DIRECTIONS), false, Def::Int(3);
    // pagers, refresh and notifications
    NUMBER_OF_PAGES = "NumberOfPages": T::Int, false, Def::Int(0);
    MAX_VISIBLE_PIPS = "MaxVisiblePips": T::Int, false, Def::Int(5);
    SELECTED_PAGE_INDEX = "SelectedPageIndex": T::Int, false, Def::Int(0);
    IS_PREVIOUS_BUTTON_VISIBLE = "IsPreviousButtonVisible": T::Bool, false, Def::Bool(true);
    IS_NEXT_BUTTON_VISIBLE = "IsNextButtonVisible": T::Bool, false, Def::Bool(true);
    IS_SWIPE_ENABLED = "IsSwipeEnabled": T::Bool, false, Def::Bool(false);
    VIEWPORT_FRACTION = "ViewportFraction": T::Double, false, Def::F64(1.0);
    PULL_DIRECTION = "PullDirection": T::Enum(&PULL_DIRECTION), false, Def::Int(0);
    IS_MOUSE_ENABLED = "IsMouseEnabled": T::Bool, false, Def::Bool(false);
    NOTIFICATION_TYPE = "NotificationType": T::Enum(&NOTIFICATION_TYPE), false, Def::Int(0);
    IS_CLOSED = "IsClosed": T::Bool, false, Def::Bool(false);
    IS_CLOSING = "IsClosing": T::Bool, false, Def::Bool(false);
    POSITION = "Position": T::Enum(&NOTIFICATION_POSITION), false, Def::Int(1);
    MAX_ITEMS = "MaxItems": T::Int, false, Def::Int(5);
    // flex layout and arcs
    DIRECTION = "Direction": T::Enum(&FLEX_DIRECTION), false, Def::Int(0);
    WRAP = "Wrap": T::Enum(&FLEX_WRAP), false, Def::Int(0);
    JUSTIFY_CONTENT = "JustifyContent": T::Enum(&JUSTIFY_CONTENT), false, Def::Int(0);
    ALIGN_ITEMS = "AlignItems": T::Enum(&FLEX_ALIGN_ITEMS), false, Def::Int(3);
    ALIGN_CONTENT = "AlignContent": T::Enum(&FLEX_ALIGN_CONTENT), false, Def::Int(3);
    FLEX_ORDER = "Flex.Order": T::Int, false, Def::Int(0);
    FLEX_GROW = "Flex.Grow": T::Double, false, Def::F64(0.0);
    FLEX_SHRINK = "Flex.Shrink": T::Double, false, Def::F64(1.0);
    FLEX_BASIS = "Flex.Basis": T::Object, false, Def::Null;
    FLEX_ALIGN_SELF = "Flex.AlignSelf": T::Enum(&FLEX_ALIGN_ITEMS), false, Def::Null;
    START_ANGLE = "StartAngle": T::Double, false, Def::F64(0.0);
    SWEEP_ANGLE = "SweepAngle": T::Double, false, Def::F64(0.0);
    // drag and drop
    ALLOW_DROP = "DragDrop.AllowDrop": T::Bool, true, Def::Bool(false);
    LAYOUT_TRANSFORM = "LayoutTransform": T::Transform, false, Def::Null;
    // shapes, borders and images
    STROKE_DASH_OFFSET = "StrokeDashOffset": T::Double, false, Def::F64(0.0);
    STROKE_MITER_LIMIT = "StrokeMiterLimit": T::Double, false, Def::F64(10.0);
    FILL_RULE = "FillRule": T::Enum(&FILL_RULE), false, Def::Int(0);
    BACKGROUND_SIZING = "BackgroundSizing": T::Enum(&BACKGROUND_SIZING), false, Def::Int(2);
    BLEND_MODE = "BlendMode": T::Enum(&BITMAP_BLENDING_MODE), false, Def::Int(0);
    SHOW_GRID_LINES = "ShowGridLines": T::Bool, false, Def::Bool(false);
    USE_RENDER_TRANSFORM = "UseRenderTransform": T::Bool, false, Def::Bool(false);
    // text
    BASELINE_OFFSET = "BaselineOffset": T::Double, true, Def::F64(0.0);
    FONT_FEATURES = "FontFeatures": T::Str, true, Def::Null;
    FONT_VARIATIONS = "FontVariations": T::Str, true, Def::Null;
    PLACEHOLDER_FOREGROUND = "PlaceholderForeground": T::Brush, false, Def::Null;
    USE_FLOATING_PLACEHOLDER = "UseFloatingPlaceholder": T::Bool, false, Def::Bool(false);
    SELECTION_FOREGROUND_BRUSH = "SelectionForegroundBrush": T::Brush, false, Def::Null;
    CLEAR_SELECTION_ON_LOST_FOCUS = "ClearSelectionOnLostFocus": T::Bool, false, Def::Bool(true);
    CARET_BLINK_INTERVAL = "CaretBlinkInterval": T::Int, false, Def::Int(5_000_000);
    IS_INACTIVE_SELECTION_HIGHLIGHT_ENABLED = "IsInactiveSelectionHighlightEnabled": T::Bool, false, Def::Bool(true);
    IS_UNDO_ENABLED = "IsUndoEnabled": T::Bool, false, Def::Bool(true);
    UNDO_LIMIT = "UndoLimit": T::Int, false, Def::Int(10);
    MIN_LINES = "MinLines": T::Int, false, Def::Int(0);
    NEW_LINE = "NewLine": T::Str, false, Def::Str("\r\n");
    REVEAL_PASSWORD = "RevealPassword": T::Bool, false, Def::Bool(false);
    SELECTED_TEXT = "SelectedText": T::Str, false, Def::Str("");
    // selection
    IS_TEXT_SEARCH_ENABLED = "IsTextSearchEnabled": T::Bool, false, Def::Bool(false);
    SELECTED_VALUE = "SelectedValue": T::Object, false, Def::Null;
    SELECTED_VALUE_BINDING = "SelectedValueBinding": T::Object, false, Def::Null;
    WRAP_SELECTION = "WrapSelection": T::Bool, false, Def::Bool(false);
    IS_EDITABLE = "IsEditable": T::Bool, false, Def::Bool(false);
    SELECTION_BOX_ITEM_TEMPLATE = "SelectionBoxItemTemplate": T::Template, false, Def::Null;
    SELECTION_BOX_ITEM = "SelectionBoxItem": T::Object, false, Def::Null;
    // popups and flyouts
    HORIZONTAL_OFFSET = "HorizontalOffset": T::Double, false, Def::F64(0.0);
    VERTICAL_OFFSET = "VerticalOffset": T::Double, false, Def::F64(0.0);
    PLACEMENT_ANCHOR = "PlacementAnchor": T::Enum(&POPUP_ANCHOR), false, Def::Int(0);
    PLACEMENT_GRAVITY = "PlacementGravity": T::Enum(&POPUP_GRAVITY), false, Def::Int(0);
    PLACEMENT_CONSTRAINT_ADJUSTMENT = "PlacementConstraintAdjustment": T::Enum(&POPUP_CONSTRAINT_ADJUSTMENT), false, Def::Int(63);
    PLACEMENT_RECT = "PlacementRect": T::Object, false, Def::Null;
    CUSTOM_POPUP_PLACEMENT_CALLBACK = "CustomPopupPlacementCallback": T::Object, false, Def::Null;
    IS_LIGHT_DISMISS_ENABLED = "IsLightDismissEnabled": T::Bool, false, Def::Bool(false);
    OVERLAY_DISMISS_EVENT_PASS_THROUGH = "OverlayDismissEventPassThrough": T::Bool, false, Def::Bool(false);
    OVERLAY_INPUT_PASS_THROUGH_ELEMENT = "OverlayInputPassThroughElement": T::Object, false, Def::Null;
    SHOW_MODE = "ShowMode": T::Enum(&FLYOUT_SHOW_MODE), false, Def::Int(0);
    INHERITS_TRANSFORM = "InheritsTransform": T::Bool, false, Def::Bool(false);
    SHOULD_USE_OVERLAY_LAYER = "ShouldUseOverlayLayer": T::Bool, false, Def::Bool(false);
    TAKES_FOCUS_FROM_NATIVE_CONTROL = "TakesFocusFromNativeControl": T::Bool, false, Def::Bool(true);
    WINDOW_MANAGER_ADD_SHADOW_HINT = "WindowManagerAddShadowHint": T::Bool, false, Def::Bool(false);
    STAYS_OPEN_ON_CLICK = "StaysOpenOnClick": T::Bool, false, Def::Bool(false);
    // tool tips
    TOOLTIP_IS_OPEN = "ToolTip.IsOpen": T::Bool, false, Def::Bool(false);
    TOOLTIP_PLACEMENT = "ToolTip.Placement": T::Enum(&PLACEMENT_MODE), false, Def::Int(0);
    TOOLTIP_HORIZONTAL_OFFSET = "ToolTip.HorizontalOffset": T::Double, false, Def::F64(0.0);
    TOOLTIP_VERTICAL_OFFSET = "ToolTip.VerticalOffset": T::Double, false, Def::F64(20.0);
    TOOLTIP_SHOW_DELAY = "ToolTip.ShowDelay": T::Int, false, Def::Int(400);
    TOOLTIP_BETWEEN_SHOW_DELAY = "ToolTip.BetweenShowDelay": T::Int, false, Def::Int(100);
    TOOLTIP_SHOW_ON_DISABLED = "ToolTip.ShowOnDisabled": T::Bool, true, Def::Bool(false);
    TOOLTIP_SERVICE_ENABLED = "ToolTip.ServiceEnabled": T::Bool, true, Def::Bool(true);
    // grids and panels
    DRAG_INCREMENT = "DragIncrement": T::Double, false, Def::F64(1.0);
    KEYBOARD_INCREMENT = "KeyboardIncrement": T::Double, false, Def::F64(10.0);
    RESIZE_BEHAVIOR = "ResizeBehavior": T::Enum(&GRID_RESIZE_BEHAVIOR), false, Def::Int(0);
    SHOWS_PREVIEW = "ShowsPreview": T::Bool, false, Def::Bool(false);
    IS_SHARED_SIZE_SCOPE = "Grid.IsSharedSizeScope": T::Bool, false, Def::Bool(false);
    ALIGN_LEFT_WITH_PANEL = "RelativePanel.AlignLeftWithPanel": T::Bool, false, Def::Bool(false);
    ALIGN_RIGHT_WITH_PANEL = "RelativePanel.AlignRightWithPanel": T::Bool, false, Def::Bool(false);
    ALIGN_TOP_WITH_PANEL = "RelativePanel.AlignTopWithPanel": T::Bool, false, Def::Bool(false);
    ALIGN_BOTTOM_WITH_PANEL = "RelativePanel.AlignBottomWithPanel": T::Bool, false, Def::Bool(false);
    ALIGN_HORIZONTAL_CENTER_WITH_PANEL = "RelativePanel.AlignHorizontalCenterWithPanel": T::Bool, false, Def::Bool(false);
    ALIGN_VERTICAL_CENTER_WITH_PANEL = "RelativePanel.AlignVerticalCenterWithPanel": T::Bool, false, Def::Bool(false);
    // scrolling
    BRING_INTO_VIEW_ON_FOCUS_CHANGE = "BringIntoViewOnFocusChange": T::Bool, false, Def::Bool(true);
    HORIZONTAL_SNAP_POINTS_TYPE = "HorizontalSnapPointsType": T::Enum(&SNAP_POINTS_TYPE), false, Def::Int(0);
    VERTICAL_SNAP_POINTS_TYPE = "VerticalSnapPointsType": T::Enum(&SNAP_POINTS_TYPE), false, Def::Int(0);
    HORIZONTAL_SNAP_POINTS_ALIGNMENT = "HorizontalSnapPointsAlignment": T::Enum(&SNAP_POINTS_ALIGNMENT), false, Def::Int(0);
    VERTICAL_SNAP_POINTS_ALIGNMENT = "VerticalSnapPointsAlignment": T::Enum(&SNAP_POINTS_ALIGNMENT), false, Def::Int(0);
    ARE_HORIZONTAL_SNAP_POINTS_REGULAR = "AreHorizontalSnapPointsRegular": T::Bool, false, Def::Bool(false);
    ARE_VERTICAL_SNAP_POINTS_REGULAR = "AreVerticalSnapPointsRegular": T::Bool, false, Def::Bool(false);
    IS_DEFERRED_SCROLLING_ENABLED = "IsDeferredScrollingEnabled": T::Bool, false, Def::Bool(false);
    IS_SCROLL_CHAINING_ENABLED = "IsScrollChainingEnabled": T::Bool, false, Def::Bool(true);
    IS_SCROLL_INERTIA_ENABLED = "IsScrollInertiaEnabled": T::Bool, false, Def::Bool(true);
    // range and buttons
    TICKS = "Ticks": T::Doubles, false, Def::Null;
    CLIP_VALUE_TO_MIN_MAX = "ClipValueToMinMax": T::Bool, false, Def::Bool(false);
    FORMAT_STRING = "FormatString": T::Str, false, Def::Str("");
    DELAY = "Delay": T::Int, false, Def::Int(300);
    INTERVAL = "Interval": T::Int, false, Def::Int(100);
    ITEM_WIDTH_BOTTOM = "ItemWidthBottom": T::Double, false, Def::F64(70.0);
    ITEM_WIDTH_RIGHT = "ItemWidthRight": T::Double, false, Def::F64(102.0);
    ITEM_WIDTH_COLLAPSED = "ItemWidthCollapsed": T::Double, false, Def::F64(42.0);
    // split views, tabs, switches and tables
    PANE_BACKGROUND = "PaneBackground": T::Brush, false, Def::Null;
    PANE_PLACEMENT = "PanePlacement": T::Enum(&SPLIT_VIEW_PANE_PLACEMENT), false, Def::Int(0);
    PANE_TEMPLATE = "PaneTemplate": T::Template, false, Def::Null;
    USE_LIGHT_DISMISS_OVERLAY_MODE = "UseLightDismissOverlayMode": T::Bool, false, Def::Bool(false);
    INDICATOR_TEMPLATE = "IndicatorTemplate": T::Template, false, Def::Null;
    ICON_TEMPLATE = "IconTemplate": T::Template, false, Def::Null;
    ON_CONTENT_TEMPLATE = "OnContentTemplate": T::Template, false, Def::Null;
    OFF_CONTENT_TEMPLATE = "OffContentTemplate": T::Template, false, Def::Null;
    CAN_USER_RESIZE_COLUMNS = "CanUserResizeColumns": T::Bool, false, Def::Bool(true);
    CAN_USER_RESIZE = "CanUserResize": T::NullableBool, false, Def::Null;
    // windows and tray icons
    CAN_MAXIMIZE = "CanMaximize": T::Bool, false, Def::Bool(true);
    CAN_MINIMIZE = "CanMinimize": T::Bool, false, Def::Bool(true);
    CLOSING_BEHAVIOR = "ClosingBehavior": T::Enum(&WINDOW_CLOSING_BEHAVIOR), false, Def::Int(0);
    EXTEND_CLIENT_AREA_TO_DECORATIONS_HINT = "ExtendClientAreaToDecorationsHint": T::Bool, false, Def::Bool(false);
    EXTEND_CLIENT_AREA_TITLE_BAR_HEIGHT_HINT = "ExtendClientAreaTitleBarHeightHint": T::Double, false, Def::F64(-1.0);
    IS_EXTENDED_INTO_WINDOW_DECORATIONS = "IsExtendedIntoWindowDecorations": T::Bool, false, Def::Bool(false);
    WINDOW_DECORATION_MARGIN = "WindowDecorationMargin": T::Thickness, false, Def::Thickness;
    TOOL_TIP_TEXT = "ToolTipText": T::Str, false, Def::Null;
    TEXT_SEARCH_TEXT = "TextSearch.Text": T::Str, false, Def::Null;
    // automation
    AUTOMATION_ID = "AutomationProperties.AutomationId": T::Str, false, Def::Null;
    AUTOMATION_HELP_TEXT = "AutomationProperties.HelpText": T::Str, false, Def::Null;
    ACCESSIBILITY_VIEW = "AutomationProperties.AccessibilityView": T::Enum(&ACCESSIBILITY_VIEW), false, Def::Int(0);
    IS_OFFSCREEN_BEHAVIOR = "AutomationProperties.IsOffscreenBehavior": T::Enum(&IS_OFFSCREEN_BEHAVIOR), false, Def::Int(0);
    LIVE_SETTING = "AutomationProperties.LiveSetting": T::Enum(&AUTOMATION_LIVE_SETTING), false, Def::Int(0);
}

pub struct Registry {
    metas: Vec<PropMeta>,
    by_name: HashMap<Rc<str>, Prop>,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::new());
}

impl Registry {
    fn new() -> Self {
        let metas = builtin();
        let by_name = metas
            .iter()
            .enumerate()
            .map(|(i, m)| (m.name.clone(), Prop(i as u16)))
            .collect();
        Registry { metas, by_name }
    }
}

/// Resolves (registering on first use) a property by its name.
pub fn prop(name: &str) -> Prop {
    let name = normalize_name(name);
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(p) = r.by_name.get(name) {
            return *p;
        }
        let id = Prop(r.metas.len() as u16);
        let name: Rc<str> = Rc::from(name);
        r.metas.push(PropMeta {
            name: name.clone(),
            ty: PropType::Object,
            inherits: false,
            default: Value::Null,
        });
        r.by_name.insert(name, id);
        id
    })
}

/// Looks a property up without registering it.
pub fn find_prop(name: &str) -> Option<Prop> {
    let name = normalize_name(name);
    REGISTRY.with(|r| r.borrow().by_name.get(name).copied())
}

fn normalize_name(name: &str) -> &str {
    match name {
        "PlaceholderText" => "Watermark",
        "UseFloatingWatermark" => "UseFloatingPlaceholder",
        "ToolTip" => "ToolTip.Tip",
        "Grid.Row" | "Grid.Column" => name,
        "Panel.ZIndex" => "ZIndex",
        "TextBlock.FontSize" | "TextElement.FontSize" => "FontSize",
        "TextBlock.FontWeight" | "TextElement.FontWeight" => "FontWeight",
        "TextBlock.Foreground" | "TextElement.Foreground" => "Foreground",
        "TextBlock.FontFamily" | "TextElement.FontFamily" => "FontFamily",
        _ => name,
    }
}

pub fn name(p: Prop) -> Rc<str> {
    REGISTRY.with(|r| r.borrow().metas[p.0 as usize].name.clone())
}

pub fn prop_type(p: Prop) -> PropType {
    REGISTRY.with(|r| r.borrow().metas[p.0 as usize].ty)
}

pub fn inherits(p: Prop) -> bool {
    REGISTRY.with(|r| r.borrow().metas[p.0 as usize].inherits)
}

pub fn default_value(p: Prop) -> Value {
    REGISTRY.with(|r| r.borrow().metas[p.0 as usize].default.clone())
}

/// Converts a value (usually an AXAML string or a bound scalar) to the
/// property's type. Unconvertible strings stay strings.
pub fn coerce(p: Prop, v: Value) -> Value {
    coerce_to(prop_type(p), v)
}

pub fn coerce_to(ty: PropType, v: Value) -> Value {
    if v.is_null() {
        return v;
    }
    match ty {
        PropType::Bool => v.as_bool().map(Value::Bool).unwrap_or(v),
        PropType::NullableBool => match &v {
            Value::Str(s) if s.trim().eq_ignore_ascii_case("null") => Value::Null,
            _ => v.as_bool().map(Value::Bool).unwrap_or(v),
        },
        PropType::Double => match &v {
            Value::Double(_) => v,
            _ => v.as_f64().map(Value::Double).unwrap_or(v),
        },
        PropType::Int => match &v {
            Value::Int(_) => v,
            _ => v.as_i64().map(Value::Int).unwrap_or(v),
        },
        PropType::Str => match &v {
            Value::Str(_) => v,
            Value::Null => v,
            Value::Int(_) | Value::Double(_) | Value::Bool(_) => Value::from(v.display_string()),
            _ => v,
        },
        PropType::Brush => v.as_brush().map(Value::Brush).unwrap_or(v),
        PropType::Color => v.as_color().map(Value::Color).unwrap_or(v),
        PropType::Thickness => v.as_thickness().map(Value::Thickness).unwrap_or(v),
        PropType::CornerRadius => v.as_corner_radius().map(Value::CornerRadius).unwrap_or(v),
        PropType::Enum(def) => match &v {
            Value::Str(s) => def.parse(s).map(Value::Int).unwrap_or(v),
            Value::Double(d) => Value::Int(*d as i64),
            Value::Bool(b) => Value::Int(*b as i64),
            _ => v,
        },
        PropType::GridLengths => match &v {
            Value::Str(s) => GridLength::parse_list(s)
                .map(|l| Value::GridLengths(Rc::new(l)))
                .unwrap_or(v),
            _ => v,
        },
        PropType::Size => match &v {
            Value::Str(s) => match parse_numbers(s).as_deref() {
                Some([w, h]) => Value::Size(Size::new(*w, *h)),
                _ => v,
            },
            _ => v,
        },
        PropType::Point => match &v {
            Value::Str(s) => parse_relative_point(s).map(Value::Point).unwrap_or(v),
            _ => v,
        },
        PropType::Geometry => match &v {
            Value::Str(s) => crate::geometry::Geometry::parse(s)
                .map(|g| Value::Geometry(Rc::new(g)))
                .unwrap_or(v),
            _ => v,
        },
        PropType::Transform => match &v {
            Value::Str(s) => Transform::parse(s)
                .map(|t| Value::Transform(Rc::new(t)))
                .unwrap_or(v),
            _ => v,
        },
        PropType::Image => match &v {
            Value::Str(s) => crate::resources::load_image(s)
                .map(Value::Image)
                .unwrap_or(v),
            _ => v,
        },
        PropType::Points => match &v {
            Value::Str(s) => parse_numbers(s)
                .map(|n| {
                    Value::Any(Rc::new(
                        n.chunks_exact(2)
                            .map(|c| Point::new(c[0], c[1]))
                            .collect::<Vec<_>>(),
                    ))
                })
                .unwrap_or(v),
            _ => v,
        },
        PropType::Doubles => match &v {
            Value::Str(s) => parse_numbers(s)
                .map(|n| Value::Any(Rc::new(n)))
                .unwrap_or(v),
            _ => v,
        },
        PropType::Strings => match &v {
            Value::Str(s) => {
                Value::Strings(Rc::new(s.split_whitespace().map(str::to_string).collect()))
            }
            _ => v,
        },
        _ => v,
    }
}

/// Parses `"0.5,0.5"`, `"50%,50%"` or absolute points.
pub fn parse_relative_point(s: &str) -> Option<Point> {
    let parts: Vec<&str> = s
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 2 {
        return None;
    }
    let p = |x: &str| -> Option<f64> {
        if let Some(pct) = x.strip_suffix('%') {
            pct.trim().parse::<f64>().ok().map(|v| v / 100.0)
        } else {
            x.trim().parse().ok()
        }
    };
    Some(Point::new(p(parts[0])?, p(parts[1])?))
}

/// Whether `p` is one of the well-known properties (not registered at run time).
pub fn is_builtin(p: Prop) -> bool {
    (p.0 as usize) < PropIndex::__Count as usize
}
