using Avalonia.Automation.Peers;
using Avalonia.Automation.Provider;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.UnitTests;
using Xunit;

namespace Avalonia.Host.Tests;

/// <summary>
/// Text from Rust crosses the ABI as a control: a <see cref="TextBlock"/>, or an
/// <see cref="AccessText"/> where the template recognizes access keys. The automation peers patched
/// by <c>avalonia-automation-names.patch</c> name these controls after their text, not after the
/// control's type name, or not at all.
/// </summary>
public class AutomationContentNameTests
{
    [Fact]
    public void Combo_box_value_is_the_text_of_the_selected_text_block()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var combo = new ComboBox();
        foreach (var label in new[] { "First", "Second", "Third" })
        {
            combo.Items.Add(new ComboBoxItem { Content = new TextBlock { Text = label } });
        }

        var window = new Window { Content = combo };
        window.Show();
        combo.SelectedIndex = 1;
        window.UpdateLayout();

        // The drop-down has never been opened, so the value comes from the unrealized selection.
        var peer = ControlAutomationPeer.CreatePeerForElement(combo);
        var value = Assert.IsAssignableFrom<IValueProvider>(peer);
        Assert.Equal("Second", value.Value);
    }

    [Fact]
    public void Menu_item_is_named_after_its_access_text_header()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var file = new MenuItem { Header = new AccessText { Text = "_File" } };
        var edit = new MenuItem { Header = new TextBlock { Text = "Edit" } };
        var menu = new Menu { Items = { file, edit } };
        var window = new Window { Content = menu };
        window.Show();
        window.UpdateLayout();

        var filePeer = ControlAutomationPeer.CreatePeerForElement(file);
        Assert.Equal("File", filePeer.GetName());
        Assert.False(string.IsNullOrWhiteSpace(filePeer.GetAccessKey()));
        Assert.Equal("Edit", ControlAutomationPeer.CreatePeerForElement(edit).GetName());
    }

    [Fact]
    public void Label_is_named_after_its_text_content()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var user = new Label { Content = new AccessText { Text = "_User name" } };
        var notes = new Label { Content = new TextBlock { Text = "Notes" } };
        var plain = new Label { Content = "_Password" };
        var window = new Window { Content = new StackPanel { Children = { user, notes, plain } } };
        window.Show();
        window.UpdateLayout();

        Assert.Equal("User name", ControlAutomationPeer.CreatePeerForElement(user).GetName());
        Assert.Equal("Notes", ControlAutomationPeer.CreatePeerForElement(notes).GetName());
        Assert.Equal("Password", ControlAutomationPeer.CreatePeerForElement(plain).GetName());
    }
}
