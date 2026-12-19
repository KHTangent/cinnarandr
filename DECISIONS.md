# Decisions and assumptions

This is a running log. Entries are added or revised as the project develops.

## D1 — CLI style

**Decision:** `cinnarandr` uses an order-sensitive, `xrandr`-style `--output`
clause interface. With no configuration flags it lists the current state;
`--query` is an explicit alias for listing.

**Why:** the product owner asked for commands equivalent to
`xrandr --output DP-1 --same-as DP-2`, including use in keyboard shortcuts.
Convenience subcommands were offered and declined.

## D2 — Persistence default

**Decision:** changes are temporary (D-Bus method `1`) by default. `--persistent`
selects method `2`, which triggers Cinnamon's "Keep these display settings?"
confirmation dialog. `--dry-run` selects method `0` (verify only).

**Why:** keyboard shortcuts should not require confirming a dialog every time.
The product owner approved this default.

## D3 — D-Bus library

**Decision:** use `zbus` 5.15.0 with its blocking API instead of the `dbus`
crate that binds to `libdbus`.

**Why:** the product owner asked for Rust and D-Bus and allowed the libraries to
be chosen. `zbus` is pure Rust, needs no extra development headers, and supports
the dynamic/nested signatures used by the DisplayConfig interface. The plan
calls the library "zbus 5" (not v1 `dbus`) and pins the exact version.

## D4 — License

**Decision:** MIT (Copyright 2026 KHTangent). Approved by the product owner.

## D5 — Target API

**Decision:** target the installed Cinnamon 6.4.13 / Muffin 6.4.1.

- Bus name: `org.cinnamon.Muffin.DisplayConfig`
- Object path: `/org/cinnamon/Muffin/DisplayConfig`
- Interface: `org.cinnamon.Muffin.DisplayConfig`
- `GetCurrentState()` returns
  `(u32 serial, monitors, logical_monitors, properties)`.
- `ApplyMonitorsConfig(serial, method, logical_monitors, properties)` uses
  `a(iiduba(ssa{sv}))` for logical monitors.

Muffin's interface XML is the source of truth; older `GetResources` /
`ApplyConfiguration` methods are not used.

## D6 — Layout mode handling

**Decision:** preserve the current `layout-mode` property by sending it back
only when `GetCurrentState` reports `supports-changing-layout-mode = true`.
Otherwise send an empty properties map so Muffin uses its default mode.

**Why:** Muffin rejects `layout-mode` when it lacks the capability, but omitting
it when the capability is present could reset a non-default mode.

## D7 — Mirroring semantics

**Decision:** `--same-as ANCHOR` joins the selected output to the anchor's
logical monitor. **Existing mirror groups are sticky:** active outputs that are
currently in the same logical monitor remain together unless a member has an
explicit placement request (`--same-as`, `--left-of`/`--right-of`/`--above`/
`--below`, or `--pos`) or is disabled with `--off`. Mode, `--auto`, `--primary`,
`--rotate`, and `--scale` clauses do not split a mirror group.

The group's canonical mode is chosen by priority: (1) the anchor/root's own
mode request, (2) the first member (root first, then final member order) with a
mode request (`--mode` or `--auto`), (3) the root's implicit mode (current when
the root is active, else preferred, else first available). Non-requesting
members keep their current mode if it supports the group scale and produces the
canonical logical size; otherwise they auto-select a compatible mode (preferred,
non-interlaced, highest refresh, original order). Members with explicit/`--auto`
requests must match the canonical logical size and shared scale, or the plan
errors with an actionable message.

When a disabled member is not currently active, any stale `is-current` flag on
its modes is ignored. Scale and rotation are shared logical-monitor properties;
explicit values requested on any member must agree. `UnsupportedScale` names
both the mode's output and the member that requested the scale.

**Why:** Muffin models mirroring as multiple monitors in one logical monitor,
each with its own mode and one shared scale/transform. Requiring identical
physical modes is unnecessary, but logical sizes must match. Sticky membership
means `cinnarandr --output DP-2 --mode 1920x1080 --primary` on an existing
mirror behaves as users expect instead of splitting the pair and colliding at
the same coordinates.

*Correction:* a mirror group shares one scale, so two members must produce the
same logical size at that same scale (for example both 2560x1440 at scale 2, or
both 1920x1080 at scale 1).

## D8 — Enabling disabled outputs

**Decision:** any non-`--off` clause for a disabled output enables it. Without
`--mode`/`--auto` it uses the preferred mode. Without an explicit position it is
placed immediately to the right of the rightmost logical monitor, aligned with
that monitor's top edge, so it cannot silently overlap an existing display.

## D9 — Mode and rate selection

**Decision:** `--mode WxH` without a rate chooses the mode marked preferred if
one has that resolution, otherwise the highest refresh rate. With `--rate` or
`WxH@Hz`, choose the closest refresh rate within 1.0 Hz, otherwise error and
list the available rates. Interlaced modes are eligible like any other mode.
`--auto` selects the mode marked preferred, falling back to the first mode.

Implicit scale fallback (when no explicit `--scale` was requested and a new mode
does not support the inherited/default scale) picks the mode's
`preferred_scale`, then `1.0`, then the first valid supported scale. An empty
`supported_scales` list is treated as unrestricted. A non-empty list with no valid positive
supported scale is a `NoUsableScale` error rather than silently emitting an
unsupported value.

## D10 — Geometry and layout modes

**Decision:** logical sizes are computed like Muffin:
swap width/height for rotated transforms, divide by scale with `f64::round`
in logical layout modes, and do not divide in physical layout mode (2). Layout
mode 3 is passed through and treated as logical for geometry on a best-effort
basis; it is not a primary test target.

## D11 — Primary monitor reassignment

**Decision:** explicit `--primary` flags are applied in order, so the last one
wins; multiple final groups cannot claim primary. When the old primary logical
monitor is removed or split, primary stays with the group that inherited the old
primary position without an explicit placement; failing that, it follows the
first surviving member of the old primary group; failing that, it goes to the
first remaining logical monitor in layout order. The planner always emits
exactly one primary.

## D12 — Rotation names

**Decision:** follow `xrandr`/Wayland conventions: `left` is 90° counter-clockwise
(Wayland transform 1), `right` is 270° counter-clockwise (transform 3), and
`inverted` is 180° (transform 2). Flipped transforms reported by Muffin (4–7)
are displayed but cannot be set directly by this CLI.

## D13 — Mirroring capability

**Decision:** if `GetCurrentState` reports `supports-mirroring = false`, any
plan that leaves multiple monitors in one logical monitor is rejected before
D-Bus.

## D14 — Muffin layout validity rules

**Decision (discovered from Muffin 6.4.1 source while preparing F2):** the
planner enforces the same structural rules as
`meta_verify_monitors_config` / `meta_verify_logical_monitor_config`:

- Exactly one logical monitor is primary.
- Logical monitors do not overlap and must have positive area.
- Every logical monitor must be edge-adjacent to at least one other logical
  monitor when there is more than one; gaps and corner-only contact are
  rejected. Relative placement options always produce adjacent rectangles; an
  explicit `--pos` layout with a gap gets a clear error.
- The bounding box's top-left must be `(0,0)`. Because relative commands such as
  `--output B --left-of A` naturally produce negative coordinates, the planner
  resolves the layout first and then translates all logical monitors by the
  same offset so the top-left is at the origin. Relative positions are
  preserved; `--pos` values are in the same translated coordinate space.
- Muffin rejects negative positions and offset layouts, so `--pos` is
  normalized with the rest of the layout rather than allowing an invalid plan.
- If `global-scale-required` is true, all logical monitors must use the same
  scale; conflicting scales are rejected with a clear error.

## D15 — Test infrastructure

**Decision:** the product owner installed `xvfb` so the project can run a real
nested Muffin instance with two dummy monitors under `Xvfb` and a private
`dbus-run-session` bus. Mock D-Bus tests use a private `dbus-daemon` per test so
they never touch the developer's session bus.

The working nested-Muffin recipe on this machine is:
`Xvfb :97 -screen 0 1280x1024x24 -nolisten tcp` plus
`MUTTER_DEBUG_NUM_DUMMY_MONITORS=2 MUTTER_DEBUG_DUMMY_MODE_SPECS=1920x1080@60:1280x720@60:800x600@60`
and `muffin --wayland --nested --no-x11 --sm-disable` inside
`dbus-run-session`. Do **not** set `META_DUMMY_MONITORS`: in Muffin 6.4.1 it
forces the dummy manager a second time and segfaults in
`meta_backend_get_settings` during init. Nested Muffin already uses the dummy
monitor manager, so the `MUTTER_DEBUG_*` tuning variables work without it.

F1 QA (independent reviewer) passed with no blocking defects: 24 tests,
fmt/clippy clean, real nested-Muffin listing verified for two outputs, mirror
(including rotation), physical layout-mode geometry, and the no-service error
path. Non-blocking notes kept for later polish: the `Screen:` header omits
bounds if a logical monitor is malformed, non-integer logical-mode rounding
lacks a dedicated live check, and non-method zbus failures are labelled
"protocol error".

F2 QA (independent reviewer) passed with no blocking correctness bugs. Its 21
scratch adversarial tests all passed. It exposed one real UX/semantic gap:
existing mirror groups were split whenever a request touched only one member
(e.g. changing that member's mode, scale, or primary), causing an overlap error.
The fix made existing mirror groups sticky unless explicitly split by a
placement clause or `--off`, and let an explicit/`--auto` mode on any member
drive the group's canonical mode. The same fix addressed three low-severity
notes: scale-error attribution names the requester, inactive members ignore
stale `is-current` flags, and malformed non-empty supported-scale lists produce
`NoUsableScale` instead of inventing scale 1.0. After the fix: 77 tests pass
(31 unit + 46 planner integration), fmt and clippy clean. QA round 2 focused on
the revised sticky-group behavior: 20 directed scratch tests plus 12,000
randomized request/state combinations all passed with no invariant violations
or panics. One low-severity note (self-`--same-as` inside an existing mirror
caused an overlap error) was fixed by treating self-`--same-as` as staying in
place; a dedicated test covers it, bringing the suite to 78 tests (31 unit + 47
planner integration).

## D16 — State decoding and display conventions

**Decision:** `GetCurrentState` is decoded with typed tuple deserialization.
Wrong-typed known properties and unknown transform/layout-mode codes are hard
decode errors naming the offending property or value; unknown property keys
are ignored. Flipped transforms (4–7) are modeled and rendered but cannot be set
by the CLI. The `primary` marker is shown for every member of a primary logical
monitor because Muffin attaches `primary` to the logical monitor, not to an
individual member. Layout mode 3 renders as `logical-ui-scaling`.

## D17 — F3 CLI and application details

**Decision:** the order-sensitive parser pre-scans help/version flags anywhere
(help wins over version if both are present), then strips global
`--persistent`, `--dry-run`, and `--query`/`-q` flags before splitting on
`--output`/`--output=NAME`. Clap validates each output clause with its own
options and conflict rules; semantic conflicts are usage errors (exit 2).
Connector names must be non-empty, non-whitespace, and must not start with `-`.
`--rate` and `--scale` accept hyphen-prefixed values so negative/invalid values
produce clean validation errors; `--mode` rate text allows only digits and `.`
(no signs/exponents/spaces); `--pos` accepts signed i32 coordinates. Repeated
output clauses are passed to the planner, which reports duplicates at runtime
(exit 1). A bare `--output NAME` clause is valid. `--persistent` and `--dry-run`
conflict with each other; either requires `--output`; `--query` conflicts with
configuration. Candidate mode IDs are Muffin mode strings.

**Application details:** runtime errors are prefixed `cinnarandr: ` on stderr and
exit 1; Clap usage errors exit 2; help/version exit 0 on stdout. Temporary
success prints `Configuration applied.`; persistent success prints the
confirmation hint; dry-run prints the planned summary then
`Dry run: configuration is valid and was not applied.`; temporary no-ops print
`No changes.` and skip Apply, while dry-run and persistent always send Apply.
The dry-run summary lists logical-monitor positions, scale, rotation, primary
flag, connector + mode IDs, and `layout-mode` when present; it does not include
logical pixel dimensions because `PlannedConfig` intentionally stores only what
the D-Bus payload needs. `AppError::Plan` boxes `PlanError` to satisfy Clippy's
large-error lint. Stale serials retry up to 3 total attempts with a fresh
`GetCurrentState` each time. Muffin's persistent (method 2) confirmation may be
implemented with Cinnamon's dialog or, in a nested session without Cinnamon, a
zenity fallback; a no-op temporary command does not send Apply and therefore
does not cancel a pending persistent confirmation.

F3 QA (independent reviewer) found no blocking defects. It verified unit tests,
CLI stream/exit-code behavior, real nested-Muffin mirror/extend/mode/scale/
rotate/primary/off/dry-run/persistent flows, and a scratch mock-bus matrix for
payloads, no-op rules, stale retries (including fresh serials), non-retryable
errors, and plan errors. Non-blocking observations for F5 polish: help should
state the default is temporary and summarize key conflicts; `-h` currently
prints the same long help as `--help` (whose text says `-h` gives a summary);
per-clause Clap errors lack the full `Usage`/`For more information` footer of
top-level errors; and pre-scanned help/version flags win even when placed where
a missing option value would otherwise be an error.

**F5 follow-up:** the help text now states the temporary default, the method
numbers, and the key global/per-clause conflicts, and `-h` prints Clap short
help while `--help` prints long help with examples. The per-clause error footer
and pre-scanned help/version precedence remain as recorded non-blocking
observations; README documents that help/version may appear anywhere and that
help wins over version.

## D18 — F4 integration harness

**Decision:** committed integration tests (`tests/dbus_mock.rs` with
`tests/dbus_support/mod.rs`) use a per-test private `dbus-daemon` listening on
an explicit `unix:path` inside a `cinnarandr-testbus-<pid>-<n>` directory
(mode 0700), plus an in-process zbus mock of
`org.cinnamon.Muffin.DisplayConfig` built from the normal fixture states. The
bus child and socket directory are removed on drop, including on startup
failures, and no test touches the developer's session bus. There are 18 mock
tests covering listing, mirror/extend payloads, underscanning/None properties,
layout-mode inclusion/omission, methods 0/1/2, temporary/dry-run/persistent
no-op rules, stale retries with fresh serials (max 3), non-retryable errors,
plan/usage/duplicate errors, and missing service.

`scripts/e2e-nested-muffin.sh` builds the binary, re-execs itself inside
`dbus-run-session`, starts a free-display `Xvfb` and nested Muffin 6.4.1 with
two dummy monitors, and runs nine scenario groups (list/query/help/version,
dry-run, mirror, sticky mirror mode change, extend right, multi-clause
mode+primary+relative placement, disable/re-enable, persistent + immediate
temporary cancel, error paths with unchanged state). It needs bash plus `cargo`,
`dbus-run-session`, `Xvfb`, `muffin`, `gdbus`, `awk`, `grep`, and `mktemp`.
Cleanup recursively terminates all Muffin descendants across all thread child
lists, then Xvfb, and removes temp dirs. E2E bus noise is captured to a temp log
and only printed on failure; activated AT-SPI/zenity services can still emit a
couple of informational lines on stdout during the persistent step.

F4 QA (independent reviewer) passed functionality and mutation checks (swapped
method codes, omitted layout-mode, disabled retries, and broken mirror-group
rendering were all caught; 20 repeated mock runs had no flakes; E2E passed from
the repo, from `/tmp`, with forced display, stale locks, and failure paths).
Its one blocking finding — each mock test leaked a `/tmp/dbus-*` socket because
SIGKILL prevented dbus-daemon cleanup — was fixed by the explicit per-test
socket directory above, along with the direct-inner-mode `CARGO_TARGET_DIR`
fallback bug, all-thread descendant cleanup, a dependency preflight, stderr
diagnostics, and a short post-cancel state recheck. After the fix: 118 tests
pass in the final suite (53 unit including F5's help test + 18 mock-bus + 47
planner), `/tmp/dbus-*` count is unchanged across `cargo test`, and all 9 E2E
scenario groups pass.

## D19 — Out-of-scope options

**Decision:** no JSON output, no reflection option, no `--reflect`, no custom
mode creation, and no Top-level `mirror`/`extend` subcommands. These were not
requested and would enlarge the CLI surface without serving the core shortcuts.

## D20 — F5 documentation and final state

**Decision:** `README.md` is the user and developer entry point: features,
requirements/install, command reference, keyboard-shortcut recipes, mirroring
and Muffin layout rules, persistence/confirmation behavior and save path,
architecture and extension guide, D-Bus contract/invariants, testing, known
limitations, and MIT license. CLI help was polished to describe defaults and
conflicts; `-h` is short help and `--help` is long help with examples.

**Final verification:** `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings`, `cargo test` (118 tests: 53 unit + 18 mock-bus + 47 planner), and
`scripts/e2e-nested-muffin.sh` (9/9 groups against real Muffin 6.4.1) all pass.
QA also installed the crate with `cargo install --path . --root <tmp>`, ran the
installed binary's help/version successfully, checked the package file list
(README, LICENSE, sources, tests, script included), and found no source/test
TODOs, no debug macros, and no non-test `unwrap`/`expect` calls. The README
accuracy audit found all substantive claims accurate; six small precision
notes (mirror-member enable mode, `--pos` sign syntax, primary fallback
wording, an extra example connector assumption, absent-resolution error
wording, and next-feature hook names) were applied before the final commit.
No unresolved TODO comments or known blocking limitations remain beyond the
explicitly documented limitations in the README.
