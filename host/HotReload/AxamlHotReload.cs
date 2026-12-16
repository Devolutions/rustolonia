using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text.RegularExpressions;
using System.Threading;
using Avalonia.Controls;
using Avalonia.Interactivity;
using Avalonia.Markup.Xaml;
using Avalonia.Threading;
using Avalonia.VisualTree;

namespace Avalonia.Host.HotReload;

/// <summary>
/// AXAML hot reload for the managed host (AvaloniaRustHostRuntime=Managed with
/// a presentation project). Watches the presentation projects' .axaml files
/// and, when one with an x:Class is saved, loads it again with Avalonia's
/// runtime XAML loader into every live instance of that class. The instances
/// are not recreated, so their DataContext, and with it the Rust view model,
/// survives. The runtime loader needs System.Reflection.Emit, so NativeAOT
/// hosts do not include this. See rust/MANAGED_HOST.md.
/// </summary>
internal static partial class AxamlHotReload
{
    /// <summary>Set to <c>0</c> to turn hot reload off.</summary>
    private const string EnvironmentVariable = "RUSTOLONIA_AXAML_HOT_RELOAD";

    /// <summary>Assembly metadata key: one full presentation project path per attribute.</summary>
    private const string ProjectMetadataKey = "RustoloniaAxamlProject";

    private static readonly TimeSpan Debounce = TimeSpan.FromMilliseconds(150);
    private static readonly object Gate = new();
    private static readonly List<string> Roots = [];
    private static readonly List<FileSystemWatcher> Watchers = [];
    private static readonly Dictionary<string, Timer> Pending = new(StringComparer.OrdinalIgnoreCase);
    // x:Class name -> live instances, filled from Control.Loaded.
    private static readonly Dictionary<string, List<WeakReference<StyledElement>>> Live = new(StringComparer.Ordinal);
    // x:Class names declared by the watched files.
    private static readonly HashSet<string> Classes = new(StringComparer.Ordinal);

    internal static void Start()
    {
        if (Environment.GetEnvironmentVariable(EnvironmentVariable) is "0" or "false")
            return;

        var roots = typeof(AxamlHotReload).Assembly
            .GetCustomAttributes<AssemblyMetadataAttribute>()
            .Where(attribute => attribute.Key == ProjectMetadataKey && !string.IsNullOrEmpty(attribute.Value))
            .Select(attribute => Path.GetDirectoryName(attribute.Value!)!)
            .Where(Directory.Exists)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();
        if (roots.Count == 0)
            return;

        foreach (var root in roots)
        {
            foreach (var file in Directory.EnumerateFiles(root, "*.axaml", SearchOption.AllDirectories))
            {
                if (IsSource(root, file) && ReadClass(SafeRead(file)) is { } name)
                    Classes.Add(name);
            }

            var watcher = new FileSystemWatcher(root, "*.axaml")
            {
                IncludeSubdirectories = true,
                NotifyFilter = NotifyFilters.LastWrite | NotifyFilters.FileName | NotifyFilters.Size,
            };
            watcher.Changed += (_, e) => Schedule(root, e.FullPath);
            watcher.Created += (_, e) => Schedule(root, e.FullPath);
            // Editors that save through a temporary file end with a rename.
            watcher.Renamed += (_, e) => Schedule(root, e.FullPath);
            watcher.EnableRaisingEvents = true;
            Roots.Add(root);
            Watchers.Add(watcher);
            Log($"watching {root}");
        }

        Control.LoadedEvent.AddClassHandler<Control>(Track, handledEventsToo: true);
    }

    private static void Track(Control control, RoutedEventArgs args)
    {
        var name = control.GetType().FullName;
        if (name is null)
            return;
        lock (Gate)
        {
            if (!Classes.Contains(name))
                return;
            if (!Live.TryGetValue(name, out var instances))
                Live[name] = instances = [];
            instances.RemoveAll(reference => !reference.TryGetTarget(out _));
            if (!instances.Any(reference => reference.TryGetTarget(out var existing) && ReferenceEquals(existing, control)))
                instances.Add(new WeakReference<StyledElement>(control));
        }
    }

    private static bool IsSource(string root, string file)
    {
        var relative = Path.GetRelativePath(root, file);
        var first = relative.Split(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar)[0];
        return !first.Equals("bin", StringComparison.OrdinalIgnoreCase)
            && !first.Equals("obj", StringComparison.OrdinalIgnoreCase);
    }

    private static void Schedule(string root, string file)
    {
        if (!file.EndsWith(".axaml", StringComparison.OrdinalIgnoreCase) || !IsSource(root, file))
            return;
        lock (Gate)
        {
            // Editors write a file in several steps: reload once they stop.
            if (Pending.Remove(file, out var previous))
                previous.Dispose();
            Pending[file] = new Timer(_ => Reload(root, file), null, Debounce, Timeout.InfiniteTimeSpan);
        }
    }

    private static void Reload(string root, string file)
    {
        lock (Gate)
        {
            if (Pending.Remove(file, out var timer))
                timer.Dispose();
        }

        var xaml = SafeRead(file);
        if (xaml is null)
            return;
        var relative = Path.GetRelativePath(root, file).Replace('\\', '/');
        if (ReadClass(xaml) is not { } name)
        {
            Log($"{relative}: no x:Class, so there is nothing to reload in place (only views reload)");
            return;
        }
        lock (Gate)
            Classes.Add(name);
        Dispatcher.UIThread.Post(() => Apply(name, relative, xaml));
    }

    private static void Apply(string name, string relative, string xaml)
    {
        List<StyledElement> instances;
        lock (Gate)
        {
            instances = Live.TryGetValue(name, out var references)
                ? references.Select(reference => reference.TryGetTarget(out var target) ? target : null)
                    .OfType<StyledElement>().ToList()
                : [];
        }
        if (instances.Count == 0)
        {
            Log($"{relative}: saved; no {name} is open");
            return;
        }

        var reloaded = 0;
        foreach (var instance in instances)
        {
            var assembly = instance.GetType().Assembly;
            var uri = new Uri($"avares://{assembly.GetName().Name}/{relative}");
            var resources = instance.Resources;
            var styles = instance.Styles.ToList();
            var view = ViewState.Capture(instance);
            try
            {
                // Loading into an existing instance adds to these collections, so
                // start them over; the loader sets every other property again.
                instance.Resources = new ResourceDictionary();
                instance.Styles.Clear();
                AvaloniaRuntimeXamlLoader.Load(
                    new RuntimeXamlLoaderDocument(uri, instance, xaml),
                    new RuntimeXamlLoaderConfiguration
                    {
                        LocalAssembly = assembly,
                        UseCompiledBindingsByDefault = true,
                    });
                view.Restore(instance);
                reloaded++;
            }
            catch (Exception e)
            {
                // Keep the view usable until the next save fixes the file.
                instance.Resources = resources;
                instance.Styles.Clear();
                instance.Styles.AddRange(styles);
                Log($"{relative}: {e.GetType().Name}: {e.Message}");
            }
        }
        if (reloaded > 0)
            Log($"{relative}: reloaded into {reloaded} {name}");
    }

    /// <summary>
    /// What the user changed rather than the AXAML: a window's size and
    /// position, and how far each scroll viewer is scrolled. Reloading would
    /// otherwise reset them on every save.
    /// </summary>
    private readonly record struct ViewState(Size? ClientSize, PixelPoint? Position, Vector[] Offsets)
    {
        internal static ViewState Capture(StyledElement instance)
        {
            var window = instance as Window;
            return new ViewState(
                window?.ClientSize,
                window?.Position,
                ScrollViewers(instance).Select(viewer => viewer.Offset).ToArray());
        }

        internal void Restore(StyledElement instance)
        {
            if (instance is Window window && ClientSize is { } size && Position is { } position)
            {
                window.Width = size.Width;
                window.Height = size.Height;
                window.Position = position;
            }
            if (Offsets.Length == 0)
                return;
            var offsets = Offsets;
            // The new scroll viewers have no extent until they are laid out.
            Dispatcher.UIThread.Post(() =>
            {
                foreach (var (viewer, offset) in ScrollViewers(instance).Zip(offsets))
                    viewer.Offset = offset;
            }, DispatcherPriority.Background);
        }

        private static IEnumerable<ScrollViewer> ScrollViewers(StyledElement instance) =>
            instance is Visual visual ? visual.GetVisualDescendants().OfType<ScrollViewer>() : [];
    }

    private static string? SafeRead(string file)
    {
        for (var attempt = 0; ; attempt++)
        {
            try
            {
                return File.ReadAllText(file);
            }
            catch (FileNotFoundException)
            {
                return null;
            }
            catch (IOException) when (attempt < 10)
            {
                // The editor may still hold the file open.
                Thread.Sleep(50);
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException)
            {
                Log($"{file}: {e.Message}");
                return null;
            }
        }
    }

    private static string? ReadClass(string? xaml)
    {
        if (xaml is null)
            return null;
        var match = ClassAttribute().Match(xaml);
        return match.Success ? match.Groups[1].Value : null;
    }

    private static void Log(string message) => Console.Error.WriteLine($"[axaml hot reload] {message}");

    [GeneratedRegex("""\bx:Class\s*=\s*["']([^"']+)["']""")]
    private static partial Regex ClassAttribute();
}
