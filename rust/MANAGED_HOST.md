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

The application starts the .NET runtime that `hostfxr` finds: `DOTNET_ROOT`,
the registered install location (`/etc/dotnet/install_location` on Linux and
macOS) or the default one. A .NET installed for one user, such as
`dotnet-install.sh` into `~/.dotnet`, is none of these, and the application
then aborts on its first call into the host without a message. The script
detects this and prints the `DOTNET_ROOT` to export with
`RUSTOLONIA_HOST_LIB`; `-Watch` sets it.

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
rebuild (see [AXAML hot reload](#axaml-hot-reload)), and with `-Watch` so does
most C# (see [.NET Hot Reload](#net-hot-reload)). Otherwise:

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
| `-Watch -Program <exe>` | Run the application under `dotnet watch` with .NET Hot Reload; see below. |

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

The runtime loader compiles with `System.Reflection.Emit`, so only the
managed desktop host includes the reloader and the `Avalonia.Markup.Xaml.Loader`
reference. NativeAOT, Browser, NetWasm, and Android builds leave it out.
Set `RUSTOLONIA_AXAML_HOT_RELOAD=0`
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

## .NET Hot Reload

With `-Watch`, the script runs the application under `dotnet watch` instead of
building once. Each C# change to the host or to the presentation projects is
applied to the running application, which keeps its state, Rust side included.
Build the application first, then:

```powershell
pwsh ./rust/build-managed-host.ps1 -Watch -Manifest ..\my-app\avalonia-app.json `
    -Program ..\my-app\target\debug\my-app.exe
```

`-ProgramArguments` passes arguments to the application. `dotnet watch` builds
the host, starts the application with `RUSTOLONIA_HOST_LIB` pointing at it, and
reports each change:

```text
dotnet watch ⌚ File updated: .\managed\Views\MainWindow.axaml.cs
dotnet watch 🔥 C# and Razor changes applied in 1521ms.
```

A change Hot Reload cannot apply (a "rude edit", such as removing a method or
changing a base class) makes `dotnet watch` rebuild the host and restart
the application. AXAML saves are left to the host's
[AXAML hot reload](#axaml-hot-reload): `dotnet watch` reports "No managed code
changes to apply" and keeps the application running. Stop with Ctrl+C.

How it fits together:

- `dotnet watch` runs the project's `dotnet run` command. The host is a
  library, so the script sets `StartAction=Program` and `StartProgram`, the
  properties a library uses to name the program it runs (Visual Studio uses
  them too). MSBuild reads environment variables as properties, which is how
  the script passes the host's build properties to `dotnet watch`.
- `dotnet watch` delivers changes through an agent it names in
  `DOTNET_STARTUP_HOOKS`, and sets `DOTNET_MODIFIABLE_ASSEMBLIES=debug`. The
  runtime runs startup hooks only before an application's `Main`, which the
  managed host, a component DNNE loads, does not have. The managed host runs
  them itself as soon as it is loaded (`host/Managed/StartupHooks.cs`), and
  the agent connects back to `dotnet watch`.
- Changes apply only to Debug builds, so `-Watch` refuses `-Configuration
  Release`.

- On Linux, `dotnet watch` takes an inotify instance for each directory it
  watches: several hundred across the Avalonia projects, while Linux allows
  128 per user by default. Below 1024, the script has `dotnet watch` poll for
  changes instead (`DOTNET_USE_POLLING_FILE_WATCHER`) and says so. Raise the
  limit to have it notified instead:
  `sudo sysctl fs.inotify.max_user_instances=1024`.

On one Windows x64 workstation, the application started in 25 to 80 seconds
under `dotnet watch` (it loads the whole project graph). The first C# change
then took 40 to 70 seconds to apply, while `dotnet watch` compiled the host's
first delta. Each later change was visible in about 5 to 8 seconds, and
presentation code-behind changes applied in under 2 seconds. Under WSL
(Ubuntu 24.04, polling), the first host C# change took about 100 seconds.

A changed method runs its new body the next time it is called. Code that
already ran, such as a constructor or setup done once at startup, needs the
application or view to run it again.
