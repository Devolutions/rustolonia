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
| `unread` | the core declares the property in `props.rs`, but no core or host code reads it (by constant or by `prop("Name")`): stored, never acted on |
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
cargo run -p my-app --features rustolonia/rust-core
rust/target/release/rustolonia-parity coverage coverage.jsonl
```

The summary lists the members the application relies on that are not
implemented, fail, or are silent. Fix those first.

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
- Objects are probed detached from any window. Layout results (`Bounds`,
  `DesiredSize`), templates applied on attach and rendering are not compared.
  The Jiffshot self-test on both hosts covers those end to end.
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
