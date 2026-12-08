//! The hand-written part of the Fluent theme: resources the Fluent XAML
//! does not define (beneath Fluent's own), and the window style. The
//! controls whose Fluent control theme is not used yet (see `CONTROLS` in
//! `lib.rs`) take `rustolonia_theme::fallback`.

pub const THEME: &str = r##"<Styles xmlns="https://github.com/avaloniaui"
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

</Styles>
"##;
