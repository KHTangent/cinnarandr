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
logical monitor. If the anchor is active it keeps its current mode unless the
anchor's own clause requests another mode; the selected output keeps its current
mode when it produces the same logical size, otherwise the planner selects a
compatible available mode. Explicitly requested incompatible modes are an
error. In a mirror group, scale and rotation are shared logical-monitor
properties; explicit values requested on any member must agree.

**Why:** Muffin models mirroring as multiple monitors in one logical monitor,
each with its own mode and one shared scale/transform. Requiring identical
physical modes is unnecessary, but logical sizes must match.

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

## D16 — State decoding and display conventions

**Decision:** `GetCurrentState` is decoded with typed tuple deserialization.
Wrong-typed known properties and unknown transform/layout-mode codes are hard
decode errors naming the offending property or value; unknown property keys
are ignored. Flipped transforms (4–7) are modeled and rendered but cannot be set
by the CLI. The `primary` marker is shown for every member of a primary logical
monitor because Muffin attaches `primary` to the logical monitor, not to an
individual member. Layout mode 3 renders as `logical-ui-scaling`.

## D17 — Out-of-scope options

**Decision:** no JSON output, no reflection option, no `--reflect`, no custom
mode creation, and no Top-level `mirror`/`extend` subcommands. These were not
requested and would enlarge the CLI surface without serving the core shortcuts.
