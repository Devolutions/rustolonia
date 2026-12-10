using System;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.Marshalling;
using Avalonia.Host.Com;
using Xunit;

namespace Avalonia.Host.Tests;

public class RenderersTests
{
    private static bool Desktop => OperatingSystem.IsWindows() || OperatingSystem.IsLinux() || OperatingSystem.IsMacOS();

    /// <summary>This platform's GPU rendering modes, in the order skia-gpu tries them.</summary>
    private static string[] Gpu =>
        OperatingSystem.IsWindows() ? ["AngleEgl", "Wgl"]
        : OperatingSystem.IsMacOS() ? ["Metal", "OpenGl"]
        : ["Glx", "Egl"];

    [Fact]
    public void The_list_crosses_COM_and_is_staged_before_initialization()
    {
        var host = new AvnApplication();
        var wrappers = new StrategyBasedComWrappers();
        var unknown = wrappers.GetOrCreateComInterfaceForObject(host, CreateComInterfaceFlags.None);
        try
        {
            var application = (IAvnApplication)wrappers.GetOrCreateObjectForComInstance(unknown, CreateObjectFlags.None);
            if (!Desktop)
            {
                Assert.Equal(HResults.E_NOTIMPL, application.SetRenderers("software"));
                return;
            }
            Assert.Null(host.Renderers);
            Assert.Equal(HResults.S_OK, application.SetRenderers("skia-gpu,software"));
            Assert.Equal("skia-gpu,software", host.Renderers);
            Assert.Equal(HResults.E_INVALIDARG, application.SetRenderers("vulkan"));
            Assert.Contains("unknown renderer 'vulkan'", AbiError.Take());
            Assert.Equal("skia-gpu,software", host.Renderers);
            host.CreateApplication();
            Assert.True(application.SetRenderers("software") < 0);
            Assert.Contains("before Avalonia initialization", AbiError.Take());
        }
        finally
        {
            Marshal.Release(unknown);
        }
    }

    [Fact]
    public void Lists_map_to_the_platform_rendering_modes_in_order()
    {
        if (!Desktop)
            return;
        string[] Modes(string list) => RendererList.Resolve(list).Select(m => m.ToString()).ToArray();

        // Avalonia always draws with Skia: software and skia-cpu are its CPU mode.
        Assert.Equal(["Software"], Modes("software"));
        Assert.Equal(["Software"], Modes(" Skia-CPU , tiny-skia "));
        Assert.Equal([.. Gpu, "Software"], Modes("skia"));
        Assert.Equal([.. Gpu, "Software"], Modes("auto"));
        Assert.Equal([.. Gpu, "Software"], Modes(" , "));
        Assert.Equal(["Software", .. Gpu], Modes("software,skia-gpu"));
        Assert.Equal(Gpu, Modes("skia-gpu"));
        Assert.Throws<ArgumentException>(() => Modes("gpu"));
    }
}
