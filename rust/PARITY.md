# Host parity

An application talks to Avalonia only through the COM ABI in
`rustolonia-sys/include/avalonia-rust-abi.h`. Two hosts serve that ABI:

- the .NET NativeAOT host (`host/`, Avalonia itself), the reference;
- the Rust host (`rustolonia-host` on `rustolonia-core`), which must behave the
  same so an application can switch between them without changes.

`rustolonia-parity` checks that they do. It drives both hosts through the same
ABI and lists every difference, with enough context to fix each one.

## Run it

```powershell
pwsh ./rust/parity.ps1                         # every class and statics interface
pwsh ./rust/parity.ps1 -Type IAvnTextBox       # one or more interfaces
pwsh ./rust/parity.ps1 -FailOn not-implemented,create-failed   # gate (CI)
```

The script builds the tool and runs three steps, writing to
`rust/target/parity/`:

1. `probe --backend dotnet` writes `dotnet.json`.
2. `probe --backend rust --like dotnet.json` writes `rust.json`. It replays the
   exact values the .NET run sent, so both hosts get identical input.
3. `diff dotnet.json rust.json` writes `report.md` (for people) and
   `report.json` (for tools and agents), and prints the summary table.

A full run takes a few seconds per host.

The .NET host must be built from the current ABI header; a mismatched host is
refused at load. The script looks for one in this order: `-DotnetHost`, then
`RUSTOLONIA_HOST_LIB`, then a host published by `rust/build.ps1`
(`rust/target/dotnet-<rid>/…`), then the downloaded release host in the
rustolonia cache. After changing an interface, run `pwsh ./rust/build.ps1`
first.

## What the probe does

The tool generates a typed caller for every vtable slot of every interface
from the ABI header (`rustolonia-parity/build.rs`). Arguments go by value with
their exact C types. The probe therefore exercises each host exactly as an
application would, and depends on neither host's Rust wrappers.

For every class the control factory creates (`create_*`) and every statics
interface (`get_*_statics`), it:

| step | records |
|---|---|
| reads every getter on a fresh object | defaults; values that differ between two fresh objects are marked `volatile` and not compared |
| for each setter, on a fresh object: sets a value, reads it back, re-reads every other getter | `sent`, `readback`, and `effects` (the other properties that changed) |
| subscribes to and unsubscribes from every event | the HRESULTs |
| calls methods whose parameters are all outputs, and argument-less methods that are safe to call | the HRESULT and outputs |

Sample values come from the projection IR (`rust/projection.ir.json`):
- a different valid enum value;
- the opposite boolean;
- a parseable string for typed strings (key gestures, geometry, grid definitions, colours);
- a new object from the factory for interface-valued properties;
- a solid colour brush for brushes.

Returned objects are described by their most derived projected class. Value
objects such as brushes are described by their scalar state.

Every failing call records the host's `avn_get_last_error` message.

### Rust host routes

The Rust host's generic dispatcher answers any `get_X`/`set_X` by storing a
property named `X`. If the core declares no such property, the call succeeds
but nothing ever reads the value. This is the hardest kind of gap to spot, so
the host records how it served every call
(`rustolonia-host/src/coverage.rs`). Each probe entry carries that `route`:

| route | meaning |
|---|---|
| `explicit` | code written for this member |
| `prop-declared` | a property `rustolonia-core/src/props.rs` declares |
| `prop-dynamic` | **a name the core does not know: stored, never acted on** |
| `list` | a collection object over a property |
| `advise` | an event subscription (whether the core raises it is not checked here) |
| `hand` | a hand-written interface |
| `not-implemented` / `failed` | the call returned `E_NOTIMPL` / another failure |

## Reading the report

Findings are grouped by member: the same difference inherited by 60 classes is
one line that names the classes. Categories, most severe first:

| category | meaning |
|---|---|
| `create-failed` | the Rust host cannot create the class |
| `not-implemented` | Rust returns `E_NOTIMPL` where .NET succeeds |
| `fails` | Rust fails where .NET succeeds |
| `silent` | Rust accepts the setter, but the core has no such property |
| `unread` | the core declares the property in `props.rs`, but no core or host code, nor the fallback layer every theme loads (`rustolonia-theme/src`), reads it (by constant, by `prop("Name")` or by `{TemplateBinding Name}`): stored, never acted on |
| `readback` | after the same set, the value read back differs (often coercion: Avalonia clamps `CaretIndex` to the text, normalises `1*`) |
| `default` | a fresh object reports a different value |
| `effects` | the set changes other properties differently (setting `SelectedText` inserts text and moves the caret) |
| `event` | unsubscribing behaves differently |
| `method` | a method returns different outputs |
| `reference-fails` | .NET fails where Rust succeeds (informational) |
| `unprobed` | probed on one side only |

`report.json` holds the same groups as data. Each group carries:
- `category`;
- `member` (declaring interface and slot);
- `managed` (the Avalonia member, such as `Avalonia.Controls.TextBox.SelectedText`);
- `types`;
- `reference` and `candidate` values;
- `note` (the value sent, the Rust route, the error message).

## Explaining one member

```powershell
rust/target/release/rustolonia-parity explain IAvnTextBox.SelectedText
rust/target/release/rustolonia-parity explain TextBox.CaretIndex
rust/target/release/rustolonia-parity explain IAvnListBox.unselect_all
```

`explain` prints everything needed to close one gap:
- the IR entry, with its managed type;
- the ABI slots and their signatures;
- both hosts' probe readings, side by side, from `rust/target/parity/`;
- the Rust code that names the member;
- the core property constant, every place that reads it, or the fact that none exists;
- the Avalonia declaration the .NET host projects, and any C# host or projection code that names it.

The Avalonia sources come from the `avalonia-src` submodule. In a git worktree
without it, `explain` falls back to the main checkout's copy, or to
`RUSTOLONIA_AVALONIA_SRC`.

## Coverage of a real application

Set `RUSTOLONIA_HOST_COVERAGE=<file>` when running an application on the Rust
host. Every distinct (interface, member, route) the application uses is
appended to the file as JSON lines. Then summarise it:

```powershell
$env:RUSTOLONIA_HOST_COVERAGE = "$PWD/coverage.jsonl"
$env:RUSTOLONIA_CORE = "rust"
cargo run -p my-app --no-default-features --features rust-core
rust/target/release/rustolonia-parity coverage coverage.jsonl
```

The application must forward its `rust-core` feature to `rustolonia/rust-core`
and disable default features on that dependency so it does not enable both
cores.

The summary lists the members the application relies on that are not
implemented, fail, or are silent. Fix those first.

## Scene comparison: layout, templates and pixels

The probe checks members one at a time on detached objects. Scenes check what
an application actually sees: the same window built on both cores, laid out,
styled and rendered.

```powershell
pwsh ./rust/parity-scenes.ps1                    # every scene
pwsh ./rust/parity-scenes.ps1 -Scene Buttons     # one or more scenes
pwsh ./rust/parity-scenes.ps1 -FailOnNew         # gate: fail on findings not in the baseline
pwsh ./rust/parity-scenes.ps1 -UpdateBaseline    # accept the current findings
pwsh ./rust/parity-scenes.ps1 -SkipRun           # re-compare the last dumps
pwsh ./rust/parity-scenes.ps1 -Theme SimpleTheme  # both cores with Avalonia's Simple theme
```

Each scene is an AXAML file in `rust/parity-scenes/scenes/` whose `x:Class` is
its file name. `rust/parity-scenes` compiles them with rustolonia-bindgen, so
both cores receive the identical sequence of COM calls, then for each scene:

1. builds and shows the window, and waits until two consecutive visual-tree
   dumps match (layout and templates have settled);
2. writes `<scene>.json` with `IAvnApplication.DescribeVisualTree`: every
   visual's type, name, classes, pseudo-classes, bounds in window
   coordinates, visibility, opacity and text, and which visual is the
   window's content;
3. writes `<scene>.png` with `IAvnApplication.CaptureWindow`, rendered at
   scale 1 without a caret.

The script builds and runs a .NET-only runner (the reference), then rebuilds
and runs a Rust-only runner into `rust/target/parity-scenes/{dotnet,rust}`, then
`tools/ParityScenes` (C#) compares them and writes `report.md`, `report.json`,
`<scene>.diff.png` (.NET | Rust | differing pixels in red) and crops of the
visuals that differ most. The .NET host must include `DescribeVisualTree`, so
the script uses a host published from this revision (it publishes one on
Windows when none is found, or pass `-DotnetHost`/`-PublishHost`).

The comparison:

- starts at the window's content. The window chrome (the .NET window
  template, the overlay layers) differs by design and is only compared in
  pixels;
- aligns children by type and name (a longest common subsequence), so a
  missing template part is one `missing` finding, not a cascade;
- leaves out Avalonia's internal visuals that no application can reach, such
  as the Viewbox's `ViewboxContainer`: their children take their place
  (`InternalTypes` in `tools/ParityScenes/VisualTree.cs`);
- reports `size` and `position` (relative to the parent, 0.5 px tolerance) at
  the visual where a difference starts, plus `visibility`, `opacity`,
  `classes`, `pseudo` (ignoring `:pointerover` and focus) and `text`;
- charges each differing pixel (largest channel difference above 24 over
  white) to the deepest reference visual covering it, and reports `pixels`
  per visual, heaviest first. The note says whether moving the Rust capture
  by up to 3 px makes the visual match (`shifting Rust by (dx, dy) px leaves
  N`: a placement difference, look at layout rounding or alignment) or not
  (`no shift matches better`: a drawing difference), and how many of the
  pixels differ in luminance rather than only in colour. The crops stack .NET,
  Rust and the difference vertically when the visual is wider than tall.

Findings have stable ids (`scene|category|path`). `rust/parity-scenes/baseline.json`
lists the known ones (`baseline-simple.json` with `-Theme SimpleTheme`); the
report marks new findings and lists those fixed since the baseline, and
`-FailOnNew` fails on any new one.

Anti-aliased edges can land just over the pixel threshold on one machine and
under it on another (the CI runners report a few rounded corners that a
developer machine does not). `-UpdateBaseline` records only the findings of
the machine it runs on, so keep the entries the CI report adds when you
regenerate the baseline locally.

To cover more of Avalonia, add a scene: a `Window` of a fixed size with the
controls to compare, no animations and no time- or machine-dependent content.
Keep a scene focused on one area so its findings stay readable.

## In CI

The `host-parity` job of `.github/workflows/avalonia-rust.yml` publishes the
.NET host on Windows and runs both comparisons: the scenes with `-FailOnNew`,
then the probe with every non-informational category in `-FailOn`. Its
reports and images are uploaded as the `host-parity-win-x64` artifact. The
`rust-core` jobs run the rustolonia tests and the native AXAML fixture on the
Rust core (`RUSTOLONIA_CORE=rust`) on Windows, Linux and macOS. Both run in
parallel with `release-gate`, which runs the same applications on the .NET
core, so they do not lengthen the workflow.

## Workflow for closing gaps

1. Run `pwsh ./rust/parity.ps1`. Pick a group from `report.md` or `report.json`.
2. Run `rustolonia-parity explain <Interface>.<Member>` and read the Avalonia
   declaration and the .NET readings: the default, the coerced readback, the
   side effects.
3. Implement it in `rustolonia-core`: declare the property in `props.rs` and
   make the core act on it, or add a method arm in `rustolonia-host/src/dispatch.rs`.
   COM interfaces stay unchanged unless the ABI itself must change (see
   `COMPATIBILITY.md`).
4. Re-run with `-Type <Interface>` until the group is gone, then run the whole
   probe to check nothing else moved.

## Limits

- Only projected interfaces are probed (those in `avalonia-rust-abi.h`). The
  hand-written ones in `rustolonia-sys/src` (application, dispatcher,
  clipboard, storage, view models) are not covered yet.
- The probe works on objects detached from any window. Layout results
  (`Bounds`, `DesiredSize`), templates applied on attach and rendering are
  compared by the scenes instead, for the controls the scenes use.
- Scenes compile AXAML with rustolonia-bindgen, which does not yet support
  every construct: `TextTrimming` values (no string converter for
  `AvnTextTrimming`), the `x:Null` markup extension, and
  `FontWeight="SemiBold"` (the Rust enum names it `DemiBold`).
- Text rendering uses different font rasterizers: on Windows the .NET core
  draws ClearType (DirectWrite, coloured fringes) and the Rust core grayscale
  antialiasing, so glyph edges always differ and a TextBlock can show 20% of
  its area differing with nothing misplaced. A `pixels` finding on text
  matters when its `size` or `position` differs too, or when a shift matches
  better.
- Events are subscribed to but not raised. A route of `advise` does not prove
  the core raises the event; `explain` lists where the core raises it, if
  anywhere.
- Methods are called with probe arguments (a string, a fresh button, the
  first enum value, `1.0`) and the same arguments on both hosts, except those
  that open windows or popups (`show`, `open`, `close`, `run`, ...).
- `unread` is a static check: a property counts as read when its constant
  appears anywhere outside `props.rs`, even if that code only handles it
  partly. `explain` lists those places. It is reported whatever either host
  returned for the probe's value: a setter that rejects the probe's text on
  both hosts still stores what an application sends it.
- `reference-fails` is informational but usually worth fixing: when .NET
  rejects the probe's value (a `FormatException` for text it cannot convert),
  the Rust host should return the same HRESULT.
- Event probing assumes the caller cleans the stack, as on 64-bit targets.
  It is skipped on 32-bit x86.
