//! Theme templates for the composite controls (pickers, calendar,
//! auto-complete, split and drop-down buttons, command bar, pager,
//! notifications, refresh container, transitioning content). Their behaviour
//! lives in `rustolonia_core::controls::composite`, which wires the named `PART_` elements.

pub const CONTROLS: &str = r##"<Styles xmlns="https://github.com/avaloniaui"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">

  <!-- Shared bits -->
  <Style Selector="Button.chrome">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
    <Setter Property="Padding" Value="8,4"/>
    <Setter Property="MinHeight" Value="0"/>
  </Style>
  <!-- Drawn window decorations: Fluent's caption buttons -->
  <Style Selector="Button.captionButton">
    <Setter Property="Foreground" Value="{DynamicResource CaptionButtonForeground}"/>
    <Setter Property="Width" Value="45"/>
    <Setter Property="MinHeight" Value="0"/>
    <Setter Property="VerticalAlignment" Value="Stretch"/>
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter" Background="Transparent"
                          HorizontalContentAlignment="Center" VerticalContentAlignment="Center"
                          Content="{TemplateBinding Content}"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="Button.captionButton:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource CaptionButtonBackground}"/>
  </Style>
  <Style Selector="Button.captionButton:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource CaptionButtonBorderBrush}"/>
  </Style>
  <Style Selector="Button.captionClose:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="#ffe81123"/>
  </Style>
  <Style Selector="Button.captionClose:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="#fff1707a"/>
  </Style>
  <Style Selector="Button.captionButton:disabled">
    <Setter Property="Opacity" Value="0.2"/>
  </Style>
  <Style Selector="RepeatButton.chrome">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
    <Setter Property="Padding" Value="6,2"/>
  </Style>
  <Style Selector="Path.glyph">
    <Setter Property="Stroke" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
    <Setter Property="StrokeThickness" Value="1.5"/>
    <Setter Property="VerticalAlignment" Value="Center"/>
    <Setter Property="HorizontalAlignment" Value="Center"/>
  </Style>
  <Style Selector="Border.pickerPresenter">
    <Setter Property="Background" Value="{DynamicResource PopupBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource PopupBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="8"/>
  </Style>

  <!-- DropDownButton -->
  <Style Selector="DropDownButton">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="11,5,11,6"/>
    <Setter Property="HorizontalContentAlignment" Value="Center"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Name="PART_Border" Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}"
                Padding="{TemplateBinding Padding}">
          <Grid ColumnDefinitions="*,Auto">
            <ContentPresenter Name="PART_ContentPresenter" RecognizesAccessKey="True"
                              Content="{TemplateBinding Content}"
                              ContentTemplate="{TemplateBinding ContentTemplate}"
                              HorizontalAlignment="{TemplateBinding HorizontalContentAlignment}"
                              VerticalAlignment="{TemplateBinding VerticalContentAlignment}"/>
            <Path Grid.Column="1" Classes="glyph" Margin="8,0,0,0" Data="M0,0 L4,4 L8,0"/>
          </Grid>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="DropDownButton:pointerover /template/ Border#PART_Border">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPointerOver}"/>
  </Style>
  <Style Selector="DropDownButton:pressed /template/ Border#PART_Border">
    <Setter Property="Background" Value="{DynamicResource ButtonBackgroundPressed}"/>
  </Style>
  <Style Selector="DropDownButton:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>

  <!-- SplitButton / ToggleSplitButton -->
  <Style Selector="SplitButton">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="11,5,11,6"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Name="PART_Border" Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}">
          <Grid ColumnDefinitions="*,1,Auto">
            <Button Name="PART_PrimaryButton" Classes="chrome splitPart"
                    Padding="{TemplateBinding Padding}"
                    Foreground="{TemplateBinding Foreground}"
                    Content="{TemplateBinding Content}"
                    ContentTemplate="{TemplateBinding ContentTemplate}"/>
            <Border Grid.Column="1" Margin="0,6" Background="{DynamicResource ButtonBorderBrush}"/>
            <Button Name="PART_SecondaryButton" Grid.Column="2" Classes="chrome splitPart" Padding="9,0">
              <Path Classes="glyph" Data="M0,0 L4,4 L8,0"/>
            </Button>
          </Grid>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="ToggleSplitButton">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="11,5,11,6"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Name="PART_Border" Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}">
          <Grid ColumnDefinitions="*,1,Auto">
            <Button Name="PART_PrimaryButton" Classes="chrome splitPart"
                    Padding="{TemplateBinding Padding}"
                    Foreground="{TemplateBinding Foreground}"
                    Content="{TemplateBinding Content}"
                    ContentTemplate="{TemplateBinding ContentTemplate}"/>
            <Border Grid.Column="1" Margin="0,6" Background="{DynamicResource ButtonBorderBrush}"/>
            <Button Name="PART_SecondaryButton" Grid.Column="2" Classes="chrome splitPart" Padding="9,0">
              <Path Classes="glyph" Data="M0,0 L4,4 L8,0"/>
            </Button>
          </Grid>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="ToggleSplitButton:checked">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Foreground" Value="{DynamicResource AccentButtonForeground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
  </Style>
  <Style Selector="ToggleSplitButton:checked /template/ Path.glyph">
    <Setter Property="Stroke" Value="{DynamicResource AccentButtonForeground}"/>
  </Style>
  <Style Selector="SplitButton:disabled, ToggleSplitButton:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>

  <!-- HyperlinkButton -->
  <Style Selector="HyperlinkButton">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="4,3"/>
    <Setter Property="Cursor" Value="Hand"/>
    <Setter Property="Template">
      <ControlTemplate>
        <ContentPresenter Name="PART_ContentPresenter" RecognizesAccessKey="True"
                          Background="{TemplateBinding Background}"
                          CornerRadius="{TemplateBinding CornerRadius}"
                          Padding="{TemplateBinding Padding}"
                          Content="{TemplateBinding Content}"
                          ContentTemplate="{TemplateBinding ContentTemplate}"
                          HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                          VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="HyperlinkButton:pointerover /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="HyperlinkButton:pressed /template/ ContentPresenter#PART_ContentPresenter">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListMediumBrush}"/>
  </Style>
  <Style Selector="HyperlinkButton:visited">
    <Setter Property="Foreground" Value="{DynamicResource SystemAccentColorDark1}"/>
  </Style>
  <Style Selector="HyperlinkButton:disabled">
    <Setter Property="Opacity" Value="0.55"/>
  </Style>

  <!-- ButtonSpinner -->
  <Style Selector="ButtonSpinner">
    <Setter Property="Background" Value="{DynamicResource TextControlBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource TextControlBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="10,5"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="VerticalContentAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}">
          <Grid Name="PART_Grid" ColumnDefinitions="*,Auto">
            <ContentPresenter Name="PART_ContentPresenter"
                              Padding="{TemplateBinding Padding}"
                              Content="{TemplateBinding Content}"
                              ContentTemplate="{TemplateBinding ContentTemplate}"
                              HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                              VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
            <StackPanel Name="PART_SpinnerPanel" Grid.Column="1" Orientation="Horizontal"
                        IsVisible="{TemplateBinding ShowButtonSpinner}">
              <RepeatButton Name="PART_IncreaseButton" Classes="chrome" VerticalAlignment="Stretch">
                <Path Classes="glyph" Data="M0,4 L4,0 L8,4"/>
              </RepeatButton>
              <RepeatButton Name="PART_DecreaseButton" Classes="chrome" VerticalAlignment="Stretch">
                <Path Classes="glyph" Data="M0,0 L4,4 L8,0"/>
              </RepeatButton>
            </StackPanel>
          </Grid>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>

  <!-- AutoCompleteBox -->
  <Style Selector="AutoCompleteBox">
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Panel>
          <TextBox Name="PART_TextBox"
                   Watermark="{TemplateBinding Watermark}"
                   FontSize="{TemplateBinding FontSize}"
                   IsReadOnly="{TemplateBinding IsReadOnly}"
                   MaxLength="{TemplateBinding MaxLength}"
                   InnerLeftContent="{TemplateBinding InnerLeftContent}"
                   InnerRightContent="{TemplateBinding InnerRightContent}"/>
          <Popup Name="PART_Popup" Classes="dropdown" Placement="Bottom" IsLightDismissEnabled="True">
            <ListBox Name="PART_SelectingItemsControl" Classes="autoCompleteList"
                     ItemTemplate="{TemplateBinding ItemTemplate}"
                     MaxHeight="{TemplateBinding MaxDropDownHeight}"/>
          </Popup>
        </Panel>
      </ControlTemplate>
    </Setter>
  </Style>
  <!-- Lists inside popups show their container's background, as in
       Fluent's AutoCompleteBox and picker templates. -->
  <Style Selector="ListBox.autoCompleteList, ListBox.pickerList">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
  </Style>
  <Style Selector="ListBox.autoCompleteList ListBoxItem">
    <Setter Property="Padding" Value="11,5,11,7"/>
    <Setter Property="Margin" Value="5,2"/>
    <Setter Property="CornerRadius" Value="4"/>
  </Style>

  <!-- MaskedTextBox uses the TextBox look -->

  <!-- Calendar -->
  <Style Selector="Calendar">
    <Setter Property="Background" Value="{DynamicResource PopupBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource PopupBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="8"/>
    <Setter Property="Padding" Value="8"/>
    <Setter Property="HorizontalAlignment" Value="Left"/>
    <Setter Property="VerticalAlignment" Value="Top"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}"
                Padding="{TemplateBinding Padding}">
          <DockPanel>
            <Grid DockPanel.Dock="Top" ColumnDefinitions="*,Auto,Auto" Margin="0,0,0,6"
                  Background="{TemplateBinding HeaderBackground}">
              <Button Name="PART_HeaderButton" Classes="chrome calendarHeader" HorizontalAlignment="Stretch"
                      HorizontalContentAlignment="Left"/>
              <Button Name="PART_PreviousButton" Grid.Column="1" Classes="chrome calendarNav">
                <Path Classes="glyph" Data="M0,4 L4,0 L8,4"/>
              </Button>
              <Button Name="PART_NextButton" Grid.Column="2" Classes="chrome calendarNav">
                <Path Classes="glyph" Data="M0,0 L4,4 L8,0"/>
              </Button>
            </Grid>
            <Grid ColumnDefinitions="Auto,*" RowDefinitions="Auto,*">
              <UniformGrid Name="PART_DayNames" Grid.Column="1" Columns="7" Rows="1"/>
              <UniformGrid Name="PART_WeekNumbers" Grid.Row="1" Columns="1" Rows="6" IsVisible="False"/>
              <UniformGrid Name="PART_Days" Grid.Row="1" Grid.Column="1" Columns="7" Rows="6"/>
            </Grid>
          </DockPanel>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="Button.calendarHeader">
    <Setter Property="FontWeight" Value="SemiBold"/>
    <Setter Property="Padding" Value="8,6"/>
  </Style>
  <Style Selector="Button.calendarNav">
    <Setter Property="Padding" Value="10,8"/>
  </Style>
  <Style Selector="TextBlock.calendarDayName">
    <Setter Property="HorizontalAlignment" Value="Center"/>
    <Setter Property="Margin" Value="0,4"/>
    <Setter Property="FontSize" Value="12"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
  </Style>
  <Style Selector="TextBlock.calendarWeekNumber">
    <Setter Property="VerticalAlignment" Value="Center"/>
    <Setter Property="Margin" Value="0,0,6,0"/>
    <Setter Property="FontSize" Value="11"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
  </Style>
  <Style Selector="Button.calendarItem">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderBrush" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="2"/>
    <Setter Property="CornerRadius" Value="20"/>
    <Setter Property="Padding" Value="0"/>
    <Setter Property="Margin" Value="1"/>
    <Setter Property="MinWidth" Value="38"/>
    <Setter Property="MinHeight" Value="38"/>
    <Setter Property="HorizontalAlignment" Value="Stretch"/>
    <Setter Property="VerticalAlignment" Value="Stretch"/>
  </Style>
  <Style Selector="Button.calendarItem.wide">
    <Setter Property="MinWidth" Value="56"/>
    <Setter Property="MinHeight" Value="56"/>
  </Style>
  <Style Selector="Button.calendarItem.otherMonth">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumLowBrush}"/>
  </Style>
  <Style Selector="Button.calendarItem.blackout">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlDisabledBaseMediumLowBrush}"/>
  </Style>
  <Style Selector="Button.calendarItem.inRange">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentLowBrush}"/>
  </Style>
  <Style Selector="Button.calendarItem.selected">
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
  </Style>
  <Style Selector="Button.calendarItem.today">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightAccentBrush}"/>
    <Setter Property="Foreground" Value="{DynamicResource AccentButtonForeground}"/>
  </Style>
  <Style Selector="Button.calendarItem.today.selected">
    <Setter Property="BorderBrush" Value="{DynamicResource SystemAccentColorDark1}"/>
  </Style>

  <!-- CalendarDatePicker -->
  <Style Selector="CalendarDatePicker">
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="HorizontalAlignment" Value="Left"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Panel>
          <TextBox Name="PART_TextBox" Padding="10,5,40,6" Watermark="{TemplateBinding Watermark}"/>
          <Button Name="PART_Button" Classes="chrome" HorizontalAlignment="Right"
                  VerticalAlignment="Stretch" Margin="0,1,2,1" Padding="10,0">
            <Path Classes="glyph" Data="M0,2 L12,2 L12,12 L0,12 Z M0,5 L12,5 M3,0 L3,3 M9,0 L9,3"/>
          </Button>
          <Popup Name="PART_Popup" Classes="bare" Placement="Bottom" IsLightDismissEnabled="True">
            <Calendar Name="PART_Calendar"/>
          </Popup>
        </Panel>
      </ControlTemplate>
    </Setter>
  </Style>

  <!-- DatePicker / TimePicker -->
  <Style Selector="DatePicker, TimePicker">
    <Setter Property="Background" Value="{DynamicResource ButtonBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource ButtonBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="MinHeight" Value="32"/>
    <Setter Property="HorizontalAlignment" Value="Left"/>
  </Style>
  <Style Selector="DatePicker">
    <Setter Property="MinWidth" Value="296"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Panel>
          <Button Name="PART_FlyoutButton" Classes="pickerButton"
                  Background="{TemplateBinding Background}"
                  BorderBrush="{TemplateBinding BorderBrush}"
                  BorderThickness="{TemplateBinding BorderThickness}"
                  CornerRadius="{TemplateBinding CornerRadius}"
                  HorizontalAlignment="Stretch" HorizontalContentAlignment="Stretch" Padding="0">
            <Grid Name="PART_ButtonContentGrid" ColumnDefinitions="*,*,*">
              <TextBlock Name="PART_MonthTextBlock" Classes="pickerText" HorizontalAlignment="Left"/>
              <TextBlock Name="PART_DayTextBlock" Grid.Column="1" Classes="pickerText"/>
              <TextBlock Name="PART_YearTextBlock" Grid.Column="2" Classes="pickerText"/>
            </Grid>
          </Button>
          <Popup Name="PART_Popup" Classes="bare" Placement="Bottom" IsLightDismissEnabled="True">
            <Border Classes="pickerPresenter">
              <DockPanel>
                <Grid DockPanel.Dock="Bottom" ColumnDefinitions="*,*" Margin="4">
                  <Button Name="PART_AcceptButton" Classes="chrome" HorizontalAlignment="Stretch">
                    <Path Classes="glyph" Data="M0,5 L4,9 L12,0"/>
                  </Button>
                  <Button Name="PART_DismissButton" Grid.Column="1" Classes="chrome" HorizontalAlignment="Stretch">
                    <Path Classes="glyph" Data="M0,0 L9,9 M9,0 L0,9"/>
                  </Button>
                </Grid>
                <Grid Name="PART_PickerHost" ColumnDefinitions="*,*,*" Height="260">
                  <ListBox Name="PART_MonthSelector" Classes="pickerList"/>
                  <ListBox Name="PART_DaySelector" Grid.Column="1" Classes="pickerList"/>
                  <ListBox Name="PART_YearSelector" Grid.Column="2" Classes="pickerList"/>
                </Grid>
              </DockPanel>
            </Border>
          </Popup>
        </Panel>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="TimePicker">
    <Setter Property="MinWidth" Value="242"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Panel>
          <Button Name="PART_FlyoutButton" Classes="pickerButton"
                  Background="{TemplateBinding Background}"
                  BorderBrush="{TemplateBinding BorderBrush}"
                  BorderThickness="{TemplateBinding BorderThickness}"
                  CornerRadius="{TemplateBinding CornerRadius}"
                  HorizontalAlignment="Stretch" HorizontalContentAlignment="Stretch" Padding="0">
            <Grid Name="PART_ButtonContentGrid" ColumnDefinitions="*,*,*,*">
              <TextBlock Name="PART_HourTextBlock" Classes="pickerText"/>
              <TextBlock Name="PART_MinuteTextBlock" Grid.Column="1" Classes="pickerText"/>
              <TextBlock Name="PART_SecondTextBlock" Grid.Column="2" Classes="pickerText"/>
              <TextBlock Name="PART_PeriodTextBlock" Grid.Column="3" Classes="pickerText"/>
            </Grid>
          </Button>
          <Popup Name="PART_Popup" Classes="bare" Placement="Bottom" IsLightDismissEnabled="True">
            <Border Classes="pickerPresenter">
              <DockPanel>
                <Grid DockPanel.Dock="Bottom" ColumnDefinitions="*,*" Margin="4">
                  <Button Name="PART_AcceptButton" Classes="chrome" HorizontalAlignment="Stretch">
                    <Path Classes="glyph" Data="M0,5 L4,9 L12,0"/>
                  </Button>
                  <Button Name="PART_DismissButton" Grid.Column="1" Classes="chrome" HorizontalAlignment="Stretch">
                    <Path Classes="glyph" Data="M0,0 L9,9 M9,0 L0,9"/>
                  </Button>
                </Grid>
                <Grid Name="PART_PickerHost" ColumnDefinitions="*,*,*,*" Height="260">
                  <ListBox Name="PART_HourSelector" Classes="pickerList"/>
                  <ListBox Name="PART_MinuteSelector" Grid.Column="1" Classes="pickerList"/>
                  <ListBox Name="PART_SecondSelector" Grid.Column="2" Classes="pickerList"/>
                  <ListBox Name="PART_PeriodSelector" Grid.Column="3" Classes="pickerList"/>
                </Grid>
              </DockPanel>
            </Border>
          </Popup>
        </Panel>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="TextBlock.pickerText">
    <Setter Property="Margin" Value="12,6"/>
    <Setter Property="HorizontalAlignment" Value="Center"/>
    <Setter Property="VerticalAlignment" Value="Center"/>
  </Style>
  <Style Selector="TextBlock.pickerText.placeholder">
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
  </Style>
  <Style Selector="ListBox.pickerList ListBoxItem">
    <Setter Property="Padding" Value="8,8"/>
    <Setter Property="HorizontalContentAlignment" Value="Center"/>
  </Style>

  <!-- CommandBar -->
  <Style Selector="CommandBar">
    <Setter Property="Background" Value="{DynamicResource SystemControlBackgroundChromeMediumLowBrush}"/>
    <Setter Property="CornerRadius" Value="6"/>
    <Setter Property="Padding" Value="4"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}"
                Padding="{TemplateBinding Padding}">
          <DockPanel>
            <Button Name="PART_OverflowButton" DockPanel.Dock="Right" Classes="chrome" Padding="10,8"
                    VerticalAlignment="Stretch">
              <Path Fill="{DynamicResource SystemControlForegroundBaseHighBrush}"
                    Data="M0,1 A1,1 0 1 1 0,1.01 Z M6,1 A1,1 0 1 1 6,1.01 Z M12,1 A1,1 0 1 1 12,1.01 Z"
                    VerticalAlignment="Center"/>
            </Button>
            <StackPanel Name="PART_PrimaryItemsHost" DockPanel.Dock="Right" Orientation="Horizontal"/>
            <ContentPresenter Name="PART_ContentPresenter" VerticalAlignment="Center"
                              Content="{TemplateBinding Content}"
                              ContentTemplate="{TemplateBinding ContentTemplate}"/>
            <Popup Name="PART_OverflowPopup" Classes="bare" Placement="Bottom" IsLightDismissEnabled="True">
              <Border Classes="pickerPresenter" Padding="4" MinWidth="160">
                <StackPanel Name="PART_SecondaryItemsHost"/>
              </Border>
            </Popup>
          </DockPanel>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="CommandBarButton, CommandBarToggleButton">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
    <Setter Property="CornerRadius" Value="4"/>
    <Setter Property="Padding" Value="8,4"/>
    <Setter Property="MinWidth" Value="56"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Name="PART_Border" Background="{TemplateBinding Background}"
                CornerRadius="{TemplateBinding CornerRadius}"
                Padding="{TemplateBinding Padding}">
          <StackPanel Name="PART_Stack" Spacing="2" VerticalAlignment="Center">
            <ContentPresenter Name="PART_IconPresenter" Content="{TemplateBinding Icon}"
                              HorizontalAlignment="Center" VerticalAlignment="Center"/>
            <TextBlock Name="PART_LabelText" Text="{TemplateBinding Label}" FontSize="12"
                       HorizontalAlignment="Center" VerticalAlignment="Center"/>
          </StackPanel>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="CommandBarButton:pointerover /template/ Border#PART_Border, CommandBarToggleButton:pointerover /template/ Border#PART_Border">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListLowBrush}"/>
  </Style>
  <Style Selector="CommandBarButton:pressed /template/ Border#PART_Border, CommandBarToggleButton:pressed /template/ Border#PART_Border">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListMediumBrush}"/>
  </Style>
  <Style Selector="CommandBarToggleButton:checked /template/ Border#PART_Border">
    <Setter Property="Background" Value="{DynamicResource SystemControlHighlightListAccentLowBrush}"/>
  </Style>
  <Style Selector="CommandBarButton.overflow, CommandBarToggleButton.overflow">
    <Setter Property="HorizontalAlignment" Value="Stretch"/>
    <Setter Property="Padding" Value="10,6"/>
  </Style>
  <Style Selector="CommandBarButton:disabled, CommandBarToggleButton:disabled">
    <Setter Property="Opacity" Value="0.5"/>
  </Style>
  <Style Selector="CommandBarSeparator">
    <Setter Property="Width" Value="1"/>
    <Setter Property="Height" Value="NaN"/>
    <Setter Property="Margin" Value="4,6"/>
    <Setter Property="Background" Value="{DynamicResource SystemControlForegroundBaseLowBrush}"/>
  </Style>
  <Style Selector="CommandBarSeparator.overflow">
    <Setter Property="Width" Value="NaN"/>
    <Setter Property="Height" Value="1"/>
    <Setter Property="Margin" Value="4"/>
  </Style>

  <!-- Carousel -->
  <Style Selector="Carousel">
    <Setter Property="ClipToBounds" Value="True"/>
    <Setter Property="ItemsPanel">
      <ItemsPanelTemplate>
        <Panel/>
      </ItemsPanelTemplate>
    </Setter>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}"
                ClipToBounds="True">
          <ItemsPresenter Name="PART_ItemsPresenter" Margin="{TemplateBinding Padding}"/>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>

  <!-- PipsPager -->
  <Style Selector="PipsPager">
    <Setter Property="HorizontalAlignment" Value="Center"/>
    <Setter Property="Template">
      <ControlTemplate>
        <StackPanel Name="PART_Root" Orientation="{TemplateBinding Orientation}" Spacing="2">
          <Button Name="PART_PreviousButton" Classes="chrome pipsNav">
            <Path Name="PART_PreviousGlyph" Classes="glyph" Data="M4,0 L0,4 L4,8"/>
          </Button>
          <StackPanel Name="PART_PipsPagerList" Orientation="{TemplateBinding Orientation}"
                      Spacing="2" VerticalAlignment="Center" HorizontalAlignment="Center"/>
          <Button Name="PART_NextButton" Classes="chrome pipsNav">
            <Path Name="PART_NextGlyph" Classes="glyph" Data="M0,0 L4,4 L0,8"/>
          </Button>
        </StackPanel>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="Button.pip">
    <Setter Property="Background" Value="Transparent"/>
    <Setter Property="BorderThickness" Value="0"/>
    <Setter Property="Padding" Value="5"/>
    <Setter Property="MinHeight" Value="0"/>
  </Style>
  <Style Selector="Button.pip Ellipse">
    <Setter Property="Width" Value="6"/>
    <Setter Property="Height" Value="6"/>
    <Setter Property="Fill" Value="{DynamicResource SystemControlForegroundBaseMediumLowBrush}"/>
  </Style>
  <Style Selector="Button.pip.selected Ellipse">
    <Setter Property="Width" Value="8"/>
    <Setter Property="Height" Value="8"/>
    <Setter Property="Fill" Value="{DynamicResource SystemControlForegroundBaseHighBrush}"/>
  </Style>

  <!-- RefreshContainer -->
  <Style Selector="RefreshContainer">
    <Setter Property="Template">
      <ControlTemplate>
        <Panel ClipToBounds="True">
          <ContentPresenter Name="PART_ContentPresenter"
                            Content="{TemplateBinding Content}"
                            ContentTemplate="{TemplateBinding ContentTemplate}"/>
          <Border Name="PART_RefreshVisualizer" Classes="refreshVisualizer" IsVisible="False"
                  HorizontalAlignment="Center" VerticalAlignment="Top">
            <Arc Name="PART_Arc" Width="20" Height="20" StartAngle="0" SweepAngle="0"
                 Stroke="{DynamicResource SystemControlHighlightAccentBrush}" StrokeThickness="2.5"
                 StrokeLineCap="Round" RenderTransformOrigin="50%,50%"/>
          </Border>
        </Panel>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="Border.refreshVisualizer">
    <Setter Property="Width" Value="36"/>
    <Setter Property="Height" Value="36"/>
    <Setter Property="CornerRadius" Value="18"/>
    <Setter Property="Background" Value="{DynamicResource PopupBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource PopupBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
  </Style>

  <!-- Notifications -->
  <Style Selector="WindowNotificationManager">
    <Setter Property="Margin" Value="0"/>
    <Setter Property="Template">
      <ControlTemplate>
        <StackPanel Name="PART_Items" Margin="16" Spacing="8"/>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="NotificationCard">
    <Setter Property="Width" Value="350"/>
    <Setter Property="Background" Value="{DynamicResource PopupBackground}"/>
    <Setter Property="BorderBrush" Value="{DynamicResource PopupBorderBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="6"/>
    <Setter Property="Template">
      <ControlTemplate>
        <Border Name="PART_Root" Background="{TemplateBinding Background}"
                BorderBrush="{TemplateBinding BorderBrush}"
                BorderThickness="{TemplateBinding BorderThickness}"
                CornerRadius="{TemplateBinding CornerRadius}" ClipToBounds="True">
          <DockPanel>
            <Border Name="PART_HeaderBar" DockPanel.Dock="Left" Width="4"
                    Background="{DynamicResource SystemControlHighlightAccentBrush}"/>
            <Button Name="PART_CloseButton" DockPanel.Dock="Right" Classes="chrome"
                    VerticalAlignment="Top" Margin="4" Padding="8">
              <Path Classes="glyph" Data="M0,0 L8,8 M8,0 L0,8"/>
            </Button>
            <ContentPresenter Name="PART_ContentPresenter" Margin="12,10,4,12"
                              Content="{TemplateBinding Content}"
                              ContentTemplate="{TemplateBinding ContentTemplate}"/>
          </DockPanel>
        </Border>
      </ControlTemplate>
    </Setter>
  </Style>
  <Style Selector="NotificationCard:success /template/ Border#PART_HeaderBar">
    <Setter Property="Background" Value="#0F7B0F"/>
  </Style>
  <Style Selector="NotificationCard:warning /template/ Border#PART_HeaderBar">
    <Setter Property="Background" Value="#9D5D00"/>
  </Style>
  <Style Selector="NotificationCard:error /template/ Border#PART_HeaderBar">
    <Setter Property="Background" Value="#C42B1C"/>
  </Style>
  <Style Selector="TextBlock.notificationTitle">
    <Setter Property="FontWeight" Value="SemiBold"/>
    <Setter Property="Margin" Value="0,0,0,4"/>
  </Style>
  <Style Selector="TextBlock.notificationMessage">
    <Setter Property="TextWrapping" Value="Wrap"/>
    <Setter Property="Foreground" Value="{DynamicResource SystemControlForegroundBaseMediumBrush}"/>
  </Style>

  <!-- TransitioningContentControl -->
  <Style Selector="TransitioningContentControl">
    <Setter Property="Template">
      <ControlTemplate>
        <Panel ClipToBounds="True">
          <ContentPresenter Name="PART_ContentPresenter"
                            Background="{TemplateBinding Background}"
                            Content="{TemplateBinding Content}"
                            ContentTemplate="{TemplateBinding ContentTemplate}"
                            HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                            VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
          <ContentPresenter Name="PART_ContentPresenter2"
                            ContentTemplate="{TemplateBinding ContentTemplate}"
                            HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                            VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}"/>
        </Panel>
      </ControlTemplate>
    </Setter>
  </Style>

  <!-- GroupBox -->
  <Style Selector="GroupBox">
    <Setter Property="BorderBrush" Value="{DynamicResource SystemControlForegroundBaseLowBrush}"/>
    <Setter Property="BorderThickness" Value="1"/>
    <Setter Property="CornerRadius" Value="6"/>
    <Setter Property="Padding" Value="10"/>
    <Setter Property="Template">
      <ControlTemplate>
        <DockPanel>
          <ContentPresenter Name="PART_HeaderPresenter" DockPanel.Dock="Top" Margin="2,0,0,6"
                            RecognizesAccessKey="True"
                            FontWeight="SemiBold"
                            Content="{TemplateBinding Header}"
                            ContentTemplate="{TemplateBinding HeaderTemplate}"/>
          <Border Background="{TemplateBinding Background}"
                  BorderBrush="{TemplateBinding BorderBrush}"
                  BorderThickness="{TemplateBinding BorderThickness}"
                  CornerRadius="{TemplateBinding CornerRadius}"
                  Padding="{TemplateBinding Padding}">
            <ContentPresenter Name="PART_ContentPresenter" RecognizesAccessKey="True"
                              Content="{TemplateBinding Content}"
                              ContentTemplate="{TemplateBinding ContentTemplate}"/>
          </Border>
        </DockPanel>
      </ControlTemplate>
    </Setter>
  </Style>

  <!-- SelectableTextBlock -->
  <Style Selector="SelectableTextBlock">
    <Setter Property="Cursor" Value="IBeam"/>
    <Setter Property="SelectionBrush" Value="{DynamicResource TextControlSelectionHighlightColor}"/>
  </Style>
</Styles>
"##;
