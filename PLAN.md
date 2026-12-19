# cinnarandr implementation plan

## Overview

`cinnarandr` is a local command-line tool that brings the everyday display
configuration workflows of `xrandr` to Cinnamon on Wayland. It talks directly to
Muffin's display configuration D-Bus service, so it works without wlroots, X11,
or a background daemon. The primary use case is binding keyboard shortcuts to
switch two monitors between mirrored and extended layouts.

## Goals

- List connected outputs, their current layout, and available modes.
- Mirror, extend, position, enable, disable, and reconfigure outputs atomically.
- Use an `xrandr`-style, order-sensitive `--output` clause interface.
- Default to temporary changes that are convenient for keyboard shortcuts, with
  an explicit `--persistent` option for saved layouts.
- Return clear, actionable errors and avoid changing anything when validation
  fails.
- Keep the implementation boring, small, and well tested.

## Non-goals

- X11/xrandr fallback or an XRandR compatibility layer.
- wlroots output management, GNOME's `org.gnome.Mutter` bus name, or other
  compositors.
- Custom mode creation, EDID parsing, display profiles, hotplug daemons, or
  automatic profile switching.
- Gamma, backlight, color management, or output properties.
- Creating or managing desktop keyboard shortcuts.
- Machine-readable JSON output.

## Stack and platform

- Rust (edition 2021), `clap` 4 for argument parsing, `zbus` 5 with its blocking
  API for D-Bus, `thiserror` for typed errors. Dependencies are version-pinned
  and `Cargo.lock` is committed.
- Target: the installed Cinnamon 6.4.13 / Muffin 6.4.1 on Wayland.
- D-Bus API:
  - Bus name: `org.cinnamon.Muffin.DisplayConfig`
  - Object path: `/org/cinnamon/Muffin/DisplayConfig`
  - Interface: `org.cinnamon.Muffin.DisplayConfig`
  - Methods used: `GetCurrentState`, `ApplyMonitorsConfig`
  - `ApplyMonitorsConfig` methods: `0` verify, `1` temporary, `2` persistent.
    In Cinnamon 6.4, method `2` triggers the "Keep these display settings?"
    dialog and a revert-on-timeout timer.
- Geometry follows Muffin: a logical monitor's size is derived from the anchor
  monitor's mode, swapped when the transform rotates, and divided by the scale
  in logical layout mode (not divided in physical layout mode). The current
  layout mode is passed back when Muffin reports that it can be changed.

## CLI shape

```text
cinnarandr                         # list outputs and layout
cinnarandr --query                 # same as above
cinnarandr [--persistent] [--dry-run] --output NAME [OPTIONS] [--output NAME [OPTIONS] ...]
```

Per-output options: `--mode WxH[@Hz]`, `--rate HZ`, `--auto`, `--off`,
`--same-as OUT`, `--left-of OUT`, `--right-of OUT`, `--above OUT`, `--below OUT`,
`--pos XxY`, `--primary`, `--rotate normal|left|right|inverted`,
`--scale FACTOR`.

## Features

### F1 — CLI foundation and display listing

- [x] Parse the command line with `clap`, including help/version and the
  default list action, using a parser that can be unit tested without spawning
  the process.
- [x] Read `GetCurrentState` from Muffin over the session bus into a typed model.
- [x] Render an `xrandr`-like listing: outputs, active/disabled state, current
  mode and refresh rate, geometry, rotation, scale, primary status, mirror
  groups, monitor identity, and available modes with current/preferred markers.
- [x] Give a helpful error when Muffin's service is unavailable or returns an
  error.

**Acceptance:** with a fixture or mock service, `cinnarandr` lists every
connected output, its modes, and the logical layout; `--help` and `--version`
work; the listing groups mirrored outputs under one geometry.

**Verification:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test`; later exercised against a real nested Muffin in F4.

### F2 — Display configuration planner

- [x] Implement a pure planner that applies an ordered list of output clauses to
  the current state and returns a complete desired configuration without talking
  to D-Bus.
- [x] Mirroring: `--same-as` joins outputs into one logical monitor, and
  existing mirror groups stay together unless a member is explicitly moved
  (`--same-as`/relative/`--pos`) or disabled. Any member's explicit
  `--mode`/`--auto` can drive the shared mode; other members keep a compatible
  current mode or select a compatible available mode. Incompatible explicit
  modes produce an actionable error.
- [x] Extending (`--left-of`, `--right-of`, `--above`, `--below`, `--pos`)
  creates a separate logical monitor and computes coordinates from final logical
  sizes, including rotation and scale.
- [x] Modes: `--mode WxH`, `--mode WxH@Hz`, `--rate HZ`, and `--auto` (preferred
  mode). Without `--rate`, choose the preferred mode for that resolution if
  marked, otherwise the highest refresh rate. With a rate, choose the closest
  available refresh rate within 1 Hz or report available rates.
- [x] Output controls: `--off`, `--primary`, `--rotate`, and `--scale`.
- [x] Enabling a disabled output without an explicit mode uses its preferred
  mode; if no position is given it is placed to the right of the rightmost
  logical monitor. Moving or resizing leaves explicit positioning to the user
  and never silently overlaps monitors.
- [x] Primary handling: the last explicit `--primary` wins; if the old primary
  is removed, promote the group that kept the old primary position/remaining
  primary member, otherwise the first remaining logical monitor. Exactly one
  active logical monitor is primary.
- [x] Preserve per-monitor underscanning by carrying `is-underscanning` state
  into `enable_underscanning`.
- [x] Enforce Muffin's layout validity rules: exactly one primary logical
  monitor; every logical monitor adjacent (edge-touching with overlap) to at
  least one other; no overlaps or gaps; bounding box anchored at `(0,0)` by
  translating the finished layout so its top-left is at the origin (which also
  makes `--left-of`/`--above` usable at the screen edge); and equal scales on
  all logical monitors when `global-scale-required` is reported.
- [x] Reject invalid plans with useful messages: unknown/disabled anchors,
  duplicate output clauses, conflicting options, mirroring when unsupported,
  incompatible mirror modes/scales, positioning cycles, overlapping rectangles,
  non-adjacent/gapped rectangles, disabling every output, scale not supported
  by the chosen mode, and no matching mode/rate.
- [x] Detect a plan identical to the current state.

**Acceptance:** table-driven tests cover mirror, unmirror/extend, relative and
absolute placement, resolution/rate/auto, disabled outputs, off, primary,
rotation, scale, multi-clause transactions, layout-mode geometry, no-op
detection, and every error class above.

**Verification:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (31 unit + 47 planner integration tests passing after QA fixes).

### F3 — Apply pipeline and xrandr-style configuration CLI

- [x] Complete the order-sensitive `--output` clause parser, including global
  `--persistent` and `--dry-run` flags allowed before, between, or after clauses.
- [x] Build and send `ApplyMonitorsConfig` with the exact Muffin signature,
  preserving `layout-mode` when Muffin reports
  `supports-changing-layout-mode`, and using method `0`/`1`/`2` for
  dry-run/temporary/persistent.
- [x] Orchestrate read → plan → apply with a bounded retry (3 attempts) when
  Muffin rejects a stale serial; do not retry non-stale errors.
- [x] Skip the D-Bus apply for a no-op temporary configuration; still allow
  `--dry-run` validation and `--persistent` saving.
- [x] Print clear status messages, including the Cinnamon confirmation hint for
  `--persistent`, and return exit code 0 on success, 1 on runtime/validation
  errors, and clap's usage code on argument errors.
- [x] Unit-test CLI parsing and provide a human-readable dry-run summary.

**Acceptance:** an invocation such as
`cinnarandr --output DP-1 --same-as DP-2` produces one atomic method-1 call;
`--persistent` uses method 2; `--dry-run` uses method 0; stale-serial failures
retry from a fresh read; invalid arguments never reach D-Bus.

**Verification:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (52 unit + 47 planner integration tests passing after F3; F3 QA
also verified real nested-Muffin flows and a scratch mock-bus retry/payload
matrix). F4 adds the committed mock-bus and nested-Muffin suites.

### F4 — Integration verification

- [x] Add integration tests that start a private session bus and a mock
  `org.cinnamon.Muffin.DisplayConfig` service, run the compiled binary against
  it, and assert recorded D-Bus calls and user-visible behavior for: listing,
  mirror/extend payloads, method selection, layout-mode preservation, stale
  serial retry, and error surfacing.
- [x] Add `scripts/e2e-nested-muffin.sh`, using the installed `Xvfb`,
  `dbus-run-session`, and `muffin --wayland --nested` with Muffin's dummy
  monitor manager (two outputs) to exercise the real service: list, dry-run,
  mirror, extend right, mode + primary, disable/re-enable, and a failing
  invalid-mode case.
- [x] Run the E2E script and record the result and any environment caveats.

**Acceptance:** `cargo test` passes with isolated mock-bus tests, and the E2E
script passes against real Muffin 6.4.1 under Xvfb.

**Verification:** `cargo test` (118 tests after F5's added help test: 53 unit +
18 mock-bus integration + 47 planner integration); `scripts/e2e-nested-muffin.sh`
(all 9 scenario groups pass against Muffin 6.4.1 on Xvfb). QA round 1 caught a
`/tmp/dbus-*` socket leak in the mock harness and a direct-inner-mode
`CARGO_TARGET_DIR` fallback bug; both were fixed. QA mutation checks (swapped
method codes, omitted layout-mode, disabled retries, broken mirror-group
rendering) were all caught by the suites.

### F5 — Documentation and final polish

- [x] README: what the project is, implemented features, prerequisites, build
  and install, command reference with shortcut examples, persistence/dialog
  behavior, architecture and directory map, how to add the next feature,
  testing instructions, known limitations, and MIT license.
- [x] Cross-cutting review for naming, duplication, dead code, error handling,
  and consistency; update `PLAN.md` and `DECISIONS.md`.
- [x] Confirm build, fmt, clippy, unit/integration tests, and E2E all pass; no
  unresolved TODOs without a recorded decision.

**Delivered:** `README.md` covers usage, keyboard shortcuts, mirroring, layout
rules, persistence, architecture/extending, testing, and limitations. Help now
states the temporary default and key conflicts, and `-h` prints short help while
`--help` prints long help with examples. QA round 1 found no blocking defects;
its six small README precision notes were applied (enable-mode wording for
mirror members, `--pos` sign syntax, primary fallback wording, HDMI-1 example
assumption, absent-resolution error wording, and next-feature hook names).

**Verification:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (118 passing: 53 unit + 18 mock-bus + 47 planner),
`scripts/e2e-nested-muffin.sh` (9/9 groups passing), and
`cargo install --path . --root <tmp>` + installed binary `--version`/`-h`/`--help`
verified by QA.

## Milestones and order

1. M0: plan, `.gitignore`, license, and minimal scaffold (this commit).
2. M1: F1 — read and list displays.
3. M2: F2 — planner and its tests.
4. M3: F3 — configuration CLI, payload, and apply pipeline.
5. M4: F4 — mock D-Bus suite and nested-Muffin E2E.
6. M5: F5 — README, cleanup, and final handoff.

Each feature is implemented by a subagent, reviewed, verified, committed by the
leader, and followed by a QA pass. `PLAN.md` and `DECISIONS.md` are updated as
work progresses.

## Verification commands

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/e2e-nested-muffin.sh
```

## Risks and mitigations

- **No live Cinnamon session:** use Muffin's dummy monitor manager in a nested
  compositor under Xvfb for real D-Bus verification; note the persistent-dialog
  path is verified against the API contract and mock, not by clicking Cinnamon's
  dialog.
- **Mirroring compatibility:** Muffin only accepts a logical monitor when all
  member modes yield the same logical size. The planner picks compatible modes
  where possible and otherwise explains the mismatch.
- **Concurrent display changes:** Muffin's serial guards against stale layouts;
  the client re-reads and replans up to three times.
- **Experimental layout modes:** layout mode 3 (global UI scaling) is passed
  through but not a primary target; document any observed limitation.
