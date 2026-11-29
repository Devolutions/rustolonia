using System;
using System.Diagnostics.CodeAnalysis;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.JavaScript;

namespace Avalonia.Host.NetWasm;

/// <summary>
/// JavaScript entry points of the NetWasm browser host. The page opens the
/// NetWasm module, then calls <see cref="Start"/>, which runs the statically
/// linked Rust app. The other exports back the subset of .NET's browser
/// runtime API that Avalonia's JavaScript uses (see wwwroot/main.mjs).
/// </summary>
internal static unsafe partial class NetWasmEntry
{
    private const string RuntimeModule = "rustolonia.netwasm";

    /// <summary>
    /// Runs the Rust app linked from rustolonia_app.a. It loads the static
    /// host, builds its UI and calls App::run, which returns once the browser
    /// lifetime is started; Avalonia's JavaScript drives the UI from then on.
    /// </summary>
    // Exports are called by the statically linked Rust app, not by managed
    // code, so they must be rooted for the linker to resolve them.
    [DynamicDependency(DynamicallyAccessedMemberTypes.All, typeof(Exports))]
    [JSExport("RustoloniaStart")]
    public static int Start()
    {
        AttachHeap();
        var result = rustolonia_main();
        if (result < 0)
            Console.Error.WriteLine($"rustolonia_main failed: 0x{result:X8}");
        return result;
    }

    /// <summary>
    /// Hands the page a view of the module's linear memory. JavaScript keeps
    /// its buffer and calls this again once growing memory detaches it.
    /// </summary>
    [JSExport("RustoloniaAttachHeap")]
    public static void AttachHeap()
    {
        byte probe = 0;
        AttachHeap(new Span<byte>(&probe, 1));
    }

    /// <summary>
    /// The C library's malloc, which NativeMemory also uses, so memory
    /// JavaScript allocates here can be freed with NativeMemory.Free, as
    /// Avalonia's input queue does.
    /// </summary>
    [JSExport("RustoloniaMalloc")]
    public static int Malloc(int size) => (int)(nint)NativeMemory.Alloc((nuint)size);

    [JSImport("attachHeap", RuntimeModule)]
    private static partial void AttachHeap(Span<byte> view);

    [LibraryImport("rustolonia_app")]
    private static partial int rustolonia_main();
}
