**Warning**: This tool is entirely vibecoded, with minimal oversight. It works for my use cases, but be careful if you use it yourself.

# cinnarandr

`cinnarandr` is an `xrandr`-style command-line tool for configuring displays on Cinnamon Wayland. It talks directly to Muffin's `org.cinnamon.Muffin.DisplayConfig` D-Bus service on the session bus, so it needs no background daemon and no wlroots or X11 layer. The primary use case is binding keyboard shortcuts to switch two monitors between mirrored and extended layouts.

Tested against Cinnamon 6.4.13 / Muffin 6.4.1 on Wayland, with automated tests against a mock D-Bus service and a real nested Muffin running under Xvfb (see [Testing](#testing)).

## Features

Implemented:

- Listing connected outputs, their modes, supported scales, current mode, rotation, scale, primary status, mirror membership, and the logical layout (`cinnarandr`, `--query`, `-q`).
- Mirroring (`--same-as`) and extending/positioning (`--left-of`, `--right-of`, `--above`, `--below`, `--pos`).
- Mode selection (`--mode WxH[@HZ]`, `--rate HZ`, `--auto`), disabling (`--off`), primary selection (`--primary`), rotation (`--rotate`), and scaling (`--scale`).
- Sticky mirror groups: existing mirrored outputs stay in one logical monitor unless a member is explicitly moved or disabled. Changing a member's mode, scale, rotation, or primary flag does not split the group; an explicit `--mode` or `--auto` on any member can drive the shared canonical mode, and other members keep or auto-select a compatible mode. Incompatible requests fail with an explanation.
- Atomic multi-output updates: all `--output` clauses are planned together and sent in one `ApplyMonitorsConfig` call.
- Temporary changes by default (Muffin method 1), with explicit `--persistent` (method 2, Cinnamon confirmation) and `--dry-run` (method 0, validate only).
- No-op detection for temporary commands (skips the D-Bus apply and prints `No changes.`).
- Stale-serial retry: when Muffin rejects a stale configuration, the tool re-reads the state and replans, up to 3 attempts total.
- Validation before D-Bus: unknown/disabled anchors, duplicate clauses, conflicting options, incompatible mirror modes/scales, overlapping or gapped layouts, disabling every output, unsupported scale, and missing modes/rates are reported without changing anything.
- Preserves per-monitor underscanning and the current `layout-mode` property (when Muffin reports that it can be changed).
- 118 tests (`cargo test`): 53 unit, 18 mock-bus integration, and 47 planner integration, plus 9 real nested-Muffin E2E scenario groups.

## Requirements and installation

### Runtime

- A Cinnamon Wayland session with Muffin's `org.cinnamon.Muffin.DisplayConfig` service available on the D-Bus session bus.
- Tested with Cinnamon 6.4.13 / Muffin 6.4.1. Other compositors and Cinnamon/Muffin versions are not supported or verified.
- X11 sessions are not supported; keep using `xrandr` there.

### Build requirements

- Rust and Cargo (tested with rustc/cargo 1.100).
- No `libdbus` development headers or extra system packages are needed: D-Bus is handled in pure Rust by `zbus` 5.15.0. The other dependencies are `clap` 4.6.10 and `thiserror` 2.0.21. Versions are pinned with `=` in `Cargo.toml`, and `Cargo.lock` is committed.

### Build and install

```sh
cargo build --release
./target/release/cinnarandr --help

cargo install --path .
# Installs to ~/.cargo/bin/cinnarandr by default (or $CARGO_HOME/bin).

# Optional per-user prefix:
cargo install --path . --root ~/.local
# Installs to ~/.local/bin/cinnarandr.
```

If the install directory is not on the PATH used by your desktop session, use the absolute binary path in keyboard shortcuts.

## Quick start and command reference

### Listing displays

With no arguments, or with `--query` / `-q`, `cinnarandr` lists the connected outputs, their modes, and the logical layout:

```console
$ cinnarandr
Screen: 3840x1080, layout physical, serial 1
LVDS1 connected 1920x1080+0+0 "Laptop Panel" (product "LVDS1 panel")
  current: 1920x1080@60, rotation normal, scale 1, primary
  modes:
    *+ 1920x1080@60 scales: 1, 2
       1280x720@60 scales: 1, 2, 3
LVDS2 connected 1920x1080+1920+0 "External Monitor" (product "LVDS2 panel")
  current: 1920x1080@60, rotation normal, scale 1
  modes:
    *+ 1920x1080@60 scales: 1, 2
       1280x720@60 scales: 1, 2
HDMI-1 connected disabled "Projector" (product "HDMI-1 panel")
  modes:
     + 1280x720@60 scales: 1, 2
       1920x1080@60 scales: 1, 2

Logical monitors:
  LVDS1: 1920x1080+0+0, scale 1, rotation normal, primary
  LVDS2: 1920x1080+1920+0, scale 1, rotation normal
```

Example output, not a fixed fixture. Notes:

- `Screen:` shows the logical bounding box, layout mode (`logical`, `physical`, or `logical-ui-scaling`), and Muffin's state serial.
- Active outputs show logical geometry (`WxH+X+Y`), current mode, rotation, scale, and `primary` when applicable.
- Mirrored active outputs also show `mirrored with ...` and `mirror group: ...` on their `current:` line.
- Disabled outputs show `connected disabled`.
- Mode lines are marked `*` for the current mode and `+` for the preferred mode; interlaced modes are suffixed `[interlaced]`. `scales:` lists the scales that mode supports (`none` if the list is empty).
- Connector names (`LVDS1`, `DP-1`, etc.) are the names to pass to `--output` and placement options.

### Configuration form

```text
cinnarandr [--persistent | --dry-run] --output <OUTPUT> [PER-OUTPUT OPTIONS] \
    [--output <OUTPUT> [PER-OUTPUT OPTIONS]]...
```

- Each `--output <OUTPUT>` starts a clause; per-output options following it apply to that output, up to the next `--output`.
- `--output=NAME` is also accepted.
- `--persistent` and `--dry-run` are global and may appear before, between, or after output clauses.
- `--query` and configuration clauses cannot be combined.
- Help (`-h`, `--help`) and version (`-V`, `--version`) may appear anywhere; help wins over version, and `--help` wins over `-h` if both are present.
- A bare `--output NAME` clause is valid (for an enabled output it requests no change; for a disabled output it enables it).
- Each output may appear at most once per command; duplicates are reported as a runtime error (`exit 1`).

### Options

Global options:

| Option | Description |
| --- | --- |
| `-q`, `--query` | List outputs, modes, and layout. This is the default action with no arguments. Cannot be combined with `--output`/configuration. |
| `--persistent` | Save the configuration (Muffin method 2). Cinnamon asks for confirmation before saving. Conflicts with `--dry-run` and requires at least one `--output` clause. Without it, changes are temporary (method 1). |
| `--dry-run` | Validate the configuration without applying it (Muffin method 0). Conflicts with `--persistent` and requires at least one `--output` clause. |
| `--output <OUTPUT>` | Begin a configuration clause for connector `OUTPUT`; repeat for multiple outputs. |
| `-h`, `--help` | Print short help (`-h`) or long help with conflicts and examples (`--help`). |
| `-V`, `--version` | Print `cinnarandr <version>`. |

Per-output options:

| Option | Description and constraints |
| --- | --- |
| `--mode WxH[@HZ]` | Choose a mode by resolution and optional refresh rate. Without `@HZ`, uses the mode marked preferred at that resolution if Muffin marks one, otherwise the highest refresh rate (non-interlaced wins ties). With `@HZ`, picks the closest refresh rate within 1.0 Hz, or errors listing available rates for that resolution (or available resolutions when the WxH itself is absent). Conflicts with `--auto`; cannot use `--mode WxH@HZ` together with `--rate`. |
| `--rate HZ` | Refresh rate for `--mode WxH`. Requires `--mode` without `@HZ`; value must be a finite positive number. |
| `--auto` | Use the preferred mode, falling back to the first available mode. Conflicts with `--mode` and `--rate`. |
| `--off` | Disable the output. Cannot be combined with any other per-output option. At least one output must remain active. |
| `--same-as OUTPUT` | Mirror with `OUTPUT`: join its logical monitor. |
| `--left-of OUTPUT`, `--right-of OUTPUT`, `--above OUTPUT`, `--below OUTPUT` | Place this output immediately on that side of `OUTPUT`'s final logical monitor (edge-adjacent; left/right align top edges, above/below align left edges). |
| `--pos XxY` | Request absolute layout coordinates as decimal integers with an optional leading `-` (for example `1920x0` or `-100x0`; a leading `+` is not accepted). Coordinates are translated along with the rest of the final layout so its bounding box starts at `(0,0)`. Overlaps and gaps are rejected. |
| `--primary` | Make this output's logical monitor primary. The last explicit `--primary` wins; exactly one logical monitor is always primary. |
| `--rotate normal\|left\|right\|inverted` | Set rotation (name matching is case-insensitive and whitespace-trimmed). `left` is 90° counter-clockwise, `right` is 270° counter-clockwise, and `inverted` is 180°. Flip transforms are reported by Muffin but cannot be set with this flag. |
| `--scale FACTOR` | Set a finite positive logical scale (for example `1.5`). The chosen mode must support the scale. |

Within a clause, placement options (`--same-as`, `--left-of`, `--right-of`, `--above`, `--below`, `--pos`) are mutually exclusive. Repeating an option in the same clause, or combining `--rate` with a mode that already includes `@RATE`, is a usage error.

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success, temporary no-op, `--help`/`-h`, or `--version`. |
| `1` | Runtime, planning, validation, or D-Bus error. The message is written to stderr prefixed with `cinnarandr: `. Nothing is applied when planning fails. |
| `2` | Command-line usage error from argument parsing. Nothing is sent to D-Bus. |

### Output messages

| Situation | Output |
| --- | --- |
| Temporary change applied | `Configuration applied.` |
| Temporary plan identical to current state | `No changes.` (no `ApplyMonitorsConfig` call is sent) |
| Persistent change sent | `Persistent configuration applied; confirm it in Cinnamon's "Keep these display settings?" dialog.` |
| Dry run | A `Planned configuration:` summary, then `Dry run: configuration is valid and was not applied.` |
| List/query | The listing described above |

The dry-run summary shows each logical monitor's `(x, y)`, scale, rotation, `primary` flag when set, its member connectors and chosen Muffin mode IDs, and `layout-mode: N` when that property will be sent.

## Recipes and keyboard shortcuts

Use the connector names reported by `cinnarandr`; the examples below assume `DP-1` and `DP-2` exist, and `HDMI-1` exists for the disable/re-enable examples.

### Common commands

```sh
# Mirror DP-1 with DP-2 (both show the same logical desktop)
cinnarandr --output DP-1 --same-as DP-2

# Extend: place DP-1 to the right of DP-2
cinnarandr --output DP-1 --right-of DP-2

# Extend to the left/above/below instead
cinnarandr --output DP-1 --left-of DP-2
cinnarandr --output DP-1 --above DP-2

# Choose a mode and make the output primary
cinnarandr --output DP-1 --mode 1920x1080 --rate 60 --primary
cinnarandr --output DP-1 --mode 1920x1080@59.94 --primary

# Use the preferred mode
cinnarandr --output DP-1 --auto

# Configure multiple outputs atomically in one command
cinnarandr \
  --output DP-1 --mode 1920x1080 --primary \
  --output DP-2 --mode 1920x1080 --right-of DP-1

# Absolute placement (must remain adjacent, no gaps)
cinnarandr --output DP-2 --pos 1920x0

# Rotate or scale
cinnarandr --output DP-2 --rotate left
cinnarandr --output DP-2 --scale 1.5

# Disable an output
cinnarandr --output HDMI-1 --off

# Re-enable an output next to another one
cinnarandr --output HDMI-1 --right-of DP-1

# Re-enable with the preferred mode, auto-placed right of the rightmost monitor
cinnarandr --output HDMI-1

# Validate without applying and print the plan
cinnarandr --dry-run --output DP-1 --same-as DP-2

# Save the layout persistently (Cinnamon asks for confirmation)
cinnarandr --persistent --output DP-1 --same-as DP-2
```

### Cinnamon keyboard shortcuts

`cinnarandr` does not create or manage shortcuts. Create them in Cinnamon:

1. Open **Settings → Keyboard → Shortcuts → Custom Shortcuts**.
2. Add a custom shortcut (for example named "Mirror displays" or "Extend displays").
3. Set the command to the absolute path of the binary plus arguments, for example:
   - Mirror: `/home/you/.local/bin/cinnarandr --output DP-1 --same-as DP-2`
   - Extend: `/home/you/.local/bin/cinnarandr --output DP-1 --right-of DP-2`
4. Assign a key binding to each shortcut.

Cinnamon's shortcut UI labels vary slightly by version. `cinnarandr` does not manage shortcuts.

### Toggle semantics

There is no built-in toggle state. Two shortcuts, one issuing the mirror command and one issuing the extend command, are the simplest way to switch layouts back and forth:

- `--output DP-1 --same-as DP-2` joins `DP-1` to `DP-2`'s logical monitor.
- `--output DP-1 --right-of DP-2` moves `DP-1` out to the right of `DP-2`.

Existing mirror groups stay together unless a member is explicitly moved (a placement option for that member) or disabled. For example, if `DP-1` and `DP-2` are mirrored, `cinnarandr --output DP-1 --mode 1280x720` changes the shared mode for the group and adjusts `DP-2` to a compatible mode rather than splitting them. To split them, give `DP-1` an explicit placement such as `--right-of DP-2`.

## How mirroring, geometry, and persistence work

### Mirror groups

Muffin models a logical monitor as one or more physical monitors with a shared position, scale, and transform, while each member monitor uses its own mode. `--same-as ANCHOR` joins the output to the anchor's logical monitor.

- Existing mirror groups are sticky: active outputs that already share a logical monitor stay grouped unless a member has an explicit placement request (`--same-as` to another output, `--left-of`/`--right-of`/`--above`/`--below`, or `--pos`) or is disabled with `--off`. Mode, `--auto`, `--primary`, `--rotate`, and `--scale` do not split a group.
- Canonical mode choice for a group: if any member has an explicit `--mode` or `--auto` request, the anchor's request wins, otherwise the first member (root first, then member order) with a request supplies the canonical mode. If no member requests a mode, the anchor's implicit mode is used (its current mode when active, otherwise its preferred mode, otherwise its first mode).
- Non-requesting active members keep their current mode when it supports the group scale and produces the same logical size as the canonical mode; otherwise a compatible mode is auto-selected (preferred, non-interlaced, highest refresh).
- Explicit/`--auto` mode requests on other members must produce the same logical size and support the shared scale, or the plan fails with an error naming the outputs and sizes/scales involved.
- Scale and rotation are shared logical-monitor properties. If several members specify `--scale` or `--rotate`, the values must agree (within floating-point tolerance for scale); conflicting values are errors.
- If Muffin reports `supports-mirroring = false`, any plan that leaves more than one monitor in a logical monitor is rejected before D-Bus.

### Layout rules and geometry

- A logical monitor's logical size is derived from its selected mode: width and height are swapped for 90°/270° rotations, then divided by the scale (rounded) in logical layout modes. Physical layout mode (2) does not divide by scale. Layout mode 3 (`logical-ui-scaling`) is treated as logical for geometry on a best-effort basis.
- If `--scale` is omitted for a mode that does not support the inherited scale, the planner falls back to the mode's `preferred_scale`, then `1.0`, then the first valid positive supported scale. An empty supported-scale list means unrestricted; a malformed non-empty list with no valid positive value is an error.
- Muffin's layout validity rules are enforced: logical monitors must have positive area, must not overlap, and with more than one monitor each must be edge-adjacent (sharing a positive-length edge) to another. Gaps and corner-only contact are rejected.
- Relative options (`--left-of`, `--right-of`, etc.) compute coordinates from final logical sizes, including rotation and scale, so they naturally produce adjacent layouts.
- The final layout's bounding box is translated so its top-left is at `(0,0)`. `--pos` coordinates are in that same coordinate space and translated with the rest of the layout; an explicit `--pos` layout with a gap is rejected.
- Exactly one logical monitor is primary. Explicit `--primary` flags are applied in order (last one wins). When the old primary is removed or split, primary stays with the group that inherited the old primary position without an explicit placement; failing that, it follows the first surviving member of the old primary group; failing that, it goes to the first group in final layout order (top-to-bottom, then left-to-right). The planner always emits exactly one primary.
- If Muffin reports `global-scale-required = true`, all logical monitors must use the same scale or the plan is rejected.

### Enabling disabled outputs

Any non-`--off` clause for a disabled output enables it:

- For a standalone output without `--mode` or `--auto`, it uses the preferred mode (falling back to the first available mode). A disabled output enabled as a mirror member instead selects a mode compatible with the group's canonical logical size (preferring its preferred mode, then non-interlaced, then highest refresh).
- Without an explicit placement (`--same-as`, relative option, or `--pos`), it is placed immediately to the right of the rightmost logical monitor, aligned with that monitor's top edge, so it cannot silently overlap existing displays.
- Stale `is-current` flags on modes of currently inactive outputs are ignored.

### Persistence and Muffin methods

| Invocation | Muffin method | Behavior |
| --- | --- | --- |
| Default (temporary) | 1 — Temporary | Applies immediately; not saved. If the planned configuration matches the current state, prints `No changes.` and sends no `ApplyMonitorsConfig`. |
| `--dry-run` | 0 — Verify | Validates with Muffin and prints the planned summary without applying. Still sent even when the plan is a no-op. |
| `--persistent` | 2 — Persistent | Triggers Cinnamon's "Keep these display settings?" confirmation. The layout is saved only after confirmation; Muffin reverts it if the dialog is not confirmed (the revert timer is roughly 20 seconds in Muffin 6.4). On confirmation, Cinnamon saves it to `$XDG_CONFIG_HOME/cinnamon-monitors.xml` (normally `~/.config/cinnamon-monitors.xml`). Still sent for a no-op plan so the current layout can be saved. |

Additional details:

- `--persistent` and `--dry-run` cannot be combined, and either requires at least one `--output` clause.
- The outgoing `layout-mode` property is preserved (sent with the current layout mode) only when Muffin reports `supports-changing-layout-mode = true`; otherwise it is omitted.
- Per-monitor `enable_underscanning` is copied from the current state when Muffin reports an `is-underscanning` value; it is omitted when the property is absent.
- A pending persistent confirmation is cancelled by an actual temporary apply. A temporary command that is a no-op prints `No changes.` and sends no apply, so it does **not** cancel the pending confirmation; issue a real temporary change or respond in the dialog.
- Stale serial retry: if Muffin rejects `ApplyMonitorsConfig` with `org.freedesktop.DBus.Error.AccessDenied` whose message mentions "stale", `cinnarandr` reads the state again (fresh serial), replans, and retries, up to 3 total attempts. Other errors are not retried. If all 3 attempts are stale, it exits 1 with an error naming the attempt count and last D-Bus error.

## Architecture and extending

### Request flow

```text
src/main.rs
  -> cli.rs (order-sensitive parser: global flags + --output clauses -> CliAction)
     -> app.rs (connect to session bus, read state, select method, plan, apply, retry)
        |-> muffin.rs (D-Bus: GetCurrentState -> DisplayState; PlannedConfig -> ApplyMonitorsConfig)
        |-> planner.rs (pure: DisplayState + [OutputRequest] -> PlannedConfig, or PlanError)
        |-> render.rs (listing text and dry-run planned summary)
```

- `cli.rs` owns argument order and usage errors; it validates option values and converts clauses into `OutputRequest`s.
- `app.rs` owns orchestration, apply-method selection, temporary no-op short-circuiting, stale-serial retries, and status output.
- `planner.rs` is pure and does not talk to D-Bus. It enforces Muffin's layout rules and selects modes/scales, mirror grouping, positions, and primary.
- `model.rs` holds the typed state decoded from `GetCurrentState`.
- `muffin.rs` holds the D-Bus constants, raw signatures, decoding/encoding, and error classification.
- `render.rs` formats state listings and planned-config summaries.

### Directory map

| Path | Purpose |
| --- | --- |
| `src/main.rs` | Process entry: parse CLI, run action, print `cinnarandr: ...` runtime errors, map exit codes. |
| `src/lib.rs` | Library module exports (`app`, `cli`, `model`, `muffin`, `planner`, `render`). |
| `src/cli.rs` | Order-sensitive parser (`HelpArgs`, `ClauseArgs`, `ConfigCommand`, `OutputClause`), help/version handling, value validation, conversion to planner requests, and CLI unit tests. |
| `src/app.rs` | Runtime orchestration: list/configure, apply method selection, no-op shortcut, stale-serial retry loop, and success messages. |
| `src/muffin.rs` | D-Bus session connection, `GetCurrentState` decoding, `ApplyMonitorsConfig` payload construction, error mapping, and unit tests. |
| `src/model.rs` | Typed display state (`DisplayState`, `Monitor`, `MonitorMode`, `LogicalMonitor`, `Transform`, `LayoutMode`, `StateProperties`) and helpers. |
| `src/planner.rs` | Pure planner (`plan`, `PlannedConfig`, `PlanError`): grouping, mode/scale selection, geometry, validation, primary selection, layout normalization, no-op comparison, and unit tests. |
| `src/render.rs` | xrandr-like state listing, dry-run planned-config summary, number formatting, and unit tests. |
| `tests/common/mod.rs` | Shared display-state fixtures (`default_state`, `mirrored_state`, `three_active_state`, `three_active_mirrored_state`). |
| `tests/planner.rs` | 47 planner integration tests covering plans, geometry, mirroring, primary, no-ops, and error classes. |
| `tests/dbus_mock.rs` | 18 integration tests running the compiled binary against a private session bus and mock DisplayConfig service. |
| `tests/dbus_support/mod.rs` | Per-test private `dbus-daemon` (`TestBus`), in-process mock service (`MockRig`), recorded applies, scripted errors, and CLI output assertions. |
| `scripts/e2e-nested-muffin.sh` | 9 scenario groups against real nested Muffin 6.4.1 under Xvfb and a private session bus. |
| `PLAN.md` | Feature plan, acceptance criteria, and verification record. |
| `DECISIONS.md` | Running log of architecture, behavior decisions, and QA notes. |

### Adding the next feature

A feature usually touches these layers in order:

1. **CLI (`src/cli.rs`)**: add the flag/field to `HelpArgs` (so it appears in help); for per-output options also add it to `ClauseArgs`, `into_output_clause`, `OutputClause`, and `is_per_output_option` (which recognizes per-output options written before `--output` for a clearer error). A new global flag goes through the pre-scan in `parse_from` into `ConfigCommand`. Update `to_request()` / `requests()`. Add unit tests for parsing, conflicts, invalid values, and help output if the help contract changes.
2. **Planner (`src/planner.rs`, `tests/planner.rs`)**: add fields to `OutputRequest`/`PlannedConfig` as needed, validate them in `validate_requests`, implement semantics in `plan`/`build_group_plans`, and update `is_noop` if the feature affects state comparison. Add focused planner tests for success, no-op, interactions with mirror groups, and every error class. If fixtures need new state shapes, add helpers in `tests/common/mod.rs`.
3. **Protocol (`src/muffin.rs`, `tests/dbus_support/mod.rs`, `tests/dbus_mock.rs`)**: update raw types/decode/encode for new D-Bus properties or methods, and update the mock's `raw_state`/`Mock` so mock tests mirror Muffin's wire format. Extend the signature unit tests and add payload/recorded-call tests.
4. **Rendering (`src/render.rs`)**: add listing or dry-run summary output and unit tests. Keep formatting stable and non-panicking for missing/odd values.
5. **E2E (`scripts/e2e-nested-muffin.sh`)**: add or extend a scenario group, assert stdout/stderr/exit code and post-command state, and ensure any new process is cleaned up. Update `README.md`, `PLAN.md`, and `DECISIONS.md` when behavior, counts, or assumptions change.

### D-Bus contract and invariants

Constants in `src/muffin.rs`:

- Bus name: `org.cinnamon.Muffin.DisplayConfig`
- Object path: `/org/cinnamon/Muffin/DisplayConfig`
- Interface: `org.cinnamon.Muffin.DisplayConfig`
- Methods: `GetCurrentState`, `ApplyMonitorsConfig`
- `ApplyMonitorsConfig` method codes: `0` verify (`--dry-run`), `1` temporary (default), `2` persistent (`--persistent`)

Wire signatures used:

- `GetCurrentState()` returns `(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})`:
  - `u` serial
  - monitors: `((connector, vendor, product, serial), modes, properties)`
  - logical monitors: `(x, y, scale, transform, primary, members, properties)`
  - global properties
- `ApplyMonitorsConfig` takes `(uua(iiduba(ssa{sv}))a{sv})`:
  - serial, method code
  - logical monitors: `(x, y, scale, transform, primary, monitors)`
  - monitors: `(connector, mode_id, properties)`
  - global properties

Mode IDs are strings in this Muffin API version. Known properties decoded from `GetCurrentState`: global `supports-mirroring` (default true), `layout-mode` (`1` logical, `2` physical, `3` logical-ui-scaling), `supports-changing-layout-mode` (default false), `global-scale-required` (default false), `max-screen-size`, `legacy-ui-scaling-factor`; monitor `display-name`, `is-builtin`, `width-mm`, `height-mm`, `is-underscanning` (absent means unsupported/`None`), `max-screen-size`; mode `is-current`, `is-preferred`, `is-interlaced`. Unknown property keys are ignored; wrong-typed known properties and unknown transform/layout-mode codes are decode errors. Flipped transforms (4–7) are modeled/rendered but cannot be set by the CLI.

Invariants the planner enforces before sending (matching Muffin 6.4.1 validation):

- Exactly one primary logical monitor.
- Positive-area, non-overlapping logical monitors; with more than one, every logical monitor shares a positive-length edge with at least one other (no gaps or corner-only contact).
- Bounding box top-left normalized to `(0,0)`; no offset layouts are sent.
- Uniform scale across logical monitors when `global-scale-required` is reported.
- No mirror group with multiple members when `supports-mirroring` is false.
- All active outputs appear exactly once; at least one output remains active (disabling all is rejected).
- Chosen mode exists on the monitor, supports the shared scale, and mirror members yield matching logical sizes.
- `layout-mode` is only sent when changing it is supported; `enable_underscanning` is only sent when the current state reported it.

## Testing

### Commands

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/e2e-nested-muffin.sh
```

### Suites and counts

`cargo test` currently runs 118 tests, all passing:

| Suite | Count | What it covers |
| --- | --- | --- |
| Unit tests (`src/*.rs`) | 53 | CLI parsing/help/conflicts, model round-trips/geometry, Muffin decoding/payload signatures, planner helpers, rendering/formatting, app method selection/error text. |
| Planner integration (`tests/planner.rs`) | 47 | Mirror/extend, sticky mirror groups, relative/absolute placement, rotation/scale geometry, mode/rate/auto selection, disabled outputs, `--off`, primary selection, layout modes, global scale, no-op detection, and plan error cases. |
| Mock-bus integration (`tests/dbus_mock.rs`) | 18 | Compiled binary against a private `dbus-daemon` and in-process mock DisplayConfig service: listing, payloads, underscanning/layout-mode handling, methods 0/1/2, no-op rules, stale retries (3 attempts), non-retryable errors, plan/usage errors, missing service. |

### Mock-bus isolation

Each mock-bus test starts its own private `dbus-daemon --session` listening on an explicit `unix:path` inside a per-test temporary directory (mode `0700`) and starts an in-process zbus service named `org.cinnamon.Muffin.DisplayConfig`. Tests point the binary at that private bus via `DBUS_SESSION_BUS_ADDRESS` and never touch the user's session bus. The daemon is killed/reaped and its socket directory removed on drop. `dbus-daemon` must be available on `PATH` to run these tests.

### Nested-Muffin E2E

`scripts/e2e-nested-muffin.sh` verifies the compiled binary against a real Muffin 6.4.1 DisplayConfig service:

- Requires bash, `cargo`, `dbus-run-session`, `Xvfb`, `muffin`, `gdbus`, `awk`, `grep`, and `mktemp`.
- Builds the debug binary (`cargo build`; respects `CARGO_TARGET_DIR`), then re-executes itself inside `dbus-run-session` on a private session bus.
- Selects a free X display in `:90..:199`, or uses `CINNARANDR_E2E_DISPLAY` (for example `:97` or `97`).
- Starts `Xvfb` and nested Muffin (`muffin --wayland --nested --no-x11 --sm-disable`) with two dummy monitors and a private `XDG_RUNTIME_DIR`.
- Runs 9 scenario groups: list/query/version/help basics, dry-run mirror, temporary mirror, mode change on a mirrored pair, extend, multi-clause modes/primary/relative placement, disable/re-enable, persistent mirror with immediate temporary cancel, and error paths with state-unchanged checks.
- Cleans up Muffin and all descendants, Xvfb, and temporary directories. Bus/service noise is captured to a temporary log and printed only on failure; a couple of AT-SPI/zenity informational lines may still appear on stdout during the persistent step.
- For manual nested testing, Muffin's dummy monitor manager is controlled with `MUTTER_DEBUG_NUM_DUMMY_MONITORS=2` and `MUTTER_DEBUG_DUMMY_MODE_SPECS=1920x1080@60:1280x720@60:800x600@60`. Do **not** set `META_DUMMY_MONITORS`: in this Muffin build it registers the dummy manager twice and segfaults during init.

## Known limitations

- No X11 support: use `xrandr` on X11 sessions. Only Cinnamon/Muffin 6.4's DisplayConfig interface is targeted; other compositors and versions are unverified.
- No custom mode creation or EDID parsing, no display profiles/autorandr/hotplug automation, no JSON output, and no shortcut management.
- No gamma, backlight, color, underscanning, or other output property controls. Underscanning is preserved, not settable.
- Flipped transforms (reported by Muffin as transforms 4–7) are displayed but cannot be set with `--rotate`.
- `--persistent` relies on Cinnamon's confirmation dialog and is not a profile manager; every invocation computes a layout from the current state rather than storing named profiles.
- Layout mode 3 (`logical-ui-scaling`) is passed through and treated as logical for geometry on a best-effort basis; it is not a primary test target.
- Manual `--pos` coordinates cannot create gaps or overlaps (Muffin rejects separated layouts), and coordinates may be translated when the layout is normalized to the origin. Relative placement options always produce adjacent layouts.
- Mirroring requires compatible logical sizes and shared scale/rotation; incompatible explicit modes, scales, or rotations produce errors instead of being silently adjusted.
- Real hardware may reject modes or transforms that Muffin advertises; errors are surfaced to the caller.
- No live-hardware test coverage: verification uses fixtures, mock D-Bus, and nested Muffin with dummy monitors under Xvfb. Persistent confirmation behavior is verified through the method-2 call contract/mock and nested run rather than clicking Cinnamon's dialog on real hardware.
- A temporary command that is a no-op (`No changes.`) does not send an apply, so it does not cancel a pending persistent confirmation. Changes are temporary unless `--persistent` is confirmed.

## License

MIT. Copyright (c) 2026 KHTangent. See [LICENSE](LICENSE).
