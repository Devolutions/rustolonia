# Managed host for the inner dev loop

The .NET core normally ships as a NativeAOT library (`rustolonia_host.dll`,
`librustolonia_host.so`, `librustolonia_host.dylib`). Each change to the host's
C#, or to an application's compiled AXAML, then needs a NativeAOT publish
before a Rust application can load it. The managed host removes that step
during development: the same `Avalonia.Host` project is built as an ordinary
JIT-compiled assembly, and a small native library with the same file name and
exports loads it into the installed .NET runtime.

The managed host is for development only. Applications ship the NativeAOT host,
and CI tests against it.

## How it works

`host/Avalonia.Host.csproj` takes `AvaloniaRustHostRuntime`:

| Value | Output |
| --- | --- |
| `NativeAot` (default) | The NativeAOT shared or static library. |
| `Managed` | `Avalonia.Host.dll` (JIT), its references and `Avalonia.Host.runtimeconfig.json`, plus a native library built by [DNNE](https://github.com/AaronRobinsonMSFT/DNNE). |

DNNE generates a C function for each `[UnmanagedCallersOnly(EntryPoint = ...)]`
method in `host/Exports.cs` and compiles them into a library named like the
NativeAOT host. On the first call, the library starts the .NET runtime through
`hostfxr` with `Avalonia.Host.runtimeconfig.json`, then forwards each call to
the managed method. Everything after the entry points is COM over vtables,
exactly as with NativeAOT. `rustolonia-sys` therefore loads the managed host
like any other host, with the same ABI fingerprint check. Neither the Rust
crates nor the application change.

DNNE only exports public methods whose parameters and return type it can write
in C. The exports therefore take primitives, primitive pointers and `void*`,
and `ManagedHostExportsTests` (in `tests/Avalonia.Host.Tests`) fails when one
does not.

## Use it

Requirements:

- the .NET 10 runtime (the SDK includes it);
- a C compiler for DNNE: MSVC (Visual Studio or Build Tools, found
  automatically) on Windows, `clang` on Linux and macOS.

Build the code-first host and point an application at it:

```powershell
pwsh ./rust/build-managed-host.ps1
$env:RUSTOLONIA_HOST_LIB = '<the path the script prints>'
cargo run --manifest-path rust/Cargo.toml -p rustolonia --example imperative_counter
```

For an application with compiled AXAML, pass its consumer manifest so the host
includes its presentation project and view registry, as `build-app.ps1` does
for the packaged host:

```powershell
pwsh ./rust/build-managed-host.ps1 -Manifest ../my-app/avalonia-app.json
```

The host is then in `<app>/.avalonia/managed-host`. Regenerate the view-model
sources first if the IR changed (`build-app.ps1` does this when it packages).

Then iterate. A saved view's AXAML reloads in the running application with no
rebuild (see [AXAML hot reload](#axaml-hot-reload)). For anything else:

1. Change host C#, or the application's presentation code.
2. Run `build-managed-host.ps1` again with the same arguments. Add `-HostOnly`
   when only `host/` changed, to skip the referenced Avalonia projects.
3. Run the application again. Nothing on the Rust side needs rebuilding unless
   the Rust code changed.

On one Windows x64 workstation, after editing one file in `host/`, the
`-HostOnly` rebuild took about 27 seconds, almost all of it compiling the
host's C# and running its COM source generator. Republishing the NativeAOT
host after the same edit took about three minutes.

Other switches:

| Switch | Effect |
| --- | --- |
| `-Configuration Release` | Build optimized code (default `Debug`). |
| `-DeveloperTools` | Include Avalonia's developer tools (F12), as `build-app.ps1 -DeveloperTools`. |
| `-PresentationProject`, `-ViewRegistryFile` | Compose a presentation without a manifest. |
| `-ArtifactsPath` | Build somewhere else. |

The host is ordinary JIT code, so a .NET debugger attached to the application's
process steps through the host and the presentation with full symbols. In
Visual Studio, attach to the Rust executable with the *Managed (.NET Core)* code
type.

The same `RUSTOLONIA_HOST_LIB` works with `cargo test`, with the parity
probe (`rustolonia-parity --host-lib`), and with any packaged application:
copy the build output directory next to the executable, or set the variable.

## Differences from the NativeAOT host

- **Startup.** The first call starts the runtime, and code is JIT-compiled
  as it is first reached. In the `offscreen` example on one Windows x64
  workstation, the Debug managed host took about 0.5 seconds to start and
  0.4 seconds more for the first frame, against about 0.15 seconds and
  15 milliseconds for the NativeAOT host.
- **Dynamic code works.** Reflection, `System.Reflection.Emit` and trimmed-away
  members work under the JIT, and NativeAOT rejects or removes them. Code that
  works on the managed host can still fail on NativeAOT, so test the NativeAOT
  host before shipping.
- **No analyzers.** The managed build skips Roslyn analyzers, including the
  trimming and AOT analyzers, which make up most of the host's compile time.
  The NativeAOT build still runs them and reports their warnings. Pass
  `-p:RunAnalyzersDuringBuild=true` to `dotnet build` to run them anyway.
- **Desktop only.** Windows, Linux and macOS. The mobile, browser and static
  hosts have no managed variant.
- **One runtime.** A process can host one .NET runtime. Do not load the
  managed host into a process that already runs .NET.

## AXAML hot reload

A managed host built with a presentation project (`-Manifest`, or
`-PresentationProject` and `-ViewRegistryFile`) reloads AXAML while the
application runs, with no rebuild. It watches the `.axaml` files under each
presentation project's directory (except `bin` and `obj`). When one with an
`x:Class` is saved, it loads the file again, with Avalonia's runtime XAML
loader, into every open instance of that class. It reports each reload, or the
error with its line and position, on standard error:

```text
[axaml hot reload] watching D:\src\my-app\managed
[axaml hot reload] Views/MainWindow.axaml: reloaded into 1 MyApp.Views.MainWindow
[axaml hot reload] Views/MainWindow.axaml: XamlTransformException: Unable to resolve type NoSuchControl from namespace https://github.com/avaloniaui Line 47, position 8.
```

The instance is loaded again rather than replaced, so these survive:

- its DataContext, and so the Rust view model and its state;
- what code-behind set up in the constructor, such as attached menus and key
  bindings;
- a window's size and position, and the scroll offsets of its scroll viewers.

When a save fails, the view keeps its previous resources and styles, and the
next good save reloads it.

The runtime loader compiles with `System.Reflection.Emit`, which NativeAOT
disables, so only the managed host includes the reloader and the
`Avalonia.Markup.Xaml.Loader` reference. Set `RUSTOLONIA_AXAML_HOT_RELOAD=0`
to turn it off for a run, or build with `-p:AvaloniaRustAxamlHotReload=false`
to leave it out.

Limits:

- Only files with an `x:Class` (windows, user controls) reload. Resource
  dictionaries, styles and `App.axaml`-level files need a rebuild.
- Code-behind still holds the controls it found before the reload, and
  `x:Name` fields are not assigned again. Rust that kept a control from the
  old tree keeps the old control.
- Changing code-behind, the view-model IR or the generated adapters still
  needs a rebuild of the host.
- Bindings compile as `AvaloniaUseCompiledBindingsByDefault=true` (the
  repository and template setting).

## Next steps

.NET Hot Reload of the host's C# through a debugger is possible on a JIT host,
but not wired up.
