using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.Marshalling;
using Avalonia.Controls;
using Avalonia.Threading;
#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
using Avalonia.Controls.Embedding;
using Avalonia.Controls.Primitives;
using Avalonia.Headless;
using Avalonia.Input;
using Avalonia.Input.Raw;
using Avalonia.LogicalTree;
using Avalonia.Platform;
using Avalonia.Platform.Surfaces;
using Avalonia.Rendering.Composition;
using Avalonia.VisualTree;
#endif

namespace Avalonia.Host.Com;

// Offscreen views: control trees drawn in memory for an embedder that owns the
// window and the event loop (rust/PLATFORMS.md). StartOffscreen sets Avalonia
// up on Avalonia's headless platform, on the calling thread, without a
// lifetime or a message loop; each view is a top level whose framebuffer is a
// retained buffer in this process, so the compositor redraws only what changed.
public partial class AvnApplication
{
    public int StartOffscreen(IAvnAppHandler? handler)
    {
        if (handler is null)
            return HResults.E_POINTER;
#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
        try
        {
            if (Application.Current is not null)
                return HResults.E_FAIL;
            AppBuilder.Configure(CreateApplication)
                .UseHeadless(new AvaloniaHeadlessPlatformOptions
                {
                    UseHeadlessDrawing = false,
                    FrameBufferFormat = PixelFormat.Bgra8888,
                })
                .UseSkia()
                .SetupWithoutStarting();
            OffscreenTopLevelImpl.Start();
            // A failing startup callback returns the HRESULT of the host call
            // that failed; keep that call's captured error message for the caller.
            var started = handler.OnStarted();
            return started < 0 ? started : HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
#else
        return HResults.E_NOTIMPL;
#endif
    }

    public int CreateOffscreenView(IAvnControl? content, int width, int height, double scale, out IAvnOffscreenView? view)
    {
        view = null;
        if (content is null)
            return HResults.E_POINTER;
        if (width <= 0 || height <= 0 || !(scale > 0) || double.IsInfinity(scale))
            return HResults.E_INVALIDARG;
#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            if (!OffscreenTopLevelImpl.Started)
                return HResults.E_FAIL;
            if (ProjectionRuntime.Unwrap(content) is not Control control)
                return HResults.E_INVALIDARG;
            view = new AvnOffscreenView(new OffscreenRoot(control, width, height, scale));
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
#else
        return HResults.E_NOTIMPL;
#endif
    }
}

/// <summary>The COM face of an offscreen view.</summary>
[GeneratedComClass]
internal sealed partial class AvnOffscreenView : IAvnOffscreenView
{
#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
    private OffscreenRoot? _root;

    internal AvnOffscreenView(OffscreenRoot root) => _root = root;

    public int Resize(int width, int height, double scale)
    {
        if (width <= 0 || height <= 0 || !(scale > 0) || double.IsInfinity(scale))
            return HResults.E_INVALIDARG;
        return Run(root => root.Resize(width, height, scale));
    }

    public int GetPixelSize(out int width, out int height)
    {
        int w = 0, h = 0;
        var hr = Run(root => (w, h) = (root.Impl.PixelWidth, root.Impl.PixelHeight));
        width = w;
        height = h;
        return hr;
    }

    public int Render(nint target, int length, int stride, nint rects, int capacity, out int count)
    {
        var written = 0;
        var hr = Run(root =>
        {
            CheckTarget(root, target, length, stride);
            if (capacity < 0 || (capacity > 0 && rects == 0))
                throw new ArgumentException("Invalid damage buffer.");
            written = root.Render(target, stride, rects, capacity);
        });
        count = written;
        return hr;
    }

    public int Snapshot(nint target, int length, int stride) =>
        Run(root =>
        {
            CheckTarget(root, target, length, stride);
            root.Snapshot(target, stride);
        });

    public int Invalidate() => Run(root => root.Impl.InvalidateShown());

    public int PointerMove(double x, double y) => Run(root => root.PointerMove(x, y));

    public int PointerButton(double x, double y, int button, int pressed)
    {
        if (button is < 0 or > 2)
            return HResults.E_INVALIDARG;
        return Run(root => root.PointerButton(x, y, button, pressed != 0));
    }

    public int PointerLeave() => Run(root => root.PointerLeave());

    public int HitTest(double x, double y, out string? name)
    {
        string? found = null;
        var hr = Run(root => found = root.HitTest(x, y));
        name = found;
        return hr;
    }

    public int FindControl(string? name, out IAvnControl? control)
    {
        IAvnControl? found = null;
        if (string.IsNullOrEmpty(name))
        {
            control = null;
            return HResults.E_INVALIDARG;
        }
        var hr = Run(root =>
        {
            if (root.Find(name) is { } match)
                found = (IAvnControl?)ProjectionRuntime.Wrap(match);
        });
        control = found;
        return hr;
    }

    public int Focus(IAvnControl? control)
    {
        Control? managed = null;
        if (control is not null && (managed = ProjectionRuntime.Unwrap(control) as Control) is null)
            return HResults.E_INVALIDARG;
        return Run(root => root.Focus(managed));
    }

    public int Update() => Run(root => root.Update());

    public int Close()
    {
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            _root?.Dispose();
            _root = null;
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }

    private static void CheckTarget(OffscreenRoot root, nint target, int length, int stride)
    {
        if (target == 0)
            throw new ArgumentNullException(nameof(target));
        var (width, height) = (root.Impl.PixelWidth, root.Impl.PixelHeight);
        if (stride < width * 4 || length < (long)stride * (height - 1) + width * 4)
            throw new ArgumentException("The target buffer does not hold the view.");
    }

    private int Run(Action<OffscreenRoot> action)
    {
        try
        {
            Dispatcher.UIThread.VerifyAccess();
            if (_root is not { } root)
                return HResults.E_FAIL;
            action(root);
            return HResults.S_OK;
        }
        catch (Exception e)
        {
            return AbiError.Capture(e);
        }
    }
#else
    public int Resize(int width, int height, double scale) => HResults.E_NOTIMPL;
    public int GetPixelSize(out int width, out int height) { width = height = 0; return HResults.E_NOTIMPL; }
    public int Render(nint target, int length, int stride, nint rects, int capacity, out int count) { count = 0; return HResults.E_NOTIMPL; }
    public int Snapshot(nint target, int length, int stride) => HResults.E_NOTIMPL;
    public int Invalidate() => HResults.E_NOTIMPL;
    public int PointerMove(double x, double y) => HResults.E_NOTIMPL;
    public int PointerButton(double x, double y, int button, int pressed) => HResults.E_NOTIMPL;
    public int PointerLeave() => HResults.E_NOTIMPL;
    public int HitTest(double x, double y, out string? name) { name = null; return HResults.E_NOTIMPL; }
    public int FindControl(string? name, out IAvnControl? control) { control = null; return HResults.E_NOTIMPL; }
    public int Focus(IAvnControl? control) => HResults.E_NOTIMPL;
    public int Update() => HResults.E_NOTIMPL;
    public int Close() => HResults.E_NOTIMPL;
#endif
}

#if AVN_HOST_WIN32 || AVN_HOST_X11 || AVN_HOST_OSX
/// <summary>An offscreen top level holding one control.</summary>
internal sealed class OffscreenRoot : IDisposable
{
    private readonly EmbeddableControlRoot _root;
    private readonly Control _content;

    internal OffscreenRoot(Control content, int width, int height, double scale)
    {
        Detach(content);
        _content = content;
        Impl = new OffscreenTopLevelImpl(width, height, scale);
        _root = new EmbeddableControlRoot(Impl) { Content = content };
        _root.Prepare();
        _root.StartRendering();
        Settle();
    }

    internal OffscreenTopLevelImpl Impl { get; }

    internal void Resize(int width, int height, double scale)
    {
        Impl.Resize(width, height, scale);
        Settle();
    }

    internal int Render(nint target, int stride, nint rects, int capacity)
    {
        Settle();
        return Impl.CopyChanges(target, stride, rects, capacity);
    }

    internal void Snapshot(nint target, int stride)
    {
        Settle();
        Impl.CopyAll(target, stride);
    }

    internal void Update()
    {
        Dispatcher.UIThread.RunJobs();
        _root.UpdateLayout();
    }

    internal void PointerMove(double x, double y)
    {
        Settle();
        Impl.RaisePointer(RawPointerEventType.Move, x, y);
    }

    internal void PointerButton(double x, double y, int button, bool pressed)
    {
        Settle();
        Impl.RaisePointer(RawPointerEventType.Move, x, y);
        var type = (button, pressed) switch
        {
            (0, true) => RawPointerEventType.LeftButtonDown,
            (0, false) => RawPointerEventType.LeftButtonUp,
            (1, true) => RawPointerEventType.RightButtonDown,
            (1, false) => RawPointerEventType.RightButtonUp,
            (_, true) => RawPointerEventType.MiddleButtonDown,
            _ => RawPointerEventType.MiddleButtonUp,
        };
        Impl.RaisePointer(type, x, y);
    }

    internal void PointerLeave()
    {
        Settle();
        Impl.RaisePointer(RawPointerEventType.LeaveWindow, -1, -1);
    }

    internal string? HitTest(double x, double y)
    {
        Update();
        var point = new Point(x / Impl.RenderScaling, y / Impl.RenderScaling);
        for (var visual = _root.InputHitTest(point) as Visual; visual is not null; visual = visual.GetVisualParent())
        {
            if (visual is StyledElement { Name: { Length: > 0 } name, TemplatedParent: null })
                return name;
        }
        return null;
    }

    internal Control? Find(string name)
    {
        Update();
        // Compiled XAML registers its names in the content's name scope, which
        // also holds elements a hidden control has not templated yet; code-built
        // trees have none, so walk the logical tree, which control templates
        // stay out of.
        if (NameScope.GetNameScope(_content)?.Find(name) is Control named)
            return named;
        foreach (var logical in _content.GetSelfAndLogicalDescendants())
        {
            if (logical is Control { TemplatedParent: null } control && control.Name == name)
                return control;
        }
        return null;
    }

    internal void Focus(Control? control)
    {
        if (control is null)
            _root.FocusManager?.Focus(null);
        else
            control.Focus();
        Settle();
    }

    public void Dispose()
    {
        _root.StopRendering();
        _root.Content = null;
        _root.Dispose();
        Impl.Dispose();
    }

    /// <summary>Runs pending work and renders until nothing more is scheduled.</summary>
    private static void Settle()
    {
        var dispatcher = Dispatcher.UIThread;
        for (var i = 0; i < 10; i++)
        {
            dispatcher.RunJobs();
            AvaloniaHeadlessPlatform.ForceRenderTimerTick();
            if (!dispatcher.HasJobsWithPriority(DispatcherPriority.SystemIdle))
                return;
        }
        dispatcher.RunJobs();
    }

    private static void Detach(Control control)
    {
        switch (control.Parent)
        {
            case null:
                break;
            case ContentControl owner when ReferenceEquals(owner.Content, control):
                owner.Content = null;
                break;
            case Decorator owner when ReferenceEquals(owner.Child, control):
                owner.Child = null;
                break;
            case Panel owner:
                owner.Children.Remove(control);
                break;
            default:
                throw new ArgumentException("The control belongs to a parent it cannot be taken from.");
        }
    }
}

/// <summary>
/// The platform side of an offscreen view: a BGRA framebuffer that keeps its
/// contents between frames, and the latest frame handed out, to find what changed.
/// </summary>
internal sealed unsafe class OffscreenTopLevelImpl : ITopLevelImpl, IFramebufferPlatformSurface
{
    private const int Tile = 16;
    private static Compositor? s_compositor;
    private readonly MouseDevice _mouse = new();
    private IInputRoot? _inputRoot;
    private byte* _frame;
    private byte* _shown;
    private bool _retained;
    private bool _rendered;
    private bool _shownValid;
    private bool _disposed;

    internal static bool Started => s_compositor is not null;

    internal static void Start() => s_compositor = new Compositor(null);

    internal OffscreenTopLevelImpl(int width, int height, double scale)
    {
        RenderScaling = scale;
        Allocate(width, height);
    }

    internal int PixelWidth { get; private set; }
    internal int PixelHeight { get; private set; }
    private int Stride => PixelWidth * 4;

    public double DesktopScaling => RenderScaling;
    public IPlatformHandle? Handle => null;
    public Size ClientSize => new(PixelWidth / RenderScaling, PixelHeight / RenderScaling);
    public double RenderScaling { get; private set; }
    public IPlatformRenderSurface[] Surfaces => [this];
    public Action<RawInputEventArgs>? Input { get; set; }
    public Action<ITopLevelImpl.PaintOptions?>? Paint { get; set; }
    public Action<Size, WindowResizeReason>? Resized { get; set; }
    public Action<double>? ScalingChanged { get; set; }
    public Action<WindowTransparencyLevel>? TransparencyLevelChanged { get; set; }
    public Compositor Compositor => s_compositor ?? throw new InvalidOperationException("Offscreen rendering was not started.");
    public Action? Closed { get; set; }
    public Action? LostFocus { get; set; }
    public WindowTransparencyLevel TransparencyLevel => WindowTransparencyLevel.None;
    public AcrylicPlatformCompensationLevels AcrylicCompensationLevels => new(1, 1, 1);

    public void SetInputRoot(IInputRoot inputRoot) => _inputRoot = inputRoot;
    public Point PointToClient(PixelPoint point) => point.ToPoint(RenderScaling);
    public PixelPoint PointToScreen(Point point) => PixelPoint.FromPoint(point, RenderScaling);
    public void SetCursor(ICursorImpl? cursor) { }
    public IPopupImpl? CreatePopup() => null;
    public void SetTransparencyLevelHint(IReadOnlyList<WindowTransparencyLevel> transparencyLevels) { }
    public void SetFrameThemeVariant(PlatformThemeVariant? themeVariant) { }
    public object? TryGetFeature(Type featureType) => null;

    public IFramebufferRenderTarget CreateFramebufferRenderTarget() =>
        new FuncFramebufferRenderTarget(LockFrame, retainsFrameContents: true);

    internal void Resize(int width, int height, double scale)
    {
        var scaleChanged = scale != RenderScaling;
        RenderScaling = scale;
        if (width != PixelWidth || height != PixelHeight)
            Allocate(width, height);
        else
            _retained = _shownValid = false;
        if (scaleChanged)
            ScalingChanged?.Invoke(scale);
        Resized?.Invoke(ClientSize, WindowResizeReason.Unspecified);
        Paint?.Invoke(null);
    }

    internal void InvalidateShown() => _shownValid = false;

    internal void RaisePointer(RawPointerEventType type, double x, double y)
    {
        if (_inputRoot is null || Input is null)
            return;
        var point = new Point(x / RenderScaling, y / RenderScaling);
        Input(new RawPointerEventArgs(_mouse, (ulong)Environment.TickCount64, _inputRoot, type, point, RawInputModifiers.None));
    }

    /// <summary>Copies the 16-pixel tiles that differ from the last frame handed out, and reports them.</summary>
    internal int CopyChanges(nint target, int stride, nint rects, int capacity)
    {
        var count = 0;
        var output = (int*)rects;
        void Report(int x, int y, int width, int height)
        {
            if (capacity == 0)
                return;
            if (count < capacity)
            {
                var r = output + count * 4;
                r[0] = x; r[1] = y; r[2] = width; r[3] = height;
                count++;
                return;
            }
            // Out of room: the last rectangle grows to cover the rest.
            var last = output + (capacity - 1) * 4;
            var left = Math.Min(last[0], x);
            var top = Math.Min(last[1], y);
            var right = Math.Max(last[0] + last[2], x + width);
            var bottom = Math.Max(last[1] + last[3], y + height);
            last[0] = left; last[1] = top; last[2] = right - left; last[3] = bottom - top;
        }

        if (!_shownValid)
        {
            CopyRows(_frame, Stride, _shown, Stride, PixelWidth, PixelHeight);
            CopyRows(_frame, Stride, (byte*)target, stride, PixelWidth, PixelHeight);
            _shownValid = true;
            _rendered = false;
            Report(0, 0, PixelWidth, PixelHeight);
            return count;
        }
        if (!_rendered)
            return 0;
        _rendered = false;
        for (var top = 0; top < PixelHeight; top += Tile)
        {
            var rows = Math.Min(Tile, PixelHeight - top);
            var run = -1;
            for (var left = 0; ; left += Tile)
            {
                var end = PixelWidth <= left;
                var changed = !end && TileDiffers(left, top, Math.Min(Tile, PixelWidth - left), rows);
                if (changed && run < 0)
                    run = left;
                if (!changed && run >= 0)
                {
                    var width = Math.Min(left, PixelWidth) - run;
                    CopyRect(run, top, width, rows, (byte*)target, stride);
                    Report(run, top, width, rows);
                    run = -1;
                }
                if (end)
                    break;
            }
        }
        return count;
    }

    internal void CopyAll(nint target, int stride) => CopyRows(_frame, Stride, (byte*)target, stride, PixelWidth, PixelHeight);

    public void Dispose()
    {
        if (_disposed)
            return;
        _disposed = true;
        Closed?.Invoke();
        Free();
    }

    private ILockedFramebuffer LockFrame(IRenderTarget.RenderTargetSceneInfo sceneInfo, out FramebufferLockProperties properties)
    {
        if (_disposed)
            throw new ObjectDisposedException(nameof(OffscreenTopLevelImpl));
        properties = new FramebufferLockProperties(_retained);
        _retained = true;
        _rendered = true;
        return new LockedFramebuffer((nint)_frame, new PixelSize(PixelWidth, PixelHeight), Stride,
            new Vector(96, 96) * RenderScaling, PixelFormat.Bgra8888, AlphaFormat.Premul, null);
    }

    private bool TileDiffers(int left, int top, int width, int rows)
    {
        for (var row = top; row < top + rows; row++)
        {
            var offset = row * Stride + left * 4;
            if (!new ReadOnlySpan<byte>(_frame + offset, width * 4).SequenceEqual(new ReadOnlySpan<byte>(_shown + offset, width * 4)))
                return true;
        }
        return false;
    }

    private void CopyRect(int left, int top, int width, int rows, byte* target, int stride)
    {
        for (var row = top; row < top + rows; row++)
        {
            var source = new ReadOnlySpan<byte>(_frame + row * Stride + left * 4, width * 4);
            source.CopyTo(new Span<byte>(_shown + row * Stride + left * 4, width * 4));
            source.CopyTo(new Span<byte>(target + (long)row * stride + left * 4, width * 4));
        }
    }

    private static void CopyRows(byte* source, int sourceStride, byte* target, int targetStride, int width, int height)
    {
        for (var row = 0; row < height; row++)
            new ReadOnlySpan<byte>(source + (long)row * sourceStride, width * 4)
                .CopyTo(new Span<byte>(target + (long)row * targetStride, width * 4));
    }

    private void Allocate(int width, int height)
    {
        Free();
        PixelWidth = width;
        PixelHeight = height;
        var bytes = (nuint)width * (nuint)height * 4;
        _frame = (byte*)NativeMemory.AllocZeroed(bytes);
        _shown = (byte*)NativeMemory.AllocZeroed(bytes);
        _retained = _shownValid = false;
    }

    private void Free()
    {
        NativeMemory.Free(_frame);
        NativeMemory.Free(_shown);
        _frame = _shown = null;
    }
}
#endif
