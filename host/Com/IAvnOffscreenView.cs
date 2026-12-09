using System.Runtime.InteropServices;
using System.Runtime.InteropServices.Marshalling;

namespace Avalonia.Host.Com;

/// <summary>
/// A control tree drawn in memory into a caller's BGRA buffer, with the pointer
/// and focus driven by the caller instead of a window. Created by
/// <see cref="IAvnApplication.CreateOffscreenView"/> after
/// <see cref="IAvnApplication.StartOffscreen"/>; every member must be called on
/// the thread that started it. Coordinates are device pixels.
/// </summary>
[GeneratedComInterface(StringMarshalling = StringMarshalling.Utf16)]
[Guid(AvnGuids.IAvnOffscreenView)]
public partial interface IAvnOffscreenView
{
    /// <summary>Changes the size in device pixels and the scale; the next render draws everything.</summary>
    [PreserveSig]
    int Resize(int width, int height, double scale);

    /// <summary>The size in device pixels.</summary>
    [PreserveSig]
    int GetPixelSize(out int width, out int height);

    /// <summary>
    /// Runs pending UI work, draws what changed and copies it into
    /// <paramref name="target"/>: BGRA rows of <paramref name="stride"/> bytes,
    /// <paramref name="length"/> bytes in all, which must hold the view.
    /// Writes up to <paramref name="capacity"/> changed rectangles
    /// (x, y, width, height as 32-bit integers) to <paramref name="rects"/>
    /// and their number to <paramref name="count"/>; with more changes than
    /// room, the last rectangle covers the rest. Pixels outside them are left alone.
    /// </summary>
    [PreserveSig]
    int Render(nint target, int length, int stride, nint rects, int capacity, out int count);

    /// <summary>
    /// Draws the whole view into <paramref name="target"/>, as <see cref="Render"/>
    /// lays it out, without changing what the next <see cref="Render"/> reports.
    /// </summary>
    [PreserveSig]
    int Snapshot(nint target, int length, int stride);

    /// <summary>Makes the next <see cref="Render"/> report the whole view, for a target that was overwritten.</summary>
    [PreserveSig]
    int Invalidate();

    /// <summary>Moves the pointer to (<paramref name="x"/>, <paramref name="y"/>).</summary>
    [PreserveSig]
    int PointerMove(double x, double y);

    /// <summary>
    /// Presses or releases <paramref name="button"/> (0 left, 1 right, 2 middle)
    /// at (<paramref name="x"/>, <paramref name="y"/>).
    /// </summary>
    [PreserveSig]
    int PointerButton(double x, double y, int button, int pressed);

    /// <summary>The pointer left the view.</summary>
    [PreserveSig]
    int PointerLeave();

    /// <summary>
    /// The name of the innermost named element at (<paramref name="x"/>,
    /// <paramref name="y"/>), skipping names given inside control templates,
    /// or null when there is none.
    /// </summary>
    [PreserveSig]
    int HitTest(double x, double y, out string? name);

    /// <summary>The element named <paramref name="name"/>, outside control templates, or null.</summary>
    [PreserveSig]
    int FindControl(string? name, out IAvnControl? control);

    /// <summary>Focuses <paramref name="control"/>, or clears the focus when it is null.</summary>
    [PreserveSig]
    int Focus(IAvnControl? control);

    /// <summary>Runs pending UI work and lays the view out, without drawing.</summary>
    [PreserveSig]
    int Update();

    /// <summary>Releases the view's resources; its content is detached and later calls fail.</summary>
    [PreserveSig]
    int Close();
}
