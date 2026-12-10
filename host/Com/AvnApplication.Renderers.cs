using System;
using System.Collections.Generic;
#if AVN_HOST_WIN32
using HostRenderingMode = Avalonia.Win32RenderingMode;
#elif AVN_HOST_X11
using HostRenderingMode = Avalonia.X11RenderingMode;
#elif AVN_HOST_OSX
using HostRenderingMode = Avalonia.AvaloniaNativeRenderingMode;
#endif

namespace Avalonia.Host.Com;

/// <summary>
/// The renderer list of <see cref="IAvnApplication.SetRenderers"/> and
/// <c>RUSTOLONIA_RENDERER</c>, mapped to Avalonia's rendering modes.
/// </summary>
/// <remarks>
/// The names are the Rust core's: <c>software</c>, <c>skia-cpu</c> and
/// <c>skia-gpu</c>, with <c>skia</c> for <c>skia-gpu,skia-cpu</c> and <c>auto</c>
/// for the default list. Avalonia always draws with Skia, so <c>software</c>
/// and <c>skia-cpu</c> both select its software (CPU) mode, and
/// <c>skia-gpu</c> its GPU modes: ANGLE EGL then WGL on Windows, GLX then EGL
/// on X11, Metal then OpenGL on macOS. Other hosts return <c>E_NOTIMPL</c>.
/// </remarks>
public partial class AvnApplication
{
    internal const string RendererEnvironmentVariable = "RUSTOLONIA_RENDERER";

#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
    private string? _renderers;

    /// <summary>The list <see cref="SetRenderers"/> staged, if any.</summary>
    internal string? Renderers => _renderers;
#endif

    public int SetRenderers(string? renderers)
    {
        if (renderers is null)
            return HResults.E_POINTER;
#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
        try
        {
            if (_applicationCreated || Application.Current is not null)
                throw new InvalidOperationException("The renderers must be set before Avalonia initialization.");
            RendererList.Resolve(renderers);
            _renderers = renderers;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            // An unknown name, or no renderer for this platform: E_INVALIDARG.
            return AbiError.Capture(e);
        }
#else
        return HResults.E_NOTIMPL;
#endif
    }

#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
    /// <summary>
    /// Applies the renderer list (<c>RUSTOLONIA_RENDERER</c>, else the one
    /// <see cref="SetRenderers"/> staged) to <paramref name="builder"/>; without
    /// either, Avalonia's defaults stay. Throws when the list has no renderer
    /// this platform can draw with, so the application does not start.
    /// </summary>
    private AppBuilder ApplyRenderers(AppBuilder builder)
    {
        var list = Environment.GetEnvironmentVariable(RendererEnvironmentVariable);
        if (string.IsNullOrEmpty(list))
            list = _renderers;
        if (list is null)
            return builder;
        var modes = RendererList.Resolve(list);
#if AVN_HOST_WIN32
        return builder.With(new Win32PlatformOptions { RenderingMode = modes });
#elif AVN_HOST_X11
        return builder.With(new X11PlatformOptions { RenderingMode = modes });
#else
        return builder.With(new AvaloniaNativePlatformOptions { RenderingMode = modes });
#endif
    }
#endif
}

#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
/// <summary>Parses a renderer list into this platform's rendering modes.</summary>
internal static class RendererList
{
#if AVN_HOST_WIN32
    private static readonly HostRenderingMode[] s_gpu = [HostRenderingMode.AngleEgl, HostRenderingMode.Wgl];
#elif AVN_HOST_X11 && AVN_HOST_STATIC_MUSL
    // The static host keeps GLX away from a second, dynamic Xlib: no GPU modes.
    private static readonly HostRenderingMode[] s_gpu = [];
#elif AVN_HOST_X11
    private static readonly HostRenderingMode[] s_gpu = [HostRenderingMode.Glx, HostRenderingMode.Egl];
#else
    private static readonly HostRenderingMode[] s_gpu = [HostRenderingMode.Metal, HostRenderingMode.OpenGl];
#endif
    private static readonly HostRenderingMode[] s_cpu = [HostRenderingMode.Software];

    /// <summary>
    /// The rendering modes of <paramref name="list"/>, in its order, each
    /// once. Throws <see cref="ArgumentException"/> for an unknown name or a
    /// list this platform has no mode for.
    /// </summary>
    internal static HostRenderingMode[] Resolve(string list)
    {
        var modes = new List<HostRenderingMode>();
        var any = false;
        foreach (var raw in list.Split(','))
        {
            var name = raw.Trim().ToLowerInvariant();
            if (name.Length == 0)
                continue;
            any = true;
            string[] renderers = name switch
            {
                "auto" => ["skia-gpu", "skia-cpu"],
                "skia" => ["skia-gpu", "skia-cpu"],
                "skia-gpu" => ["skia-gpu"],
                "skia-cpu" or "software" or "tiny-skia" => ["skia-cpu"],
                _ => throw new ArgumentException(
                    $"unknown renderer '{raw.Trim()}' (expected software, skia, skia-cpu or skia-gpu)"),
            };
            foreach (var renderer in renderers)
                Add(modes, renderer == "skia-gpu" ? s_gpu : s_cpu);
        }
        if (!any)
        {
            Add(modes, s_gpu);
            Add(modes, s_cpu);
        }
        if (modes.Count == 0)
            throw new ArgumentException($"no renderer of '{list}' is available on this platform");
        return [.. modes];
    }

    private static void Add(List<HostRenderingMode> modes, HostRenderingMode[] add)
    {
        foreach (var mode in add)
        {
            if (!modes.Contains(mode))
                modes.Add(mode);
        }
    }
}
#endif
