using System.Linq;
using Avalonia.Host.Com;
using Avalonia.Themes.Fluent;
using Avalonia.Themes.Simple;
using Avalonia.UnitTests;
using Xunit;

namespace Avalonia.Host.Tests;

public class ThemeHostTests
{
    [Fact]
    public void Theme_abi_switches_between_fluent_and_simple()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var host = new AvnApplication();
        var application = Application.Current!;
        application.Styles.Add(new FluentTheme());
        application.Styles.Add(new FluentTheme());

        Assert.Equal(HResults.S_OK, host.GetTheme(out var name));
        Assert.Equal("FluentTheme", name);

        Assert.Equal(HResults.E_INVALIDARG, host.SetTheme("NoSuchTheme"));
        Assert.Equal(HResults.E_INVALIDARG, host.SetTheme(null));

        Assert.Equal(HResults.S_OK, host.SetTheme("SimpleTheme"));
        Assert.Equal(HResults.S_OK, host.GetTheme(out name));
        Assert.Equal("SimpleTheme", name);
        // The theme is replaced, and the application keeps one.
        Assert.Single(application.Styles, s => s is FluentTheme or SimpleTheme);
        Assert.IsType<SimpleTheme>(application.Styles.Single(s => s is SimpleTheme));
        // Simple's own resources are in effect.
        Assert.Equal(HResults.S_OK, host.TryGetResource("ThemeAccentColor", 0, out var found, out _));
        Assert.Equal(1, found);

        Assert.Equal(HResults.S_OK, host.SetTheme("FluentTheme"));
        Assert.Equal(HResults.S_OK, host.GetTheme(out name));
        Assert.Equal("FluentTheme", name);
        Assert.Single(application.Styles, s => s is FluentTheme or SimpleTheme);
    }

    [Fact]
    public void Theme_abi_adds_a_theme_when_the_application_has_none()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var host = new AvnApplication();
        var application = Application.Current!;
        foreach (var theme in application.Styles.Where(s => s is FluentTheme or SimpleTheme).ToList())
            application.Styles.Remove(theme);

        Assert.Equal(HResults.S_OK, host.GetTheme(out var name));
        Assert.Equal(string.Empty, name);
        Assert.Equal(HResults.S_OK, host.SetTheme("SimpleTheme"));
        Assert.Equal(HResults.S_OK, host.GetTheme(out name));
        Assert.Equal("SimpleTheme", name);
    }
}
