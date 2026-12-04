using Avalonia.Controls;
using Avalonia.Host.Com;
using Avalonia.UnitTests;
using Xunit;

namespace Avalonia.Host.Tests.Desktop;

public class ShellTrayTests
{
    [Fact]
    public void Code_first_tray_initializes_tooltip_before_attaching_and_normalizes_null()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var application = new AvnApplication();

        Assert.Equal(HResults.S_OK, application.CreateTrayIcon(null, out var tray));
        Assert.NotNull(tray);
        var icons = TrayIcon.GetIcons(Application.Current!);
        var icon = Assert.Single(icons!);
        Assert.Equal(string.Empty, icon.ToolTipText);
        Assert.Equal(HResults.S_OK, tray.SetToolTip("Tooltip"));
        Assert.Equal("Tooltip", icon.ToolTipText);
        Assert.Equal(HResults.S_OK, tray.SetToolTip(null));
        Assert.Equal(string.Empty, icon.ToolTipText);
        Assert.Equal(HResults.S_OK, tray.Remove());
        Assert.Empty(icons!);
    }

    [Fact]
    public void Tray_menu_updates_submenu_and_item_headers_while_preserving_state()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var application = new AvnApplication();

        Assert.Equal(HResults.S_OK, application.CreateTrayIcon(null, out var tray));
        Assert.NotNull(tray);
        var icon = Assert.Single(TrayIcon.GetIcons(Application.Current!)!);

        Assert.Equal(HResults.S_OK, tray.AddMenuItem(0, 10, NativeMenuTree.KindSubmenu, "Capture", 0));
        Assert.Equal(
            HResults.S_OK,
            tray.AddMenuItem(10, 11, NativeMenuTree.KindCheckBox, "Include cursor", NativeMenuTree.FlagChecked));

        Assert.Equal(HResults.S_OK, tray.UpdateMenuItem(10, "Capturer", NativeMenuTree.FlagPreserveState));
        Assert.Equal(HResults.S_OK, tray.UpdateMenuItem(11, "Inclure le curseur", NativeMenuTree.FlagPreserveState));

        var submenu = (NativeMenuItem)Assert.Single(icon.Menu!.Items);
        Assert.Equal("Capturer", submenu.Header);
        var child = (NativeMenuItem)Assert.Single(submenu.Menu!.Items);
        Assert.Equal("Inclure le curseur", child.Header);
        Assert.True(child.IsChecked);
        Assert.True(child.IsEnabled);
        Assert.Equal(HResults.S_OK, tray.Remove());
    }
}
