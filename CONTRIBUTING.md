# Contributing to Rustolonia

Rustolonia owns the Rust bindings, projection tools, managed interop and NativeAOT
host. Avalonia itself is a pinned producer dependency, not another copy of our
source tree.

## Prepare a checkout

Use Git with recursive submodules, PowerShell 7, the .NET SDK selected by
`global.json`, and a stable Rust toolchain with `rustfmt`. NativeAOT publishing also
needs the platform's native compiler/linker; see `rust/PLATFORMS.md` and
`rust/PRODUCTIZATION.md` for platform details.

The root `rust-toolchain.toml` selects stable Rust with `rustfmt`, including in CI.
Workflows invoke the runner's rustup directly, without a local wrapper or
third-party toolchain action. See
[CI action policy](rust/PRODUCTIZATION.md#ci-action-policy) before adding action
dependencies.

```powershell
git submodule update --init --recursive
pwsh .\avalonia-patches\apply-avalonia-patches.ps1 -AvaloniaRoot .\avalonia-src
pwsh .\rust\regenerate-and-build.ps1 -Configuration Release
```

The Rust build entry points also initialize the in-repository producer at the
revision recorded by the Git index, so a fresh or reused checkout cannot build
against a different `avalonia-src` revision. When updating the producer, stage
the new submodule gitlink with `git add avalonia-src` before regeneration.

The `avalonia-nskia` submodule pins Avalonia.NSkia, the Skia wrapper of the
Rust core's optional Skia renderer, with its own patches in `nskia-patches/`
(applied by `rust/static-deps/nskia/build-nskia.ps1`). It is needed only to
build that renderer's static library or to update its vendored Rust bindings;
see [nskia-patches/README.md](nskia-patches/README.md).

Open `Rustolonia.slnx` to navigate the eleven Rustolonia-owned managed projects.
Producer projects remain transitive project references, with their own build
configuration. When adding a project to the solution, pass
`--include-references false` so platform-specific producer projects do not become
unconditional solution entries.

## Choose the smallest relevant validation

Quick script, package-helper and scaffold cases do not compile native code:

```powershell
pwsh .\rust\tests\test-build-app.ps1
```

The Ubuntu APT mirror helper has a fixture test that does not modify the host:

```sh
python3 rust/tests/test-ubuntu-mirror.py
```

Alpine static-host source resolution has offline fixture tests:

```sh
python3 rust/tests/test-linux-musl-sources.py
```

The PR workflow also verifies current signed Alpine packages and source
checksums on x64 and ARM64; see `rust/PLATFORMS.md#alpine-dependency-updates`.

The standalone AXAML template has a copy-out Cargo check that blocks .NET:

```sh
bash rust/tests/test-axaml-template.sh
```

With `RUSTOLONIA_HOST_LIB` and `RUSTOLONIA_HOST_DIR` pointing at a matching
prebuilt host and a desktop display available, pass `--native-smoke` to run
the copied template's generated views and lifecycle fixture without .NET.

Managed tests and the Rust generator can run independently:

```powershell
dotnet test .\Rustolonia.slnx -c Release
cargo test --manifest-path .\rust\Cargo.toml -p rustolonia-bindgen --locked
cargo check --manifest-path .\rust\Cargo.toml -p rustolonia --examples --locked
```

The browser COM generator's assembly-loading regression runs without the
WebAssembly workload or a browser:

```powershell
dotnet test --project .\tests\Avalonia.Rust.BrowserCom.Generator.Tests -c Release
```

For native integration, `rust/build.ps1` publishes a host and runs the Rust
workspace against it. The explicit consumer smoke flow builds an application
outside the repository and launches its adjacent bundle:

```powershell
pwsh .\rust\build.ps1
pwsh .\rust\tests\test-build-app.ps1 -RunNativeSmoke
```

For a faster loop on host or AXAML changes, `rust/build-managed-host.ps1`
builds the host as a JIT-compiled assembly that Rust loads like the NativeAOT
library; point `RUSTOLONIA_HOST_LIB` at its output. It is a development aid
only: validate with the NativeAOT host. See
[rust/MANAGED_HOST.md](rust/MANAGED_HOST.md).

Native execution needs a matching OS/architecture and a desktop display. On a
headless Linux runner, use Xvfb for the consumer smoke flow. Cross-compilation
alone does not establish native runtime coverage.

Browser (WebAssembly) changes need the `wasm32-unknown-emscripten` Rust
target and the `wasm-tools` .NET workload. `build-browser.ps1` builds the
sample, links it into the browser host and publishes a static site; open it in
a browser to verify (see `rust/PLATFORMS.md#browser-webassembly`):

```powershell
cargo check --manifest-path .\rust\Cargo.toml --target wasm32-unknown-emscripten -p browser-sample
pwsh .\rust\build-browser.ps1 -Serve
```

The experimental NetWasm browser host (`host/NetWasm`) needs neither the
workload nor Emscripten. `build-netwasm.ps1` builds it. A Release build takes
about 50 minutes, and `-DotnetArgs '-p:NetWasmOptimization=O0'` cuts a rebuild
to about 10 (see `rust/PLATFORMS.md#browser-netwasm-experimental`):

```powershell
pwsh .\rust\build-netwasm.ps1 -Serve
```

`rust/package-netwasm-host.ps1` builds the release's NetWasm build kit, which
compiles C# only. `samples/browser-standalone/build.py --netwasm` compiles an
app with that kit (see `rust/PLATFORMS.md#prebuilt-netwasm-host`).

## Change the source of truth

Edit projection policy, schemas and generators rather than generated C#, Rust
or native headers. Regenerate related outputs together, preserve canonical LF
line endings, and inspect the resulting diff for unintended API changes.

Each generator records its files and content hashes in a checked-in
`.*.owned.json` sidecar. Keep these manifests with their outputs. Regeneration
prunes only previously owned, unmodified obsolete files and refuses conflicting
claims from another generator. Do not manually delete or rewrite the manifests
to bypass a conflict.

The two managed projection tools and `rustolonia-bindgen` accept `--check` before
their normal positional arguments. This compares outputs without creating or
rewriting them. `--check --normalize` is rejected rather than silently modifying
the view-model input.

COM interfaces are unversioned. The host and the crates ship together, so change
an interface in place: update its C# definition, Rust vtable and every
implementation in the same change. Never add a numbered successor (`IFoo2`) or
change an IID to signal a change. Follow
[rust/COMPATIBILITY.md](rust/COMPATIBILITY.md#native-abi); preserve regression
coverage when reorganizing old wave-named tests.

Application-specific schema, presentation and generated registry changes must
remain compatible with the explicit external-consumer path. Exercise both the
existing samples and an external consumer when changing that boundary.

## Keep producer and generated artifacts contained

Do not commit temporary compiler outputs, instantiated consumer applications,
or package bundles. Do not edit an unrelated checkout to make a local build
work. Producer changes belong in the documented patch set and upstreaming
tracker; keep the submodule revision unchanged unless intentionally updating the
supported producer contract.

`rustolonia`, `rustolonia-sys` and `rustolonia-bindgen` are published to
crates.io in lockstep with the prebuilt host tarballs of the matching GitHub
release; `avalonia-sample` stays `publish = false`. Follow the release
procedure in [rust/PRODUCTIZATION.md](rust/PRODUCTIZATION.md#releasing)
(`rust/prepare-release.ps1` and `.github/workflows/release.yml`); never bump a
crate version or publish by hand. Changing the host/ABI contract requires a new
version of all three crates.
