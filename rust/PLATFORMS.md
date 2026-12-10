# Platform hosts

The Rust ABI and generated view-model pipeline are platform-neutral. The
NativeAOT host selects one Avalonia windowing backend at publish time:

| Host platform | Runtime identifiers | Backend | Build entry point |
| --- | --- | --- | --- |
| Windows | `win-x64`, `win-arm64` | Win32 | `build.ps1` |
| Linux | `linux-x64`, `linux-arm64` | X11 | `build.ps1` |
| Linux, fully static | `linux-musl-x64`, `linux-musl-arm64` | X11, software rendering | `build-linux-musl-release-host.sh` |
| Embedded Linux (experimental) | `linux-x64`, `linux-arm64` | DRM/KMS, single view | `build.ps1 -LinuxBackend Drm` |
| macOS | `osx-x64`, `osx-arm64` | Avalonia.Native | `build.ps1` |
| iOS (experimental) | `ios-arm64`, `iossimulator-arm64`, `iossimulator-x64` | Avalonia.iOS | `samples/ios/build.sh` |
| Android | `android-arm64`, `android-x64` | Avalonia.Android (CoreCLR) | `build-android.ps1` (see [Android](#android)) |

`AvaloniaRustHostPlatform` controls the compile-time selection. The shared
host contains the nano-COM ABI, ownership runtime, generated control
projection, and generated view registry. `RustHostPlatform` contains only
backend setup and the Win32 OLE thread scope. The source-built iOS host is not
a shared library: UIKit owns the event loop and a Rust static library supplies
one main view. See the [iOS sample](../samples/ios/README.md) for requirements
and limitations.

The default shared Linux host has a `$ORIGIN` runpath. Consequently
`libSkiaSharp.so` and `libHarfBuzzSharp.so` are resolved beside
`librustolonia_host.so` without requiring a process-wide `LD_LIBRARY_PATH`.

The default shared macOS host publishes against `Avalonia.Native` and loads
`libAvaloniaNative.dylib` from `@loader_path`. `build.ps1`, `package.ps1`,
and `build-app.ps1` generate the native COM headers and invoke the producer's
`xcodebuild` project with an explicit target `ARCHS` and
`CONFIGURATION_BUILD_DIR=Build/Products/Release`, so the generated
`libAvalonia.Native.OSX.dylib` is included by `Avalonia.Native` as
`libAvaloniaNative.dylib` in the NativeAOT publish output.

The opt-in desktop `static-host` feature links the host and project graphics
libraries into the Rust executable. On Linux GNU, macOS, and Windows, system
libraries remain dynamic. Linux musl targets instead select a separate
fully static X11 host; see [static host packaging](PRODUCTIZATION.md#prebuilt-host-tarballs).
The Linux GNU graphics build continues to target the glibc 2.35 baseline.

`build.ps1` publishes the host and runs `cargo test` on the workspace's
default members, which leave out the opt-in Rust core. It requires
the requested architecture to match `RuntimeInformation.OSArchitecture` on
all three operating systems. `regenerate-and-build.ps1` regenerates sources,
builds managed code unless skipped, and runs tests only with `-Test`.

`package.ps1` and `build-app.ps1` build delivery bundles; they do not run the
workspace tests. Both allow cross-architecture packaging on the same OS,
with a warning that the target binary cannot be smoke-launched on the build
runner. Install the requested Rust target and its native linker/toolchain.
Linux cross-builds also require the target `objcopy` (for example,
`aarch64-linux-gnu-objcopy`) and a configured Cargo cross-linker. Cross-OS
packaging is rejected. macOS packages use the requested target architecture
for Xcode even when the build runner has a different architecture.

Bundle construction, signing, SBOM generation, and checksums happen in an
isolated staging directory. Only a completed bundle replaces an existing
empty or Rustolonia-owned destination; a failed build leaves the previous
bundle intact. External consumer manifests must name their
`generatedRegistryFile` **`RustViewRegistry.g.cs`**, in any chosen directory.

Outside pull requests, CI uploads `.tar.gz` bundles rather than raw directories, preserving the hidden
ownership marker and Unix execute permissions. It downloads and extracts the
actual uploaded archives before checking checksums. Native jobs smoke-launch
the extracted sample; cross-build jobs verify checksums and Unix execute
permissions without attempting to execute the target binary. CI also runs
the patched Avalonia table accessibility, column-width, and viewport tests.

## Linux build

Initialize the producer and its dependencies from the Rustolonia root:

```bash
git submodule update --init --recursive
```

Then publish the X11 NativeAOT host and run the complete Rust workspace:

```bash
pwsh ./rust/build.ps1
```

Pass `-Architecture arm64` for native Linux ARM64. The PowerShell entry points
invoke `dotnet` from `PATH`; they do not read a `DOTNET` override. WSL users can
select a local SDK through `PATH` and keep intermediate files on the Linux
filesystem:

```bash
PATH="$HOME/.dotnet:$PATH" \
AVN_DOTNET_ARTIFACTS="$HOME/.cache/avalonia-rust/dotnet-linux-x64" \
CARGO_TARGET_DIR="$HOME/.cache/avalonia-rust/cargo-linux-x64" \
pwsh ./rust/build.ps1
```

The X11 host requires the standard Avalonia Linux runtime libraries, including
X11, fontconfig, and OpenGL/EGL or software-rendering dependencies.

### Fully static Linux executable

The `linux-musl-x64` and `linux-musl-arm64` release hosts are static-only,
use X11 software rendering, and do not load shared libraries. They are separate
from the GNU/glibc and DRM assets. Enable `static-host` and select a Rust musl
target; the `linux-drm` feature is not supported with these hosts. For x64:

```toml
[dependencies]
rustolonia = { version = "=X.Y.Z", default-features = false, features = ["static-host"] }
```

```bash
rustup target add x86_64-unknown-linux-musl
# Install the native musl compiler/linker (for example, musl-tools on Ubuntu).
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=musl-gcc \
RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static" \
cargo build --release --target x86_64-unknown-linux-musl
```

For ARM64, use `aarch64-unknown-linux-musl` and the matching target linker.
Cross-compilation needs an architecture-matching musl toolchain. The target's
static CRT is required and the host build fails if it is disabled. A release
containing the musl archives is required; existing releases do not contain
them. The `relocation-model=static` option avoids a `musl-gcc` static-PIE
wrapper issue that can otherwise introduce a dynamic interpreter; it produces
a non-PIE executable. A linker that supports static PIE can retain PIE instead,
but verify the resulting executable's ELF headers and dependencies.

With the application's own native dependencies also linked statically, the
executable has no ELF interpreter or `DT_NEEDED` entries. It still needs an
accessible X server, usable fonts and fontconfig data, and any resources the
application uses, such as TLS certificate roots or D-Bus services.
Hardware GL and dynamically loaded GTK integrations are unavailable in this
variant. Application dependencies that require loading shared modules at
runtime are not supported by static musl.

#### Alpine dependency updates

The release builder installs current packages from Alpine 3.24's signed
repositories, rather than requesting old APK revisions that Alpine may remove
after a security update. `linux-musl-static-sources.tsv` is the archive/owner
inventory and baseline; the two source-built `xorg-*` libraries remain pinned.
`install-linux-musl-deps.sh` resolves each installed package's exact version,
origin and aports commit from the APK database. It reads (never executes) that
commit's APKBUILD from Alpine's GitHub mirror and verifies the literal package
version and source SHA-512. Unrecognized source naming, missing metadata or
changed checksums without a version change fail closed.

All source archives are downloaded and checksum-checked before the expensive
graphics/host builds. The build-local resolved manifest is passed to X11
building and archive staging through `RUSTOLONIA_MUSL_SOURCE_MANIFEST`.
Staging still checks each archive's installed owner and exact resolved version.
Bundles carry that manifest (including aports commits), archive hashes and
matching upstream notices; their SBOM records the actual installed versions,
not the baseline versions. Builds at different times can therefore consume
different verified Alpine updates; retain the published bundle and its metadata
when reproducing a release.

The regular PR workflow exercises this same dependency installation and source
verification on both x64 and ARM64, without waiting for a full release build.
To run just that preflight in a disposable native Alpine 3.24 container:

```sh
sh rust/install-linux-musl-deps.sh /tmp/resolved-musl-sources.tsv
```

### Embedded Linux: direct DRM/KMS display

The experimental `LinuxDrm` host runs a single fullscreen control tree without
X11 or a Wayland compositor. It targets Linux application processors, not
Cortex-M microcontrollers, bare metal, or RTOS firmware. X11 remains the default.

#### Standalone Rust apps with prebuilt hosts

Enable the `linux-drm` Cargo feature to download the matching DRM host rather
than X11. This requires a **new release containing this feature and its DRM
assets**; existing releases cannot supply them. Replace `vX.Y.Z` below with
that published release tag:

```toml
[dependencies]
rustolonia = { git = "https://github.com/Devolutions/rustolonia", tag = "vX.Y.Z", features = ["linux-drm"] }
```

After crates.io publication, the equivalent is
`rustolonia = { version = "=X.Y.Z", features = ["linux-drm"] }`.
The app can live anywhere, with no Rustolonia checkout, Avalonia submodule,
.NET SDK, or PowerShell. Only the Rust toolchain/linker and device's native
runtime libraries are needed. Build on the device or cross-compile with a
configured Linux GNU target toolchain.

Mount a root control, not a desktop window:

```rust
use rustolonia::{App, Button, TextBlock};

fn main() -> rustolonia::Result<()> {
    App::load_from_env()?.run(|scope| {
        let shutdown = scope.clone();
        let root = Button::new()?
            .content(Some(&TextBlock::new()?.text("Shut down")?))?
            .on_click(scope, move |_| {
                shutdown.shutdown().expect("failed to shut down");
            })?;
        scope.set_main_view(&root)
    })
}
```

`cargo run` stages and loads the prebuilt host with the default
`dev-host-path` feature. Downloads use
`rustolonia-host-X.Y.Z-linux-arm64-drm.tar.gz` (or `linux-x64-drm`), verified
against the release hashes embedded in `rustolonia-sys`. Cache entries are
`<cache>/X.Y.Z/linux-arm64-drm`, separate from desktop Linux. The tarball
manifest also checks `platform = LinuxDrm`; selecting DRM never falls back
to an X11 release. The feature is rejected on non-Linux-GNU targets.

For deployment, set `default-features = false` **on the dependency** while
keeping `features = ["linux-drm"]`, to avoid embedding a development cache
path. For a native ARM64 build of an app named `my_device`:

```bash
RUSTOLONIA_CACHE_DIR="$PWD/.host-cache" cargo build --release
mkdir -p dist
cp target/release/my_device dist/
cp .host-cache/X.Y.Z/linux-arm64-drm/* dist/
./dist/my_device
```

Replace `X.Y.Z` with the dependency's exact release version. Ship the whole
`dist` directory, including native dependencies and notices. No .NET runtime
installation is needed. Native Linux graphics/input dependencies and device
permissions below are still required; prebuilt hosts do not replace the BSP.
Custom compiled AXAML/view-model registries still require a source-built host.

#### Building the host from source

On a native ARM64 Linux build machine or VM:

```bash
sudo apt-get install clang zlib1g-dev libfontconfig1 fonts-dejavu-core \
    libdrm2 libgbm1 libegl1 libgl1-mesa-dri libinput10
pwsh ./avalonia-patches/apply-avalonia-patches.ps1 -AvaloniaRoot ./avalonia-src
dotnet build ./avalonia-src/src/Avalonia.Build.Tasks/Avalonia.Build.Tasks.csproj -c Release
pwsh ./rust/package.ps1 -Rid linux-arm64 -LinuxBackend Drm
./rust/artifacts/linux-arm64-drm/embedded_linux
```

Install the SDK from `global.json`, PowerShell 7, and Rust first. For x64 Linux,
use `-Rid linux-x64`. `build.ps1 -Architecture arm64 -LinuxBackend Drm` publishes
the host and runs workspace tests; add `-RunExamples` to launch the same sample.
`build-app.ps1 -LinuxBackend Drm` builds a compiled-AXAML consumer, but its app
must mount a root control rather than create a desktop window.

The bundled `embedded_linux` example uses `AppScope::set_main_view`, updates a
counter on button clicks, and exits through `AppScope::shutdown`. `App::run`
blocks until shutdown, retaining the control factory and event subscriptions.
SIGINT and SIGTERM request shutdown on the UI dispatcher. Desktop `Window`,
tray, file-picker, clipboard and native-dialog APIs are not promised on this
single-view backend; use in-view UI for appliance navigation and dialogs.

The DRM host accepts these optional environment variables at startup. Invalid
values fail startup rather than silently reverting to defaults:

| Variable | Default | Meaning |
| --- | --- | --- |
| `RUSTOLONIA_DRM_CARD` | Auto-detect | DRM card path, for example `/dev/dri/card0` |
| `RUSTOLONIA_DRM_SCALING` | `1` | Finite positive display scale, using a decimal point |
| `RUSTOLONIA_DRM_ROTATION` | `0` | `0`, `90`, `180`, or `270` degrees |

The process needs access to its DRM card and input devices, and exclusive
control of the display. Configure device permissions/seat access for a dedicated
user (often `video`, `render`, and `input` groups); do not run a desktop compositor
on the same display. Disable the text console cursor on the appliance's display
if it overlays the UI. A deployment service should launch the bundled executable,
restart on failure, and allow time for SIGTERM shutdown.

DRM packages go to `rust/artifacts/<rid>-drm` and default host build artifacts
use a `-drm` suffix, so they do not overwrite X11 bundles. Consumer bundle paths
also receive `-drm`. Explicit `AVN_DOTNET_ARTIFACTS` overrides remain caller-owned.
Release publishing produces separate X11 and DRM host archives for both Linux
architectures. `package-host.ps1 -Rid linux-arm64 -LinuxBackend Drm` builds
the DRM release archive; normal `package.ps1` also includes the sample app.
For Cargo development, set `RUSTOLONIA_HOST_DIR` to the DRM publish directory
at build time and `RUSTOLONIA_HOST_LIB` to its `librustolonia_host.so` at run time,
or ship the DRM host and its native dependencies beside the executable.

Before running Rustolonia on a new image, install `kmscube` and `libdrm-tests`.
Check connectors with `modetest -M <driver> -c`, then run
`kmscube -D /dev/dri/card0`. A DRM device node alone does not establish a working
GBM/EGL rendering path. Software rendering through Mesa llvmpipe can be used
for functional VM coverage; it does not qualify hardware graphics performance.
An ARM64 QEMU `virt` guest with `virtio-gpu-pci` is suitable for this check.
Validate the shipping board/BSP, touch controller, display, and power behavior
on real hardware before claiming device support.

For an already-booted QEMU guest with a 1280x800 VirtIO display, a virtual
absolute pointer, SSH access, and a loopback QMP TCP listener, run the packaged
sample's end-to-end fixture from the QEMU host:

```bash
python3 rust/tests/test-embedded-linux.py \
    --identity /path/to/guest-key --known-hosts /path/to/known_hosts \
    --qmp-port 22274 --bundle /home/tester/rustolonia/rust/artifacts/linux-arm64-drm \
    --output /path/to/test-artifacts
```

The default SSH endpoint is `tester@127.0.0.1:22273`; override `--ssh-host`,
`--ssh-port`, or `--ssh-user` as needed. Provision a known host key first.
The fixture does not install software or boot a VM. It runs without sudo,
captures actual QEMU display frames, clicks the counter and shutdown buttons,
then verifies a fresh process shuts down cleanly on SIGTERM. Keep QMP private:
it provides unauthenticated control over the VM.

## macOS native lifecycle tests

For macOS desktop lifecycle regression coverage, build and stage the host with
`pwsh ./rust/build.ps1 -Architecture arm64` (or `x64` on an Intel runner), then
set `RUSTOLONIA_HOST_LIB` to the published `librustolonia_host.dylib` and
`RUSTOLONIA_HOST_DIR` to its directory. Run
`cargo test --manifest-path rust/Cargo.toml -p rustolonia --test native_host_shutdown -- --ignored`.
The tests launch the host on a child process's main thread, check process-exit
shutdown, and exercise a mounted window with tray icon/menu setup and cleanup.
The tray fixture uses the initialized Avalonia submodule's `Star512.png` test asset.

### macOS background/accessory launches

Call `App::with_macos_background()` before `run` for an Accessory application
that has no Dock icon and does not activate at launch. The app delegate remains
installed, so tray icons, reopen events and termination callbacks keep working.
Use `ShutdownMode::OnExplicitShutdown` to keep a service alive without windows,
and `scope.show_window(&window, false)` for nonactivating overlays/HUDs.

An explicit user open can call `scope.promote_macos_to_foreground()` on the UI
thread, then `scope.show_window(&window, true)`. Promotion is fallible, changes
to Regular policy and activates the application; it does not create a window.
Calls from the startup callback (before the native loop runs) synchronize
Avalonia's native desired policy immediately; the native finish-launching
callback activates only if the desired policy is Regular.
Other platforms return `E_NOTIMPL`; guard these macOS-specific calls in
cross-platform apps. Foreground startup remains the default.

For a strict no-transient-Dock-icon guarantee, use `LSUIElement=true` as the
baseline of the same `.app` bundle for both modes. Ordinary launches still
become Regular through the host's default startup options; background launches
stay Accessory. A conventional bundle can already be Regular when AppKit is
created, before the host's startup options run. Bundle metadata alone is not a
replacement for the per-launch Rust choice.

These APIs require a matching new host/crate release; `v12.1.7` hosts lack the
handwritten slots and are rejected even when their generated-header hash
matches. For source-build validation, set `RUSTOLONIA_HOST_DIR` to the matching
local publish directory at build time and `RUSTOLONIA_HOST_LIB` to its
`librustolonia_host.dylib` at runtime. A git dependency alone does not build a
source host: distributable source builds must build/package that same revision
beside the app (or link its static host). Do not replace published assets or use
an absolute local Cargo path as a shipping dependency.

With those overrides, run
`cargo test --manifest-path rust/Cargo.toml -p rustolonia --test macos_background -- --ignored`.
The isolated agent bundle checks nonactivating startup, Avalonia's application
subclass, a tray and topmost window, rejected off-thread promotion, promotion
both before and after the native loop starts, and default foreground startup.
The promotion-only case does not show an activating window. It restores the
previous frontmost application only if the probe itself is still frontmost,
and removes its temporary bundle.

The popup fixture opens real macOS tooltips and `MenuFlyout`s on two top-levels:
`AppContext::set_overlay_popups(&window, true)` keeps the protected window's
popups embedded, while the normal window continues to use native popups.
AppKit visible-window counts verify that the embedded opens allocate no visible
popup window. Set the policy before opening any popup; changing it does not
migrate an already-open native popup. Nested Avalonia popups use the same host
selection path. System-owned dialogs and native menu-bar/tray menus are outside
this policy.

For ScreenCaptureKit, Jiffshot must still cloak the owner, register its window
number and await every active stream's filter acknowledgement before revealing
it. This policy does not perform capture exclusion or rely on NSWindow sharing
flags. Because embedded popups draw into the excluded owner rather than another
NSWindow, they introduce no separate first-frame exclusion acknowledgement.
Overlay content cannot extend outside the owner's client area; toolbars may
need a larger host layout. Direct first-frame recording assertions remain the
capture application's responsibility.

### Native popup pre-show gate

Compact excluded windows can instead use
`AppContext::set_native_popup_gate(&window, handler)` on macOS. Set this
independently on each protected owner (toolbar, Capture Widget, etc.) before
opening popups. Leave `set_overlay_popups` disabled on those owners.
`NativePopupEvent::Preparing { token, window_number }` arrives on the UI thread
after the native popup exists but before its first show. Return promptly,
resolve its hidden `SCWindow` with `onScreenWindowsOnly: false`, and update
every active stream's filter asynchronously. Only after all filter updates
acknowledge success, post `acknowledge_native_popup(token)` onto the UI thread.
Until then there is no native show, focus transfer, or light-dismiss overlay.
Normal popup size, screen placement and input resume at acknowledgement.

`Closed { token }` invalidates the token. Closed/recreated popups use distinct
tokens; stale and duplicate acknowledgements return `E_INVALIDARG`. Do not
remove the exclusion until in-flight filter operations have completed safely.
Close all owner popups before clearing/replacing the handler. There is no
implicit timeout/reveal on failure. The contract exchanges values only, never
borrowed NSWindow pointers, and applies to nested Avalonia popup owners.
Native menu-bar/tray menus and system dialogs remain outside this policy.

For an auxiliary-application COM bridge, close owner popups (or close the
owner) on the UI thread, process their `Closed` callbacks, then call
`SetNativePopupGate(owner, null)` on that same auxiliary instance before
dropping its COM reference and shutting down the running application.
Clearing while a popup is logically open is rejected. An owned projected
`IAvnWindow` can clear the handler after `Window.close()`: the managed owner
is still retained, although its borrowed NSWindow handle is no longer valid.
Do not use this as permission for native-window operations after closure.
The native auxiliary teardown matrix covers pending/revealed tooltips and
menus with both owner close and application shutdown. All emit one `Closed`
per token before those calls return, and clearing then succeeds. Cancellation
of owner/application closure must still be handled by the caller.
Managed COM wrappers may retain the callback until garbage collection even
after clearing and releasing caller references; callback state must remain
owned by its COM reference count, not freed manually at shutdown. Host loading
is process-lifetime; neither this sequence nor `Closed` permits unloading the
host library or proves a ScreenCaptureKit frame-drain fence.

The v12.1.2 Rust application handler exposes startup only, not the managed
lifetime's `Exit` event. For automatic shutdown, register each protected
owner's public `on_unloaded(scope, callback)` before mounting. Clear that
owner's gate synchronously in the UI-thread callback, not with `post`.
The native fixture verifies popup `Closed` precedes owner `Unloaded` and
null-handler clearing succeeds there for pending/revealed tooltips and menus
with `OnLastWindowClose`, without calling `AppScope.shutdown()`. This is a
per-owner notification, not a global after-all-windows-close hook. Ordinary
managed OS quit follows the same owner-close path in Avalonia; actual OS quit
was not exercised. Forced process termination provides no cleanup guarantee.

The macOS fixture checks hidden-before-ack, real native tooltip/MenuFlyout
show after ack, asynchronous posted acknowledgement, and close/recreation
races. A public ScreenCaptureKit probe confirmed hidden NSWindow discovery on
the development Mac; the capture application must still validate this on its
supported macOS versions and assert first-frame stream pixels. No sharing-flag
capture guarantee is claimed.

Tooltips default to `PlacementMode::Pointer`, using the owner's last pointer
event position (desktop origin if none has arrived). A programmatic
`set_tool_tip_is_open(true)` does not simulate a hover or anchor to the button.
For a deterministic button-anchored tooltip, first call
`set_tool_tip_placement(PlacementMode::Bottom)`. The native placement fixture
compares actual AppKit frames with/without gating after moving an alpha-zero
owner from offscreen, including a dispatcher-posted acknowledgement:
`cargo test --manifest-path rust/Cargo.toml -p rustolonia --test native_host_shutdown native_tooltip_placement -- --ignored --nocapture`.

### Application-wide macOS termination coordination

Optional `IAvnApplication11` can be queried from the running application or
an auxiliary application created through the same loaded host. Install its
handler on the UI thread inside `App::run`, before users can request quit.
This is process/application-wide and does not require a shown window or tray.
Only one application interface can own it. The original v12.1.2 interfaces
and ABI-header fingerprint are unchanged; consumers pinned to those crates
can declare these additional COM types themselves:

| Interface | IID | Methods after IUnknown, in order |
| --- | --- | --- |
| IAvnApplication11 | `6B2E8F10-4C91-4E3A-9A77-1F0C2B3A4DA4` | `SetTerminationHandler(handler*) -> HRESULT`; `CompleteTermination(i64 token, i32 accept) -> HRESULT` |
| IAvnTerminationHandler | `6B2E8F10-4C91-4E3A-9A77-1F0C2B3A4DA5` | `OnRequested(i64 token, i32 flags) -> HRESULT` |

Methods use `extern "system"`/PreserveSig and ordinary IUnknown ownership.
`OnRequested` runs on the UI thread before any native-quit window teardown.
Flags are bitwise: 1 means AppKit/native request, 2 means OS logout/restart/
shutdown reason. Zero means managed lifetime `TryShutdown` (including
automatic shutdown). Return promptly, start idempotent async save/capture
finalization, and post completion to the UI dispatcher. Synchronous completion
inside the callback is rejected: AppKit has not yet received its deferred reply.
Repeated requests reuse the pending token, OR their flags, and notify again.
Deduplicate work by token; a request with upgraded flags is not a new cleanup.
Callback failure is reported through host error diagnostics and remains held.

AppKit receives public `NSTerminateLater`; no windows close until the consumer
acknowledges. `CompleteTermination(token, 0)` cancels and sends
`replyToApplicationShouldTerminate:false` for native requests. A later request
gets a fresh token. `CompleteTermination(token, 1)` accepts: after the caller
has finished cleanup, the host closes managed windows/popups synchronously,
removes coordination, then replies true to AppKit. `Closed`/owner `Unloaded`
callbacks can therefore clear popup gates after cleanup but before
`NSApplicationWillTerminateNotification` and platform disposal. A native
accepted quit may exit without returning from `App::run`; no mandatory cleanup
belongs after that call. Managed acceptance instead unwinds the managed loop.

Unknown/duplicate tokens and accept values other than 0/1 return E_INVALIDARG.
Reconfiguration/removal with a pending or completing request is rejected;
cancel it first, then set a null handler. Retain the same owning I11 reference
through completion and release it afterward, without strong callback-reference
cycles. Managed wrappers can retain the callback until GC; never manually free
its state independently of COM Release. Explicit `AppScope.shutdown()` is a
forced shutdown and intentionally bypasses this coordination. Last-window
automatic shutdown is intercepted only after that window has already closed;
save presentation state in window Closing when this mode is used.

Both the new host and rebuilt `libAvaloniaNative.dylib` must be deployed
together. Installation verifies the companion's additive
`avn_supports_deferred_termination` export and fails on an older companion
rather than accidentally accepting quit. Apply the hash-pinned
`avalonia-termination.patch` before rebuilding producer native code.

The desktop fixture tests managed automatic requests, tray-only native quit,
repeated requests, a real deferred cancel/retry, and cleanup-before-popup/
window/WillTerminate ordering. Its OS case sends a quit AppleEvent with a
logout reason to its own child PID; it does not log out the machine.
ARM64 and Rosetta x86_64 are covered; actual machine logout/restart, Intel
hardware, macOS 13, AppKit's finite OS-termination deadline, and force-kill
cannot be inferred from those results. No UI-thread blocking wait or timeout
that accepts failed cleanup is introduced.

To repeat the discovery probe without requesting new privacy permission:
`swiftc -parse-as-library rust/rustolonia/tests/native_popup_capture_probe.swift -o rust/target/popup-capture-probe`
then run `rust/target/popup-capture-probe`. It exits with code 2 when permission
is absent and code 1 if hidden-window discovery fails.

## Additive outgoing file drags (macOS and Linux X11)

Linux X11 hosts implement the same ABI on top of Avalonia's XDND drag source
(`X11DragSource`): no native companion, retained event or capability probe is
needed, and `DragDrop.DoDragDropAsync` starts from the recorded pointer press.
Windows still returns `E_NOTIMPL`. The rest of this section describes the
macOS-specific parts (retained AppKit event, `libAvaloniaNative.dylib` probe).

The local host optionally implements `IAvnApplication12`, IID
`6B2E8F10-4C91-4E3A-9A77-1F0C2B3A4DA6`. It leaves the published v12.1.2
interfaces and crate pins unchanged. Consumers may declare the following
`extern "system"` vtable slots after `QueryInterface`, `AddRef`, `Release`:

```text
HRESULT SetFileDragHandler(IAvnControl* target, IAvnFileDragHandler* handler);
HRESULT CompleteFileDrag(int64_t token, const uint16_t* fileUrlsJson);
HRESULT CancelFileDrag(int64_t token);
```

`IAvnFileDragHandler`, IID `6B2E8F10-4C91-4E3A-9A77-1F0C2B3A4DA7`, has
these slots after the same three IUnknown slots:

```text
HRESULT OnPreparing(int64_t token);
HRESULT OnCompleted(int64_t token, int32_t effect, HRESULT status);
```

Use owned COM projections and an ordinary reference-counted callback CCW.
An auxiliary application obtained through the public v12.1.2 activation
factory can QI I12; keep it alive and use that same application for the entire
registration/token lifetime. All methods and callbacks run on the UI thread.
The host retains the control, owner and callback while registered. Dropping
the caller's callback reference after successful installation is valid;
clearing a registration is not a synchronous managed-GC destruction fence.
Targets must already be mounted in a Window. Overlapping targets, including
registrations on ancestors/descendants from another auxiliary application,
are rejected. A null handler removes a registration, cancelling a pending
gesture; clearing/replacing during its callback or native drag is rejected.

A genuine AppKit left mouse-down is retained without handling the press.
Below five DIPs of movement, ordinary Button click/capture behavior is
unchanged. Crossing the threshold resets pressed state through Avalonia's
capture-lost path, recaptures the target while preparing, suppresses its click,
and emits `OnPreparing`. Post work/completion rather than mutating UI or
calling the bridge synchronously from callbacks. Return promptly, prepare
edited snapshots on a worker, then post `CompleteFileDrag`. It consumes a
NUL-terminated UTF-16 JSON array of one or more absolute, existing, local file
URLs. It copies the string before returning; no borrowed event/control/native
pointer is exported. Invalid payloads fail synchronously and leave the token
pending for correction or cancellation.

Successful completion submission means accepted, **not dropped**. The host
resolves files, revalidates the gesture after each await, and invokes Avalonia's
outgoing drag with the retained original native event and Copy only. A second
submission while resolving/dragging fails. Release, capture loss, Escape,
detachment or owner closure cancels preparation. Tokens are never reused on
that application; stale, duplicate, callback-reentrant and already-started
operations return `E_INVALIDARG`. `OnCompleted` arrives once per preparing
token: effect 1 is copied, 0 is cancelled/no drop; a negative status is a host
failure. A failing preparing callback cancels with that HRESULT. A native
session is owned by AppKit and cannot be programmatically cancelled with this
ABI; native completion remains authoritative even if its owner closes.
Keep snapshots and the auxiliary application alive until completion. Do not
dispose the host while a native drag is outstanding; finish/cancel through
AppKit and clear registrations first. Forced process exit cannot promise
completion. No move/link effect is offered, so original files are not removed.

The host requires the hash-pinned `avalonia-file-drag.patch` in the native
companion. The no-UI preflight is to load the exact staged
`libAvaloniaNative.dylib` in a dedicated child and call its default-visible C
export `int avn_supports_retained_file_drag_event(void)`, requiring 1. I12 QI
alone cannot identify an old native companion. The companion also exports
UI-thread-only `void* avn_retain_file_drag_event(int windowNumber)`,
`int avn_set_file_drag_event(void* retainedEvent)` and
`void avn_release_file_drag_event(void* retainedEvent)` for the host's scoped
event selection. They are not a consumer drag API; do not change the selected
event while the host is starting a drag.

Build into separate drag-specific artifact directories, not an existing
termination bundle:

```sh
pwsh ./avalonia-patches/apply-avalonia-patches.ps1 -AvaloniaRoot ./avalonia-src
dotnet publish host/Avalonia.Host.csproj -c Release -r osx-arm64 \
  -p:AvaloniaRustHostPlatform=OSX --artifacts-path rust/target/dotnet-drag-osx-arm64
dotnet publish host/Avalonia.Host.csproj -c Release -r osx-x64 \
  -p:AvaloniaRustHostPlatform=OSX --artifacts-path rust/target/dotnet-drag-osx-x64
```

The ignored `file_drag_preserves_clicks_and_rejects_cancelled_gestures`
desktop fixture dispatches self-directed `NSEvent` mouse events after initial
activation, without changing the user's cursor. It covers click preservation,
pending release/cancel/owner-close, callback-reentrant/stale/duplicate operations,
invalid payload retry, delayed two-file preparation and actual AppKit native
session cancellation with Escape, including closing an active session's owner.
A child-only NSView method observer calls the original AppKit implementation
and verifies retained mouse-down, Copy in both dragging contexts, and both file
URLs through an isolated NSPasteboard NSURL reader. This is real native
session/cancellation plus receiving-data coverage, **not** a successful
cross-application drop into Finder or a hardware-pointer gesture. Manual
Finder/other-app successful-drop coverage, native Intel hardware and execution
on macOS 13 remain separate integration checks.

## Android

Android inverts the desktop bootstrap. The Android runtime owns the process,
so the Rust application is a `cdylib` that the host starts, not an executable
that loads the host:

1. The APK's `[Application]` subclass of `RustoloniaAndroidApplication`
   (`host/Android`) sets Avalonia up with `UseAndroid` and replaces
   Avalonia.Android's windowing stub with *logical windows*.
2. It loads `lib<crate>.so` and calls the `rustolonia_android_main` export
   that `rustolonia::android_main!(ui::build)` declares, on the UI thread,
   passing the same in-process `HostExports` function-pointer table the iOS
   host uses (`avn_get_activation_factory`, `avn_free`, `avn_alloc_utf16`,
   `avn_get_last_error`, `avn_get_host_info`; `struct_size`-versioned).
3. `App::from_in_process` (`rustolonia_sys::Host::from_in_process`) applies
   the same ABI fingerprint and allocator checks as `Host::load`. `App::run` calls the same `ui::build`
   the desktop `main.rs` uses, then returns: the activity owns the UI loop,
   and the application stays alive for the process lifetime.

The ABI header and fingerprint are unchanged; `HostExports` is a bootstrap
table, not a COM interface. `host/Android/Avalonia.Host.Android.csproj`
compiles the same shared host sources as the desktop host (assembly identity
`Avalonia.Host`) with `AVN_HOST_ANDROID`; the desktop project is unaffected.

**Runtime.** The APK must use CoreCLR (`<UseMonoRuntime>false</UseMonoRuntime>`,
.NET 10+): the nano-COM ABI relies on `ComWrappers`, which Mono rejects with
`PlatformNotSupportedException`. CoreCLR on Android supports arm64 and x64.

**Windows.** `new Window()` creates a real Avalonia `Window` over a surfaceless
platform impl. Shown windows form a stack presented by the activity:

- the top window's `Content` is moved into the activity (setting it again
  later moves the new content too), with its `DataContext`; its `Title`
  becomes the activity title;
- Back closes the top window while more than one is shown (its `Closing`
  handlers can cancel); closing the last window finishes the activity;
- `AppScope::set_main_view` (`IAvnApplication13`, as in the browser) sets a
  root that is shown whenever no window is; Back and closing a window then
  return to it instead of finishing the activity;
- size, position, owner, topmost, decorations and window state are ignored;
- clipboard, storage pickers, launcher and insets resolve through the
  activity's top level, so they become available once the activity exists.

**Capabilities.** Tray icons, native window handles, topmost/transparency/
capture exclusion, outgoing file drags, deferred termination and the native
popup gate report `E_NOTIMPL` (or "unsupported"), as on desktop hosts without
them. Startup arguments are always empty; desktop `on_activation` never fires.

**Build.** Install the .NET `android` workload, an Android SDK with
`platforms;android-36`, `build-tools`, `platform-tools` and an NDK, and
`rustup target add aarch64-linux-android x86_64-linux-android`. Then:

```pwsh
pwsh ./rust/build-android.ps1 -Abi x86_64 -Install -Launch   # emulator
pwsh ./rust/build-android.ps1                                # arm64-v8a + x86_64 APK
```

`apps/android-hello` is the reference layout: `Cargo.toml` builds
`crate-type = ["cdylib", "rlib"]`, `src/lib.rs` holds `android_main!`,
`src/main.rs` keeps the desktop entry, and `android/` holds the APK project
(`ApplicationId`, theme, `[Application]`/`[Activity]` subclasses and one
`AndroidNativeLibrary` per ABI). Rust `stdout`/`stderr` and panics go to logcat
(`adb logcat -s rustolonia`). `adb shell setprop log.tag.rustolonia DEBUG`
additionally logs every first-chance managed exception, since projected calls
report failures to Rust only as HRESULTs.

**Cargo-only builds (prebuilt host APK).** The managed half of a code-first
app is the same for every app, so it can ship prebuilt, like the desktop host
tarballs. `rust/package-android-host.ps1` builds `host/Android/App`, which is the
Android host with generic `net.devolutions.rustolonia.android.RustoloniaApplication`
and `RustoloniaActivity` classes, into `rustolonia-host-<version>-android.apk`
(+ `.sha256`). Releases publish it beside the desktop and iOS host tarballs and
pin its SHA-256 in `rustolonia-sys`'s `host-checksums.txt`.
`cargo rustolonia-apk` (`rust/rustolonia-apk`) then needs only Cargo, the NDK
and the Rust targets, with no .NET SDK, Android workload or JDK:

```toml
# Cargo.toml: [lib] crate-type = ["cdylib", "rlib"], plus
[package.metadata.rustolonia.android]
package = "com.example.my_app"   # required
label = "My App"                 # default: crate name
version-code = 1                 # default: 1
version-name = "1.0"             # default: crate version
```

```pwsh
cargo install --git https://github.com/Devolutions/rustolonia --tag vX.Y.Z rustolonia-apk
cargo rustolonia-apk --launch
```

Without `--host-apk`, the tool runs `cargo metadata` on the app, takes the
version of the `rustolonia-sys` it resolves, and uses
`rustolonia-host-<that version>-android.apk` from the matching GitHub release.
The download is checked against that crate's `host-checksums.txt` before it is
used or cached (in the same cache as the desktop hosts,
`<cache dir>/rustolonia/host/<version>/android/`), and a cached copy is
re-checked on every build, so the host always matches the app's bindings,
whichever version of the tool runs. The `rustolonia-sys` variables apply:
`RUSTOLONIA_HOST_BASE_URL` (a mirror, including `file://`),
`RUSTOLONIA_HOST_CHECKSUMS` (the checksum list for that mirror; the tool
resolves a relative path against its working directory),
`RUSTOLONIA_CACHE_DIR`, and `CARGO_NET_OFFLINE` (cache only). A release without
an Android host fails with an explicit error. `--host-apk <apk>` or
`RUSTOLONIA_ANDROID_HOST_APK` instead use a local host as is, for example one
built from a source checkout with `rust/package-android-host.ps1`.

The tool cross-compiles the `cdylib` per ABI with the NDK clang linker. It then
copies the host APK, dropping ABIs without a Rust library, adds
`lib/<abi>/lib<crate>.so`, and rewrites the binary `AndroidManifest.xml`: every
string equal to or starting with the host package
`net.devolutions.rustolonia.hostapp.` (the package, its permission and both
provider authorities, so several apps install side by side), the version, the
labels and the `net.devolutions.rustolonia.library` meta-data the host reads
to find the library. Finally it aligns the archive (16 KiB for stored `.so`
files, 4 bytes for other stored files) and signs it with APK Signature Scheme
v2 (ECDSA P-256). The default identity is a persistent self-signed debug key in
`~/.rustolonia/android`; `--key`/`--cert` take a PKCS#8 key and DER
certificate for release signing. `.NET for Android` also writes the host
package name into its generated `libxamarin-app.so`; the renamed apps run
regardless (it is only used by Fast Deployment, which embedded APKs do not use).

Verified on the emulator, with `dotnet` removed from `PATH`: `android-hello`
packaged from the release artifact passes `apksigner verify` (v2) and
`zipalign -c -P 16 4`, renders, runs its click handler, and installs and runs
next to a second copy under another package. The release workflow builds the
host APK on Linux and packages `android-hello` from it through the download
and checksum path, with a `dotnet` shim on `PATH` that fails if anything runs
it, then checks the result with `zipalign -c` and `apksigner verify`. Not yet
done: custom icons and themes (these need resources compiled with aapt2), AAB
output for Play, and v3 key rotation.
Compiled AXAML and Rust view-model apps still need a C# APK project, as they
need their own host on desktop.

**Verified.** The `android-hello` Release APK (arm64-v8a + x86_64, 55 MB)
launched on an API 36 x86_64 emulator, rendered the Rust-built window, ran
the Rust click handler on tap, and exited cleanly on Back. Not yet covered:
physical arm64 devices, clipboard and pickers at run time, multiple windows,
compiled AXAML / Rust view-model apps (`build-app.ps1`), NativeAOT for
Android, and CI.

## Prebuilt host platform floors

Release tarballs (`rust/package-host.ps1`) define the minimum OS a published
`rustolonia-sys` supports:

| RID | Build environment | Floor |
| --- | --- | --- |
| `win-x64`, `win-arm64` | `windows-latest` / `windows-11-arm` runners | Windows 10 1607 / Server 2016 (.NET 10 support floor) |
| `linux-x64`, `linux-arm64` | `ubuntu-22.04` / `ubuntu-22.04-arm` runners | glibc 2.35 |
| `linux-musl-x64`, `linux-musl-arm64` | Alpine 3.24 on the matching architecture | Linux and X11; no glibc dependency |
| `osx-x64`, `osx-arm64` | `macos-14` (Apple silicon) runners for both; osx-x64 is cross-built and smoke-tested under Rosetta 2; `MACOSX_DEPLOYMENT_TARGET=12.0` | macOS 12 |

Desktop hosts need an X11 display (XWayland works) and usable fonts. GNU
hosts additionally need the X11 client libraries (`libX11`, `libICE`, `libSM`)
and fontconfig at runtime; the static musl variant links these libraries.
Desktop hosts (`win-*`, `osx-*`, GNU `linux-*`) enable full .NET globalization
by default so `CultureInfo` and controls such as `NumericUpDown` and
`DatePicker` honor locale formatting (`AppContext::set_culture`); the static
`linux-musl`, `iOS`, and browser hosts default to `InvariantGlobalization=true`
(override desktop/musl builds with `-p:AvaloniaRustInvariantGlobalization=...`)
and return `E_NOTIMPL` from `AppContext::set_culture`.
DRM variants retain the GNU glibc floor, but use the graphics/input
dependencies and permissions described in the
[embedded Linux section](#embedded-linux-direct-drmkms-display), not X11.

## Cross-platform gate result

The generated `rust_vm_axaml` application was published and launched through
the Linux X11 NativeAOT host under WSLg. The same generated Rust model and
managed AXAML presentation handled:

- two-way model text editing
- synchronous command dispatch
- observable collection insertion
- Rust worker-thread status publication
- normal window shutdown

No platform-specific ABI or generated model code was added. The tested
`linux-x64` host is 21.8 MB, plus 11.2 MB for Skia and 2.8 MB for HarfBuzz.
The corresponding `win-x64` host is approximately 20 MB before its two native
rendering dependencies.

The sample interaction performs six calls for initial attachment/state and
twelve calls for the edit, increment, add, and async-save flow. Platform
selection does not add boundary calls. Its application schema is 72 lines and
generates 216 lines of Rust model API, managed adapter, and host registry.

**Decision:** Rust-owned view models with managed compiled AXAML remain the
recommended full-application architecture. The platform gate no longer blocks
model work. Code-first control projection should still expand only when either
application mode demonstrates a concrete missing capability.

## Desktop file integration (stage 29)

Pickers, incoming file drag-and-drop and "open with" activation are
platform-neutral: they use `TopLevel.StorageProvider`, the `DragDrop` routed
events and the desktop lifetime, so one Rust API covers all three hosts and no
platform dialog code was added. Design and rules are in
[DESKTOP_FILES.md](DESKTOP_FILES.md); what differs per host is only what the
platform itself supports:

| Capability | Windows (Win32) | Linux (X11) | macOS (Avalonia.Native) |
| --- | --- | --- | --- |
| Open / folder / save pickers | yes | yes | yes |
| Folder multi-select | reported by `StorageCapabilities`; honoured where the platform picker supports it |||
| File type filters | glob patterns | glob patterns and MIME types | uniform type identifiers |
| Incoming file drop | yes | yes | yes |
| Outgoing file drag (`IAvnApplication12`) | no | yes | yes |
| Startup "open with" | command line | command line | command line |
| Later activation (`on_activation`) | not raised | not raised | `Files`, `OpenUri`, `Reopen` |
| Local path for every item | usually | usually | not guaranteed (security-scoped items) |

Consumers always get a URI; `StorageItem::local_path()` is optional by design
and must not be assumed. Where a host has no activation feature the
subscription stays valid and never fires, so no consumer needs a platform
branch.

**Decision:** desktop file integration ships as platform-neutral
`IAvnApplication` slots rather than per-platform host methods. Drag-effect
negotiation stays a conservative, subscription-time declaration instead of a
synchronous Rust callback, because calling an external consumer from inside a
platform drag loop is not safe. File type associations are packaging metadata
(template snippets), not application code; MSIX and platform installers remain
out of scope.

## In memory (no window)

The Rust core can draw a small UI tree into memory for an embedder that has
no window of its own to give it: a remote desktop server drawing its own
chrome, an overlay, a test. `rustolonia_core::offscreen::OffscreenView` is a
`Window` node with a size in device pixels and a scale factor; the embedder
renders it into its own buffer, feeds it input and changes the tree between
renders. No .NET host, window or OS compositor is involved.

```toml
[dependencies]
# Without the default `windowing` feature: no winit, softbuffer, AccessKit
# adapter, tray icon or system clipboard is linked.
rustolonia-core = { git = "https://github.com/Devolutions/rustolonia", default-features = false }
rustolonia-theme-fluent = { git = "https://github.com/Devolutions/rustolonia" }
```

```rust
use rustolonia_core::offscreen::{key, OffscreenView, PointerButton};
use rustolonia_core::{props::p, tree::with_ui, Value};

with_ui(rustolonia_theme_fluent::install);
let mut view = OffscreenView::from_xaml(TOOLBAR_AXAML, 1920, 72, 1.5)?;
let address = view.find("Address").unwrap();
view.on_click(view.find("Reload").unwrap(), || reload());

// Each turn of the embedder's loop:
view.pointer_move(x, y);                                   // device pixels
view.pointer_button(x, y, PointerButton::Left, true);
view.key_down(key::ENTER, None);
with_ui(|ui| ui.set(address, p::TEXT, Value::from(url))); // bound state
let damage = view.render(&mut frame[offset..], stride);   // BGRA, top-down
for rect in damage { send(rect) }                          // only what changed
```

| Need | API |
| --- | --- |
| A view of a size and scale | `OffscreenView::new(node, width, height, scale)`, `from_xaml`; `resize` |
| Render | `render(&mut [u8], stride)`: BGRA rows from the top, premultiplied, opaque unless the window's background is transparent; `snapshot` draws the whole view into another buffer without disturbing `render`'s damage tracking |
| What changed | `render`'s result: the rectangles whose pixels differ from the last render, merged into their bounding box past `set_max_damage_rects` (32); the whole view after `new`, `resize` and `invalidate` |
| Cheap when idle | `update`/`needs_render`: `render` draws nothing and returns no rectangles when nothing drawn changed |
| Pointer | `pointer_move`, `pointer_button` (double clicks are counted), `pointer_wheel`, `pointer_leave` |
| Keyboard | `set_modifiers`, `key_down(key, text)` (true when the view used the key), `key_up`, `text_input`; `key::*` and `key::from_name` give Avalonia `Key` values |
| State | `is_pointer_over`, `is_pressed`, `is_focused`, `focused`, `focus`, `hit_test`, `cursor` (an Avalonia cursor name) |
| Callbacks | `on_click(node, f)`, `on_event(node, "TextChanged", f)`; handlers run outside the UI borrow and may change the tree |
| Activation | `set_active(false)` when the embedder loses focus: popups close and focus visuals follow |
| Scheduling | `offscreen::next_wakeup()` (caret blink, tooltips, animations, posted work); `offscreen::set_waker` for work posted from other threads |

Coordinates are device pixels; layout runs in device-independent pixels
(`size()` is the pixel size divided by the scale). Changing the scale with
`resize` lays the view out again and re-renders text for the new scale.

`render` settles the UI first (posted work, due timers, animations,
bindings, styles, layout), then draws only if something it shows changed.
It diffs the new frame against the previous one in 16-pixel tiles and
tightens each rectangle to the pixels that differ, so the damage is exact:
a hover reports the button, a caret blink the caret. It writes only those
rectangles, so the target must keep what the previous render left; call
`invalidate` if it did not. On a 1920x48 toolbar (release build, one core),
a change such as a hover or a new status text takes about 0.35 ms to
render and diff, and an unchanged view about 1 µs; at 2880x72 (scale 1.5)
a change takes about 0.75 ms. The first render, which installs the theme and
loads fonts, takes about 35 ms. `cargo run --release -p rustolonia-core
--no-default-features --example offscreen` measures this.

### Rules

- The UI arena is per thread: create, drive and drop views on one thread.
  `platform::post` from other threads runs in the next `update` or `render`.
- Several views may share the thread; each tracks its own damage. Hover,
  pointer capture and keyboard modifiers are per thread, as they are for the
  windows of one application.
- Text uses the system fonts (cosmic-text's font database), Segoe UI first.
  Load an application font with `text::load_font_data` before the first
  render to get the same text everywhere.
- Without `windowing`, the clipboard stays in the process unless the
  embedder installs one with `platform::set_clipboard`;
  `platform::set_system_theme_variant` chooses light or dark; popups
  (tooltips, flyouts, drop-downs) draw inside the view and are clipped to it;
  `Window`s other than views are never shown; and links are not opened.
- With `windowing`, views work beside native windows on the event loop's
  thread.

### Either core, through the host ABI

An application written against `rustolonia` draws in memory the same way on
both cores. `App::start_offscreen` sets the host up on the calling thread,
which becomes the UI thread, and returns at once: no window, lifetime or
message loop. `OffscreenSession::create_view` then draws a control built
with the usual code-first API into the caller's BGRA buffers
(`rustolonia::offscreen::OffscreenView`: `render`, `snapshot`, `invalidate`,
`resize`, `pointer_move`, `pointer_button`, `pointer_leave`, `hit_test`,
`find`, `focus`, `update`).

```rust
let session = rustolonia::App::load_from_env()?.start_offscreen()?;
let view = session.create_view(&root, 1920, 72, 1.5)?;
let damage = view.render(&mut frame, stride)?; // only what changed
```

| | Rust core (`rust-core`) | .NET core (desktop host) |
| --- | --- | --- |
| Drawn by | `rustolonia_core::offscreen` in process | Avalonia's headless platform and compositor (Skia) |
| Damage | the pixels that changed | 16-pixel tiles that changed |
| Text | grayscale antialiasing | subpixel (ClearType-style) antialiasing |
| Idle | renders report nothing | renders report nothing |

Both cores serve `IAvnApplication::StartOffscreen`, `CreateOffscreenView`
and `IAvnOffscreenView`; mobile and browser .NET hosts return `E_NOTIMPL`.
`cargo run -p rustolonia --example offscreen` (the .NET core) and the same
with `--no-default-features --features rust-core` draw the same tree.

## Rust core renderers: tiny-skia and Skia

The Rust core draws with [tiny-skia](https://github.com/linebender/tiny-skia)
on the CPU. With the `skia` feature it can also draw with Skia, through the C
ABI of NSkia's `libnskia` (Avalonia.NSkia),
which Avalonia's own Skia renderer is built on. Both renderers implement
`canvas::Canvas`; `render` describes each frame to whichever is selected.

The features decide which renderers are built in; a list chosen at run time
decides which one draws. The names are the same in both places:

| Renderer | Draws | Built in |
| --- | --- | --- |
| `software` | tiny-skia on the CPU | always |
| `skia-cpu` | Skia on the CPU | feature `skia`, on the targets with a static `libnskia` |
| `skia-gpu` | Skia on the GPU through OpenGL (WGL, CGL, EGL), in windows | feature `skia` with `windowing`, on Windows, macOS and Linux glibc |

The `rustolonia` and `rustolonia-host` crates forward `skia`; in `rustolonia`
it selects the Rust core. `wgpu-present` (formerly `gpu`) is separate: it
presents frames drawn on the CPU through a wgpu swapchain instead of
softbuffer, and does not change which renderer draws them.

### Choosing a renderer at run time

The core draws with the first available renderer of an ordered list:

- `RUSTOLONIA_RENDERER`, if set: names separated by commas, such as
  `skia-gpu,software`. `skia` stands for `skia-gpu,skia-cpu`, and `auto`
  for the default list. `tiny-skia` is also `software`.
- Otherwise the list the application set with `App::with_renderers`
  (`rustolonia::Renderer`), which reaches the host through
  `IAvnApplication::SetRenderers`, or `renderer::set_renderers` in the core.
- Otherwise `skia-gpu,skia-cpu,software`: the best renderer built in.

The list is fixed when the application starts (or the first frame is
drawn). Renderers that are not built in are skipped, and the first one
skipped is logged. A window draws with the first entry; when that is
`skia-gpu` and the window gets no OpenGL context, or loses it, the window
draws with the next CPU entry from then on, and the core logs why.
Offscreen views, pixmaps, and transparent and popup windows (presented as
layered windows) draw with the first CPU entry, or with Skia on the CPU when
the list has only `skia-gpu`.

A list with no available renderer is an error: the application does not
start. So `RUSTOLONIA_RENDERER=skia` fails where Skia is not built in, where
`skia,software` falls back to tiny-skia. `Renderer::active()` (in the core,
`renderer::active()`) reports the renderer of the last frame, and
`Renderer::unavailable_reason()` why one is not built in.

The .NET core takes the same list, through the same ABI member and
variable, and maps it to Avalonia's rendering modes. Avalonia always draws
with Skia, so `software` and `skia-cpu` both select its software mode:

| Host | `skia-gpu` | `software`, `skia-cpu` |
| --- | --- | --- |
| Windows | `AngleEgl`, then `Wgl` | `Software` |
| X11 | `Glx`, then `Egl` (none on the static musl host) | `Software` |
| macOS | `Metal`, then `OpenGl` | `Software` |

Without a list, Avalonia's defaults stay. The browser, iOS, Android and
direct-display (DRM) hosts take no list: `SetRenderers` returns
`E_NOTIMPL`, and `Renderer::unavailable_reason` says so.

### Linking libnskia

`libnskia` is linked statically into the application, with the Skia libraries
merged into it, so nothing ships beside the executable. Rustolonia builds it
for these targets; on every other target (Linux musl, iOS, Android, browser)
the `skia` feature compiles to tiny-skia alone:

| RID | Target | Links besides libnskia |
| --- | --- | --- |
| `win-x64`, `win-arm64` | `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc` | system DLLs (Direct3D 12, DirectWrite, OpenGL) |
| `linux-x64`, `linux-arm64` | `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | `libfontconfig.so.1`, libstdc++; glibc 2.31 or later |
| `osx-x64`, `osx-arm64` | `x86_64-apple-darwin`, `aarch64-apple-darwin` | libc++ and system frameworks; macOS 11 or later |

On Windows the library is built with the static C runtime (`/MT`), like the
static host, so the application must be too:

```toml
# .cargo/config.toml
[target.'cfg(all(windows, target_env = "msvc"))']
rustflags = ["-C", "target-feature=+crt-static"]
```

`rustolonia-nskia-sys`'s build script finds the library of the target in this
order, and checks that it matches the vendored bindings when the core first
picks a renderer:

1. `NSKIA_NATIVE_DIR`: a directory with the library and its `nskia-link.txt`,
   as `rust/static-deps/nskia/build-nskia.ps1` writes it.
2. The cache (`RUSTOLONIA_CACHE_DIR/nskia`, else the user cache directory).
3. A download of `rustolonia-nskia-<version>-<rid>.tar.gz` from the
   Rustolonia release of the crate's version, verified against the crate's
   `nskia-checksums.txt`. `RUSTOLONIA_NO_DOWNLOAD=1` and offline Cargo refuse to
   download; `RUSTOLONIA_NSKIA_BASE_URL` and `RUSTOLONIA_NSKIA_CHECKSUMS` point
   at another server and its checksums.

A version whose release ships no libnskia (a version in development) builds
with a warning and renders with tiny-skia.

If the linked `libnskia` does not match the bindings, the Skia renderers are
not available, and the list moves on to the next entry.

The renderers draw the same shapes, colours and clips; anti-aliasing, blur
and glyph rasterization differ slightly. Skia draws rotated and skewed text
under its transform, where tiny-skia draws it upright at the transformed
origin. Both set a variable font's weight axis to the weight the text layout
chose. A GPU window keeps the textures of the images it draws, uploading
each image once rather than every frame, and drops a texture once its image
is no longer used.

`tests/renderers.rs` renders the same view with both and compares them
(`canvas::with_backend` draws one thread's pixmaps with a given canvas); set
`RUSTOLONIA_RENDERER=skia` to fail, rather than skip, when Skia is not
available. The `skia_window` example opens a window on the GPU, reads a frame
back and reports the renderer that drew it:

```powershell
pwsh ./rust/static-deps/nskia/build-nskia.ps1 -Rid win-x64 -Generate
$env:NSKIA_NATIVE_DIR = "$PWD\rust\target\nskia\win-x64"
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo test -p rustolonia-core --features skia --test renderers
cargo run -p rustolonia-core --features skia --example skia_window -- 3
```

`-Generate` runs NSkia's binding generator, which needs Linux (on Windows, use
WSL with Docker, or a `native/generated` directory from CI's `nskia-generated`
artifact).

### Where NSkia comes from

The `avalonia-nskia` submodule pins
[Avalonia.NSkia](https://github.com/AvaloniaUI/Avalonia.NSkia), as
`avalonia-src` pins Avalonia; `nskia-patches/` adds the Rust bindings
generator and the static library build, and `rust/release-manifest.json`
(`nskia`) records the pin and the patch hashes. CI's `build-nskia.yml` builds
the six libraries as the `nskia` static-deps component (an immutable
`native-nskia-<hash>` release reused until the pin, a patch or the recipe
changes), and each Rustolonia release ships them as
`rustolonia-nskia-<version>-<rid>.tar.gz`. See
[nskia-patches/README.md](../nskia-patches/README.md).

`rust/rustolonia-nskia-sys` holds NSkia's raw Rust bindings, vendored with
only the `core` and `ganesh` modules and published with the other crates; its
`build.rs`, `build_support/` and `nskia-checksums.txt` are Rustolonia's. To
update the bindings, generate them in the patched submodule
(`./build.sh GenerateBindings`, on Linux), then run
`pwsh ./rust/sync-nskia.ps1`; CI checks the vendored crate with
`pwsh ./rust/sync-nskia.ps1 -Check`.

## Browser (WebAssembly)

Avalonia runs in the browser on the .NET WebAssembly runtime (Mono), and so
does Rustolonia. Browser hosting inverts the desktop architecture:

| | Desktop | Browser |
| --- | --- | --- |
| Process owner | the Rust executable | the .NET WebAssembly runtime |
| Host | NativeAOT `Avalonia.Host` shared library, loaded with `libloading` | `host/Browser/Avalonia.Host.Browser.csproj`, a `Microsoft.NET.Sdk.WebAssembly` app |
| Rust app | executable | `wasm32-unknown-emscripten` **staticlib** linked into `dotnet.native.wasm` |
| Entry point | Rust `main` | the host's `Main` calls the Rust `extern "C" fn rustolonia_main()` |
| Host exports | resolved with `dlsym` | resolved statically by `wasm-ld` (`Host::load_static`) |
| Lifetime | classic desktop, `App::run` blocks | single view in `<div id="out">`, `App::run` returns once started |

### Requirements

- `rustup target add wasm32-unknown-emscripten`
- the .NET 10 SDK with the `wasm-tools` workload
  (`dotnet workload install wasm-tools`); it brings the Emscripten SDK and
  `llvm-objcopy` used below
- network access on the first build: Avalonia.Browser bundles its JavaScript
  modules (`avalonia.js`) with Bun, which it runs through `dnx` from NuGet

### Build and run

```powershell
pwsh rust/build-browser.ps1 -Serve            # the bundled counter sample
pwsh rust/build-browser.ps1 -Package my-app   # any staticlib crate in the workspace
```

The script:

1. builds the crate for `wasm32-unknown-emscripten` with `panic = "abort"`,
   because Rust's default unwinding uses wasm exception handling that the
   .NET runtime's Emscripten link does not enable;
2. removes the `target_features` section from the archive with
   `llvm-objcopy`, because recent Rust toolchains record feature names that
   the .NET runtime's Emscripten 3.1.56 tools do not know, writing
   `rust/target/browser/rustolonia_app.a` (the host's glue objects declare
   the bulk-memory feature Rust's std needs; see
   [Prebuilt browser host](#prebuilt-browser-host));
3. restores Avalonia.Browser.BuildTasks and bundles Avalonia.Browser's
   JavaScript modules (`BunRunBuild`);
4. publishes the browser host with `NativeFileReference` to the archive into
   `rust/target/browser/publish/wwwroot`, which any static file server can
   serve. `-Serve` starts `python3 -m http.server` on `-Port` (default 8080).

`-DotnetArgs` forwards extra arguments (for example `-p:RestoreConfigFile=...`)
to the `dotnet` invocations. The host project accepts
`-p:RustoloniaBrowserApp=<path to rustolonia_app.a>` directly; the archive
file name must be `rustolonia_app.a` because the host imports
`rustolonia_main` from the `rustolonia_app` module.

By default the .NET code runs on Mono's interpreter.
`-DotnetArgs '-p:RunAOTCompilation=true'` compiles it to WebAssembly instead.
That code usually runs faster, but the site is about twice as large (see
[Size](#size)). Under AOT, Mono
binds an `[UnmanagedCallersOnly(EntryPoint)]` export only after interpreted
code has loaded its address
([dotnet/runtime#95087](https://github.com/dotnet/runtime/issues/95087)), so
the host's `Program.BindExports` does that in a `DynamicMethod` before Rust
runs.

### Application shape

A browser app is a `staticlib` crate exporting `rustolonia_main`. It shows its
UI with `AppScope::set_main_view` instead of a window:

```rust
#[no_mangle]
pub extern "C" fn rustolonia_main() -> i32 {
    match App::load_from_env().and_then(|app| app.run(build_ui)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

fn build_ui(scope: &AppScope) -> Result<()> {
    let root = StackPanel::new()?;
    // ... build controls and subscribe to events ...
    scope.set_main_view(&root)
}
```

`set_main_view` is an `IAvnApplication` slot, which is outside the generated
ABI header and fingerprint. It returns `E_NOTIMPL` on desktop hosts, whose
lifetime has no main view. On the browser `App::run` returns as soon as the single-view lifetime has
started, so the startup callback runs later on the page's event loop. The
control factory, the application scope (and every subscription it retains)
and the host stay alive for the lifetime of the page. See
`rust/browser-sample` for a complete example.

### COM interop on the browser runtime

The host and interop assemblies use source-generated COM
(`[GeneratedComInterface]`, `[GeneratedComClass]`, `ComWrappers`), which the
.NET WebAssembly runtime does not support. For the browser target framework,
`build/BrowserCom.targets` compiles shadow copies of the
`System.Runtime.InteropServices.Marshalling` types that the generator targets
(`interop/Avalonia.Rust.BrowserCom/Shadow`) and references
`Avalonia.Rust.BrowserCom`, a small COM runtime that builds the managed object
wrappers and native object proxies from the generator's own vtables. A build-time
generator adapts the .NET SDK's COM source generator and emits the proxy types,
interface registrations and class registrations ahead of time. The deployed COM
shim does not emit types, scan assemblies or discover attributes at runtime.
The generator loads the SDK generator in the compiler process, isolating its
interop helper assemblies from other analyzers and reference-pack versions
while sharing the compiler's Roslyn types. That build-time reflection is not
part of the browser app.

The ABI seen by Rust is identical on both platforms. Casts between interfaces
continue to follow `QueryInterface`. The generator groups interfaces whose
names differ only by a trailing number into a family and emits a proxy for each
possible combination of supported interfaces in it, which has an exponential
build-time and size cost (a 13-interface family needs 8,191 proxy types);
families are limited to 12 interfaces and produce a build error beyond that
limit. Interfaces are unversioned (see
[COMPATIBILITY.md](COMPATIBILITY.md#native-abi)), so every family is a single
interface with a single proxy; this cost is one more reason never to add a
numbered successor interface. Interfaces only managed code implements, such as
`IAvnApplication`, are listed in `BrowserComHostOnlyFamilies`
(`host/Browser/Avalonia.Host.Browser.csproj`): their objects return to managed
code as CCWs and unwrap, so they get no proxy type and wrapping a native object
of such an interface throws. Projects that implement
or consume Rustolonia COM interfaces must multi-target
`$(AvsCurrentBrowserTargetFramework)` and import `BrowserCom.targets`, so their
registrations and all referenced interface families are available at build time.
Families split across assemblies that are not referenced by the browser host
cannot be combined dynamically.

Removing runtime reflection from this shim does not make browser NativeAOT a
supported .NET target. The current browser host still uses Mono WebAssembly
and requires the .NET SDK and `wasm-tools` to build; apps can instead use the
prebuilt host below.

### Prebuilt browser host

The Rust app is linked into the runtime's `dotnet.native.wasm` by Emscripten,
so the browser host cannot ship as a finished binary like the desktop hosts.
Releases ship it as a relink kit instead, like the iOS host:
`rustolonia-host-<version>-browser-wasm.tar.gz`, pinned in `rustolonia-sys`'s
`host-checksums.txt`. Code-first apps then build with Cargo and the Emscripten
SDK alone; see [samples/browser-standalone](../samples/browser-standalone/README.md).

`rust/package-browser-host.ps1` publishes `host/Browser` once with
`browser-sample` as a stand-in app. The project's `RustoloniaBrowserKitCapture`
hook records that publish's exact Emscripten link: the response files, the
feature switches the runtime's JavaScript library reads from emcc's
environment (`WASM_ENABLE_SIMD`, `WASM_ENABLE_EH`, ...), and the post-link
`wasm-opt` flags. The kit contains:

| Path | Contents |
| --- | --- |
| `site/` | the published site (managed assemblies, `dotnet.js` with its boot configuration, Avalonia's JavaScript) without `dotnet.native.*` |
| `link/NN-<name>` | every link input: the .NET runtime archives, the generated interop objects (`pinvoke.o`, `driver.o`, ...), SkiaSharp/HarfBuzz and the runtime's JavaScript libraries |
| `link/emcc.rsp` | the recorded link, with `@KIT@`, `@APP@` and `@OUT@` placeholders |
| `build-site.py` | the consumer link step |
| `host-manifest.json` | version, ABI fingerprint, Emscripten and .NET runtime versions, link settings, and the SHA-256 of every file |

`build-site.py <staticlib> <out> <version> <abi>` checks the inventory, the
version and ABI fingerprint, and that `emcc` is the recorded Emscripten version
(3.1.56 for .NET 10). It strips the Rust archive's `target_features` section
with emsdk's `llvm-objcopy`, runs `emcc` with the recorded response file and
environment, then the recorded `wasm-opt` pass. It copies the site, writes the
relinked `dotnet.native.<fingerprint>.wasm`/`.js` and updates the boot
configuration embedded in `_framework/dotnet.js`: the native file names, the
wasm's integrity hash and the resource-set hash, because the runtime fetches
`dotnet.native.wasm` with `force-cache`. Fresh `.gz` copies replace the stale
precompressed files of those three; the rest keep their `.br`/`.gz` copies.

The glue objects are compiled with `-mbulk-memory` (`EmccFlags` in the host
project). Rust's prebuilt std for `wasm32-unknown-emscripten` uses bulk-memory
instructions, and Emscripten enables `wasm-opt` features from the linked
module's `target_features`. The Rust archive's section has to be stripped
(its newer feature names are unknown to Emscripten 3.1.56's LLVM), so the
glue objects declare the feature instead. Browsers with the wasm SIMD support
the runtime already requires all support bulk memory.

The release workflow builds the kit on Linux, installs the recorded Emscripten
version from the upstream emsdk, builds `samples/browser-standalone` from it
with a `dotnet` shim on `PATH` that fails if anything runs it, and loads the
site in headless Chrome until the app logs that its view is up.

### Pure Rust core

With the `rustolonia` crate's `rust-core` feature, the browser app links
`rustolonia-host` and `rustolonia-core` instead of the .NET runtime: the same
COM ABI is served in process, so no `dotnet.native.wasm` and no
`build-browser.ps1` step are needed. The core draws into a `<canvas>` it
creates in the `out` element (or the page body) and reads pointer, wheel,
keyboard, focus, resize and colour-scheme events from it. Inter is embedded
for text, because the page exposes no system fonts.

The app is then an Emscripten executable rather than a staticlib.
`rust/browser-sample` has a `browser-sample-rust` binary for this:

```sh
# with Emscripten 3.1.56 on PATH (the .NET wasm-tools workload's copy works)
export CARGO_TARGET_WASM32_UNKNOWN_EMSCRIPTEN_LINKER=emcc
export CARGO_TARGET_WASM32_UNKNOWN_EMSCRIPTEN_RUSTFLAGS="-C panic=abort   -C link-arg=-sALLOW_MEMORY_GROWTH=1 -C link-arg=-sSTACK_SIZE=4MB -C link-arg=-O0"
cargo build -p browser-sample --features rust-core --bin browser-sample-rust   --target wasm32-unknown-emscripten --release
```

Serve `browser-sample-rust.js` and `browser_sample_rust.wasm` from
`target/wasm32-unknown-emscripten/release/` with a page that has
`<div id="out"></div>` and loads the script. On Windows, point the linker at
`emcc.bat`.

- `-O0` keeps Emscripten 3.1.56's `wasm-opt` from running: it does not know
  the feature flags current Rust emits. Rust code is still optimized by
  `--release`.
- Don't enable Closure (`--closure 1`): the core's JavaScript glue refers to
  `HEAP32` and `HEAPU8` by name.
- Text arrives through key events only. There is no IME composition or
  on-screen keyboard, and the clipboard stays inside the page.
- File and folder pickers return `E_NOTIMPL`, as on Android and iOS.

### Limitations

- The page has a single view: windows, the tray icon and other
  desktop-lifetime features are unavailable, and creating a `Window` fails.
- WebAssembly threads are disabled (`WasmEnableThreads=false`), so Rust code
  must not spawn `std::thread`s; use the UI-thread async runtime instead.
- Generated MVVM presentation projects are not yet built for the browser
  target framework; the browser host supports code-first applications.
- The host renders into the element with id `out`
  (`AvnApplication.BrowserMainDivId`); customize `host/Browser/wwwroot`
  to restyle the page or its splash screen.

## Browser (NetWasm, experimental)

[NetWasm](https://www.netwasm.com/) compiles .NET ahead of time into a single
WebAssembly module, without Mono or `dotnet.js`. `host/NetWasm` is a second
browser host built with it. It runs the same `staticlib` apps as the
[Mono browser host](#browser-webassembly) and shares that host's code paths
(`AVN_HOST_BROWSER`), with `AVN_HOST_NETWASM` for what differs.

NetWasm's compiler and SDK are under the
[NetWasm Community License](https://github.com/zion-sati/NetWasm/blob/main/LICENSE.md),
which is free only below a company size and revenue threshold; its runtime and
JavaScript host are MIT. Check the license before you ship with it.

### Requirements

- `rustup target add wasm32-unknown-emscripten`
- a .NET 10 SDK. NetWasm's SDK and toolchain restore from NuGet; the
  `wasm-tools` workload and the Emscripten SDK are not needed.

### Build and run

```powershell
pwsh rust/build-netwasm.ps1 -Serve            # the bundled counter sample
pwsh rust/build-netwasm.ps1 -Package my-app   # any staticlib crate in the workspace
```

The script builds the crate for `wasm32-unknown-emscripten` with
`panic = "abort"`, bundles Avalonia.Browser's JavaScript, and publishes
`host/NetWasm` with the archive linked in, into
`rust/target/browser-netwasm/publish`.

A Release build of the sample takes about 50 minutes: about 28 minutes to
compile and about 20 minutes for `wasm-opt -Oz` on the 115 MB module. For
iteration, pass `-DotnetArgs '-p:NetWasmOptimization=O0'`. That skips
`wasm-opt` and recompiles only changed methods, so a rebuild takes about
10 minutes.

### How the host works

- The host is a NetWasm `JsModule`, not a command program: NetWasm ends a
  program's exports when `Main` returns, and Avalonia's JavaScript keeps
  calling C# after start-up. `wwwroot/main.mjs` opens the module, then calls
  the `RustoloniaStart` export (`NetWasmEntry.cs`), which calls
  `rustolonia_main`.
- Avalonia.Browser's JavaScript reaches C# through .NET's browser runtime API
  (`globalThis.getDotnetRuntime`). `main.mjs` provides the part it uses:
  - `getAssemblyExports`, backed by the module's exports;
  - views of linear memory, from a `Span<byte>` that C# passes to JavaScript;
  - `Module._malloc`.
- The Rust archive is linked as a `NativeLibrary` named `rustolonia_app`.
- NetWasm replaces WebGL with stand-ins, so the host renders with
  `BrowserRenderingMode.Software2D`. It sets the `Avalonia.Browser.IsWebGlSupported`
  feature switch to false, which leaves the WebGL render target out of the module.
- COM interop uses BrowserCom, as on Mono: NetWasm implements neither
  `ComWrappers` nor `IDynamicInterfaceCastable`.

### Prebuilt NetWasm host

NetWasm compiles the host, Avalonia, the BCL and the Rust app into one module
in a single step, with no separate link step that could take another Rust app
later. Releases therefore ship a build kit rather than a relink kit:
`rustolonia-host-<version>-browser-netwasm.tar.gz`, pinned in
`rustolonia-sys`'s `host-checksums.txt`. It holds everything that compile
needs except the Rust app, already compiled to .NET assemblies, so consumers
need Rust and the .NET SDK but not Avalonia's source, its patches or Bun.
`python3 samples/browser-standalone/build.py --netwasm` builds an app with it
([samples/browser-standalone](../samples/browser-standalone/README.md#netwasm-experimental)).

`rust/package-netwasm-host.ps1` builds `host/NetWasm`'s C# only: its
`RustoloniaNetWasmKitAssemblies` target runs with `_NetWasmBuildsModule=false`,
which turns off NetWasm's compile, and copies the assemblies NetWasm would
link. The kit contains:

| Path | Contents |
| --- | --- |
| `Avalonia.Host.NetWasm.csproj` | a NetWasm project ([rust/browser-netwasm](browser-netwasm/Avalonia.Host.NetWasm.csproj)) that compiles nothing itself and hands NetWasm the prebuilt host after `CoreCompile` |
| `NetWasmHost.targets` | what it shares with `host/NetWasm`: the module type, the WebGL switch, the Rust `NativeLibrary` and the page |
| `packages.props` | the NuGet packages `host/NetWasm` restored that bring assemblies or archives (SkiaSharp, HarfBuzzSharp, their WebAssembly archives, MicroCom.Runtime), at exact versions |
| `host/`, `lib/` | `Avalonia.Host.dll` and the Avalonia, interop and BrowserCom assemblies, with PDBs |
| `avalonia/`, `wwwroot/` | Avalonia.Browser's JavaScript and the page |
| `Directory.Build.props`/`.targets` | keep the consumer's MSBuild settings and central package management out |
| `build-site.py` | the consumer build step |
| `host-manifest.json` | version, ABI fingerprint, NetWasm SDK version, and the SHA-256 of every file |

`build-site.py <staticlib> <out> <version> <abi>` checks the inventory, the
version and ABI fingerprint, then runs `dotnet publish` on the project with
`RustoloniaBrowserApp` set to the archive. NetWasm's intermediate files and
compiler cache go to `.rustolonia-netwasm-work` next to `<out>`
(`--artifacts-path`), so the kit stays unchanged and later builds are faster.
`RUSTOLONIA_NETWASM_OPTIMIZATION` sets `NetWasmOptimization` (for example
`O0`).

The release workflow packages the kit, builds `samples/browser-standalone`
with it from nuget.org alone, and loads the site in headless Chrome. The
kit, like the Mono one, is for code-first apps (see the browser host's
[limitations](#limitations)).

### Compiler workarounds

NetWasm 0.15.2 needed these changes. Each one keeps behavior the same on the
other hosts:

| Change | NetWasm problem |
| --- | --- |
| BrowserCom generator pins strings directly (`fixed (void* p = s)`) | NW1002 pinning `Utf16StringMarshaller.GetPinnableReference` in COM proxies ([zion-sati/NetWasm#269](https://github.com/zion-sati/NetWasm/issues/269)) |
| `avalonia-netwasm-enum-accessors.patch` | NW1002 for function-pointer calls on enums from another assembly ([#268](https://github.com/zion-sati/NetWasm/issues/268)) |
| `avalonia-netwasm-commandbar.patch` | NW1011, part of `CommandBar.UpdateDynamicOverflow` not emitted at `Oz` ([#271](https://github.com/zion-sati/NetWasm/issues/271)) |
| `avalonia-browser-jsexception.patch` | NW1004, `JSException` declared in another namespace ([#270](https://github.com/zion-sati/NetWasm/issues/270)) |
| `avalonia-browser-webgl-switch.patch` | `eglGetProcAddress` cannot be linked |
| `avalonia-browser-thread-detection.patch` | no reflection metadata |
| `avalonia-netwasm-layout-loop.patch` | at `O0`, a `break` on a `\|\|` condition inside `try`/`finally` restarts the loop ([#272](https://github.com/zion-sati/NetWasm/issues/272)) |

`build/BrowserCom.targets` also takes the COM source generator from the .NET
SDK, because NetWasm.App's reference pack does not ship one.

### Size

The sample's published site, Release, without source maps:

| Host | Files | Uncompressed | gzip -9 | Brotli -11 |
| --- | --- | --- | --- | --- |
| Mono, interpreter (`rust/build-browser.ps1`) | 53 | 23.4 MB | 6.75 MB | 5.04 MB |
| Mono, AOT (`-DotnetArgs '-p:RunAOTCompilation=true'`) | 53 | 66.1 MB | 15.73 MB | 9.92 MB |
| NetWasm (`rust/build-netwasm.ps1`) | 24 | 84.0 MB | 11.41 MB | 5.70 MB |

Mono's interpreter build ships compact IL. NetWasm, like Mono's AOT build,
compiles everything reachable to WebAssembly. Little of Avalonia can be trimmed
away, because the Rust app can call any member of the host's projection, so
the whole projected API stays reachable.

Most of the NetWasm site is two files:

- `Avalonia.Host.wasm`: 66.3 MB uncompressed, 5.1 MB with Brotli;
- `Avalonia.Host.wasm.type-symbols`: 16.4 MB uncompressed. The page loads it
  at start-up because Avalonia reads type names.

Both SDKs already apply the same size-oriented feature switches by default:
`UseSystemResourceKeys`, size-optimized LINQ, and no debugger, EventSource,
metrics or HTTP activity support. Linking Mono at `-Oz` instead of the
default `-O2` makes `dotnet.native.wasm` slightly larger.
`StackTraceSupport=false` and `InvariantTimezone=true` save about 1% of the
Mono site with Brotli, at the cost of stack traces and local time.

Serve the site with Brotli to keep it close to Mono's size.

### Limitations

- Experimental. Pull-request CI does not build the host; the release
  workflow builds the [prebuilt host](#prebuilt-netwasm-host) and runs a
  sample with it.
- NetWasm deploys no reflection metadata. Avalonia features that look up
  members at run time, such as reflection bindings, throw
  `PlatformNotSupportedException`. Code-first apps and compiled bindings work.
- NetWasm 0.15 has miscompiled some code shapes silently, so code paths beyond
  the sample may need more workarounds.
- Rendering is software only, and there are no threads.
- The Mono host's other limitations also apply.
