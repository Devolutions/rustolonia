using System;
using System.Diagnostics.CodeAnalysis;
using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;

[assembly: SupportedOSPlatform("browser")]

namespace Avalonia.Host.Browser;

internal static partial class Program
{
    // Exports are called by the statically linked Rust app, not by managed
    // code, so they must be rooted against trimming for wasm-ld to resolve them.
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(Exports))]
    public static int Main()
    {
        BindExports();
        var result = rustolonia_main();
        if (result < 0)
            Console.Error.WriteLine($"rustolonia_main failed: 0x{result:X8}");
        return result;
    }

    /// <summary>
    /// Binds every export before Rust calls one. The wasm function the SDK
    /// generates for an <c>[UnmanagedCallersOnly(EntryPoint)]</c> method calls
    /// the runtime through a slot that only the interpreter fills, when it
    /// compiles a <c>ldftn</c> of the method. Without AOT the stub's first call
    /// gets the interpreter to fill it; with AOT (<c>RunAOTCompilation</c>) it
    /// finds the compiled wrapper instead and leaves the slot empty, so the call
    /// traps with "null function" (https://github.com/dotnet/runtime/issues/95087).
    /// Mono always interprets a <see cref="DynamicMethod"/>, so one that loads
    /// each export's address fills the slots in both modes.
    /// </summary>
    private static void BindExports()
    {
        var bind = new DynamicMethod(nameof(BindExports), null, null, typeof(Exports), skipVisibility: true);
        var il = bind.GetILGenerator();
        foreach (var export in typeof(Exports).GetMethods(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic))
        {
            if (!export.IsDefined(typeof(UnmanagedCallersOnlyAttribute), inherit: false))
                continue;
            il.Emit(OpCodes.Ldftn, export);
            il.Emit(OpCodes.Pop);
        }
        il.Emit(OpCodes.Ret);
        bind.Invoke(null, null);
    }

    /// <summary>
    /// Entry point of the Rust app linked from rustolonia_app.a. It loads the
    /// static host, builds its UI and calls App::run, which returns once the
    /// browser lifetime is started.
    /// </summary>
    [LibraryImport("rustolonia_app")]
    private static partial int rustolonia_main();
}
