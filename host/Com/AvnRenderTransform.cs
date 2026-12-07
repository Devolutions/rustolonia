using System;
using System.Globalization;
using Avalonia.Media;
using Avalonia.Media.Transformation;

namespace Avalonia.Host.Com;

/// <summary>
/// Converts between the ABI's UTF-16 transform text and an
/// <see cref="ITransform"/>. Text parses as Avalonia's
/// <see cref="TransformOperations.Parse"/> does (<c>rotate(45deg) scale(2)</c>);
/// a transform reads back as its matrix, <c>matrix(m11, m12, m21, m22, dx, dy)</c>,
/// each value rounded to six decimals. A null or empty string means no transform.
/// </summary>
internal static class AvnRenderTransform
{
    public static string? ToAbi(ITransform? value) =>
        value is null ? null : Format(value.Value);

    public static ITransform? FromAbi(string? value) =>
        string.IsNullOrWhiteSpace(value) ? null : TransformOperations.Parse(value);

    internal static string Format(Matrix m) =>
        $"matrix({Number(m.M11)}, {Number(m.M12)}, {Number(m.M21)}, {Number(m.M22)}, {Number(m.M31)}, {Number(m.M32)})";

    private static string Number(double value)
    {
        var rounded = Math.Round(value * 1e6, MidpointRounding.AwayFromZero) / 1e6;
        if (rounded == 0)
            rounded = 0;
        return rounded.ToString("0.######", CultureInfo.InvariantCulture);
    }
}
