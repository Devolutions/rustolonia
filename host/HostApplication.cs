using System.Globalization;
using Avalonia;
using Avalonia.Host.Com;
using Avalonia.Styling;
using Avalonia.Themes.Fluent;
#if AVN_DEVELOPER_TOOLS
using AvaloniaUI.DiagnosticsProtocol;
#endif

namespace Avalonia.Host;

public sealed class HostApplication : Application
{
    public override void Initialize()
    {
        Styles.Add(new FluentTheme());
        AvnApplication.ApplyCultureStyles(this, CultureInfo.CurrentCulture);
        RequestedThemeVariant = ThemeVariant.Default;
#if AVN_DEVELOPER_TOOLS
        this.AttachDeveloperTools(options =>
            options.DiagnosticLogger = DiagnosticLogger.CreateConsole());
#endif
#if AVN_AXAML_HOT_RELOAD
        HotReload.AxamlHotReload.Start();
#endif
    }

#if AVN_HOST_IOS
    public override void OnFrameworkInitializationCompleted()
    {
        base.OnFrameworkInitializationCompleted();
        IosBootstrap.Start();
    }
#endif
}
