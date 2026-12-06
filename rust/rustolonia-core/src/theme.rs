//! The built-in Fluent-like theme: light and dark resources, default styles
//! for natively drawn controls and control templates for templated ones.

use crate::tree::Ui;
use crate::xaml::{self, NoHooks, XamlContext};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Loads the theme into `ui` once.
pub fn ensure_installed(ui: &mut Ui) {
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    let ctx = XamlContext::new(Rc::new(NoHooks));
    match xaml::load_styles(ui, &ctx, THEME) {
        Ok((styles, dict)) => {
            *ui.theme_styles.borrow_mut() = styles;
            ui.theme_resources = dict;
            ui.mark_all_style_dirty();
        }
        Err(e) => xaml::log_warn(&format!("built-in theme failed to load: {e}")),
    }
    match xaml::load_styles(ui, &ctx, crate::theme_controls::CONTROLS) {
        Ok((styles, _)) => {
            let mut theme = ui.theme_styles.borrow_mut();
            for s in styles.items {
                theme.push(s);
            }
        }
        Err(e) => xaml::log_warn(&format!("built-in control theme failed to load: {e}")),
    }
}

const THEME: &str = r##"<Styles xmlns="https://github.com/avaloniaui"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
  <Styles.Resources>
    <ResourceDictionary>
      <ResourceDictionary.ThemeDictionaries>
        <ResourceDictionary x:Key="Light">
          <Color x:Key="SystemAccentColor">#0078D4</Color>
          <Color x:Key="SystemAccentColorLight1">#429CE3</Color>
          <Color x:Key="SystemAccentColorDark1">#005A9E</Color>
          <Color x:Key="SystemAltHighColor">#FFFFFF</Color>
          <Color x:Key="SystemBaseHighColor">#000000</Color>
          <SolidColorBrush x:Key="SystemControlBackgroundAltHighBrush" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="TitleBarBackgroundBrush" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="CaptionButtonForeground" Color="Black"/>
          <SolidColorBrush x:Key="CaptionButtonBackground" Color="#ffe5e5e5"/>
          <SolidColorBrush x:Key="CaptionButtonBorderBrush" Color="#ffcacaca"/>
          <SolidColorBrush x:Key="SystemControlBackgroundAltMediumBrush" Color="#99FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlBackgroundChromeMediumLowBrush" Color="#F9F9F9"/>
          <SolidColorBrush x:Key="SystemControlPageBackgroundChromeLowBrush" Color="#F2F2F2"/>
          <SolidColorBrush x:Key="SplitViewLightDismissOverlayBackground" Color="#99FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlBackgroundChromeMediumBrush" Color="#F3F3F3"/>
          <SolidColorBrush x:Key="SystemControlBackgroundBaseLowBrush" Color="#33000000"/>
          <SolidColorBrush x:Key="SystemControlBackgroundBaseMediumLowBrush" Color="#66000000"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseHighBrush" Color="#E4000000"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseMediumBrush" Color="#99000000"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseMediumLowBrush" Color="#66000000"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseLowBrush" Color="#33000000"/>
          <SolidColorBrush x:Key="SystemControlForegroundAltHighBrush" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlFocusVisualPrimaryBrush" Color="#E4000000"/>
          <SolidColorBrush x:Key="SystemControlPageTextBaseMediumBrush" Color="#99000000"/>
          <SolidColorBrush x:Key="SystemControlPageTextBaseHighBrush" Color="#E4000000"/>
          <SolidColorBrush x:Key="SystemControlHighlightAccentBrush" Color="#0078D4"/>
          <SolidColorBrush x:Key="SystemControlHighlightListLowBrush" Color="#0F000000"/>
          <SolidColorBrush x:Key="SystemControlHighlightListMediumBrush" Color="#1A000000"/>
          <SolidColorBrush x:Key="SystemControlHighlightListAccentLowBrush" Color="#330078D4"/>
          <SolidColorBrush x:Key="SystemControlHighlightListAccentMediumBrush" Color="#4D0078D4"/>
          <SolidColorBrush x:Key="SystemControlDisabledBaseMediumLowBrush" Color="#5C000000"/>
          <SolidColorBrush x:Key="SystemControlErrorTextForegroundBrush" Color="#C42B1C"/>
          <SolidColorBrush x:Key="ButtonBackground" Color="#FDFDFD"/>
          <SolidColorBrush x:Key="ButtonBackgroundPointerOver" Color="#F6F6F6"/>
          <SolidColorBrush x:Key="ButtonBackgroundPressed" Color="#F0F0F0"/>
          <SolidColorBrush x:Key="ButtonBackgroundDisabled" Color="#F5F5F5"/>
          <SolidColorBrush x:Key="ButtonForegroundPressed" Color="#9E000000"/>
          <SolidColorBrush x:Key="ButtonBorderBrush" Color="#D5D5D5"/>
          <SolidColorBrush x:Key="AccentButtonForeground" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="AccentButtonBackgroundPointerOver" Color="#1A86D9"/>
          <SolidColorBrush x:Key="AccentButtonBackgroundPressed" Color="#3593DC"/>
          <SolidColorBrush x:Key="TextControlBackground" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="TextControlBackgroundPointerOver" Color="#F9F9F9"/>
          <SolidColorBrush x:Key="TextControlBackgroundFocused" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="TextControlBorderBrush" Color="#C8C8C8"/>
          <SolidColorBrush x:Key="TextControlPlaceholderForeground" Color="#9E000000"/>
          <SolidColorBrush x:Key="TextControlSelectionHighlightColor" Color="#660078D4"/>
          <SolidColorBrush x:Key="CheckBoxBorderBrush" Color="#8A000000"/>
          <SolidColorBrush x:Key="CheckBoxBackground" Color="#08000000"/>
          <SolidColorBrush x:Key="PopupBackground" Color="#F9F9F9"/>
          <SolidColorBrush x:Key="PopupBorderBrush" Color="#D9D9D9"/>
          <SolidColorBrush x:Key="MenuBarBackground" Color="#00FFFFFF"/>
          <SolidColorBrush x:Key="ScrollBarThumbBrush" Color="#8A000000"/>
        </ResourceDictionary>
        <ResourceDictionary x:Key="Dark">
          <Color x:Key="SystemAccentColor">#0078D4</Color>
          <Color x:Key="SystemAccentColorLight1">#429CE3</Color>
          <Color x:Key="SystemAccentColorDark1">#005A9E</Color>
          <Color x:Key="SystemAltHighColor">#000000</Color>
          <Color x:Key="SystemBaseHighColor">#FFFFFF</Color>
          <SolidColorBrush x:Key="SystemControlBackgroundAltHighBrush" Color="#000000"/>
          <SolidColorBrush x:Key="TitleBarBackgroundBrush" Color="#202020"/>
          <SolidColorBrush x:Key="CaptionButtonForeground" Color="White"/>
          <SolidColorBrush x:Key="CaptionButtonBackground" Color="#ff1d170f"/>
          <SolidColorBrush x:Key="CaptionButtonBorderBrush" Color="#ffcacaca"/>
          <SolidColorBrush x:Key="SystemControlBackgroundAltMediumBrush" Color="#99000000"/>
          <SolidColorBrush x:Key="SystemControlBackgroundChromeMediumLowBrush" Color="#2C2C2C"/>
          <SolidColorBrush x:Key="SystemControlPageBackgroundChromeLowBrush" Color="#171717"/>
          <SolidColorBrush x:Key="SplitViewLightDismissOverlayBackground" Color="#99000000"/>
          <SolidColorBrush x:Key="SystemControlBackgroundChromeMediumBrush" Color="#282828"/>
          <SolidColorBrush x:Key="SystemControlBackgroundBaseLowBrush" Color="#33FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlBackgroundBaseMediumLowBrush" Color="#66FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseHighBrush" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseMediumBrush" Color="#C5FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseMediumLowBrush" Color="#66FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlForegroundBaseLowBrush" Color="#33FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlForegroundAltHighBrush" Color="#000000"/>
          <SolidColorBrush x:Key="SystemControlFocusVisualPrimaryBrush" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlPageTextBaseMediumBrush" Color="#C5FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlPageTextBaseHighBrush" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlHighlightAccentBrush" Color="#0078D4"/>
          <SolidColorBrush x:Key="SystemControlHighlightListLowBrush" Color="#0FFFFFFF"/>
          <SolidColorBrush x:Key="SystemControlHighlightListMediumBrush" Color="#19FFFFFF"/>
          <SolidColorBrush x:Key="SystemControlHighlightListAccentLowBrush" Color="#660078D4"/>
          <SolidColorBrush x:Key="SystemControlHighlightListAccentMediumBrush" Color="#800078D4"/>
          <SolidColorBrush x:Key="SystemControlDisabledBaseMediumLowBrush" Color="#5DFFFFFF"/>
          <SolidColorBrush x:Key="SystemControlErrorTextForegroundBrush" Color="#FF99A4"/>
          <SolidColorBrush x:Key="ButtonBackground" Color="#2D2D2D"/>
          <SolidColorBrush x:Key="ButtonBackgroundPointerOver" Color="#323232"/>
          <SolidColorBrush x:Key="ButtonBackgroundPressed" Color="#272727"/>
          <SolidColorBrush x:Key="ButtonBackgroundDisabled" Color="#2A2A2A"/>
          <SolidColorBrush x:Key="ButtonForegroundPressed" Color="#C5FFFFFF"/>
          <SolidColorBrush x:Key="ButtonBorderBrush" Color="#3A3A3A"/>
          <SolidColorBrush x:Key="AccentButtonForeground" Color="#FFFFFF"/>
          <SolidColorBrush x:Key="AccentButtonBackgroundPointerOver" Color="#1A86D9"/>
          <SolidColorBrush x:Key="AccentButtonBackgroundPressed" Color="#005A9E"/>
          <SolidColorBrush x:Key="TextControlBackground" Color="#2B2B2B"/>
          <SolidColorBrush x:Key="TextControlBackgroundPointerOver" Color="#323232"/>
          <SolidColorBrush x:Key="TextControlBackgroundFocused" Color="#1F1F1F"/>
          <SolidColorBrush x:Key="TextControlBorderBrush" Color="#4A4A4A"/>
          <SolidColorBrush x:Key="TextControlPlaceholderForeground" Color="#8AFFFFFF"/>
          <SolidColorBrush x:Key="TextControlSelectionHighlightColor" Color="#990078D4"/>
          <SolidColorBrush x:Key="CheckBoxBorderBrush" Color="#8AFFFFFF"/>
          <SolidColorBrush x:Key="CheckBoxBackground" Color="#08FFFFFF"/>
          <SolidColorBrush x:Key="PopupBackground" Color="#2C2C2C"/>
          <SolidColorBrush x:Key="PopupBorderBrush" Color="#404040"/>
          <SolidColorBrush x:Key="MenuBarBackground" Color="#00000000"/>
          <SolidColorBrush x:Key="ScrollBarThumbBrush" Color="#8AFFFFFF"/>
        </ResourceDictionary>
      </ResourceDictionary.ThemeDictionaries>
      <CornerRadius x:Key="ControlCornerRadius">4</CornerRadius>
      <CornerRadius x:Key="OverlayCornerRadius">8</CornerRadius>
      <x:Double x:Key="ControlContentThemeFontSize">14</x:Double>
      <Thickness x:Key="ButtonPadding">11,5,11,6</Thickness>
    </ResourceDictionary>
  </Styles.Resources>

  <!-- Window and text -->
  <Style Selector="Window">
    <!-- Fluent's ContentControlThemeFontFamily (Inter, else the default),
         as Avalonia reports it. -->
    <Setter Property="FontFamily" Value="compositefont:fonts:Inter#Inter, $Default#Inter, $Default"/>
    <Setter Property="Background" Value="{DynamicResource SystemControlBackgroundAltHighBrush}"/>
    <Setter Property="TransparencyBackgroundFallback" Value="{DynamicResource SystemControlBackgroundAltHighBrush}"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
    <Setter Property="FontSize" Value="14"/>
  </Style>

  <!-- Buttons -->
  <Style Selector="Button">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="11,5,11,6"/>
    <Setter Property="HorizontalContentAlignment" Value="Center"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter"
                          Background="{TemplateBinding Background}"
                          BorderBrush="{TemplateBinding BorderBrush}"
                          BorderThickness="{TemplateBinding BorderThickness}"
                          CornerRadius="{TemplateBinding CornerRadius}"
                          Padding="{TemplateBinding Padding}"
                          Content="{TemplateBinding Content}"
                          ContentTemplate="{TemplateBinding ContentTemplate}"
                          HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                          VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="ToggleButton">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="11,5,11,6"/>
    <Setter Property="HorizontalContentAlignment" Value="Center"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter"
                          Background="{TemplateBinding Background}"
                          BorderBrush="{TemplateBinding BorderBrush}"
                          BorderThickness="{TemplateBinding BorderThickness}"
                          CornerRadius="{TemplateBinding CornerRadius}"
                          Padding="{TemplateBinding Padding}"
                          Content="{TemplateBinding Content}"
                          ContentTemplate="{TemplateBinding ContentTemplate}"
                          HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                          VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="RepeatButton">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="8,5,8,6"/>
    <Setter Property="HorizontalContentAlignment" Value="Center"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter"
                          Background="{TemplateBinding Background}"
                          BorderBrush="{TemplateBinding BorderBrush}"
                          BorderThickness="{TemplateBinding BorderThickness}"
                          CornerRadius="{TemplateBinding CornerRadius}"
                          Padding="{TemplateBinding Padding}"
                          Content="{TemplateBinding Content}"
                          ContentTemplate="{TemplateBinding ContentTemplate}"
                          HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                          VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="Button:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="ToggleButton:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="RepeatButton:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="Button:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPressed}"/>
    <Setter Property="Foreground" Value="{DynamicResource ButtonForegroundPressed}"/>
  </Style>
  <Style Selector="ToggleButton:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPressed}"/>
  </Style>
  <Style Selector="RepeatButton:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPressed}"/>
  </Style>
  <Style Selector="ToggleButton:checked /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Foreground" Value="{DynamicResource AccentButtonForeground}"/>
  </Style>
  <Style Selector="ToggleButton:checked:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource AccentButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="Button.accent /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Foreground" Value="{DynamicResource AccentButtonForeground}"/>
  </Style>
  <Style Selector="Button.accent:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource AccentButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="Button.accent:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource AccentButtonBackgroundPressed}"/>
  </Style>
  <Style Selector="Button:disabled /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundDisabled}"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlDisabledBaseMediumLowBrush}"/>
  </Style>
  <Style Selector="ToggleButton:disabled /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundDisabled}"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlDisabledBaseMediumLowBrush}"/>
  </Style>
  <Style Selector="RepeatButton:disabled /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlDisabledBaseMediumLowBrush}"/>
  </Style>

  <!-- CheckBox and RadioButton -->
  <Style Selector="CheckBox">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="Padding" Value="8,0,0,0"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Grid ColumnDefinitions="20,*" Background="{TemplateBinding Background}">
          <Border Name="NormalRectangle" Width="20" Height="20" CornerRadius="4" BorderThickness="1"
                  VerticalAlignment="Center"
                  Background="{DynamicResource CheckBoxBackground}"
                  BorderBrush="{DynamicResource CheckBoxBorderBrush}"/>
          <Path Name="CheckGlyph" Width="20" Height="20" VerticalAlignment="Center" IsVisible="False"
                Data="M5,10.5 L8.5,14 L15,6.5" Stroke="White" StrokeThickness="1.6"/>
          <Rectangle Name="IndeterminateGlyph" Width="10" Height="2" VerticalAlignment="Center" IsVisible="False"
                     Fill="White"/>
          <ContentPresenter Name="PART_ContentPresenter" Grid.Column="1"
                            Margin="{TemplateBinding Padding}"
                            Content="{TemplateBinding Content}"
                            ContentTemplate="{TemplateBinding ContentTemplate}"
                            VerticalAlignment="{TemplateBinding VerticalContentAlignment}"
                            HorizontalAlignment="{TemplateBinding HorizontalContentAlignment}"/>
        </Grid>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="CheckBox:pointerover /template/ Border#NormalRectangle">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="CheckBox:checked /template/ Border#NormalRectangle">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
  </Style>
  <Style Selector="CheckBox:checked /template/ Path#CheckGlyph">
    <Setter Property="IsVisible" Value="True"/>
  </Style>
  <Style Selector="CheckBox:indeterminate /template/ Border#NormalRectangle">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
  </Style>
  <Style Selector="CheckBox:indeterminate /template/ Rectangle#IndeterminateGlyph">
    <Setter Property="IsVisible" Value="True"/>
  </Style>
  <Style Selector="CheckBox:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>

  <Style Selector="RadioButton">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="Padding" Value="8,0,0,0"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Grid ColumnDefinitions="20,*" Background="{TemplateBinding Background}">
          <Ellipse Name="OuterEllipse" Width="20" Height="20" VerticalAlignment="Center" StrokeThickness="1"
                   Fill="{DynamicResource CheckBoxBackground}"
                   Stroke="{DynamicResource CheckBoxBorderBrush}"/>
          <Ellipse Name="CheckGlyph" Width="8" Height="8" VerticalAlignment="Center" HorizontalAlignment="Center"
                   Fill="White" IsVisible="False"/>
          <ContentPresenter Name="PART_ContentPresenter" Grid.Column="1"
                            Margin="{TemplateBinding Padding}"
                            Content="{TemplateBinding Content}"
                            ContentTemplate="{TemplateBinding ContentTemplate}"
                            VerticalAlignment="{TemplateBinding VerticalContentAlignment}"
                            HorizontalAlignment="{TemplateBinding HorizontalContentAlignment}"/>
        </Grid>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="RadioButton:pointerover /template/ Ellipse#OuterEllipse">
    <Setter Property="Fill" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="RadioButton:checked /template/ Ellipse#OuterEllipse">
    <Setter Property="Fill" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Stroke" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
  </Style>
  <Style Selector="RadioButton:checked /template/ Ellipse#CheckGlyph">
    <Setter Property="IsVisible" Value="True"/>
  </Style>
  <Style Selector="RadioButton:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>

  <!-- Text input -->
  <Style Selector="TextBox, MaskedTextBox">
    <Setter Property="Background" Value="{DynamicResource TextControlBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource TextControlBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="10,5,6,6"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="SelectionBrush" Value="{DynamicResource TextControlSelectionHighlightColor}"/>
    <Setter Property="CaretBrush" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
  </Style>
  <Style Selector="TextBox:pointerover, MaskedTextBox:pointerover">
    <Setter Property="Background" Value="{DynamicResource TextControlBackgroundPointerOver}"/>
  </Style>
  <Style Selector="TextBox:focus, MaskedTextBox:focus">
    <Setter Property="Background" Value="{DynamicResource TextControlBackgroundFocused}"/>
  </Style>
  <Style Selector="TextBox:disabled, MaskedTextBox:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>
  <Style Selector="NumericUpDown">
    <Setter Property="Background" Value="{DynamicResource TextControlBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource TextControlBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="10,5,6,6"/>
    <Setter Property="MinHeight" Value="32"/>
  </Style>

  <!-- ComboBox -->
  <Style Selector="ComboBox">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="12,5,32,7"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
  </Style>
  <Style Selector="ComboBox:pointerover">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="ComboBox:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>

  <!-- Lists -->
  <Style Selector="ListBox">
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
  <Style Selector="ListBoxItem">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="Padding" Value="12,9,12,12"/>
    <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter"
                          Background="{TemplateBinding Background}"
                          BorderBrush="{TemplateBinding BorderBrush}"
                          BorderThickness="{TemplateBinding BorderThickness}"
                          CornerRadius="{TemplateBinding CornerRadius}"
                          Padding="{TemplateBinding Padding}"
                          Content="{TemplateBinding Content}"
                          ContentTemplate="{TemplateBinding ContentTemplate}"
                          HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                          VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="ListBoxItem:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="ListBoxItem:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListMediumBrush}"/>
  </Style>
  <Style Selector="ListBoxItem:selected /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentLowBrush}"/>
  </Style>
  <Style Selector="ListBoxItem:selected:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentMediumBrush}"/>
  </Style>
  <Style Selector="ComboBoxItem">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="Padding" Value="11,5,11,7"/>
    <Setter Property="Margin" Value="5,2"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
  </Style>
  <Style Selector="ComboBoxItem:pointerover">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="ComboBoxItem:selected">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentLowBrush}"/>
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
  <Style Selector="Slider">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Background" Value="{DynamicResource SystemControlForegroundBaseMediumLowBrush}"/>
    <Setter Property="MinHeight" Value="32"/>
  </Style>
  <Style Selector="ToggleSwitch">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
    <Setter Property="MinHeight" Value="32"/>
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
  <Style Selector="Separator">
    <Setter Property="Height" Value="1"/>
    <Setter Property="Margin" Value="4,4"/>
    <Setter Property="Background" Value="{DynamicResource SystemControlForegroundBaseLowBrush}"/>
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
