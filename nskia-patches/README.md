# nskia-patches

Patches against [Avalonia.NSkia](https://github.com/AvaloniaUI/Avalonia.NSkia),
the Skia wrapper the Rust core's Skia renderer uses. They apply to the
`avalonia-nskia` submodule, in the order `rust/release-manifest.json` lists them
under `nskia.patches`, with `apply-nskia-patches.ps1`.

| Patch | Contents |
|---|---|
| `nskia-rust-bindings.patch` | A Rust emitter in NSkia's generator (`src/NSkia.Generator/RustEmitter.cs`) and the `rust/nskia-sys` crate it fills: raw bindings of every thunk, linked or loaded at run time, checked against the library's binding hash. It does not change the C thunks or the binding hash. |
| `nskia-static-library.patch` | `./build.sh Native --static` (CMake `NSKIA_STATIC`) for linux-*, win-* and osx-*: one static library with the Skia libraries merged in (`libnskia.a`, `nskia.lib`), and `nskia-link.txt`, the system libraries and frameworks to link with it, written to `native/out/<rid>-static/`. |

## Usage

```pwsh
git submodule update --init --recursive avalonia-nskia
pwsh ./nskia-patches/apply-nskia-patches.ps1 -NSkiaRoot ./avalonia-nskia

# Check that the patches apply to the pinned commit, leaving the checkout alone.
pwsh ./nskia-patches/apply-nskia-patches.ps1 -NSkiaRoot ./avalonia-nskia -Check
```

Applying is idempotent: an applied patch is skipped. Then:

- `rust/static-deps/nskia/build-nskia.ps1 -Rid <rid>` builds the static
  library (what CI's `build-nskia.yml` runs);
- `rust/sync-nskia.ps1` vendors the Rust bindings into
  `rust/rustolonia-nskia-sys` (the generator runs on Linux, with Docker:
  `./build.sh GenerateBindings` in `avalonia-nskia`). CI checks the vendored
  crate with `rust/sync-nskia.ps1 -Check`.

## Maintenance

- Bump the pin by checking out an upstream commit in `avalonia-nskia`, then
  run `-Check`. If a patch stops applying, apply it with `git apply --3way`,
  resolve, and regenerate it with `git diff` in the submodule (with the patches
  before it staged, so the diff holds only this one). Update `nskia.pin` and the
  patch `sha256` in `rust/release-manifest.json`, stage the new gitlink
  (`git add avalonia-nskia`), and re-run `rust/sync-nskia.ps1`.
- A new binding hash means a new libnskia: the `nskia` static-deps component
  is keyed on the pin and the patches, so CI rebuilds it.
- The goal is for this directory to shrink to nothing as upstream takes the
  changes.

## Upstreaming tracker

| Change | Status |
|---|---|
| Rust bindings generator and `nskia-sys` | candidate PR to AvaloniaUI/Avalonia.NSkia |
| Static library build (`--static`) | candidate PR to AvaloniaUI/Avalonia.NSkia |
