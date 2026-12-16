using System;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.CompilerServices;

namespace Avalonia.Host.Managed;

/// <summary>
/// Runs the .NET startup hooks (<c>DOTNET_STARTUP_HOOKS</c>) in the managed
/// host. The runtime runs them only before an application's Main, and the
/// managed host is a component that DNNE loads into a native process, so
/// nothing would run them otherwise. <c>dotnet watch</c> delivers .NET Hot
/// Reload through one: its agent connects back to <c>dotnet watch</c> and
/// applies each C# edit to the running host. See rust/MANAGED_HOST.md.
/// </summary>
internal static class StartupHooks
{
#pragma warning disable CA2255 // The host must run the hooks before its first export does anything.
    [ModuleInitializer]
#pragma warning restore CA2255
    internal static void Run()
    {
        var hooks = AppContext.GetData("STARTUP_HOOKS") as string
            ?? Environment.GetEnvironmentVariable("DOTNET_STARTUP_HOOKS");
        if (string.IsNullOrEmpty(hooks))
            return;

        foreach (var entry in hooks.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            try
            {
                // An entry is an assembly path or, without a directory, an assembly name.
                var rooted = Path.IsPathRooted(entry);
                if (rooted && AlreadyLoaded(entry))
                    continue;
                var assembly = rooted ? Assembly.LoadFrom(entry) : Assembly.Load(new AssemblyName(entry));
                var initialize = assembly.GetType("StartupHook", throwOnError: true)!
                    .GetMethod("Initialize", BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static, Type.EmptyTypes)
                    ?? throw new MissingMethodException("StartupHook", "Initialize");
                initialize.Invoke(null, null);
            }
            catch (Exception e)
            {
                var error = e is TargetInvocationException { InnerException: { } inner } ? inner : e;
                Console.Error.WriteLine($"[startup hooks] {entry}: {error.GetType().Name}: {error.Message}");
            }
        }
    }

    // A host that ran the hook itself (a future runtime, or a .NET application
    // embedding this assembly) has loaded it already: do not run it twice.
    private static bool AlreadyLoaded(string path)
    {
        var full = Path.GetFullPath(path);
        return AppDomain.CurrentDomain.GetAssemblies()
            .Any(assembly => !assembly.IsDynamic
                && string.Equals(assembly.Location, full, StringComparison.OrdinalIgnoreCase));
    }
}
