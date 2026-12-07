using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;
using Avalonia.Controls;
using Avalonia.Controls.Presenters;
using Avalonia.Media.Imaging;
using Avalonia.VisualTree;

namespace Avalonia.Host.Com;

// IAvnApplication diagnostics: the laid-out visual tree as JSON and the
// rendered window as a PNG, in the same shape the Rust host writes them
// (rust/rustolonia-host/src/diagnostics.rs), so the parity scene tools
// (rust/PARITY.md) can compare the two cores.
public partial class AvnApplication
{
    public int DescribeVisualTree(IAvnWindow? window, out string? json)
    {
        string? result = null;
        var hr = WithWindow(window, managed =>
        {
            managed.UpdateLayout();
            using var stream = new MemoryStream();
            using (var writer = new Utf8JsonWriter(stream))
            {
                WriteVisual(writer, managed, managed);
            }
            result = Encoding.UTF8.GetString(stream.ToArray());
        });
        json = result;
        return hr;
    }

    public int CaptureWindow(IAvnWindow? window, string? pngPath)
    {
        if (string.IsNullOrEmpty(pngPath))
            return HResults.E_INVALIDARG;
        return WithWindow(window, managed =>
        {
            managed.UpdateLayout();
            var size = managed.ClientSize;
            var pixels = new PixelSize(
                Math.Max(1, (int)Math.Round(size.Width)),
                Math.Max(1, (int)Math.Round(size.Height)));
            using var bitmap = new RenderTargetBitmap(pixels, new Vector(96, 96));
            bitmap.Render(managed);
            bitmap.Save(pngPath);
        });
    }

    private static double Round(double value) => Math.Round(value, 2, MidpointRounding.AwayFromZero);

    private static void WriteVisual(Utf8JsonWriter writer, Visual visual, Window window)
    {
        writer.WriteStartObject();
        // The projected root is Avalonia's Window, whatever subclass the host uses.
        writer.WriteString("type", visual == window ? "Window" : visual.GetType().Name);
        var styled = visual as StyledElement;
        if (string.IsNullOrEmpty(styled?.Name))
            writer.WriteNull("name");
        else
            writer.WriteString("name", styled.Name);

        writer.WriteStartArray("classes");
        foreach (var c in (styled?.Classes ?? []).Where(c => !c.StartsWith(':')).Order(StringComparer.Ordinal))
            writer.WriteStringValue(c);
        writer.WriteEndArray();
        writer.WriteStartArray("pseudo");
        foreach (var c in (styled?.Classes ?? []).Where(c => c.StartsWith(':')).Order(StringComparer.Ordinal))
            writer.WriteStringValue(c);
        writer.WriteEndArray();

        // Window coordinates without render transforms, as the Rust core lays out.
        Rect bounds;
        if (visual == window)
        {
            bounds = new Rect(window.ClientSize);
        }
        else
        {
            var origin = visual.Bounds.Position;
            for (var parent = visual.GetVisualParent(); parent is not null && parent != window; parent = parent.GetVisualParent())
                origin += parent.Bounds.Position;
            bounds = new Rect(origin, visual.Bounds.Size);
        }
        writer.WriteStartArray("bounds");
        writer.WriteNumberValue(Round(bounds.X));
        writer.WriteNumberValue(Round(bounds.Y));
        writer.WriteNumberValue(Round(bounds.Width));
        writer.WriteNumberValue(Round(bounds.Height));
        writer.WriteEndArray();
        writer.WriteBoolean("visible", visual.IsVisible);
        writer.WriteNumber("opacity", Round(visual.Opacity));
        // The window's content: the tools compare from here, since the window
        // chrome around it differs between the cores.
        if (visual != window && ReferenceEquals(visual, window.Content))
            writer.WriteBoolean("content", true);

        var text = visual switch
        {
            TextBlock block => block.Text,
            TextPresenter presenter => presenter.Text,
            _ => null,
        };
        if (text is not null)
            writer.WriteString("text", text);

        writer.WriteStartArray("children");
        foreach (var child in visual.GetVisualChildren())
            WriteVisual(writer, child, window);
        writer.WriteEndArray();
        writer.WriteEndObject();
    }
}
