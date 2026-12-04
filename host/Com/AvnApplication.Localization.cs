using System;
using System.Globalization;
using System.Runtime.CompilerServices;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Styling;
using Avalonia.Threading;

namespace Avalonia.Host.Com;

public partial class AvnApplication
{
    private const string CultureNumberFormatResourceKey = "Rustolonia.Host.CurrentNumberFormat";
    private const string CultureInfoResourceKey = "Rustolonia.Host.CurrentCulture";
    private static readonly string s_systemCulture = CaptureSystemCulture();
    private static readonly ConditionalWeakTable<Application, Styles> s_cultureStyles = new();
    private CultureInfo? _stagedCulture;
    private CultureInfo? _stagedUICulture;

    private static bool IsInvariantGlobalization() =>
        AppContext.TryGetSwitch("System.Globalization.Invariant", out var isInvariant) && isInvariant;

    private static string CaptureSystemCulture()
    {
        if (IsInvariantGlobalization())
            return string.Empty;

        var ui = CultureInfo.CurrentUICulture.Name;
        if (!string.IsNullOrEmpty(ui))
            return ui;

        var installed = CultureInfo.InstalledUICulture.Name;
        if (!string.IsNullOrEmpty(installed))
            return installed;

        return CultureInfo.CurrentCulture.Name;
    }

    public int GetSystemCulture(out string? culture)
    {
        culture = s_systemCulture;
        return HResults.S_OK;
    }

    public int GetCurrentCulture(out string? culture)
    {
        culture = null;
        try
        {
            if (Application.Current is not null)
                Dispatcher.UIThread.VerifyAccess();
            culture = (_stagedCulture ?? CultureInfo.CurrentCulture).Name;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int GetCurrentUICulture(out string? culture)
    {
        culture = null;
        try
        {
            if (Application.Current is not null)
                Dispatcher.UIThread.VerifyAccess();
            culture = (_stagedUICulture ?? CultureInfo.CurrentUICulture).Name;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int SetCurrentCulture(string? culture, string? uiCulture)
    {
        if (culture is null)
            return HResults.E_POINTER;
        if (string.IsNullOrWhiteSpace(culture) || culture.Contains('\0'))
            return HResults.E_INVALIDARG;
        if (uiCulture is not null && (uiCulture.Contains('\0') || (uiCulture.Length > 0 && string.IsNullOrWhiteSpace(uiCulture))))
            return HResults.E_INVALIDARG;
        if (IsInvariantGlobalization())
            return HResults.E_NOTIMPL;

        try
        {
            if (Application.Current is not null)
                Dispatcher.UIThread.VerifyAccess();

            var parsedCulture = ParseCulture(culture);
            var parsedUICulture = string.IsNullOrEmpty(uiCulture)
                ? parsedCulture
                : ParseCulture(uiCulture);

            _stagedCulture = parsedCulture;
            _stagedUICulture = parsedUICulture;
            ApplyCultures(parsedCulture, parsedUICulture);
            if (Application.Current is { } application)
                ApplyCultureStyles(application, parsedCulture);
            return HResults.S_OK;
        }
        catch (CultureNotFoundException e)
        {
            return AbiError.Capture(new ArgumentException(e.Message, e));
        }
        catch (ArgumentException e)
        {
            return AbiError.Capture(e);
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int SetApplicationResource(string? key, AvnVariant value)
    {
        if (key is null)
            return HResults.E_POINTER;
        if (string.IsNullOrWhiteSpace(key) || key.Contains('\0'))
            return HResults.E_INVALIDARG;

        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var application = Application.Current
                ?? throw new InvalidOperationException("Avalonia application is not running.");
            var managed = value.ToObject();
            if (managed is null)
                application.Resources.Remove(key);
            else
                application.Resources[key] = managed;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    internal void ApplyStagedCulture()
    {
        if (_stagedCulture is not null && _stagedUICulture is not null)
            ApplyCultures(_stagedCulture, _stagedUICulture);
    }

    /// <summary>
    /// Installs (once per <see cref="Application"/>) dynamic-resource styles and
    /// updates the backing resources so controls whose default culture/number-format
    /// properties are captured statically at type initialization
    /// (<see cref="NumericUpDown.NumberFormatProperty"/>,
    /// <see cref="MaskedTextBox.CultureProperty"/>) follow <paramref name="culture"/>
    /// immediately on live culture changes.
    /// </summary>
    internal static void ApplyCultureStyles(Application application, CultureInfo culture)
    {
        application.Resources[CultureNumberFormatResourceKey] = culture.NumberFormat;
        application.Resources[CultureInfoResourceKey] = culture;

        if (!s_cultureStyles.TryGetValue(application, out _))
        {
            var sheet = new Styles
            {
                new Style(x => x.OfType<NumericUpDown>())
                {
                    Setters =
                    {
                        new Setter(
                            NumericUpDown.NumberFormatProperty,
                            new DynamicResourceExtension(CultureNumberFormatResourceKey)),
                    },
                },
                new Style(x => x.OfType<MaskedTextBox>())
                {
                    Setters =
                    {
                        new Setter(
                            MaskedTextBox.CultureProperty,
                            new DynamicResourceExtension(CultureInfoResourceKey)),
                    },
                },
            };
            application.Styles.Add(sheet);
            s_cultureStyles.AddOrUpdate(application, sheet);
        }
    }

    private static void ApplyCultures(CultureInfo culture, CultureInfo uiCulture)
    {
        CultureInfo.DefaultThreadCurrentCulture = culture;
        CultureInfo.DefaultThreadCurrentUICulture = uiCulture;
        CultureInfo.CurrentCulture = culture;
        CultureInfo.CurrentUICulture = uiCulture;
    }

    private static CultureInfo ParseCulture(string name)
    {
        var trimmed = name.Trim();
        foreach (var ch in trimmed)
        {
            if (!(char.IsAsciiLetterOrDigit(ch) || ch is '-' or '_'))
                throw new ArgumentException($"Invalid culture identifier '{name}'.", nameof(name));
        }
        var normalized = trimmed.Replace('_', '-');
        return CultureInfo.GetCultureInfo(normalized);
    }
}
