//! Styles and templates for the standard controls the theme does not
//! template: text input drawn natively, lists, tables, tabs, split views,
//! expanders, range controls, menus, popups and splitters.

pub const STYLES: &str = r##"<Styles xmlns="https://github.com/avaloniaui"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
  <!-- Text input: MaskedTextBox and NumericUpDown are drawn natively. -->
  <Style Selector="MaskedTextBox">
    <Setter Property="Background" Value="{DynamicResource TextControlBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource TextControlBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="{DynamicResource TextControlThemePadding}"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="SelectionBrush" Value="{DynamicResource TextControlSelectionHighlightColor}"/>
    <Setter Property="CaretBrush" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
  </Style>
  <Style Selector="MaskedTextBox:pointerover">
    <Setter Property="Background" Value="{DynamicResource TextControlBackgroundPointerOver}"/>
  </Style>
  <Style Selector="MaskedTextBox:focus">
    <Setter Property="Background" Value="{DynamicResource TextControlBackgroundFocused}"/>
  </Style>
  <!-- Avalonia's themes dim a disabled text box through its brushes, not its opacity;
       the box is drawn natively, so they go on the control itself. -->
  <Style Selector="MaskedTextBox:disabled">
    <Setter Property="Foreground" Value="{DynamicResource TextControlForegroundDisabled}"/>
    <Setter Property="Background" Value="{DynamicResource TextControlBackgroundDisabled}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource TextControlBorderBrushDisabled}"/>
  </Style>
  <Style Selector="NumericUpDown">
    <Setter Property="Background" Value="{DynamicResource TextControlBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource TextControlBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="{DynamicResource TextControlThemePadding}"/>
    <Setter Property="MinHeight" Value="32"/>
  </Style>

  <!-- Lists -->
  <Style Selector="TreeView">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Name="border" Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}">
          <ScrollViewer Name="PART_ScrollViewer">
            <ItemsPresenter Name="PART_ItemsPresenter" Margin="{TemplateBinding Padding}"/>
          </ScrollViewer>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="TreeViewItem">
    <Setter Property="Padding" Value="0,6"/>
    <Setter Property="Background" Value="Transparent"/>
  </Style>
  <Style Selector="TreeViewItem:selected">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentLowBrush}"/>
  </Style>

  <!-- TableView -->
  <Style Selector="TableView">
    <Setter Property="Background" Value="Transparent"/>
  </Style>
  <Style Selector="TableViewRow">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="MinHeight" Value="28"/>
  </Style>
  <Style Selector="TableViewRow:pointerover">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="TableViewRow:selected">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentLowBrush}"/>
  </Style>
  <Style Selector="TableViewCell">
    <Setter Property="Padding" Value="8,4"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
  </Style>
  <Style Selector="ContentPresenter.columnHeader">
    <Setter Property="Padding" Value="8,6"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
  </Style>
  <Style Selector="Thumb#PART_Resizer">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="Width" Value="6"/>
  </Style>

  <!-- Tabs -->
  <Style Selector="TabItem">
    <Setter Property="Padding" Value="12,8"/>
    <Setter Property="FontSize" Value="16"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
    <Setter Property="Background" Value="Transparent"/>
  </Style>
  <Style Selector="TabItem:pointerover">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
  </Style>
  <Style Selector="TabItem:selected">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
  </Style>

  <!-- SplitView -->
  <Style Selector="SplitView">
    <Setter Property="PaneBackground" Value="{DynamicResource SystemControlPageBackgroundChromeLowBrush}"/>
  </Style>

  <!-- Expander -->
  <Style Selector="Expander">
    <Setter Property="Background" Value="{DynamicResource SystemControlBackgroundChromeMediumLowBrush}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource PopupBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
  </Style>

  <!-- Range controls -->
  <Style Selector="ProgressBar">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Background" Value="{DynamicResource SystemControlBackgroundBaseLowBrush}"/>
    <Setter Property="MinHeight" Value="4"/>
  </Style>

  <!-- Menus and popups -->
  <Style Selector="Menu">
    <Setter Property="Background" Value="{DynamicResource MenuBarBackground}"/>
  </Style>
  <Style Selector="NativeMenuBar">
    <Setter Property="Background" Value="{DynamicResource MenuBarBackground}"/>
  </Style>
  <Style Selector="MenuItem">
    <Setter Property="Padding" Value="11,6,11,7"/>
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="CornerRadius" Value="4"/>
  </Style>
  <Style Selector="MenuItem:pointerover">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="MenuItem:submenuopen">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="MenuItem:disabled">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlDisabledBaseMediumLowBrush}"/>
  </Style>
  <Style Selector="Border.popup">
    <Setter Property="Background" Value="{DynamicResource PopupBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource PopupBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="8"/>
    <Setter Property="Padding" Value="4"/>
  </Style>
  <Style Selector="Border.popup.menu">
    <Setter Property="MinWidth" Value="140"/>
  </Style>
  <Style Selector="Border.popup.dropdown">
    <Setter Property="Padding" Value="0,3"/>
  </Style>
  <Style Selector="Border.popup.tooltip">
    <Setter Property="Padding" Value="8,5,8,7"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="MaxWidth" Value="320"/>
  </Style>
  <Style Selector="Border.popup.flyout">
    <Setter Property="Padding" Value="12"/>
  </Style>
  <Style Selector="Border.popup.bare">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
    <Setter Property="Padding" Value="0"/>
  </Style>

  <Style Selector="GridSplitter">
    <Setter Property="Background" Value="{DynamicResource SystemControlForegroundBaseLowBrush}"/>
    <Setter Property="MinWidth" Value="1"/>
    <Setter Property="MinHeight" Value="1"/>
  </Style>
</Styles>
"##;
