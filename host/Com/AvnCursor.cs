using Avalonia.Input;

namespace Avalonia.Host.Com;

/// <summary>
/// Converts between the ABI's UTF-16 standard cursor name
/// (<see cref="StandardCursorType"/>, such as <c>Hand</c>) and a
/// <see cref="Cursor"/>. Names parse ignoring case and read back as
/// Avalonia spells them; a null or empty string means no cursor (the
/// parent's).
/// </summary>
internal static class AvnCursor
{
    public static string? ToAbi(Cursor? value) => value?.ToString();

    public static Cursor? FromAbi(string? value) =>
        string.IsNullOrEmpty(value) ? null : Cursor.Parse(value);
}
