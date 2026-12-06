namespace Avalonia.Host.Com;

/// <summary>
/// Converts between the ABI's UTF-16 text and a <see cref="RelativePoint"/>,
/// through its own <see cref="RelativePoint.Parse"/> and
/// <see cref="RelativePoint.ToString"/>: <c>50%, 50%</c> is relative and
/// <c>10, 10</c> absolute.
/// </summary>
internal static class AvnRelativePointText
{
    public static string ToAbi(RelativePoint value) => value.ToString();

    public static RelativePoint FromAbi(string? value) => RelativePoint.Parse(value ?? string.Empty);
}
