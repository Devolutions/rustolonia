using System;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using Xunit;

namespace Avalonia.Host.Tests;

/// <summary>
/// The managed host (AvaloniaRustHostRuntime=Managed) exports the host's C
/// entry points through DNNE, which skips methods that are not public and
/// cannot spell struct or managed types in C. A skipped export only shows up
/// when a Rust application fails to load the managed host, so these tests
/// keep every export within what DNNE generates.
/// </summary>
public class ManagedHostExportsTests
{
    private static readonly string[] RequiredByRustoloniaSys =
    [
        "avn_get_activation_factory",
        "avn_free",
        "avn_alloc_utf16",
        "avn_get_last_error",
        "avn_get_host_info",
    ];

    private static MethodInfo[] NamedExports() =>
        typeof(Exports).Assembly.GetTypes()
            .SelectMany(type => type.GetMethods(
                BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static | BindingFlags.DeclaredOnly))
            .Where(method => method.GetCustomAttribute<UnmanagedCallersOnlyAttribute>()?.EntryPoint is not null)
            .ToArray();

    [Fact]
    public void Exports_are_public_static_methods()
    {
        var hidden = NamedExports()
            .Where(method => !method.IsPublic)
            .Select(method => $"{method.DeclaringType}.{method.Name}");
        Assert.Empty(hidden);
    }

    [Fact]
    public void Exports_take_and_return_only_primitives_and_primitive_pointers()
    {
        static bool CSpellable(Type type)
        {
            while (type.IsPointer)
                type = type.GetElementType()!;
            return type == typeof(void) || type.IsPrimitive;
        }

        var unspellable = NamedExports()
            .Where(method => !CSpellable(method.ReturnType)
                || method.GetParameters().Any(parameter => !CSpellable(parameter.ParameterType)))
            .Select(method => $"{method.DeclaringType}.{method.Name}");
        Assert.Empty(unspellable);
    }

    [Fact]
    public void Exports_include_every_entry_point_rustolonia_sys_loads()
    {
        var entryPoints = NamedExports()
            .Select(method => method.GetCustomAttribute<UnmanagedCallersOnlyAttribute>()!.EntryPoint)
            .ToHashSet(StringComparer.Ordinal);
        Assert.All(RequiredByRustoloniaSys, name => Assert.Contains(name, entryPoints));
    }
}
