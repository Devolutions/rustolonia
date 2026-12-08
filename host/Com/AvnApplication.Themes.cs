using System;
using Avalonia.Styling;
using Avalonia.Themes.Fluent;
using Avalonia.Themes.Simple;
using Avalonia.Threading;

namespace Avalonia.Host.Com;

// IAvnApplication theme: which of Avalonia's themes the application renders
// with. The Rust host answers the same names from its theme registry
// (rust/THEMING.md).
public partial class AvnApplication
{
    internal const string FluentThemeName = "FluentTheme";
    internal const string SimpleThemeName = "SimpleTheme";

    public int GetTheme(out string? name)
    {
        name = null;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var application = Application.Current
                ?? throw new InvalidOperationException("Avalonia application is not running.");
            name = FindTheme(application.Styles) is { } index
                ? ThemeName(application.Styles[index])
                : string.Empty;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int SetTheme(string? name)
    {
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var application = Application.Current
                ?? throw new InvalidOperationException("Avalonia application is not running.");
            IStyle? theme = name switch
            {
                FluentThemeName => new FluentTheme(),
                SimpleThemeName => new SimpleTheme(),
                _ => null,
            };
            if (theme is null)
                return HResults.E_INVALIDARG;

            // The theme in effect is replaced; other theme instances go, so
            // the application keeps one.
            var styles = application.Styles;
            if (FindTheme(styles) is not { } index)
            {
                styles.Insert(0, theme);
                return HResults.S_OK;
            }
            for (var i = index - 1; i >= 0; i--)
            {
                if (ThemeName(styles[i]) is not null)
                {
                    styles.RemoveAt(i);
                    index--;
                }
            }
            if (ThemeName(styles[index]) != name)
                styles[index] = theme;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    // The last theme added is the one in effect.
    private static int? FindTheme(Styles styles)
    {
        for (var i = styles.Count - 1; i >= 0; i--)
        {
            if (ThemeName(styles[i]) is not null)
                return i;
        }
        return null;
    }

    private static string? ThemeName(IStyle style) => style switch
    {
        FluentTheme => FluentThemeName,
        SimpleTheme => SimpleThemeName,
        _ => null,
    };
}
