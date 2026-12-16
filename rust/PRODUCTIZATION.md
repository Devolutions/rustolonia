# Productizing the Rust application workflow

This documents the reusable, scripted path from "empty directory" to a
packaged Rust Avalonia application: the copyable project template, the
one-command regeneration/build loop, native host discovery, the deterministic
per-runtime-identifier (RID) artifact layout with checksums and an optional
signing hook, crates.io packaging, and the EU CRA CycloneDX
SBOM scope decision for everything this workflow ships.

Nothing here changes the generated ABI, the ownership contract, or the
view-model transport; see [README.md](README.md), [OWNERSHIP.md](OWNERSHIP.md),
[ASYNC.md](ASYNC.md), [VIEW_MODELS.md](VIEW_MODELS.md),
[DESKTOP_FILES.md](DESKTOP_FILES.md), and [PLATFORMS.md](PLATFORMS.md) for
those. Release compatibility, RID artifact integrity, signing, and future SBOM
requirements are defined in [COMPATIBILITY.md](COMPATIBILITY.md).

## Application template

[`templates/avalonia-app`](templates/avalonia-app) is a minimal, copyable
Cargo project (a `Cargo.toml` with a path dependency on `rustolonia`, plus a
`src/main.rs` that opens a window) meant to be copied outside this repository
to bootstrap a new application. `new-app.ps1` performs the copy and
package rename:

```powershell
.\rust\new-app.ps1 -Name my_app -Destination .\my_app
```

```bash
pwsh ./rust/new-app.ps1 -Name my_app -Destination ~/src/my_app
```

The template is excluded from the `rust` Cargo workspace (see the `exclude`
entry in `Cargo.toml`) and declares an empty workspace of its own. The template is an external consumer, including a managed AXAML project,
versioned view-model IR, and `avalonia-app.json`. It also carries copyable
Windows/Linux/macOS file type association metadata in `file-associations/`, and
a `main.rs` that already surfaces startup "open with" documents through
`AppScope::activation_items()` (see
[DESKTOP_FILES.md](DESKTOP_FILES.md#file-type-associations)). `new-app`
substitutes the Cargo package name and separate Rustolonia/producer roots,
including those snippets. Cargo paths are consumer-relative and managed roots
are anchored to the presentation project directory. Moving the entire layout
preserves these references; roots on different volumes retain absolute paths
with a warning. Explicit MSBuild root overrides remain supported; update Cargo
paths too when deliberately changing the layout.
The scaffold copies Rustolonia's supported `global.json` policy and defaults the
manifest RID/output directory to the current OS/architecture (`-Rid` overrides
this). Commit Rustolonia and the producer as a
submodule (or pin a checkout to an immutable commit); do not point a release
consumer at an unpinned branch.
Initialize the pinned producer recursively before generation or publishing:

```bash
git submodule update --init --recursive
```

This is required because the producer build consumes its XamlX and platform
submodules. The vendored template declares an empty `[workspace]`, so it does
not become an accidental member of an enclosing consumer Cargo workspace.
`regenerate-and-build.ps1 -ValidateTemplate` /
`pwsh ./regenerate-and-build.ps1 -ValidateTemplate` copies it through `new-app`
before running `cargo check`.

## External consumer build and package

`consumer-app-manifest.schema.json` defines manifest version 1. The required
fields name the consumer presentation `.csproj`, IR, generated adapter,
registry, Rust and contract outputs, Cargo manifest/package, RID,
configuration, and output directory; `binary` optionally selects a normal
Cargo binary and defaults to `packageName`.

```powershell
pwsh .\rustolonia\rust\build-app.ps1 -ProducerRoot .\rustolonia\avalonia-src `
  -Manifest .\consumer\avalonia-app.json -UpdateLockFile
```

The cross-platform `build-app.ps1` (PowerShell 7) validates the
manifest and paths, then checks the producer HEAD against `release-manifest.json`,
patch file hashes and applied patch content, and recursive submodule revisions.
Apply patches explicitly with `avalonia-patches/apply-avalonia-patches.ps1`;
preflight never modifies or downloads source/tool prerequisites.
It requires the supported .NET SDK (respecting `global.json` feature-band roll
forward), Cargo/Rust/rustup, the RID's installed Rust target and native tools:
Visual Studio C++ plus Windows SDK on Windows, clang/cc/binutils/pkg-config and
zlib development files on Linux, or Xcode on macOS. Packaging remains same-OS,
with cross-architecture builds requiring their target toolchains.

On first build, `-UpdateLockFile` explicitly permits Cargo metadata resolution
to create/update the workspace `Cargo.lock`. Commit that lockfile and
`global.json`; omit the switch for subsequent builds. Metadata resolution and
the actual Cargo build are then both locked, so missing/stale lockfiles fail
before generation. Compatible existing pins are retained during resolution;
upgrading dependencies is a separate deliberate Cargo operation.

After preflight it runs Rustolonia's
`Avalonia.ViewModelProjection.Tool` against consumer outputs. It then runs
the consumer AXAML build, builds the declared Cargo `--bin --locked`, and
publishes `Avalonia.Host` with
`AvaloniaRustPresentationProjects` and `AvaloniaRustViewRegistryFile`.
The external ProjectReference and linked generated registry are therefore
compiled statically into NativeAOT; no application-specific ABI is introduced.
Normal consumer builds never run `cargo fmt` or rewrite handwritten Rust.
External Rust output uses a crate-root compatibility bridge. Consumers must
re-export `DynamicViewModel`, `ViewModelSink`, `ViewModelBatch`, and
`BatchCompletion` from `rustolonia::view_model`; the shipped template already
does so.
Finally it writes the host, published native DLLs/shared libraries, consumer
executable, the producer's `licence.md`, Rustolonia's `LICENSE` and
`THIRD-PARTY-NOTICES.txt`, deterministic CycloneDX delivery inventory, and SHA-256
checksums to the manifest's adjacent output directory. A local
`AVALONIA_RUST_SIGN_COMMAND` wrapper may sign final binaries before SBOM and
checksums; it is never downloaded or shell-expanded.
The optional `noticeFiles` manifest array adds application-specific license or
notice files to that bundle before its SBOM and checksums are generated. Entries
must be relative files contained beneath the manifest directory, cannot traverse
symbolic links or reparse points, and must have case-insensitively distinct,
non-reserved basenames.

Both packaging entrypoints share `package-shared.ps1`: target mappings, native
preparation, command construction, native-library copying, signing and checksums.
Consumer publication uses a unique temporary staging directory, and cleans only
that invocation's directory. A `.rustolonia-bundle-owner` marker identifies
disposable output bundles. A nonempty directory without the valid marker is
rejected rather than erased; choose a new output directory for existing bundles
created before this ownership mechanism.

Windows MSVC Rust binaries are built with `target-feature=+crt-static`, so the
adjacent bundle does not require a separately installed Visual C++ runtime.
The external template carries the same target-specific Cargo configuration;
`build-app` also enforces it for existing consumer workspaces.

## One-command developer workflow

`regenerate-and-build.ps1` replaces the four
previously separate, manually copy-pasted commands from README.md's
"Regenerate bindings" section with one:

1. Regenerate the object-model projection IR, generated C# COM sources, and
   the native ABI header from the current `AvaloniaObject`/`Control`
   assemblies (`Avalonia.Projection.Tool`).
2. Regenerate the Rust `rustolonia-sys`/`rustolonia` bindings from that IR
   (`rustolonia-bindgen`), then `cargo fmt --all`.
3. Regenerate the managed adapters, application view registry, Rust
   view-model API, and `view-model.contract.md` from the sample-owned
   `rust/avalonia-sample/view-model.ir.json` (`Avalonia.ViewModelProjection.Tool`
   with `--external-rust`).
4. Build the code-first host (no sample presentation), then the
   sample-composed host (`AvaloniaRustPresentationProjects` +
   `AvaloniaRustViewRegistryFile`), then the Rust workspace's default members
   (`cargo build`), which leave out the opt-in Rust core.

```powershell
.\rust\regenerate-and-build.ps1
```

```bash
pwsh ./rust/regenerate-and-build.ps1
```

Both scripts are idempotent when the IR hasn't changed (running them against
an unmodified `projection.ir.json`/`view-model.ir.json` reproduces byte-identical
generated output) and fail fast: each step's exit code stops the script before
the next one runs.

## Tabular presentation

Schema version 3 table metadata is generated with the normal consumer
presentation sources. Consumers use built-in `TableView` columns and compiled
AXAML cell bindings; no DataGrid package, runtime binding reflection, or
application-specific host code is required. A snapshot-backed model still has
one managed row adapter per delivered row, while `TableView` virtualizes visual
rows. Schema-v4 `window` metadata provides range-backed collections: the
projection reports the whole Rust dataset size while keeping live element
objects bounded by `pageSize * maxLivePages`, and both shapes ship in the
sample so the difference is measurable rather than asserted.

Useful switches (the same PowerShell arguments work on Windows, Linux, and macOS):

| Switch | Effect |
| --- | --- |
| `-Configuration Debug` | Build configuration for the .NET regeneration tools and managed build (default `Release`). |
| `-SkipManagedBuild` | Skip the code-first and sample-composed `dotnet build` calls; generation and the Rust workspace build still run. |
| `-Test` | Run `cargo test` instead of `cargo build` (the workspace's default members). Requires a host discoverable per [Host discovery](#host-discovery) below (`rust/build.ps1` publishes one; set `RUSTOLONIA_HOST_LIB` otherwise). |
| `-ValidateTemplate` | Scaffold a temporary external consumer, generate its view-model sources, run `cargo check`, and remove it on success. |
| `-PackageRid <rid>` | Additionally run [`package.ps1`](#deterministic-per-rid-artifact-layout) for that RID. |

For example, from the repository root:

```bash
pwsh ./rust/regenerate-and-build.ps1 -SkipManagedBuild -ValidateTemplate
```

This script intentionally does not replace `rust/build.ps1`
(full RID publish plus `cargo test` against the exact published
host) or `package.ps1` (below): it is the fast inner
regenerate/compile loop, and delegates to those for anything that needs a
real NativeAOT publish.

To run applications against host or AXAML changes without a NativeAOT
publish, `build-managed-host.ps1` builds the host as a JIT-compiled assembly
behind a native library with the NativeAOT host's name and exports; see
[MANAGED_HOST.md](MANAGED_HOST.md).

## Host discovery

`rustolonia::App::load_from_env()` (used by every example and the template)
resolves the native `Avalonia.Host` library through `rustolonia::discover_host_path()`:

1. **`RUSTOLONIA_HOST_LIB`** (the `rustolonia::HOST_NATIVE_LIB_ENV_VAR` constant) -- an explicit
   override. If set, its value is used as-is, even if nothing exists at that
   path yet, so `Host::load` can surface a precise loader error instead of
   this function silently falling back to the next mechanism. This remains
   how `rust/build.ps1` point the workspace test suite at a
   freshly published host, and how you point a running app at a different
   host during development.
2. **Adjacent to the executable** -- otherwise, the platform host file name
   (`rustolonia_host.dll` on Windows, `librustolonia_host.so` on Linux,
   `librustolonia_host.dylib` on macOS) is looked up next to
   `std::env::current_exe()`. This is what lets a packaged application run
   with no environment variable at all: [`package.ps1`](#deterministic-per-rid-artifact-layout)
   copy the host and the application binary into the same directory.
3. **macOS app bundle** -- on macOS, `<exe dir>/../Frameworks`, i.e.
   `Contents/Frameworks` of an `.app` bundle.
4. **Build-time host directory** -- with the `dev-host-path` feature (on by
   default), the directory where `rustolonia-sys`'s build script staged the
   host (`RUSTOLONIA_HOST_DIR` or the download cache) is baked into the
   binary as `rustolonia_sys::BUILD_HOST_DIR`. This makes `cargo run` and
   `cargo test` work without copying files. It points at the build machine,
   so distributable builds should disable `dev-host-path` and ship the host
   beside the executable.

If nothing resolves, the error names the environment variable, the host file
name, and every directory searched. See
`rust/rustolonia/src/runtime.rs` (`discover_host_path`, `HOST_NATIVE_LIB_ENV_VAR`)
for the implementation, `rust/rustolonia/src/runtime.rs`'s
`host_discovery_tests` module for unit tests of the search order and error
message, and `rust/rustolonia/tests/host_discovery.rs` for
the same behavior exercised through the crate's public API.

## Deterministic per-RID artifact layout

`package.ps1` publish the NativeAOT host for
one RID, build a Rust binary next to it, and lay both out identically
regardless of platform, under `rust/artifacts/<rid>/`:

```powershell
.\rust\package.ps1 -Rid win-x64
```

```bash
pwsh ./rust/package.ps1 linux-x64
```

```bash
pwsh ./rust/package.ps1 osx-arm64
```

Both produce, for every supported RID:

- `Avalonia.Host.<dll|so|dylib>` -- the published NativeAOT host.
- Its native rendering dependencies that publish alongside it
  (`libSkiaSharp`/`libHarfBuzzSharp`, plus `libAvaloniaNative.dylib` on
  macOS), copied only if present. `package.ps1` copies every published `.so`,
  versioned `.so.*`, and `.dylib` dependency rather than maintaining a
  platform-specific allow-list.
- The requested Rust binary (`hello_world` by default; pass `-Example`/an
  extra argument to package a different example, or point `-OutputRoot`
  /`AVN_PACKAGE_OUTPUT` and build the copied application template the same
  way), placed **next to** the host so [host discovery](#host-discovery)
  finds it with no environment variable.
- `checksums.sha256` -- a `sha256sum -c`-compatible SHA-256 manifest of every
  other file in the directory, generated last so it never hashes itself.
- `licence.md`, `LICENSE`, `THIRD-PARTY-NOTICES.txt` -- producer and project
  licensing notices copied into every delivery bundle.
- `.rustolonia-bundle-owner` -- the marker authorizing replacement of a previously
  generated bundle; it is included in the delivery inventory and checksums.
- `sbom.cdx.json` -- a deterministic CycloneDX 1.5 delivery inventory,
  generated after optional signing and before checksums. It records SHA-256
  hashes for the host, Rust executable, bundled native libraries, and licence;
  it intentionally excludes itself and the checksum manifest to avoid a
  recursive hash. It also records the resolved third-party dependency graph:
  NuGet packages from the host's already-restored `project.assets.json` (no
  network access; `type: "project"` entries such as in-repo project
  references are excluded) and Cargo crates from `Cargo.lock` (workspace-local
  crates with no `[source]`, like `rustolonia`, are excluded as not third-party).
  Each resolved dependency is a CycloneDX `library` component with a `purl`
  (`pkg:nuget/...`/`pkg:cargo/...`). `metadata.properties` records the producer
  git pin used for the build and, when a dependency source path could not be
  supplied, an explicit note that dependency data for that ecosystem is
  unavailable rather than silently omitting it. A supplied path that does not
  exist is also recorded as unavailable. Both packaging entrypoints query
  MSBuild's `ProjectAssetsFile` with the publish configuration, RID, and output
  overrides rather than assuming `host/obj`; missing publish restore metadata
  fails packaging. This is still a delivery
  inventory of resolved packages and their identities, not a NVD/OSV
  vulnerability scan or license-compatibility check.

The layout is deterministic: the same RID with the same configuration and
example always produces the same file set at the same relative paths, which
is what makes the adjacent-host discovery above reliable and what a release
pipeline can zip and publish unchanged.

Each supported RID has an explicit native Cargo target; package scripts reject
an absent target with the corresponding `rustup target add` command:

| RID | Cargo target |
| --- | --- |
| `win-x64` | `x86_64-pc-windows-msvc` |
| `win-arm64` | `aarch64-pc-windows-msvc` |
| `linux-x64` | `x86_64-unknown-linux-gnu` |
| `linux-arm64` | `aarch64-unknown-linux-gnu` |
| `osx-x64` | `x86_64-apple-darwin` |
| `osx-arm64` | `aarch64-apple-darwin` |

Packaging supports same-OS cross-architecture builds when the required native
and Rust toolchains are available. Executing a packaged application requires a
matching native runner. Cross-build artifacts are therefore not evidence of
native runtime coverage. The exception is osx-x64: CI and the release build it
on Apple silicon and launch the x64 app through Rosetta 2 instead of using the
slow Intel macOS runners. Rosetta covers smoke launches only. Intel hardware
and the managed test suite on x64 macOS are no longer exercised in CI.

### Signing hook

Neither script downloads or bundles a signing tool -- that would be exactly
the kind of unverified-binary shortcut this workflow avoids. Instead, before
the SBOM and checksums are computed, both scripts check for
`AVALONIA_RUST_SIGN_COMMAND`. If set, it must be the path to a trusted local
wrapper executable (or executable script); the script invokes it once per
binary artifact with that artifact's path as a separate argument. The wrapper
owns all signer options and identity selection. No shell evaluation or command
template expansion is performed. If unset, signing is skipped with a message
explaining how to opt in; either way, the SBOM and checksums describe final
(optionally signed) bytes.

The entrypoints explicitly identify the application executable, including
extensionless Linux/macOS binaries. Licensing files and ownership markers are
not signing inputs. Missing explicitly requested signing inputs fail the build.

## Releases and crate publishing

The first release is **12.1.0**, backed by upstream Avalonia **12.1.3**.
Keep all the crates (`rustolonia`, `rustolonia-macros`, `rustolonia-sys`,
`rustolonia-bindgen`, and the opt-in Rust core's `rustolonia-core`,
`rustolonia-nskia-sys`, `rustolonia-theme`, `rustolonia-theme-fluent`, `rustolonia-theme-simple` and `rustolonia-host`) and the native host at that version. Major/minor
identify the Avalonia line; the patch starts at zero and counts Rustolonia
releases independently, not upstream patches. The exact upstream revision
remains recorded in `release-manifest.json` and the producer submodule.
The API is still experimental; consumers should pin an exact tag/version.
Cargo interprets these numbers as SemVer regardless of this naming convention,
so breaking Rust API changes must not be shipped as patch updates.
Use `12.1.0-rc.1` instead if a separately versioned preview is desired, and
build new host artifacts for `12.1.0` rather than reusing the RC's bytes.

A standalone Cargo project can consume the final git tag without any crates
being published to crates.io:

```toml
[dependencies]
rustolonia = { git = "https://github.com/Devolutions/rustolonia", tag = "v12.1.0" }
```

Cargo discovers `rustolonia` in the nested workspace and resolves its
`rustolonia-sys` path dependency from the same git source. Commit the app's
`Cargo.lock` and use `cargo build --locked` thereafter. No .NET SDK is needed
for code-first apps; compiled AXAML/view-model apps still build their own host.
Release tags and host assets must remain immutable after publication.

Optionally, `rustolonia`, `rustolonia-macros`, `rustolonia-sys`,
`rustolonia-bindgen`, `rustolonia-nskia-sys`, `rustolonia-core`, `rustolonia-theme`,
`rustolonia-theme-fluent`, `rustolonia-theme-simple` and `rustolonia-host` can be published
to crates.io at the same version as the NativeAOT host tarballs attached to the
GitHub release `v<version>`. `rustolonia` pins `rustolonia-sys = "=<version>"`,
`rustolonia-macros = "=<version>"` and its optional (`rust-core`)
`rustolonia-host = "=<version>"`, which pins `rustolonia-core` and the theme
crates, and `rustolonia-sys` embeds
`host-checksums.txt` (the SHA-256 of every RID tarball), so a published crate
can only ever load the host it was released with. Likewise
`rustolonia-nskia-sys` embeds `nskia-checksums.txt`, the SHA-256 of the static
libnskia archives of the same release (see
[Static libnskia](#static-libnskia-for-the-rust-cores-skia-renderer)).
`avalonia-sample` stays `publish = false`.

Each crate has an explicit `include` allow-list (sources, `build.rs`,
`build_support/`, the ABI header, `host-checksums.txt`, README, LICENSE).
Integration tests and repository-relative fixtures are not packaged. MSRV is
`rust-version = "1.88"`. docs.rs builds with `no-download` and never fetches a
host. Packaging is checked in CI with:

```bash
cd rust
cargo package --locked -p rustolonia-sys -p rustolonia-macros -p rustolonia-bindgen -p rustolonia-nskia-sys -p rustolonia-core -p rustolonia-theme -p rustolonia-theme-fluent -p rustolonia-theme-simple -p rustolonia-host -p rustolonia \
  --config 'patch.crates-io.rustolonia-sys.path="rustolonia-sys"' \
  --config 'patch.crates-io.rustolonia-macros.path="rustolonia-macros"'
```

The local patch verifies the package against the matching unpublished sys
sources rather than an older published crate with the same version. It does
not alter the published dependency; the standalone package rehearsal also
builds an external consumer from the extracted crate archives.

### Prebuilt host tarballs

`rust/package-host.ps1 -Rid <rid> [-LinuxBackend X11|Drm] [-Flavor default|devtools] [-Linkage Shared|Static]` publishes the
NativeAOT host (or packages an existing `-PublishDirectory`) into
`rust/artifacts/host/`:

| Asset | Contents |
| --- | --- |
| `rustolonia-host-<v>-<rid>[-drm][-devtools].tar.gz` | Flat root: host library, native dependencies, notices, `sbom.cdx.json`, `host-manifest.json` |
| `rustolonia-host-<v>-<rid>[-drm]-static[-devtools].tar.gz` | Static host, NativeAOT runtime and graphics archives, `rustolonia-host-link.txt`, notices, provenance, SBOM, manifest; no project shared libraries |
| `…tar.gz.sha256` | `sha256sum` sidecar |
| `rustolonia-host-<v>-<rid>[-drm][-devtools]-symbols.tar.gz` | `.pdb` / `.dbg` / `.dSYM` symbols, never downloaded by `build.rs` |

The desktop `host-manifest.json` begins with `version`, `rid`, and `abiFingerprint` (the
SHA-256 of `avalonia-rust-abi.h`), which `rustolonia-sys` checks after
extraction; it also records the platform, source revision, producer pin, patches, and
per-file hashes. Archives are deterministic: sorted entries, uid/gid 0, fixed
modes, and an mtime from `SOURCE_DATE_EPOCH` (or the HEAD commit time). The
version comes from `release-manifest.json` and must match every crate's version.
Platform floors for release builds are listed in [PLATFORMS.md](PLATFORMS.md#prebuilt-host-platform-floors).

Both Linux architectures additionally publish a `-drm` archive selected by the
`linux-drm` Cargo feature. These use separate cache entries and manifest backend
validation, while retaining the real Linux RID and shared-library filename.
Release checksum pinning requires both DRM archives; recovery from legacy
releases without either archive warns, but partial DRM sets fail.
Standalone DRM consumers are built from both packaged crates and git tags in
release CI, including an adjacent-host distributable. Hosted runners cannot
launch DRM without a display device, so these checks explicitly use
`-BuildOnly`; `rust/tests/test-embedded-linux.py` exercises presentation,
input and shutdown in a QEMU guest separately.

Every desktop RID (and both DRM variants) also publishes a `-static` archive,
built with `-Linkage Static` (`NativeLib=Static`) and selected by the
`static-host` Cargo feature. `rustolonia-sys` links the host, a whole-archive
bootstrapper, Avalonia.Native (macOS), SkiaSharp, HarfBuzzSharp and Windows
ANGLE into the Rust executable. The manifest records `linkage: Static` and
the archive `hostFile`; native and runtime notices and source provenance are
included. The Linux bootstrapper retains the NativeAOT module section under
both GNU ld and LLD section garbage collection. All static graphics and ANGLE
archives are built from pinned upstream sources in-repository via
`.github/workflows/build-skiasharp.yml` and `.github/workflows/build-angle.yml`
and cached as content-addressed immutable GitHub Releases (`native-skiasharp-<hash>`
and `native-angle-<hash>`). Windows Skia is compiled with clang-cl, as
SkiaSharp's own Windows builds are, from `LLVM_HOME` or `C:\Program Files\LLVM`:
under MSVC Skia's SIMD code (SkVx, the raster pipeline, skcms) runs scalar.
Windows ANGLE is compiled with the Chromium clang pinned by its DEPS, as
upstream ANGLE builds are. HarfBuzzSharp stays on MSVC, as in SkiaSharp's own
builds.
Version pins in `rust/static-deps/*/source.json` and
`rust/build-linux-static-graphics.sh` are validated against
`avalonia-src/Directory.Packages.props` in CI (`./rust/static-deps/artifacts.ps1 check-sync`),
and can be bumped after an Avalonia submodule update with
`./rust/static-deps/sync-from-avalonia.ps1 -Update`.
Linux graphics are built from
pinned SkiaSharp and Skia source on the supported glibc 2.35 baseline for GNU
hosts or on Alpine for musl hosts; Linux font and compiler runtime archives
are staged with their package notices and SBOM records.
`STATIC-SKIASHARP-SOURCE-NOTICES.txt` includes the notices and
license files from the pinned Linux graphics sources; its hash is recorded in
`STATIC-SKIASHARP-PROVENANCE.json`. Static host archives have no separate
symbols archive. Release checksum pinning requires every static archive.

An application does not ship those host or graphics archives or any project
DLL, `.so` or `.dylib`: they are link inputs, not runtime companions. On the
GNU targets, macOS and Windows, the result still has shared system
dependencies: macOS system dylibs and frameworks, Windows system DLLs, or
Linux glibc and platform libraries such as X11, GTK and GL/EGL (or DRM/GBM
and input libraries for the DRM backend). Windows consumers must enable
Rust's static C runtime with `-C target-feature=+crt-static`; macOS Cargo builds need
`MACOSX_DEPLOYMENT_TARGET=12.0` or newer so the system Swift runtime resolves
correctly. `build-app.ps1` sets these when needed. Release CI builds and
launches a standalone static consumer without companion libraries (DRM is
build-only on hosted runners). These platforms do not offer the fully static
system binary described below.

With `build-app.ps1 -Linkage Static`, the consumer Cargo package must declare
`rustolonia` as a direct dependency; a renamed dependency is supported. The
script enables `static-host` on that dependency when building the application.

For a Linux GNU source build of either `package-host.ps1 -Linkage Static` or
`build-app.ps1 -Linkage Static`, use a native-architecture Ubuntu 22.04 build
environment with Git, Python 3, Clang, GN (`generate-ninja`), Ninja, and the
fontconfig, FreeType, PNG, expat, zlib, Brotli and UUID development packages.
Prepare the pinned graphics archives once in a new build directory:

```bash
sh ./rust/build-linux-static-graphics.sh linux-x64 /tmp/rustolonia-static-graphics
export RUSTOLONIA_LINUX_STATIC_GRAPHICS_DIR=/tmp/rustolonia-static-graphics/out/linux-x64
pwsh ./rust/package-host.ps1 -Rid linux-x64 -Linkage Static
```

Use `linux-arm64` for a native ARM64 build. The same graphics directory works
for X11 and DRM. Release CI performs this source build before packaging; an
incompatible or missing graphics directory fails rather than falling back to
newer-glibc prebuilt archives. Consumers of the finished prebuilt host do not
need this build toolchain.

#### Static libnskia for the Rust core's Skia renderer

The Rust core's `skia` feature links NSkia's `libnskia` statically, with the
Skia libraries merged into it ([PLATFORMS.md](PLATFORMS.md#linking-libnskia)).
It is built from the `avalonia-nskia` submodule, pinned like `avalonia-src`:
`rust/release-manifest.json` records the commit (`nskia.pin`, equal to the
gitlink) and the hashes of `nskia-patches/`, which add the Rust bindings
generator and the static library build. `ReleaseManifestTests` checks both,
and `nskia-patches/apply-nskia-patches.ps1 -Check` that the patches apply.

`.github/workflows/build-nskia.yml` builds the `nskia` static-deps component
for win-x64, win-arm64, linux-x64, linux-arm64, osx-x64 and osx-arm64, the
RIDs of the static SkiaSharp component. It generates the bindings once on
Linux (and checks that they reproduce `rust/rustolonia-nskia-sys` with
`sync-nskia.ps1 -Check`), builds each RID with
`rust/static-deps/nskia/build-nskia.ps1` (Linux in NSkia's Ubuntu 20.04
image, so glibc 2.31; Windows with clang-cl and `/MT`; macOS 11), links it into
the binding crate's tests, and bundles the six into an immutable
`native-nskia-<hash>` release keyed on the pin, the patches and the recipe.
**Avalonia Rust** calls it on every pull request (it builds only when that key
changes) and tests the Rust core's renderers with the library on Windows,
Linux and macOS; a push to `master` stores the component.

Each release ships `rustolonia-nskia-<version>-<rid>.tar.gz`, packaged by
`rust/package-nskia.ps1` from the component, and `prepare-release.ps1
-Checksums` pins their hashes in `rust/rustolonia-nskia-sys/nskia-checksums.txt`
next to `host-checksums.txt`. To move to a newer Avalonia.NSkia, follow
[nskia-patches/README.md](../nskia-patches/README.md#maintenance).

#### Fully static Linux musl assets

Release CI also produces these separate X11 assets:

```text
rustolonia-host-<v>-linux-musl-x64-static.tar.gz
rustolonia-host-<v>-linux-musl-arm64-static.tar.gz
```

For `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl`, `static-host`
selects the matching musl archive and requires a static CRT. The cache and
manifest use the musl RID; the GNU/glibc host is never substituted. The musl
assets are static-only and do not support DRM. Their X11, font, OpenSSL and
compiler libraries are included as link inputs; an executable with statically
linked application dependencies has no ELF interpreter or shared-library
dependencies. It uses software rendering and still needs an X server, font
configuration and any external services or data used by the app.
`build-app.ps1 -Linkage Static` verifies those ELF properties before packaging
a musl executable.
See [Fully static Linux executable](PLATFORMS.md#fully-static-linux-executable)
for a consumer example and runtime limitations.

The release builder runs on matching-architecture Alpine 3.24, pins the .NET
SDK and the Alpine package versions used for link inputs, and builds Xau,
Xrandr, SkiaSharp, Skia and HarfBuzz from pinned sources. The archive records
their hashes, source pins, upstream notices and SBOM entries. Alpine repositories
are mutable: if a pinned package is no longer available, update the source pins
and revalidate rather than silently using a different version. To rebuild the
release host in a disposable Alpine container after initializing and patching
the producer, mount the checkout at the same absolute path inside and outside
the container:

```bash
docker run --rm -v "$PWD:$PWD" -w "$PWD" \
  alpine:3.24@sha256:3f4d6b32e26703c6082839234f43769d5046b3ac7c910033911d1e71d8cd630a \
  sh ./rust/build-linux-musl-release-host.sh linux-musl-x64 "$PWD/rust/target/musl-builder-linux-musl-x64"
pwsh ./rust/package-host.ps1 -Rid linux-musl-x64 -Linkage Static \
  -PublishDirectory rust/target/musl-builder-linux-musl-x64/dotnet/publish/Avalonia.Host/release_linux-musl-x64
```

Use the corresponding ARM64 RID on an ARM64 builder. Packaging reads the
restored NuGet metadata and notices from the same mounted checkout. Release CI
then builds a standalone packaged-crate consumer, exercises text input, the
clipboard and the managed file-picker fallback, and checks its ELF metadata and
shared-object opens.

For experimental iOS, `rust/package-ios-host.ps1 -Rid <rid>` produces a
separate archive for `ios-arm64`, `iossimulator-arm64`, or
`iossimulator-x64`. It contains the production NativeAOT object, generated
startup and registrar objects, native runtime and graphics dependencies,
licenses, an SBOM, a version/RID/ABI manifest with recursive file hashes, and
the native app linker. The simulator app is ad-hoc signed; the final device app
must be signed and provisioned by its developer. Unlike the desktop host,
these objects are linked into an app and are not independently installable.
The [standalone iOS sample](../samples/ios-standalone/README.md) verifies the
release-pinned archive and builds a Rust UI without the .NET SDK. The iOS
host build uses NativeAOT runtime and compiler 10.0.14 or newer.

### Testing the published experience locally

To check that a standalone application can use the crates and the prebuilt
host before anything is tagged, released, or published, build the host for the
current platform and run the standalone test:

```powershell
pwsh rust/build.ps1                          # -Architecture arm64 on arm64
pwsh rust/tests/test-standalone-app.ps1      # add -Distributable to ship the host
```

The script packs the published host into the release tarball
(`package-host.ps1`), runs `cargo package` on the crates, and generates a
new Cargo project outside the repository that depends on
`rustolonia = "=X.Y.Z"`. A `[patch.crates-io]` section points that dependency
at the extracted `.crate` files, which are exactly what crates.io would serve.
The app is built with an empty download cache: `rustolonia-sys` downloads the
tarball from a local `file://` release tree, verifies it against the tarball's
`.sha256`, and caches it. The app is then launched for a few seconds. With
`-Distributable`, the app uses `default-features = false`, the host is copied
next to the executable, and the cache is deleted before launch.
`-KeepWorkDirectory` keeps the generated app for inspection, and
`-TarballDirectory` reuses an existing tarball. CI runs the same script on
every native runner, and the tag build runs it too.

To exercise a tagged git dependency instead of packaged crates, pass
`-GitRepository <git-url> -GitTag vX.Y.Z`. This mode has no registry patches
and skips `cargo package`. Add `-UseCommittedChecksums` to verify the hashes
embedded in that tag, rather than overriding them with local sidecars.
The release publication gate uses this mode with `-Distributable`, an empty
host cache, and the final tag from its local git checkout. Only the host
download base URL is redirected to the staged build artifacts before the
GitHub release is created.

### CI action policy

The repository's Actions policy accepts enterprise-owned actions, actions created
by GitHub, verified Marketplace publishers, and explicitly allowed patterns.
`dtolnay/rust-toolchain@stable` is not permitted: the
[12.1.0 startup failure](https://github.com/Devolutions/rustolonia/actions/runs/37685794062)
occurred before any jobs ran. Conditions on jobs or steps do not exempt their
action references from this startup check.

Rust setup follows the checked-in toolchain/runner-rustup pattern in
[IronRDP](https://github.com/Devolutions/IronRDP/blob/bbb15f2e5c9b1546dbfc6c80513ec3e5586cd1ff/rust-toolchain.toml),
[picky-rs](https://github.com/Devolutions/picky-rs/blob/407d5c146dacc6e840eb5141ca729d39c5e722c4/rust-toolchain.toml),
and [Gateway](https://github.com/Devolutions/devolutions-gateway/blob/62de985e3ef9dfc7077ea738ec693503d80388e1/rust-toolchain.toml).
Rustolonia keeps the existing stable-channel choice rather than adopting those
projects' version pins. Workflow steps invoke rustup directly, without a local
wrapper or external toolchain action: `rustup show` installs the root
`rust-toolchain.toml` selection, followed by Cargo and rustc version checks.
Cross-builds invoke `rustup target add` for their matrix target, as in Gateway.
Direct rustup setup is also used by
[SSPI](https://github.com/Devolutions/sspi-rs/blob/21359c1e145758301a6b5fa3a55a2ed1c7bf627f/rust-toolchain.toml)
and [cirup](https://github.com/Devolutions/cirup/blob/28ae91e0c5c075beddffe426b7dd512a8aca00eb/.github/workflows/ci.yml#L22-L28).
Jobs on macOS also follow
[Gateway's macOS shim repair](https://github.com/Devolutions/devolutions-gateway/blob/62de985e3ef9dfc7077ea738ec693503d80388e1/.github/workflows/ci.yml#L365-L379):
replace the hosted runner's broken Homebrew shims with the official rustup
installer and add its bin directory to `GITHUB_PATH`.

Both workflows' remaining external actions are GitHub-created `actions/*`,
except for the optional `rust-lang/crates-io-auth-action@v1`. That action's
[Marketplace listing](https://github.com/marketplace/actions/crates-io-auth-action)
identifies `rust-lang` as a verified publisher. It is used by
[IronRDP](https://github.com/Devolutions/IronRDP/blob/bbb15f2e5c9b1546dbfc6c80513ec3e5586cd1ff/.github/workflows/release-crates.yml#L73-L81)
and [picky-rs](https://github.com/Devolutions/picky-rs/blob/407d5c146dacc6e840eb5141ca729d39c5e722c4/.github/workflows/release-crates.yml#L79-L87);
[picky-rs's successful run on 2026-10-07](https://github.com/Devolutions/picky-rs/actions/runs/37662591436)
includes a successful authentication step. Keep this trusted-publishing path;
do not replace it with a long-lived registry secret.

The policy API returned HTTP 403 during this audit, so the public failure
annotation and Marketplace verification are the available policy evidence,
not an administrator-level guarantee of the effective settings. Recheck
eligibility when adding or changing an external action; a successful run in
another organization repository alone does not prove this repository allows it.

### Releasing

Releases are driven by `.github/workflows/release.yml` and
`rust/prepare-release.ps1`. After the version bump is on `master`, one
dispatch with `phase = all` (the default) builds, pins, tags, and publishes.

#### Dry run on a branch

Dispatch `phase = dry-run` against a branch to build the release hosts before
merging, even if the checked-in version already has a tag:

```powershell
gh workflow run release.yml --repo Devolutions/rustolonia --ref BRANCH -f phase=dry-run -f version=X.Y.Z
```

The run stages its tarballs, APK and `SHA256SUMS` in an Actions artifact named
`rustolonia-dry-run-X.Y.Z`. It does not use the release signing hook, create
attestations, commit checksums, push tags, create a release, or publish crates.
Its artifact name is distinct from the release artifact and cannot be passed
to the publish phase.

#### One-dispatch release

1. `pwsh rust/prepare-release.ps1 -Version X.Y.Z` sets the version of every
   crate, the exact pins between them, `release-manifest.json`, and
   `build/SharedVersion.props`, clears `host-checksums.txt` and
   `nskia-checksums.txt`, and refreshes `Cargo.lock`. Merge that change to `master` through a pull request.
2. Dispatch **Release** from `master`:

   ```powershell
   gh workflow run release.yml --repo Devolutions/rustolonia --ref master -f phase=all -f version=12.1.2 -f publish_crates=false -f draft=false
   ```

   The run executes the build jobs described in step 2 of the manual path
   below. Then `pin-release` verifies the staged `SHA256SUMS`, checks that
   `master` still points at the commit the run built and that `vX.Y.Z` does
   not exist, and runs
   `prepare-release.ps1 -Checksums -SumsFile <SHA256SUMS> -CommitAndTag -SourceRevision <build commit>`.
   That makes one commit, "Pin rustolonia X.Y.Z release host checksums",
   whose parent is the build commit and which changes only
   `host-checksums.txt` and `nskia-checksums.txt`, plus the annotated tag
   `vX.Y.Z` on it. Both are
   pushed with one atomic, non-forced `git push --atomic`. If `master` moved
   or the tag appeared in the meantime, nothing is pushed. The `publish` and
   `publish-crates` jobs then run unchanged against that tag, as in steps 4
   and 5 below. They take the artifacts from the same run and require the tag
   to point at the commit `pin-release` pushed. `draft` and `publish_crates`
   behave as in the manual path. Do not merge to `master` while the run is
   building: the run would then fail before pushing, and a new dispatch is
   needed.

The push uses `GITHUB_TOKEN` with `contents: write`, which works while
`master` and `v*` tags have no branch protection or rulesets (true for
12.1.2: `master` is unprotected and the repository has no rulesets). Commits
and tags pushed with `GITHUB_TOKEN` do not start other workflows. That is
fine here, because publication happens in the same run, but **Avalonia Rust**
CI does not run on the checksum commit. If `master` or tags are later
protected, either let GitHub Actions bypass those rules or add a repository
secret named `RELEASE_PUSH_TOKEN`. Use a fine-grained personal access token
for an account on the bypass list, with **Contents: Read and write** on
`Devolutions/rustolonia` only. The push step uses it when present, and
pushes made with it do trigger CI. A GitHub App installation token cannot be
stored as this secret because it expires after an hour. If the rules
require signed commits, use the manual path.

If any job before the push fails, nothing is committed or tagged, so fix the
cause and dispatch `phase = all` again. If `publish` or `publish-crates`
fails after the push, the tag already exists and a new `phase = all` run
refuses to start. Re-run only the failed jobs of the same run
(`gh run rerun RUN_ID --failed`). They reuse its artifacts, build commit,
and pinned commit, and also its workflow file. `phase = publish` cannot take over, because it requires
a `build_run_id` whose run succeeded.

If `publish-crates` failed because of the workflow itself, a re-run fails the
same way. Fix the workflow on `master`, then dispatch `phase = crates` for the
released version:

```powershell
gh workflow run release.yml --repo Devolutions/rustolonia --ref master -f phase=crates -f version=X.Y.Z
```

It runs only the `publish-crates` job, against the existing `vX.Y.Z` tag. It
requires the published, non-draft GitHub release, and needs the same `crates-io` approval.
Before publishing, the job checks crates.io. It stops without publishing
anything if a crate does not exist there yet (see
[Publishing a new crate](#publishing-a-new-crate)), and it skips crates
already published at `X.Y.Z`, so it can finish a partly published release.

#### Manual two-dispatch release (fallback)

1. Prepare and merge the version as above, then dispatch `phase = build` with
   `version = X.Y.Z`. No build tag or GitHub release is created.
2. The build checks that the requested version matches every version, packages the
   default host for all six desktop RIDs (osx-x64 on Apple silicon, launched under
   Rosetta 2; the rest on native runners), builds and launches a
   standalone app against the packaged crates through the `rustolonia-sys`
   download path (`rust/tests/test-standalone-app.ps1`), and builds the three
   iOS hosts. It launches the standalone Rust sample against the Apple Silicon
   simulator host and cross-links the other two. It stages an Actions artifact
   named `rustolonia-release-X.Y.Z` with desktop, DRM, iOS, browser and NetWasm
   host tarballs, the Android host APK, native symbols, and `SHA256SUMS`, retained
   for 90 days. Both Linux DRM variants build standalone consumers without
   launching on the hosted runner. Build provenance
   attestations are generated for the tarballs. Record the successful run ID.
   The build fails if the final `vX.Y.Z` tag already exists.
3. Download the staged artifact from that run.
   `pwsh rust/prepare-release.ps1 -Checksums -SumsFile <SHA256SUMS>`
   writes the default tarball hashes into
   `host-checksums.txt` and the libnskia hashes into `nskia-checksums.txt`.
   Commit only these files to `master`, then push the
   final consumer tag `vX.Y.Z` on that commit. Adding `-CommitAndTag`
   (optionally with `-SourceRevision <build commit>`) makes the commit and
   tag locally, with the same checks `phase = all` uses. NativeAOT output is
   not guaranteed to be bit-for-bit reproducible, so the hashes always come
   from the release build itself.
4. Run the **Release** workflow manually with `phase = publish` and `version = X.Y.Z` from
   `master`, setting `build_run_id` to the successful build-phase run ID and
   leaving `publish_crates = false` for a GitHub-only release.
   It checks out the final tag, verifies all assets against `SHA256SUMS`,
   checks that the committed host hashes match, and requires the final tag
   to descend from that run's source revision with no changes other than
   `host-checksums.txt` anywhere in the repository. It builds and launches a
   fresh git-dependent application with the tag's committed checksums, then
   creates the `vX.Y.Z` GitHub release without rebuilding the host.
   **Releases are non-draft by default**. Set `draft = true` to create a draft
   under the same `vX.Y.Z` tag instead; manually publish that draft when ready,
   without moving its tag or replacing its assets. A version containing `-`
   is marked as a prerelease independently of the draft option. Existing
   releases are never overwritten. This path needs no crates.io credentials
   or environment approval.
5. To also publish crates, select `publish_crates = true`. The separate
   `publish-crates` job requires approval in the `crates-io` environment and
   crates.io trusted publishing configured for every crate it publishes. It
   packages and publishes, in dependency order, `rustolonia-sys`,
   `rustolonia-macros`, `rustolonia-bindgen`, `rustolonia-nskia-sys`,
   `rustolonia-core`, `rustolonia-theme`, `rustolonia-theme-fluent`,
   `rustolonia-theme-simple`,
   `rustolonia-host` and `rustolonia`. `rustolonia-apk` (installed from the
   tag) and `rustolonia-parity` are not published. The job first checks
   crates.io. If a crate does not exist there yet, it stops before publishing
   anything, so publish a release that adds a crate by hand (see
   [Publishing a new crate](#publishing-a-new-crate)). Crates already
   published at this version are skipped. Packaging verifies
   `rustolonia-nskia-sys` against the libnskia archives of the release, so
   the job sets `RUSTOLONIA_NO_DOWNLOAD=0` over the repository's
   `.cargo/config.toml`.
   This cannot be combined with `draft = true`. Re-running publication for
   an existing release fails rather than overwriting assets.

For a GitHub-only release of 12.1.2 the manual path is, equivalently:

```powershell
gh workflow run release.yml --ref master -f phase=build -f version=12.1.2 -f publish_crates=false
# Wait for the build to succeed; replace RUN_ID below with its run ID.
gh run download RUN_ID --name rustolonia-release-12.1.2 --dir release-assets
# In an up-to-date master checkout:
pwsh ./rust/prepare-release.ps1 -Checksums -SumsFile release-assets/SHA256SUMS
git add rust/rustolonia-sys/host-checksums.txt rust/rustolonia-nskia-sys/nskia-checksums.txt
git commit -m "Pin rustolonia 12.1.2 release host checksums"
git tag -a v12.1.2 -m "rustolonia 12.1.2"
git push origin master v12.1.2
gh workflow run release.yml --ref master -f phase=publish -f version=12.1.2 -f build_run_id=RUN_ID -f publish_crates=false -f draft=false
```

Do not push `vX.Y.Z` before committing all required host hashes: Cargo
downloads the source at the tag, not later commits on `master`. Wait for the
manual publication gate before telling consumers to use that tag. If any
source change is needed after staging the host build, run a new build before
tagging. Once the final tag or release exists, use a new version instead of
mixing changed source with the existing artifacts. `-FromRelease` remains
available to read checksums from an existing `vX.Y.Z` release, not for staging.
It warns but accepts older releases with no iOS assets; a partial iOS set is
rejected. Staged builds always require all three iOS host checksums.

The repository must allow GitHub Actions and the workflow's
`contents: write` permission to publish the release (and, for `phase = all`,
to push the checksum commit and tag; see `RELEASE_PUSH_TOKEN` above).
All five runner labels must be available to the repository (osx-x64 and
osx-arm64 share `macos-14`). No
additional secret is required for a GitHub-only release while `master` and
tags are unprotected. The provenance step
uses GitHub's `id-token: write` and `attestations: write` permissions.

Signing is enabled by setting the `AVALONIA_RUST_SIGN_COMMAND` repository
variable (see [Signing hook](#signing-hook)).

#### Publishing a new crate

crates.io accepts trusted publishing only for a crate that already exists,
so the `publish-crates` job cannot publish a crate's first version. Publish
the first release that contains a new crate (for example `rustolonia-nskia-sys`,
or the theme crates `rustolonia-theme`, `rustolonia-theme-fluent` and
`rustolonia-theme-simple`)
by hand:

1. Dispatch the release with `publish_crates = false`.
2. From a clean clone of the `vX.Y.Z` tag, a maintainer publishes every
   crate with a personal crates.io API token, using the job's command. Use a
   regular clone, not a `git worktree`: `cargo package` can fail in a
   worktree with "The system cannot find the path specified". Downloads must
   be on, so that packaging can verify `rustolonia-nskia-sys` against the
   release's libnskia. On Windows, libnskia needs the static C runtime:

   ```powershell
   git clone --branch vX.Y.Z --depth 1 https://github.com/Devolutions/rustolonia.git rustolonia-vX.Y.Z
   cd rustolonia-vX.Y.Z/rust
   $env:RUSTOLONIA_NO_DOWNLOAD = '0'
   $env:RUSTFLAGS = '-C target-feature=+crt-static'   # Windows only
   cargo login   # paste the personal token
   cargo publish --locked -p rustolonia-sys -p rustolonia-macros -p rustolonia-bindgen -p rustolonia-nskia-sys -p rustolonia-core -p rustolonia-theme -p rustolonia-theme-fluent -p rustolonia-theme-simple -p rustolonia-host -p rustolonia
   ```

   Run `cargo publish --dry-run` with the same arguments first. If a
   publication stops partway, run the command again without the `-p` entries
   already on crates.io.

3. On crates.io, add the other maintainers as owners of each new crate,
   and in its settings add a trusted publisher: repository
   `Devolutions/rustolonia`, workflow `release.yml`, environment
   `crates-io`. Then revoke the personal token if it was created for this.

Later releases publish the crate through the job.

## SBOM (EU CRA) scope

Rustolonia does not carry the upstream Avalonia producer's NUKE build or its
`SbomGenerator.cs`/Numerge infrastructure; none of that exists in this
repository. Rustolonia is not a NuGet package producer at all: every managed
project in this repository (`Avalonia.Host`, `Avalonia.Rust`,
`Avalonia.Rust.Interop`, `Avalonia.Projection.*`,
`Avalonia.ViewModelProjection.Tool`) is `IsPackable=false`, so there is no
shipped `.nupkg` for a package-level SBOM generator to cover. The published
crates (see [Crate publishing](#crate-publishing)) are covered by the Cargo
graph in the release SBOM.

What Rustolonia does ship is the packaged NativeAOT bundle produced by
[`package.ps1`](#deterministic-per-rid-artifact-layout) or `build-app.ps1`
for an external consumer, and that delivery is what
[`sbom.cdx.json`](#deterministic-per-rid-artifact-layout) inventories: every
delivered file's SHA-256 hash, plus the resolved third-party NuGet package
graph (from the host's already-restored `project.assets.json`) and Cargo
crate graph (from `Cargo.lock`), each recorded as a CycloneDX component with
a `purl`. This is a delivery-content and resolved-dependency-identity record,
not a NuGet-package-level SBOM generator and not a vulnerability or
license-compatibility scan; treat it as the inventory an EU CRA delivery
process consumes, not as the whole of that process.

## Tests

- `pwsh ./rust/tests/test-build-app.ps1` runs quick script-parser, helper,
  path/ownership, signing, manifest and scaffold regressions without a native
  build. All fixtures are created in an owned temporary directory.
- Add `-RunNativeSmoke` to build, package and launch a fresh external consumer
  for the current OS/architecture. On Linux, run under a display such as
  `xvfb-run -a pwsh ./rust/tests/test-build-app.ps1 -RunNativeSmoke`. Smoke builds
  do not invoke a user-configured signing service and clear the host override
  when launching so that the adjacent packaged host is exercised.
- `rust/rustolonia/src/runtime.rs` (`host_discovery_tests` module) and
  `rust/rustolonia/tests/host_discovery.rs` cover `discover_host_path`: the
  explicit override always winning (even to a nonexistent path), the
  adjacent-file lookup succeeding and failing, and the combined error naming
  both mechanisms -- all without requiring a published host.
- `pwsh ./rust/regenerate-and-build.ps1 -ValidateTemplate` scaffolds a temporary
  external consumer and generates its sources before compile-checking it as a
  standalone crate. The checked-in template contains placeholders and should
  not be compiled directly.
- `cargo package --workspace --exclude avalonia-sample` (see
  [Crate publishing](#crate-publishing)) is the packaging check for all three
  published crates.
- `package.ps1` self-verify their own output shape (the
  publish step fails the script if the host file is missing, the cargo build
  step fails it if the binary is missing) and were run end to end for
  `win-x64` while developing this stage, confirming the host, its native
  dependencies, the Rust binary, and a matching `checksums.sha256` land
  together in one deterministic directory.
- Desktop file integration is covered end to end from the managed picker core
  through the raw nano-COM vtables to the safe Rust API; the full table is in
  [DESKTOP_FILES.md](DESKTOP_FILES.md#tests).
