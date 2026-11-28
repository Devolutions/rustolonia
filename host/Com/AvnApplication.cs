using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.Marshalling;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.ApplicationLifetimes;
using Avalonia.Host.Generated.ViewModels;
using Avalonia.Input;
using Avalonia.Platform;
using Avalonia.Rust.Interop;
using Avalonia.Styling;
using Avalonia.Threading;

namespace Avalonia.Host.Com;

[GeneratedComClass]
public partial class AvnApplication : IAvnApplication
{
#if AVN_HOST_BROWSER || AVN_HOST_ANDROID || AVN_HOST_LINUX_DRM
    // Single-view hosts never set the desktop lifetime.
#pragma warning disable CS0649
#endif
    private ClassicDesktopStyleApplicationLifetime? _lifetime;
#if AVN_HOST_BROWSER || AVN_HOST_ANDROID || AVN_HOST_LINUX_DRM
#pragma warning restore CS0649
#endif
    private readonly AvnAsyncOperations _asyncOperations = new();

#if AVN_HOST_BROWSER
    /// <summary>
    /// Element id of the page's host div that the browser single-view
    /// lifetime renders into.
    /// </summary>
    internal const string BrowserMainDivId = "out";

    // The browser cannot block the main thread: Run starts the single-view
    // lifetime and returns S_OK; OnStarted runs once Avalonia is set up, and
    // the JavaScript event loop drives the UI from then on.
    public int Run(IAvnAppHandler? handler)
    {
        if (handler is null)
            return HResults.E_POINTER;

        try
        {
            _ = RunBrowserAsync(handler);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    private async Task RunBrowserAsync(IAvnAppHandler handler)
    {
        try
        {
            await Avalonia.Browser.BrowserAppBuilder.StartBrowserAppAsync(
                CreateAppBuilder(),
                BrowserMainDivId,
                BrowserOptions());
            var started = handler.OnStarted();
            if (started < 0)
                Marshal.ThrowExceptionForHR(started);
        }
        catch (Exception e)
        {
            Console.Error.WriteLine($"Rustolonia browser host failed to start: {e}");
        }
    }

#if AVN_HOST_NETWASM
    // NetWasm links Emscripten's WebGL functions as stand-ins that create no
    // context, so Skia renders on the CPU into a 2D canvas.
    private static Avalonia.Browser.BrowserPlatformOptions BrowserOptions() => new()
    {
        RenderingMode = new[] { Avalonia.Browser.BrowserRenderingMode.Software2D },
    };
#else
    private static Avalonia.Browser.BrowserPlatformOptions? BrowserOptions() => null;
#endif
#elif AVN_HOST_LINUX_DRM
    public int Run(IAvnAppHandler? handler)
    {
        if (handler is null)
            return HResults.E_POINTER;
        try
        {
            RunLinuxDrm(handler);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
        finally
        {
            _asyncOperations.CancelAll();
            ReleaseNativeMenus();
            ReleaseTrays();
            ReleaseDesktopFileIntegration();
        }
    }
#elif AVN_HOST_ANDROID
    // The Android activity owns the UI loop and Avalonia is already set up by
    // RustoloniaAndroidApplication when the Rust entry point calls Run on the
    // UI thread, so Run only starts the Rust application and returns.
    public int Run(IAvnAppHandler? handler)
    {
        if (handler is null)
            return HResults.E_POINTER;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            // A failing startup callback returns the HRESULT of the host call
            // that failed; keep that call's captured error message for the caller.
            var started = handler.OnStarted();
            return started < 0 ? started : HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }
#else
    public int Run(IAvnAppHandler? handler)
    {
        if (handler is null)
            return HResults.E_POINTER;

#if AVN_HOST_IOS
        return HResults.E_NOTIMPL;
#else
        try
        {
            using var platformThread = RustHostPlatform.EnterThread();

            // Startup/open-with arguments are supplied by the Rust entry point
            // through IAvnApplication before Run, because a Rust executable
            // owns argv and the managed host never sees it.
            var startupArguments = SnapshotStartupArguments();
            var lifetime = new ClassicDesktopStyleApplicationLifetime
            {
                // OnLastWindowClose unless SetShutdownMode said otherwise.
                ShutdownMode = _shutdownMode,
                Args = startupArguments,
            };
            _lifetime = lifetime;

            CreateAppBuilder()
                .SetupWithLifetime(lifetime);

            lifetime.Startup += (_, _) =>
            {
                var started = handler.OnStarted();
                if (started < 0)
                    Marshal.ThrowExceptionForHR(started);
            };

            lifetime.Start(startupArguments);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
        finally
        {
            ReleaseNativeMenus();
            ReleaseTrays();
            ReleaseDesktopFileIntegration();
            // Avalonia.Native owns a process-static dispatcher callback. Release
            // its factory before the NativeAOT host runtime starts finalizing.
            DisposeWindowingPlatform(OperatingSystem.IsMacOS(),
                AvaloniaLocator.Current.GetService<IWindowingPlatform>() as IDisposable);
        }
#endif
    }
#endif

    internal static void DisposeWindowingPlatform(bool isMacOS, IDisposable? platform)
    {
        if (isMacOS)
            platform?.Dispose();
    }

#if AVN_HOST_ANDROID
    public int Shutdown()
    {
        try
        {
            _asyncOperations.CancelAll();
            Android.AndroidWindowPresenter.Shutdown();
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }
#else
    public int Shutdown()
    {
#if AVN_HOST_IOS
        return HResults.E_NOTIMPL;
#else
        try
        {
            _asyncOperations.CancelAll();
            ShutdownLifetime(_lifetime ?? Application.Current?.ApplicationLifetime);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
#endif
    }
#endif

    internal static void ShutdownLifetime(IApplicationLifetime? lifetime)
    {
        if (lifetime is IControlledApplicationLifetime controlled)
            controlled.Shutdown();
    }

    public int StartDelay(
            int milliseconds,
            IAvnAsyncCompletion? completion,
            out long operationId)
    {
        operationId = 0;
        if (milliseconds < 0)
            return HResults.E_INVALIDARG;
        return _asyncOperations.Start(
            completion,
            async cancellation =>
            {
                await Task.Delay(milliseconds, cancellation);
                return AvnAsyncValue.None;
            },
            out operationId);
    }

    public int StartClipboardSetText(
            IAvnWindow? window,
            string? text,
            IAvnAsyncCompletion? completion,
            out long operationId)
    {
        operationId = 0;
        if (window is null || text is null)
            return HResults.E_POINTER;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var managedWindow = (Window?)ProjectionRuntime.Unwrap(window)
                ?? throw new ObjectDisposedException(nameof(window));
            var clipboard = managedWindow.Clipboard
                ?? throw new NotSupportedException("The top-level has no clipboard.");
            return _asyncOperations.Start(
                completion,
                async cancellation =>
                {
                    cancellation.ThrowIfCancellationRequested();
                    var data = new DataTransfer();
                    data.Add(DataTransferItem.CreateText(text));
                    await clipboard.SetDataAsync(data);
                    cancellation.ThrowIfCancellationRequested();
                    return AvnAsyncValue.None;
                },
                out operationId);
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int StartClipboardGetText(
            IAvnWindow? window,
            IAvnAsyncCompletion? completion,
            out long operationId)
    {
        operationId = 0;
        if (window is null)
            return HResults.E_POINTER;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var managedWindow = (Window?)ProjectionRuntime.Unwrap(window)
                ?? throw new ObjectDisposedException(nameof(window));
            var clipboard = managedWindow.Clipboard
                ?? throw new NotSupportedException("The top-level has no clipboard.");
            return _asyncOperations.Start(
                completion,
                async cancellation =>
                {
                    cancellation.ThrowIfCancellationRequested();
                    using var data = await clipboard.TryGetDataAsync();
                    var text = data is null ? null : await data.TryGetTextAsync();
                    cancellation.ThrowIfCancellationRequested();
                    return AvnAsyncValue.FromString(text);
                },
                out operationId);
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int CancelAsyncOperation(long operationId) =>
        _asyncOperations.Cancel(operationId);

    public int CreateRustVmWindow(
        int viewId,
        IAvnRustViewModel? model,
        out IAvnWindow? window)
    {
        window = null;
        if (model is null)
            return HResults.E_POINTER;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var managedWindow = RustViewRegistry.Create(viewId, model);
            window = (IAvnWindow)ProjectionRuntime.Wrap(managedWindow)!;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int SetValueConverterProvider(IAvnRustValueConverterProvider? provider)
    {
        try
        {
            Rust.RustValueConverterRuntime.Register(provider);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int GetRequestedThemeVariant(out int value)
    {
        value = 0;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            value = ToAbiTheme(Application.Current?.RequestedThemeVariant);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int SetRequestedThemeVariant(int value)
    {
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var application = Application.Current
                ?? throw new InvalidOperationException("Avalonia application is not running.");
            application.RequestedThemeVariant = FromAbiTheme(value);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int GetActualThemeVariant(out int value)
    {
        value = 0;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            value = ToAbiTheme(Application.Current?.ActualThemeVariant);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    public int TryGetResource(
        string? key,
        int themeVariant,
        out int found,
        out IAvnResourceValue? value)
    {
        found = 0;
        value = null;
        if (key is null)
            return HResults.E_POINTER;
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            var application = Application.Current
                ?? throw new InvalidOperationException("Avalonia application is not running.");
            if (!application.TryGetResource(key, FromAbiTheme(themeVariant), out var resource))
                return HResults.S_OK;
            value = new AvnResourceValue(resource);
            found = 1;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    private static ThemeVariant FromAbiTheme(int value) => value switch
    {
        0 => ThemeVariant.Default,
        1 => ThemeVariant.Light,
        2 => ThemeVariant.Dark,
        _ => throw new ArgumentOutOfRangeException(nameof(value)),
    };

    private static int ToAbiTheme(ThemeVariant? value)
    {
        if (value is null || value == ThemeVariant.Default)
            return 0;
        if (value == ThemeVariant.Light)
            return 1;
        if (value == ThemeVariant.Dark)
            return 2;
        throw new NotSupportedException($"Custom theme variant '{value.Key}' is not supported by the ABI.");
    }

}
