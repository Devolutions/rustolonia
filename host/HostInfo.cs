using System.Runtime.InteropServices;

namespace Avalonia.Host;

/// <summary>
/// Native layout written by <c>avn_get_host_info</c>. The caller sets
/// <see cref="StructSize"/> to the size it allocated so the struct can grow
/// later without breaking older callers. The string pointers refer to
/// NUL-terminated UTF-8 owned by the host for the life of the process; the
/// caller must not free them.
/// </summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct HostInfoNative
{
    public uint StructSize;
    /// <summary>Capability flags; bit 0 = macOS background launch, bit 1 = i18n/culture/resource + pixel-surface physical key slots, bit 2 = application theme slots, bit 3 = offscreen slots, bit 4 = the renderer list slot.</summary>
    public uint Reserved;
    public byte* Version;
    public byte* AbiFingerprint;
}

internal static unsafe class HostInfo
{
    // The formerly reserved word advertises handwritten application/callback slots,
    // which are not included in the generated header fingerprint.
    internal const uint MacOSBackgroundLaunch = 1;
    internal const uint I18nAndInput = 1 << 1;
    internal const uint Themes = 1 << 2;
    /// <summary>IAvnApplication.StartOffscreen and CreateOffscreenView (E_NOTIMPL on non-desktop hosts).</summary>
    internal const uint Offscreen = 1 << 3;
    /// <summary>IAvnApplication.SetRenderers (E_NOTIMPL on hosts that take no list).</summary>
    internal const uint Renderers = 1 << 4;
    private static readonly byte* VersionUtf8 = (byte*)Marshal.StringToCoTaskMemUTF8(HostBuildInfo.Version);
    private static readonly byte* AbiFingerprintUtf8 = (byte*)Marshal.StringToCoTaskMemUTF8(HostBuildInfo.AbiFingerprint);

    internal static int Fill(HostInfoNative* info)
    {
        if (info is null)
            return HResults.E_POINTER;
        if (info->StructSize < (uint)sizeof(HostInfoNative))
            return HResults.E_INVALIDARG;

        info->StructSize = (uint)sizeof(HostInfoNative);
        info->Reserved = MacOSBackgroundLaunch | I18nAndInput | Themes | Offscreen | Renderers;
        info->Version = VersionUtf8;
        info->AbiFingerprint = AbiFingerprintUtf8;
        return HResults.S_OK;
    }
}
