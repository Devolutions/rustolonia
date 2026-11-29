# avalonia-patches

Additive patches against the [Avalonia UI framework](https://github.com/AvaloniaUI/Avalonia)
that rustolonia's NativeAOT host and projected TableView surface depend on.
They are meant to be applied to the `avalonia-src` submodule checkout pinned at
the upstream `12.2.0` tag (`5d9e6d1b0e87337f74f233bead580db186412357`) by
`apply-avalonia-patches.ps1`.

| Patch | Contents |
|---|---|
| `avalonia-controls.patch` | `IViewportRangeSource`, the TableView viewport hook, host friend access, and virtualization and viewport tests. |
| `avalonia-overlay-popups.patch` | Per-top-level `UseOverlayPopups` policy and optional `NativePopupShowRequested` continuation gate. Supports embedded popups or deferred native show without affecting other windows. |
| `avalonia-termination.patch` | Deferred macOS application termination for asynchronous shutdown coordination. |
| `avalonia-file-drag.patch` | Retains a macOS mouse event for a deferred native file-drag operation. |
| `avalonia-application-name.patch` | Names the default macOS application-menu holder from `Application.Name` before export, so both the menu item and submenu retain the application name when windows become key. |
| `avalonia-grid-invalidation.patch` | Invalidates Grid's cell cache and measure when row or column definitions are replaced or changed. |
| `avalonia-background-launch.patch` | Keeps accessory macOS launches from activating the Dock or application; stages the desired policy from `ShowInDock` and activates Regular launches after AppKit finishes launching. |
| `avalonia-browser-jsexception.patch` | Matches JavaScript errors in the browser storage provider by the `JSException` type name rather than by type, so Avalonia.Browser also builds under NetWasm, which declares `JSException` in `System` instead of `System.Runtime.InteropServices.JavaScript`. |
| `avalonia-netwasm-enum-accessors.patch` | Keeps the XAML compiler's untyped property accessors for enum-typed compiled bindings. NetWasm 0.15 rejects the typed accessors' function-pointer calls when they instantiate an enum from another assembly ([zion-sati/NetWasm#268](https://github.com/zion-sati/NetWasm/issues/268)); the untyped accessors box the value instead. |
| `avalonia-netwasm-commandbar.patch` | Moves `CommandBar`'s dynamic overflow computation out of `UpdateDynamicOverflow` into its own method, without changing behavior. NetWasm 0.15 drops part of the combined method when compiling it at `Oz` (NW1011, "reachable original blocks were not emitted"; [zion-sati/NetWasm#271](https://github.com/zion-sati/NetWasm/issues/271)). |
| `avalonia-browser-webgl-switch.patch` | Adds the `Avalonia.Browser.IsWebGlSupported` feature switch (on by default) around the WebGL render target. The NetWasm host turns it off, so the target and its `eglGetProcAddress` import, which NetWasm cannot link, are left out of the build. |
| `avalonia-browser-thread-detection.patch` | Falls back to starting a thread when the browser backend cannot look up `Thread.IsThreadStartSupported` by reflection. NetWasm deploys no reflection metadata, so the lookup throws `PlatformNotSupportedException`. |
| `avalonia-netwasm-layout-loop.patch` | Evaluates `LayoutManager.ExecuteLayoutPass`'s loop exit condition into a local before breaking. At `O0`, NetWasm 0.15 sends a `break` on a short-circuit (`\|\|`) condition, in a loop inside `try`/`finally`, back to the start of the loop, so the first layout pass never ended ([zion-sati/NetWasm#272](https://github.com/zion-sati/NetWasm/issues/272)). |

## Usage

```pwsh
# after cloning submodules (avalonia-src pinned to Rustolonia's producer SHA)
pwsh ./apply-avalonia-patches.ps1 -AvaloniaRoot ../avalonia-src

# CI / after bumping the submodule to a newer producer SHA
pwsh ./apply-avalonia-patches.ps1 -AvaloniaRoot ../avalonia-src -Check
```

Applying is idempotent: an already-patched checkout is detected and skipped.

Validated producer: the patch applies cleanly to the pinned checkout at
`5d9e6d1b0e87337f74f233bead580db186412357`; the patched producer build and the
relevant `Avalonia.Controls.UnitTests` suite remain the expected baseline for
Rustolonia's compatibility work.

## Maintenance

- Track upstream stable releases: pin the submodule to an Avalonia release tag
  (`release/X.Y` line, currently `12.2.0`), not `main`. Bump on each upstream
  patch release, run with `-Check` first, and rebuild/re-release.
- If a patch stops applying (typically because upstream shipped an equivalent
  change), apply with `git apply --3way`, drop the parts upstream now provides,
  regenerate the patch with `git diff --cached` in the submodule, and update
  `rust/release-manifest.json` (`producerPin`, patch `sha256`) and the
  upstreaming tracker below. Stage the new submodule gitlink before running
  Rustolonia's regeneration and build scripts.
- The projection follows the pinned API surface. When a bump ships new members
  on projected types, add them to `AvaloniaProjectionProfiles` (or classify them
  as gaps) and run `rust/regenerate-and-build.ps1`; new members surface as
  "Not included by projection policy" entries in `rust/projection.ir.gaps.txt`.
- The goal is for this directory to shrink to nothing as the changes are
  merged upstream.

## Upstreaming tracker

| Change | Status |
|---|---|
| `IViewportRangeSource` + TableView `NotifyVisibleRange` | candidate PR — additive, framework-generic |
| `TableViewColumn.MinWidth/MaxWidth` + layout/header integration | merged upstream (AvaloniaUI/Avalonia#22707, shipped in 12.1.6); removed from the patch |
| `TableViewColumn.IsVisible` | merged upstream (AvaloniaUI/Avalonia#22162, shipped in 12.1.3); removed from the patch |
| `TableViewRowAutomationPeer` | merged upstream (AvaloniaUI/Avalonia#22709, shipped in 12.1.6); removed from the patch |
| Column/row unit tests | upstream with the corresponding features; local viewport and virtualization tests remain |
| Default macOS application-menu holder uses `Application.Name` | candidate upstream fix; covered by Rustolonia's standalone and bundled native multi-window naming regression |
| Grid row/column definition changes invalidate cached cells | candidate upstream fix; covered by managed layout and native AXAML regressions |
| Accessory macOS startup does not activate the Dock or application | candidate upstream fix; covered by Rustolonia's bundled background-launch regression |
| `InternalsVisibleTo` for `Avalonia.Host` (+ tests) in `Avalonia.Controls.csproj` | rustolonia-specific; preferred fix is a public `CustomPopupPlacement` factory, after which this line disappears |
