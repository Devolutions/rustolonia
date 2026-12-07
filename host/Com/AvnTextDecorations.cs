using System.Linq;
using Avalonia.Media;

namespace Avalonia.Host.Com;

/// <summary>
/// Projects a <see cref="TextDecorationCollection"/> as the comma-separated
/// decoration locations <see cref="TextDecorationCollection.Parse"/> reads,
/// such as <c>"Underline, Strikethrough"</c>; null text is no collection.
/// </summary>
internal static class AvnTextDecorations
{
    public static string? ToAbi(TextDecorationCollection? value) =>
        value is null ? null : string.Join(", ", value.Select(decoration => decoration.Location.ToString()));

    public static TextDecorationCollection? FromAbi(string? value) =>
        string.IsNullOrEmpty(value) ? null : TextDecorationCollection.Parse(value);
}
