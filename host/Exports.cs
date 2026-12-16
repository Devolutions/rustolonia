using System;
using System.Diagnostics.CodeAnalysis;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.Marshalling;
using Avalonia.Host.Com;
using Avalonia.Host.Ownership;

namespace Avalonia.Host;

/// <summary>
/// The host's C entry points. They are <c>public</c> and take only primitive
/// and <c>void*</c> parameters so that DNNE, which builds the managed host's
/// native shim (<c>AvaloniaRustHostRuntime=Managed</c>), can export them too:
/// it only exports public methods whose parameter types it can spell in C.
/// </summary>
public static class Exports
{
    private static readonly StrategyBasedComWrappers Wrappers = new();

    [UnmanagedCallersOnly(EntryPoint = "avn_get_activation_factory")]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnActivationFactory))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnEcho))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnApplication))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnDispatcher))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnResourceValue))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnFilePickerOptions))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnStorageItem))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(AvnStorageItemList))]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(HostApplication))]
    public static unsafe int GetActivationFactory(nint* factory)
    {
        if (factory is null)
            return HResults.E_POINTER;

        try
        {
            ProjectionAotRoots.Preserve();
            var obj = new AvnActivationFactory();
            *factory = Wrappers.GetOrCreateComInterfaceForObject(obj, CreateComInterfaceFlags.None);
            return HResults.S_OK;
        }

        catch (Exception e)
        {
            *factory = 0;
            return AbiError.Capture(e);
        }
    }

    [UnmanagedCallersOnly(EntryPoint = "avn_get_microcom_ownership_probe")]
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(MicroComOwnershipProbe))]
    public static unsafe int GetMicroComOwnershipProbe(nint* probe)
    {
        if (probe is null)
            return HResults.E_POINTER;
        try
        {
            *probe = new MicroComOwnershipProbe().GetNativePointer();
            return HResults.S_OK;
        }

        catch (Exception e)
        {
            *probe = 0;
            return AbiError.Capture(e);
        }
    }

    /// <summary>
    /// Reports the host release version and ABI fingerprint so
    /// <c>rustolonia-sys</c> can refuse a host built from a different ABI.
    /// Unlike the other exports this one never touches Avalonia, so it is
    /// safe to call before anything else.
    /// </summary>
    [UnmanagedCallersOnly(EntryPoint = "avn_get_host_info")]
    public static unsafe int GetHostInfo(void* info) => HostInfo.Fill((HostInfoNative*)info);

    [UnmanagedCallersOnly(EntryPoint = "avn_get_projection_diagnostics")]
    public static unsafe int GetProjectionDiagnostics(void* snapshot)
    {
        if (snapshot is null)
            return HResults.E_POINTER;
        *(ProjectionDiagnosticNativeSnapshot*)snapshot = ProjectionDiagnostics.CaptureNative();
        return HResults.S_OK;
    }

    /// <summary>
    /// Frees memory allocated by the host for ABI strings (Utf16StringMarshaller / CoTaskMem).
    /// Do not use ole32 CoTaskMemFree so this stays portable with nano-COM.
    /// </summary>
    [UnmanagedCallersOnly(EntryPoint = "avn_free")]
    public static unsafe void Free(void* ptr)
    {
        if (ptr is not null)
            Marshal.FreeCoTaskMem((nint)ptr);
    }

    /// <summary>
    /// Allocates a zeroed UTF-16 buffer (<paramref name="length"/> code units
    /// plus a null terminator) using the same allocator as <see cref="Free"/>
    /// (<see cref="Marshal.AllocCoTaskMem"/>). Rust uses this so it can return
    /// owned ABI strings (for example Rust value-converter results) without
    /// risking a cross-allocator mismatch between Rust's own allocator and
    /// the host's <see cref="Marshal.FreeCoTaskMem"/>.
    /// </summary>
    [UnmanagedCallersOnly(EntryPoint = "avn_alloc_utf16")]
    public static unsafe char* AllocUtf16(int length)
    {
        if (length < 0)
            return null;
        try
        {
            var bytes = checked((length + 1) * sizeof(char));
            return (char*)Marshal.AllocCoTaskMem(bytes);
        }
        catch (Exception e) when (e is OverflowException or OutOfMemoryException)
        {
            return null;
        }
    }

    [UnmanagedCallersOnly(EntryPoint = "avn_get_last_error")]
    public static unsafe int GetLastError(nint* message)
    {
        if (message is null)
            return HResults.E_POINTER;
        var value = AbiError.Take();
        *message = value is null ? 0 : Marshal.StringToCoTaskMemUni(value);
        return HResults.S_OK;
    }
}
