//! Pure display-configuration planner.
//!
//! Given the current display state and an ordered list of output clauses, the
//! planner computes a complete, valid `PlannedConfig` without talking to D-Bus.
//! It mirrors the structural rules Muffin enforces when applying a monitors
//! configuration: one primary logical monitor, positive-area non-overlapping
//! rectangles, edge adjacency without gaps, an origin-anchored bounding box,
//! and globally uniform scales when required.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::model::{DisplayState, LayoutMode, LogicalMonitor, Monitor, MonitorMode, Transform};
use crate::render::format_number;

/// Tolerance for deciding whether a mode supports a requested scale.
const SCALE_TOLERANCE: f64 = 1e-4;
/// Tolerance for deciding whether two explicit scales in a mirror group agree.
const SCALE_CONFLICT_TOLERANCE: f64 = 1e-6;
/// Tolerance for comparing scales when detecting a no-op plan.
const NOOP_SCALE_TOLERANCE: f64 = 1e-6;
/// Maximum distance from a requested refresh rate when choosing a mode.
const RATE_WINDOW_HZ: f64 = 1.0;
/// Floating-point slack around refresh-rate comparisons.
const RATE_EPSILON: f64 = 1e-9;

/// A requested mode change for one output.
#[derive(Debug, Clone, PartialEq)]
pub enum ModeRequest {
    /// `--auto`: choose the preferred mode, falling back to the first mode.
    Auto,
    /// `--mode WxH` or `--mode WxH@Hz` (with `--rate` merged into `refresh_rate`).
    Resolution {
        /// Requested pixel width.
        width: u32,
        /// Requested pixel height.
        height: u32,
        /// Requested refresh rate in Hz, if the clause specified one.
        refresh_rate: Option<f64>,
    },
}

/// Direction used to position an output relative to another output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativePosition {
    /// Place the output immediately to the left of the anchor.
    LeftOf,
    /// Place the output immediately to the right of the anchor.
    RightOf,
    /// Place the output immediately above the anchor.
    Above,
    /// Place the output immediately below the anchor.
    Below,
}

/// Positional relationship requested for an output clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    /// `--same-as ANCHOR`: mirror with the anchor's logical monitor.
    SameAs(String),
    /// `--left-of`/`--right-of`/`--above`/`--below ANCHOR`.
    Relative {
        /// Output whose final logical monitor is the anchor.
        anchor: String,
        /// Direction relative to the anchor.
        direction: RelativePosition,
    },
    /// `--pos XxY`: absolute layout coordinates before origin normalization.
    Absolute {
        /// Requested x coordinate.
        x: i32,
        /// Requested y coordinate.
        y: i32,
    },
}

/// One requested output clause.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputRequest {
    /// Connected monitor connector named by the clause.
    pub output: String,
    /// Requested mode or `--auto`; `None` keeps the current mode or uses the
    /// preferred mode when enabling an inactive output.
    pub mode: Option<ModeRequest>,
    /// `--off`: disable the output.
    pub off: bool,
    /// Mirroring or positioning relationship.
    pub placement: Option<Placement>,
    /// `--primary`: request this output's logical monitor as primary.
    pub primary: bool,
    /// `--rotate`: Normal, Left, Inverted, or Right.
    pub rotate: Option<Transform>,
    /// `--scale`: logical monitor scale factor.
    pub scale: Option<f64>,
}

/// A complete configuration ready to be sent to Muffin.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedConfig {
    /// Logical monitors in deterministic layout order.
    pub logical_monitors: Vec<PlannedLogicalMonitor>,
    /// Outgoing `layout-mode` property, or `None` when it should be omitted.
    pub layout_mode: Option<u32>,
}

/// One logical monitor in a planned configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedLogicalMonitor {
    /// Normalized x coordinate of the logical monitor's top-left corner.
    pub x: i32,
    /// Normalized y coordinate of the logical monitor's top-left corner.
    pub y: i32,
    /// Shared logical monitor scale.
    pub scale: f64,
    /// Shared logical monitor rotation/transform.
    pub transform: Transform,
    /// Whether this logical monitor is the primary one.
    pub primary: bool,
    /// Physical monitors participating in this logical monitor, anchor first.
    pub monitors: Vec<PlannedMonitor>,
}

/// One physical monitor inside a planned logical monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedMonitor {
    /// Connected monitor connector.
    pub connector: String,
    /// Chosen Muffin mode ID.
    pub mode_id: String,
    /// Outgoing `enable_underscanning` value copied from current state.
    pub enable_underscanning: Option<bool>,
}

/// Error returned when a requested configuration cannot be planned.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PlanError {
    /// The request list was empty.
    #[error("no output changes specified")]
    EmptyRequests,

    /// The plan would leave no active outputs.
    #[error("cannot disable all outputs: at least one output must remain active")]
    AllOutputsDisabled,

    /// The clause named a connector that is not connected.
    #[error("unknown output {output:?} (available: {available})")]
    UnknownOutput {
        /// Requested connector name.
        output: String,
        /// Connected connector names, or "(none)".
        available: String,
    },

    /// The same output appeared more than once in the request list.
    #[error("duplicate --output clause for {output:?}; specify each output only once")]
    DuplicateOutput {
        /// Repeated connector name.
        output: String,
    },

    /// The clause combined options that cannot be used together or supplied an
    /// invalid option value.
    #[error("invalid options for output {output}: {reason}")]
    InvalidOptions {
        /// Connector named by the clause.
        output: String,
        /// Explanation and hint.
        reason: String,
    },

    /// A placement anchor named a connector that is not connected.
    #[error("unknown anchor output {anchor:?} for {output} (available: {available})")]
    UnknownAnchor {
        /// Output whose clause named the anchor.
        output: String,
        /// Missing anchor connector.
        anchor: String,
        /// Connected connector names, or "(none)".
        available: String,
    },

    /// A mirror clause named a connected output that is disabled in the final
    /// plan.
    #[error(
        "cannot mirror with {anchor:?} (requested by {output}): that output is disabled; enable it or specify its --output clause in the same command"
    )]
    DisabledMirrorAnchor {
        /// Output requesting the mirror.
        output: String,
        /// Disabled anchor connector.
        anchor: String,
    },

    /// A relative-position clause named a connected output that is disabled in
    /// the final plan.
    #[error(
        "cannot position {output} relative to {anchor:?}: that output is disabled; enable it or specify its --output clause in the same command"
    )]
    DisabledPositionAnchor {
        /// Output requesting the relative position.
        output: String,
        /// Disabled anchor connector.
        anchor: String,
    },

    /// Two members of a mirror group requested different scales.
    #[error(
        "conflicting --scale values in mirrored group {group}: {details}; use the same --scale on every output in the group or set it on the anchor"
    )]
    ConflictingScale {
        /// Members of the mirror group.
        group: String,
        /// Conflicting clauses.
        details: String,
    },

    /// Two members of a mirror group requested different rotations.
    #[error(
        "conflicting --rotate values in mirrored group {group}: {details}; use the same --rotate on every output in the group or set it on the anchor"
    )]
    ConflictingRotation {
        /// Members of the mirror group.
        group: String,
        /// Conflicting clauses.
        details: String,
    },

    /// Two members of a mirror group requested different positions.
    #[error(
        "conflicting position options for mirrored outputs in group {group}: {details}; use a single position for the whole mirror group"
    )]
    ConflictingPosition {
        /// Members of the mirror group.
        group: String,
        /// Conflicting clauses.
        details: String,
    },

    /// A mode was needed on an output that has no available modes.
    #[error("output {output} has no available modes; cannot choose a mode")]
    NoModes {
        /// Output without modes.
        output: String,
    },

    /// A requested resolution does not exist on an output.
    #[error("output {output} has no mode {width}x{height} (available: {available})")]
    UnknownResolution {
        /// Output missing the resolution.
        output: String,
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
        /// Available WxH resolutions.
        available: String,
    },

    /// A requested refresh rate was not within 1 Hz of any mode of that size.
    #[error(
        "output {output} has no mode {width}x{height}@{requested} (available {width}x{height} rates: {available})"
    )]
    UnknownModeRate {
        /// Output missing the mode.
        output: String,
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
        /// Requested refresh rate, formatted.
        requested: String,
        /// Available refresh rates for this resolution.
        available: String,
    },

    /// An explicit scale is not supported by the selected mode.
    #[error(
        "output {output}: mode {mode} does not support scale {scale} (requested by {requested_by}; available scales: {available}); choose a supported --scale or another --mode"
    )]
    UnsupportedScale {
        /// Output whose mode rejected the scale.
        output: String,
        /// Mode label.
        mode: String,
        /// Requested scale, formatted.
        scale: String,
        /// Scales supported by the mode.
        available: String,
        /// Output whose clause requested the explicit scale.
        requested_by: String,
    },

    /// An implicit scale fallback was needed but the mode has no valid scale.
    #[error(
        "output {output}: mode {mode} does not offer any valid scale (available scales: {available}); fix the mode's scale list or choose another --mode"
    )]
    NoUsableScale {
        /// Output whose mode has the malformed scale list.
        output: String,
        /// Mode label.
        mode: String,
        /// Raw supported scales, formatted.
        available: String,
    },

    /// An explicitly selected mirror member mode yields the wrong logical size.
    #[error(
        "output {output} cannot mirror {anchor} at {anchor_size}: its selected mode {mode} gives logical size {actual_size}; specify a matching --mode or change the anchor"
    )]
    MirrorSizeMismatch {
        /// Mirror member with the incompatible selection.
        output: String,
        /// Output providing the canonical mode for the group.
        anchor: String,
        /// Canonical logical size, formatted.
        anchor_size: String,
        /// Selected mode label.
        mode: String,
        /// Logical size yielded by the selected mode.
        actual_size: String,
    },

    /// An explicitly selected mirror member mode does not support the group scale.
    #[error(
        "output {output} cannot mirror {anchor} at {anchor_size}: its selected mode {mode} does not support {scale_detail}; specify a matching --mode, --scale, or change the anchor"
    )]
    MirrorScaleMismatch {
        /// Mirror member with the incompatible selection.
        output: String,
        /// Output providing the canonical mode for the group.
        anchor: String,
        /// Canonical logical size, formatted.
        anchor_size: String,
        /// Selected mode label.
        mode: String,
        /// Shared group scale and the scales supported by the mode.
        scale_detail: String,
    },

    /// No automatic mode on a mirror member matches the anchor's logical size.
    #[error(
        "output {output} cannot mirror {anchor} at {anchor_size} (scale {scale}): no mode on this output matches that logical size; specify --mode or --scale, or change the anchor's mode"
    )]
    NoMirrorMode {
        /// Mirror member with no compatible mode.
        output: String,
        /// Output providing the canonical mode for the group.
        anchor: String,
        /// Canonical logical size, formatted.
        anchor_size: String,
        /// Shared group scale, formatted.
        scale: String,
    },

    /// An output was positioned relative to another output in the same group.
    #[error(
        "output {output} cannot be positioned relative to {anchor:?}: they are in the same mirrored group ({group}); mirrored outputs cannot be positioned relative to each other"
    )]
    RelativeWithinGroup {
        /// Output requesting the relative position.
        output: String,
        /// Anchor output in the same group.
        anchor: String,
        /// Group members.
        group: String,
    },

    /// The selected mode and scale produced a non-positive or out-of-range size.
    #[error(
        "logical monitor sizes must be positive: output {output}, mode {mode}, transform {transform}, scale {scale} produced {detail}"
    )]
    InvalidLogicalSize {
        /// Output whose mode/geometry is invalid.
        output: String,
        /// Mode label.
        mode: String,
        /// Transform name.
        transform: String,
        /// Scale, formatted.
        scale: String,
        /// Detailed reason.
        detail: String,
    },

    /// Relative positions could not be resolved because of a dependency cycle.
    #[error(
        "relative positions form a cycle: {groups}; remove one of the relative placement options (--left-of/--right-of/--above/--below)"
    )]
    PositionCycle {
        /// Unresolved group anchors.
        groups: String,
    },

    /// Coordinate arithmetic exceeded the `i32` range.
    #[error(
        "coordinate overflow while positioning {output}: {detail}; use smaller --pos coordinates"
    )]
    CoordinateOverflow {
        /// Output/group being positioned.
        output: String,
        /// Overflow details.
        detail: String,
    },

    /// Two logical monitors overlap with positive area.
    #[error(
        "logical monitors overlap: {first} and {second}; specify non-overlapping positions (for example --right-of ...)"
    )]
    Overlap {
        /// First logical monitor description.
        first: String,
        /// Second logical monitor description.
        second: String,
    },

    /// A logical monitor is not edge-adjacent to any other logical monitor.
    #[error(
        "logical monitors must be adjacent without gaps (Muffin rejects separated displays): {detail}; use --right-of/--left-of/--above/--below or adjacent --pos coordinates"
    )]
    NotAdjacent {
        /// Description of the offending monitor and other monitors.
        detail: String,
    },

    /// Logical monitors have differing scales while global scale is required.
    #[error(
        "global-scale-required is set, so all logical monitors must use the same scale: {details}; use the same --scale for all outputs"
    )]
    GlobalScaleRequired {
        /// Conflicting group scales.
        details: String,
    },

    /// Muffin reports mirroring as unsupported but a group contains multiple monitors.
    #[error(
        "Muffin reports that mirroring is not supported; cannot mirror {members}; remove --same-as or use separate outputs"
    )]
    MirroringUnsupported {
        /// Members of the offending mirror group.
        members: String,
    },
}

impl PlannedConfig {
    /// Whether applying this configuration would leave the current state
    /// unchanged.
    ///
    /// Logical monitor order and monitor member order are ignored. The
    /// comparison covers positions, scales, transforms, primary flags, member
    /// sets, each member's current mode ID, and the outgoing layout-mode
    /// property.
    pub fn is_noop(&self, state: &DisplayState) -> bool {
        let expected_layout_mode = if state.properties.supports_changing_layout_mode {
            state.properties.layout_mode.map(LayoutMode::code)
        } else {
            None
        };
        if self.layout_mode != expected_layout_mode {
            return false;
        }
        if self.logical_monitors.len() != state.logical_monitors.len() {
            return false;
        }
        // A current monitor without a current mode cannot be proven unchanged.
        for current in &state.logical_monitors {
            for member in &current.members {
                if state
                    .monitor(&member.connector)
                    .and_then(Monitor::current_mode)
                    .is_none()
                {
                    return false;
                }
            }
        }
        let mut used = vec![false; state.logical_monitors.len()];
        for planned in &self.logical_monitors {
            let Some(index) =
                state
                    .logical_monitors
                    .iter()
                    .enumerate()
                    .position(|(index, current)| {
                        !used[index] && logical_monitor_matches(planned, current, state)
                    })
            else {
                return false;
            };
            used[index] = true;
        }
        true
    }
}

/// Plan a complete configuration from the current state and ordered output
/// clauses.
pub fn plan(state: &DisplayState, requests: &[OutputRequest]) -> Result<PlannedConfig, PlanError> {
    if requests.is_empty() {
        return Err(PlanError::EmptyRequests);
    }
    validate_requests(state, requests)?;

    let request_by_output: HashMap<&str, &OutputRequest> = requests
        .iter()
        .map(|request| (request.output.as_str(), request))
        .collect();

    // Final active set: requested non-off outputs are active, requested off
    // outputs are inactive, and unrequested outputs keep their current state.
    let mut active: HashSet<&str> = HashSet::new();
    for monitor in &state.monitors {
        let connector = monitor.connector.as_str();
        let is_active = match request_by_output.get(connector) {
            Some(request) => !request.off,
            None => state.is_active(connector),
        };
        if is_active {
            active.insert(connector);
        }
    }

    validate_anchors(state, requests, &active)?;

    let raw_groups = build_raw_groups(state, requests, &active);
    if raw_groups.is_empty() {
        return Err(PlanError::AllOutputsDisabled);
    }

    let current_primary = state
        .logical_monitors
        .iter()
        .position(|logical| logical.primary);
    let mut groups = build_group_plans(state, &request_by_output, &raw_groups, current_primary)?;

    let mut group_of: HashMap<String, usize> = HashMap::new();
    for (index, group) in groups.iter().enumerate() {
        for member in &group.members {
            group_of.insert(member.clone(), index);
        }
    }

    // Resolve relative placement targets to group indices and reject placement
    // relative to an output in the same group.
    let mut relative_targets: Vec<Option<usize>> = vec![None; groups.len()];
    for index in 0..groups.len() {
        let Some(PlacementConstraint {
            kind: PositionConstraint::Relative { anchor, .. },
            requested_by,
        }) = &groups[index].constraint
        else {
            continue;
        };
        let Some(&target) = group_of.get(anchor) else {
            return Err(PlanError::UnknownAnchor {
                output: requested_by.clone(),
                anchor: anchor.clone(),
                available: available_outputs(state),
            });
        };
        if target == index {
            return Err(PlanError::RelativeWithinGroup {
                output: requested_by.clone(),
                anchor: anchor.clone(),
                group: groups[index].members.join(", "),
            });
        }
        relative_targets[index] = Some(target);
    }

    resolve_relatives(&mut groups, &relative_targets)?;

    // Auto-place groups with no base position and no relative constraint in
    // stable group order, resolving any relative dependants each time.
    for index in 0..groups.len() {
        if groups[index].position.is_some() || relative_targets[index].is_some() {
            continue;
        }
        auto_place_group(&mut groups, index)?;
        resolve_relatives(&mut groups, &relative_targets)?;
    }

    let mut positions: Vec<(i32, i32)> = Vec::with_capacity(groups.len());
    for group in &groups {
        if let Some(position) = group.position {
            positions.push(position);
        }
    }
    if positions.len() != groups.len() {
        let cycle: Vec<&str> = groups
            .iter()
            .filter(|group| group.position.is_none())
            .map(|group| group.anchor.as_str())
            .collect();
        return Err(PlanError::PositionCycle {
            groups: cycle.join(", "),
        });
    }

    // Overlap check: positive-area intersections are invalid.
    for first in 0..groups.len() {
        for second in (first + 1)..groups.len() {
            if rects_overlap(
                positions[first],
                groups[first].logical_size,
                positions[second],
                groups[second].logical_size,
            ) {
                return Err(PlanError::Overlap {
                    first: describe_group(&groups[first], positions[first]),
                    second: describe_group(&groups[second], positions[second]),
                });
            }
        }
    }

    // Muffin requires every logical monitor to touch at least one other
    // logical monitor along a positive-length edge when there are multiple.
    if groups.len() > 1 {
        for first in 0..groups.len() {
            let has_neighbor = (0..groups.len()).any(|second| {
                second != first
                    && rects_adjacent(
                        positions[first],
                        groups[first].logical_size,
                        positions[second],
                        groups[second].logical_size,
                    )
            });
            if !has_neighbor {
                let offender = describe_group(&groups[first], positions[first]);
                let others = (0..groups.len())
                    .filter(|&second| second != first)
                    .map(|second| describe_group(&groups[second], positions[second]))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(PlanError::NotAdjacent {
                    detail: format!("{offender} is not adjacent to {others}"),
                });
            }
        }
    }

    // Translate the finished layout so its bounding box starts at (0, 0).
    let min_x = positions
        .iter()
        .map(|&(x, _)| i64::from(x))
        .min()
        .unwrap_or(0);
    let min_y = positions
        .iter()
        .map(|&(_, y)| i64::from(y))
        .min()
        .unwrap_or(0);
    let mut normalized: Vec<(i32, i32)> = Vec::with_capacity(positions.len());
    for (index, &(x, y)) in positions.iter().enumerate() {
        let output = group_label(&groups[index]);
        let nx = coordinate_to_i32(i64::from(x) - min_x, &output, "x")?;
        let ny = coordinate_to_i32(i64::from(y) - min_y, &output, "y")?;
        normalized.push((nx, ny));
    }
    positions = normalized;

    if state.properties.global_scale_required {
        let base_scale = groups[0].scale;
        let conflicts: Vec<String> = groups
            .iter()
            .skip(1)
            .filter(|group| (group.scale - base_scale).abs() > SCALE_TOLERANCE)
            .map(|group| {
                format!(
                    "{} uses scale {}",
                    group_label(group),
                    format_number(group.scale)
                )
            })
            .collect();
        if !conflicts.is_empty() {
            return Err(PlanError::GlobalScaleRequired {
                details: format!(
                    "{} uses scale {}, but {}",
                    group_label(&groups[0]),
                    format_number(base_scale),
                    conflicts.join(", ")
                ),
            });
        }
    }

    if !state.properties.supports_mirroring {
        if let Some(group) = groups.iter().find(|group| group.members.len() > 1) {
            return Err(PlanError::MirroringUnsupported {
                members: group.members.join(", "),
            });
        }
    }

    let primary_index = select_primary(
        state,
        requests,
        current_primary,
        &groups,
        &group_of,
        &positions,
    )?;
    groups[primary_index].primary = true;

    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by(|&a, &b| {
        layout_order_key(&groups, &positions, a).cmp(&layout_order_key(&groups, &positions, b))
    });

    let mut logical_monitors = Vec::with_capacity(order.len());
    for index in order {
        let group = &groups[index];
        let (x, y) = positions[index];
        logical_monitors.push(PlannedLogicalMonitor {
            x,
            y,
            scale: group.scale,
            transform: group.transform,
            primary: group.primary,
            monitors: group.monitors.clone(),
        });
    }

    let layout_mode = if state.properties.supports_changing_layout_mode {
        state.properties.layout_mode.map(LayoutMode::code)
    } else {
        None
    };

    Ok(PlannedConfig {
        logical_monitors,
        layout_mode,
    })
}

/// Raw mirror group before per-group attributes are resolved.
struct RawGroup {
    anchor: String,
    members: Vec<String>,
}

/// Logical-monitor-level placement constraint collected from group members.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PositionConstraint {
    Absolute {
        x: i32,
        y: i32,
    },
    Relative {
        anchor: String,
        direction: RelativePosition,
    },
}

impl PositionConstraint {
    fn describe(&self) -> String {
        match self {
            Self::Absolute { x, y } => format!("--pos {x}x{y}"),
            Self::Relative { anchor, direction } => match direction {
                RelativePosition::LeftOf => format!("--left-of {anchor}"),
                RelativePosition::RightOf => format!("--right-of {anchor}"),
                RelativePosition::Above => format!("--above {anchor}"),
                RelativePosition::Below => format!("--below {anchor}"),
            },
        }
    }
}

/// A placement constraint together with the clause that requested it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlacementConstraint {
    kind: PositionConstraint,
    requested_by: String,
}

/// Fully resolved mirror group before layout validation, primary selection, and
/// result ordering.
struct GroupPlan {
    anchor: String,
    members: Vec<String>,
    monitors: Vec<PlannedMonitor>,
    logical_size: (i32, i32),
    scale: f64,
    transform: Transform,
    inherited_from_primary: bool,
    explicit_placement: bool,
    constraint: Option<PlacementConstraint>,
    position: Option<(i32, i32)>,
    primary: bool,
}

fn validate_requests(state: &DisplayState, requests: &[OutputRequest]) -> Result<(), PlanError> {
    let mut seen: HashSet<&str> = HashSet::new();
    for request in requests {
        if state.monitor(&request.output).is_none() {
            return Err(PlanError::UnknownOutput {
                output: request.output.clone(),
                available: available_outputs(state),
            });
        }
        if !seen.insert(request.output.as_str()) {
            return Err(PlanError::DuplicateOutput {
                output: request.output.clone(),
            });
        }
        if request.off {
            let has_conflict = request.mode.is_some()
                || request.placement.is_some()
                || request.primary
                || request.rotate.is_some()
                || request.scale.is_some();
            if has_conflict {
                return Err(PlanError::InvalidOptions {
                    output: request.output.clone(),
                    reason: "--off cannot be combined with --mode/--auto, --same-as/--left-of/--right-of/--above/--below/--pos, --primary, --rotate, or --scale".to_string(),
                });
            }
        }
        if let Some(scale) = request.scale {
            if !scale.is_finite() || scale <= 0.0 {
                return Err(PlanError::InvalidOptions {
                    output: request.output.clone(),
                    reason: format!(
                        "--scale must be a finite positive number, got {}",
                        format_number(scale)
                    ),
                });
            }
        }
        if let Some(ModeRequest::Resolution {
            width,
            height,
            refresh_rate,
        }) = &request.mode
        {
            if *width == 0 || *height == 0 {
                return Err(PlanError::InvalidOptions {
                    output: request.output.clone(),
                    reason: format!(
                        "resolution must have positive width and height, got {width}x{height}"
                    ),
                });
            }
            if let Some(rate) = refresh_rate {
                if !rate.is_finite() || *rate <= 0.0 {
                    return Err(PlanError::InvalidOptions {
                        output: request.output.clone(),
                        reason: format!(
                            "refresh rate must be a finite positive number, got {}",
                            format_number(*rate)
                        ),
                    });
                }
            }
        }
        if let Some(rotate) = request.rotate {
            if !matches!(
                rotate,
                Transform::Normal | Transform::Left | Transform::Inverted | Transform::Right
            ) {
                return Err(PlanError::InvalidOptions {
                    output: request.output.clone(),
                    reason: format!(
                        "--rotate accepts normal, left, right, or inverted; flipped transform {:?} cannot be set",
                        rotate.name()
                    ),
                });
            }
        }
    }
    Ok(())
}

fn validate_anchors(
    state: &DisplayState,
    requests: &[OutputRequest],
    active: &HashSet<&str>,
) -> Result<(), PlanError> {
    for request in requests {
        let Some(placement) = &request.placement else {
            continue;
        };
        let (anchor, is_mirror) = match placement {
            Placement::SameAs(anchor) => (anchor, true),
            Placement::Relative { anchor, .. } => (anchor, false),
            Placement::Absolute { .. } => continue,
        };
        if state.monitor(anchor).is_none() {
            return Err(PlanError::UnknownAnchor {
                output: request.output.clone(),
                anchor: anchor.clone(),
                available: available_outputs(state),
            });
        }
        if !active.contains(anchor.as_str()) {
            return if is_mirror {
                Err(PlanError::DisabledMirrorAnchor {
                    output: request.output.clone(),
                    anchor: anchor.clone(),
                })
            } else {
                Err(PlanError::DisabledPositionAnchor {
                    output: request.output.clone(),
                    anchor: anchor.clone(),
                })
            };
        }
    }
    Ok(())
}

fn available_outputs(state: &DisplayState) -> String {
    if state.monitors.is_empty() {
        "(none)".to_string()
    } else {
        state
            .monitors
            .iter()
            .map(|monitor| monitor.connector.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn find_monitor<'a>(state: &'a DisplayState, connector: &str) -> Result<&'a Monitor, PlanError> {
    state
        .monitor(connector)
        .ok_or_else(|| PlanError::UnknownOutput {
            output: connector.to_string(),
            available: available_outputs(state),
        })
}

fn find_root(parent: &mut [usize], node: usize) -> usize {
    let mut root = node;
    while parent[root] != root {
        root = parent[root];
    }
    let mut current = node;
    while parent[current] != current {
        let next = parent[current];
        parent[current] = root;
        current = next;
    }
    root
}

fn build_raw_groups(
    state: &DisplayState,
    requests: &[OutputRequest],
    active: &HashSet<&str>,
) -> Vec<RawGroup> {
    let index_of: HashMap<&str, usize> = state
        .monitors
        .iter()
        .enumerate()
        .map(|(index, monitor)| (monitor.connector.as_str(), index))
        .collect();
    let mut parent: Vec<usize> = (0..state.monitors.len()).collect();

    // Sticky membership: active outputs that are not explicitly leaving their
    // current logical monitor stay grouped together. A placement clause
    // (SameAs/Relative/Absolute) marks its output as departing; mode, primary,
    // rotate, and scale clauses do not split an existing mirror group. A
    // self-`--same-as` is a no-op, so it does not make the output depart.
    let departing: HashSet<&str> = requests
        .iter()
        .filter(|request| {
            request.placement.as_ref().is_some_and(|placement| {
                !matches!(placement, Placement::SameAs(anchor) if anchor == &request.output)
            })
        })
        .map(|request| request.output.as_str())
        .collect();
    for logical in &state.logical_monitors {
        let staying: Vec<usize> = logical
            .members
            .iter()
            .filter_map(|member| index_of.get(member.connector.as_str()).copied())
            .filter(|&index| {
                let connector = state.monitors[index].connector.as_str();
                active.contains(connector) && !departing.contains(connector)
            })
            .collect();
        if let Some((&anchor, rest)) = staying.split_first() {
            let anchor_root = find_root(&mut parent, anchor);
            for &member in rest {
                let member_root = find_root(&mut parent, member);
                let anchor_root = find_root(&mut parent, anchor_root);
                if member_root != anchor_root {
                    parent[member_root] = anchor_root;
                }
            }
        }
    }

    // Directed union-find: the anchor's root becomes the root of the group.
    // Unioning only roots makes cycles such as A->B and B->A safe no-ops once
    // they share a root.
    for request in requests {
        let Some(Placement::SameAs(anchor)) = &request.placement else {
            continue;
        };
        let Some(&child) = index_of.get(request.output.as_str()) else {
            continue;
        };
        let Some(&anchor_index) = index_of.get(anchor.as_str()) else {
            continue;
        };
        let child_root = find_root(&mut parent, child);
        let anchor_root = find_root(&mut parent, anchor_index);
        if child_root != anchor_root {
            parent[child_root] = anchor_root;
        }
    }

    let active_indices: Vec<usize> = state
        .monitors
        .iter()
        .enumerate()
        .filter(|(_, monitor)| active.contains(monitor.connector.as_str()))
        .map(|(index, _)| index)
        .collect();
    let mut resolved: Vec<(usize, usize)> = Vec::with_capacity(active_indices.len());
    for &index in &active_indices {
        let root = find_root(&mut parent, index);
        resolved.push((index, root));
    }

    // Group order follows the anchor's index in state.monitors.
    let mut roots: Vec<usize> = resolved.iter().map(|&(_, root)| root).collect();
    roots.sort_unstable();
    roots.dedup();

    let mut groups = Vec::with_capacity(roots.len());
    for root in roots {
        let anchor = state.monitors[root].connector.clone();
        let mut members = vec![anchor.clone()];
        for &(index, node_root) in &resolved {
            if node_root == root && index != root {
                members.push(state.monitors[index].connector.clone());
            }
        }
        groups.push(RawGroup { anchor, members });
    }
    groups
}

fn current_logical_index(state: &DisplayState, connector: &str) -> Option<usize> {
    state
        .logical_monitors
        .iter()
        .position(|logical| logical.contains(connector))
}

fn build_group_plans(
    state: &DisplayState,
    request_by_output: &HashMap<&str, &OutputRequest>,
    raw_groups: &[RawGroup],
    current_primary: Option<usize>,
) -> Result<Vec<GroupPlan>, PlanError> {
    let layout = state.properties.effective_layout_mode();
    let mut groups = Vec::with_capacity(raw_groups.len());

    for raw in raw_groups {
        let group_name = raw.members.join(", ");
        let explicit_scale = resolve_explicit_scale(&raw.members, request_by_output, &group_name)?;
        let explicit_rotation =
            resolve_explicit_rotation(&raw.members, request_by_output, &group_name)?;

        // Inherit from the anchor's current logical monitor, or from the first
        // currently active member when the anchor itself is disabled.
        let reference_index = raw
            .members
            .iter()
            .find_map(|connector| current_logical_index(state, connector));
        let inherited_scale = reference_index
            .map(|index| state.logical_monitors[index].scale)
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(1.0);
        let inherited_transform = reference_index
            .map(|index| state.logical_monitors[index].transform)
            .unwrap_or(Transform::Normal);
        let inherited_position = reference_index.map(|index| {
            (
                state.logical_monitors[index].x,
                state.logical_monitors[index].y,
            )
        });
        let inherited_from_primary =
            current_primary.is_some() && reference_index == current_primary;

        let proposed_scale = explicit_scale
            .as_ref()
            .map(|(_, scale)| *scale)
            .unwrap_or(inherited_scale);
        let transform = explicit_rotation.unwrap_or(inherited_transform);

        let root = raw.anchor.as_str();
        let group_monitors: Vec<&Monitor> = raw
            .members
            .iter()
            .map(|member| find_monitor(state, member))
            .collect::<Result<_, _>>()?;

        // Resolve every explicit/Auto mode request first so any member can
        // provide the canonical mode for the group.
        let requested_modes: Vec<Option<&MonitorMode>> = raw
            .members
            .iter()
            .enumerate()
            .map(|(index, member)| {
                let mode_request = request_by_output
                    .get(member.as_str())
                    .and_then(|request| request.mode.as_ref());
                match mode_request {
                    Some(mode_request) => {
                        resolve_mode_request(member, group_monitors[index], mode_request).map(Some)
                    }
                    None => Ok(None),
                }
            })
            .collect::<Result<_, _>>()?;

        // Canonical mode priority: the root's mode request, then the first
        // member with a mode request in final member order, otherwise the
        // root's implicit mode (current when active, preferred, first).
        let (canonical_index, canonical_mode) = match requested_modes
            .iter()
            .position(|candidate| candidate.is_some())
        {
            Some(index) => (
                index,
                requested_modes[index].ok_or_else(|| PlanError::NoModes {
                    output: raw.members[index].clone(),
                })?,
            ),
            None => {
                let root_monitor = group_monitors[0];
                let currently_active = state.logical_monitor_for(root).is_some();
                let current = if currently_active {
                    root_monitor.current_mode()
                } else {
                    None
                };
                let root_mode = current
                    .or_else(|| root_monitor.preferred_mode())
                    .or_else(|| root_monitor.modes.first())
                    .ok_or_else(|| PlanError::NoModes {
                        output: root.to_string(),
                    })?;
                (0, root_mode)
            }
        };
        let canonical_output = raw.members[canonical_index].as_str();

        let scale = if mode_supports_scale(canonical_mode, proposed_scale) {
            proposed_scale
        } else if let Some((requester, explicit_value)) = &explicit_scale {
            return Err(PlanError::UnsupportedScale {
                output: canonical_output.to_string(),
                mode: format_mode_full(canonical_mode),
                scale: format_number(*explicit_value),
                available: format_supported_scales(canonical_mode),
                requested_by: requester.clone(),
            });
        } else {
            fallback_scale_for_mode(canonical_mode).ok_or_else(|| PlanError::NoUsableScale {
                output: canonical_output.to_string(),
                mode: format_mode_full(canonical_mode),
                available: format_supported_scales(canonical_mode),
            })?
        };

        let canonical_size =
            logical_size_for(canonical_mode, scale, transform, layout).map_err(|detail| {
                PlanError::InvalidLogicalSize {
                    output: canonical_output.to_string(),
                    mode: format_mode_full(canonical_mode),
                    transform: transform.name().to_string(),
                    scale: format_number(scale),
                    detail,
                }
            })?;

        let mut monitors = Vec::with_capacity(raw.members.len());
        for (index, member) in raw.members.iter().enumerate() {
            let member_monitor = group_monitors[index];
            let chosen = if index == canonical_index {
                canonical_mode
            } else if let Some(candidate) = requested_modes[index] {
                if !mode_supports_scale(candidate, scale) {
                    return Err(PlanError::MirrorScaleMismatch {
                        output: member.clone(),
                        anchor: canonical_output.to_string(),
                        anchor_size: format_size(canonical_size),
                        mode: format_mode_full(candidate),
                        scale_detail: format!(
                            "scale {} (available scales: {})",
                            format_number(scale),
                            format_supported_scales(candidate)
                        ),
                    });
                }
                let candidate_size = logical_size_for(candidate, scale, transform, layout)
                    .map_err(|detail| PlanError::InvalidLogicalSize {
                        output: member.clone(),
                        mode: format_mode_full(candidate),
                        transform: transform.name().to_string(),
                        scale: format_number(scale),
                        detail,
                    })?;
                if candidate_size != canonical_size {
                    return Err(PlanError::MirrorSizeMismatch {
                        output: member.clone(),
                        anchor: canonical_output.to_string(),
                        anchor_size: format_size(canonical_size),
                        mode: format_mode_full(candidate),
                        actual_size: format_size(candidate_size),
                    });
                }
                candidate
            } else {
                select_compatible_member_mode(
                    member_monitor,
                    state.is_active(member),
                    scale,
                    transform,
                    layout,
                    canonical_size,
                )
                .ok_or_else(|| PlanError::NoMirrorMode {
                    output: member.clone(),
                    anchor: canonical_output.to_string(),
                    anchor_size: format_size(canonical_size),
                    scale: format_number(scale),
                })?
            };
            monitors.push(PlannedMonitor {
                connector: member.clone(),
                mode_id: chosen.id.clone(),
                enable_underscanning: member_monitor.is_underscanning,
            });
        }

        // Collect per-group position constraints. SameAs edges are grouping
        // edges, not position constraints.
        let mut constraint: Option<PlacementConstraint> = None;
        for member in &raw.members {
            let Some(request) = request_by_output.get(member.as_str()) else {
                continue;
            };
            let Some(placement) = &request.placement else {
                continue;
            };
            let kind = match placement {
                Placement::SameAs(_) => continue,
                Placement::Absolute { x, y } => PositionConstraint::Absolute { x: *x, y: *y },
                Placement::Relative { anchor, direction } => PositionConstraint::Relative {
                    anchor: anchor.clone(),
                    direction: *direction,
                },
            };
            record_position_constraint(&mut constraint, member, kind, &group_name)?;
        }

        let explicit_placement = constraint.is_some();
        let position = match &constraint {
            Some(PlacementConstraint {
                kind: PositionConstraint::Absolute { x, y },
                ..
            }) => Some((*x, *y)),
            Some(PlacementConstraint {
                kind: PositionConstraint::Relative { .. },
                ..
            }) => None,
            None => inherited_position,
        };

        groups.push(GroupPlan {
            anchor: raw.anchor.clone(),
            members: raw.members.clone(),
            monitors,
            logical_size: canonical_size,
            scale,
            transform,
            inherited_from_primary,
            explicit_placement,
            constraint,
            position,
            primary: false,
        });
    }

    Ok(groups)
}

fn record_position_constraint(
    constraint: &mut Option<PlacementConstraint>,
    member: &str,
    kind: PositionConstraint,
    group_name: &str,
) -> Result<(), PlanError> {
    match constraint {
        Some(existing) if existing.kind != kind => Err(PlanError::ConflictingPosition {
            group: group_name.to_string(),
            details: format!(
                "{} requests {} but {} requests {}",
                existing.requested_by,
                existing.kind.describe(),
                member,
                kind.describe()
            ),
        }),
        Some(_) => Ok(()),
        None => {
            *constraint = Some(PlacementConstraint {
                kind,
                requested_by: member.to_string(),
            });
            Ok(())
        }
    }
}

fn resolve_explicit_scale(
    members: &[String],
    request_by_output: &HashMap<&str, &OutputRequest>,
    group_name: &str,
) -> Result<Option<(String, f64)>, PlanError> {
    let mut explicit: Option<(String, f64)> = None;
    for member in members {
        let Some(scale) = request_by_output
            .get(member.as_str())
            .and_then(|request| request.scale)
        else {
            continue;
        };
        match &explicit {
            Some((first_member, first_scale)) => {
                if (scale - *first_scale).abs() > SCALE_CONFLICT_TOLERANCE {
                    return Err(PlanError::ConflictingScale {
                        group: group_name.to_string(),
                        details: format!(
                            "{} requests scale {}, {} requests scale {}",
                            first_member,
                            format_number(*first_scale),
                            member,
                            format_number(scale)
                        ),
                    });
                }
            }
            None => explicit = Some((member.clone(), scale)),
        }
    }
    Ok(explicit)
}

fn resolve_explicit_rotation(
    members: &[String],
    request_by_output: &HashMap<&str, &OutputRequest>,
    group_name: &str,
) -> Result<Option<Transform>, PlanError> {
    let mut explicit: Option<(String, Transform)> = None;
    for member in members {
        let Some(rotation) = request_by_output
            .get(member.as_str())
            .and_then(|request| request.rotate)
        else {
            continue;
        };
        match &explicit {
            Some((first_member, first_rotation)) => {
                if *first_rotation != rotation {
                    return Err(PlanError::ConflictingRotation {
                        group: group_name.to_string(),
                        details: format!(
                            "{} requests --rotate {}, {} requests --rotate {}",
                            first_member,
                            first_rotation.name(),
                            member,
                            rotation.name()
                        ),
                    });
                }
            }
            None => explicit = Some((member.clone(), rotation)),
        }
    }
    Ok(explicit.map(|(_, rotation)| rotation))
}

fn resolve_mode_request<'a>(
    output: &str,
    monitor: &'a Monitor,
    request: &ModeRequest,
) -> Result<&'a MonitorMode, PlanError> {
    match request {
        ModeRequest::Auto => monitor
            .preferred_mode()
            .or_else(|| monitor.modes.first())
            .ok_or_else(|| PlanError::NoModes {
                output: output.to_string(),
            }),
        ModeRequest::Resolution {
            width,
            height,
            refresh_rate,
        } => {
            let matching: Vec<&MonitorMode> = monitor
                .modes
                .iter()
                .filter(|mode| {
                    i64::from(mode.width) == i64::from(*width)
                        && i64::from(mode.height) == i64::from(*height)
                })
                .collect();
            if matching.is_empty() {
                return Err(PlanError::UnknownResolution {
                    output: output.to_string(),
                    width: *width,
                    height: *height,
                    available: available_resolutions(monitor),
                });
            }

            match refresh_rate {
                None => {
                    let preferred: Vec<&MonitorMode> = matching
                        .iter()
                        .copied()
                        .filter(|mode| mode.is_preferred)
                        .collect();
                    let candidates = if preferred.is_empty() {
                        matching
                    } else {
                        preferred
                    };
                    select_highest_refresh(&candidates).ok_or_else(|| {
                        PlanError::UnknownResolution {
                            output: output.to_string(),
                            width: *width,
                            height: *height,
                            available: available_resolutions(monitor),
                        }
                    })
                }
                Some(requested) => {
                    let mut best: Option<&MonitorMode> = None;
                    let mut best_diff = f64::INFINITY;
                    for mode in &matching {
                        let diff = (mode.refresh_rate - *requested).abs();
                        let replace = match best {
                            None => true,
                            Some(best_mode) => {
                                if diff + RATE_EPSILON < best_diff {
                                    true
                                } else if (diff - best_diff).abs() <= RATE_EPSILON {
                                    rate_tie_break(mode, best_mode) == Ordering::Less
                                } else {
                                    false
                                }
                            }
                        };
                        if replace {
                            best = Some(mode);
                            best_diff = diff;
                        }
                    }
                    let Some(best_mode) = best else {
                        return Err(PlanError::UnknownResolution {
                            output: output.to_string(),
                            width: *width,
                            height: *height,
                            available: available_resolutions(monitor),
                        });
                    };
                    if best_diff > RATE_WINDOW_HZ + RATE_EPSILON {
                        return Err(PlanError::UnknownModeRate {
                            output: output.to_string(),
                            width: *width,
                            height: *height,
                            requested: format_number(*requested),
                            available: available_rates(&matching),
                        });
                    }
                    Ok(best_mode)
                }
            }
        }
    }
}

/// Ordering for modes of the same resolution: highest refresh first, then
/// non-interlaced, then preferred, then original order (equal returns Equal).
fn highest_refresh_order(a: &MonitorMode, b: &MonitorMode) -> Ordering {
    b.refresh_rate
        .partial_cmp(&a.refresh_rate)
        .unwrap_or(Ordering::Equal)
        .then_with(|| a.is_interlaced.cmp(&b.is_interlaced))
        .then_with(|| b.is_preferred.cmp(&a.is_preferred))
}

/// Ordering for modes at equal distance from a requested refresh rate:
/// preferred, then non-interlaced, then higher refresh.
fn rate_tie_break(a: &MonitorMode, b: &MonitorMode) -> Ordering {
    b.is_preferred
        .cmp(&a.is_preferred)
        .then_with(|| a.is_interlaced.cmp(&b.is_interlaced))
        .then_with(|| {
            b.refresh_rate
                .partial_cmp(&a.refresh_rate)
                .unwrap_or(Ordering::Equal)
        })
}

/// Ordering for automatic mirror member mode selection: preferred, then
/// non-interlaced, then highest refresh.
fn mirror_mode_order(a: &MonitorMode, b: &MonitorMode) -> Ordering {
    b.is_preferred
        .cmp(&a.is_preferred)
        .then_with(|| a.is_interlaced.cmp(&b.is_interlaced))
        .then_with(|| {
            b.refresh_rate
                .partial_cmp(&a.refresh_rate)
                .unwrap_or(Ordering::Equal)
        })
}

fn select_highest_refresh<'a>(candidates: &[&'a MonitorMode]) -> Option<&'a MonitorMode> {
    let mut best: Option<&'a MonitorMode> = None;
    for &mode in candidates {
        let replace = match best {
            None => true,
            Some(best_mode) => highest_refresh_order(mode, best_mode) == Ordering::Less,
        };
        if replace {
            best = Some(mode);
        }
    }
    best
}

fn select_compatible_member_mode<'a>(
    monitor: &'a Monitor,
    currently_active: bool,
    scale: f64,
    transform: Transform,
    layout: LayoutMode,
    canonical_size: (i32, i32),
) -> Option<&'a MonitorMode> {
    if currently_active {
        if let Some(current) = monitor.current_mode() {
            if mode_supports_scale(current, scale)
                && logical_size_for(current, scale, transform, layout).ok() == Some(canonical_size)
            {
                return Some(current);
            }
        }
    }
    let mut best: Option<&'a MonitorMode> = None;
    for mode in &monitor.modes {
        if !mode_supports_scale(mode, scale) {
            continue;
        }
        if logical_size_for(mode, scale, transform, layout).ok() != Some(canonical_size) {
            continue;
        }
        let replace = match best {
            None => true,
            Some(best_mode) => mirror_mode_order(mode, best_mode) == Ordering::Less,
        };
        if replace {
            best = Some(mode);
        }
    }
    best
}

fn mode_supports_scale(mode: &MonitorMode, scale: f64) -> bool {
    mode.supported_scales.is_empty()
        || mode
            .supported_scales
            .iter()
            .any(|supported| (supported - scale).abs() <= SCALE_TOLERANCE)
}

fn fallback_scale_for_mode(mode: &MonitorMode) -> Option<f64> {
    if mode.preferred_scale.is_finite()
        && mode.preferred_scale > 0.0
        && mode_supports_scale(mode, mode.preferred_scale)
    {
        return Some(mode.preferred_scale);
    }
    if mode_supports_scale(mode, 1.0) {
        return Some(1.0);
    }
    mode.supported_scales
        .iter()
        .copied()
        .find(|scale| scale.is_finite() && *scale > 0.0)
}

fn logical_size_for(
    mode: &MonitorMode,
    scale: f64,
    transform: Transform,
    layout: LayoutMode,
) -> Result<(i32, i32), String> {
    let mut width = i64::from(mode.width);
    let mut height = i64::from(mode.height);
    if width <= 0 || height <= 0 {
        return Err(format!(
            "mode dimensions {}x{} are not positive",
            mode.width, mode.height
        ));
    }
    if transform.swaps_dimensions() {
        std::mem::swap(&mut width, &mut height);
    }
    if layout.scales_logical_size() {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(format!(
                "scale {} is not a finite positive number",
                format_number(scale)
            ));
        }
        let scaled_width = (width as f64 / scale).round();
        let scaled_height = (height as f64 / scale).round();
        if !scaled_width.is_finite() || !scaled_height.is_finite() {
            return Err(format!(
                "scaling by {} produced a non-finite logical size",
                format_number(scale)
            ));
        }
        width = scaled_width as i64;
        height = scaled_height as i64;
    }
    if width <= 0 || height <= 0 {
        return Err(format!(
            "logical size {}x{} is not positive after scale {} and transform {}",
            width,
            height,
            format_number(scale),
            transform.name()
        ));
    }
    let width = i32::try_from(width)
        .map_err(|_| format!("logical width {width} exceeds the supported range"))?;
    let height = i32::try_from(height)
        .map_err(|_| format!("logical height {height} exceeds the supported range"))?;
    Ok((width, height))
}

fn available_resolutions(monitor: &Monitor) -> String {
    let mut resolutions: Vec<String> = Vec::new();
    for mode in &monitor.modes {
        let label = format!("{}x{}", mode.width, mode.height);
        if !resolutions.contains(&label) {
            resolutions.push(label);
        }
    }
    if resolutions.is_empty() {
        "(none)".to_string()
    } else {
        resolutions.join(", ")
    }
}

fn available_rates(modes: &[&MonitorMode]) -> String {
    let mut rates: Vec<String> = Vec::new();
    for mode in modes {
        let label = format_number(mode.refresh_rate);
        if !rates.contains(&label) {
            rates.push(label);
        }
    }
    if rates.is_empty() {
        "(none)".to_string()
    } else {
        rates.join(", ")
    }
}

fn format_supported_scales(mode: &MonitorMode) -> String {
    if mode.supported_scales.is_empty() {
        "unrestricted".to_string()
    } else {
        mode.supported_scales
            .iter()
            .map(|scale| format_number(*scale))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn format_mode_full(mode: &MonitorMode) -> String {
    let mut label = format!(
        "{}x{}@{}",
        mode.width,
        mode.height,
        format_number(mode.refresh_rate)
    );
    if mode.is_interlaced {
        label.push_str(" [interlaced]");
    }
    label
}

fn format_size(size: (i32, i32)) -> String {
    format!("{}x{}", size.0, size.1)
}

fn format_rect(size: (i32, i32), position: (i32, i32)) -> String {
    format!("{}x{}{:+}{:+}", size.0, size.1, position.0, position.1)
}

fn group_label(group: &GroupPlan) -> String {
    group.members.join(", ")
}

fn describe_group(group: &GroupPlan, position: (i32, i32)) -> String {
    format!(
        "{} at {}",
        group_label(group),
        format_rect(group.logical_size, position)
    )
}

fn relative_direction(constraint: &Option<PlacementConstraint>) -> Option<RelativePosition> {
    match constraint {
        Some(PlacementConstraint {
            kind: PositionConstraint::Relative { direction, .. },
            ..
        }) => Some(*direction),
        _ => None,
    }
}

fn relative_position(
    anchor_position: (i32, i32),
    anchor_size: (i32, i32),
    size: (i32, i32),
    direction: RelativePosition,
) -> (i64, i64) {
    let ax = i64::from(anchor_position.0);
    let ay = i64::from(anchor_position.1);
    let aw = i64::from(anchor_size.0);
    let ah = i64::from(anchor_size.1);
    let width = i64::from(size.0);
    let height = i64::from(size.1);
    match direction {
        RelativePosition::RightOf => (ax + aw, ay),
        RelativePosition::LeftOf => (ax - width, ay),
        RelativePosition::Above => (ax, ay - height),
        RelativePosition::Below => (ax, ay + ah),
    }
}

fn coordinate_to_i32(value: i64, output: &str, axis: &str) -> Result<i32, PlanError> {
    i32::try_from(value).map_err(|_| PlanError::CoordinateOverflow {
        output: output.to_string(),
        detail: format!(
            "calculated {axis}={value} is outside the supported range {}..={}",
            i32::MIN,
            i32::MAX
        ),
    })
}

fn resolve_relatives(groups: &mut [GroupPlan], targets: &[Option<usize>]) -> Result<(), PlanError> {
    loop {
        let mut progress = false;
        for index in 0..groups.len() {
            if groups[index].position.is_some() {
                continue;
            }
            let Some(target) = targets[index] else {
                continue;
            };
            let Some(anchor_position) = groups[target].position else {
                continue;
            };
            let Some(direction) = relative_direction(&groups[index].constraint) else {
                continue;
            };
            let anchor_size = groups[target].logical_size;
            let size = groups[index].logical_size;
            let (x, y) = relative_position(anchor_position, anchor_size, size, direction);
            let output = group_label(&groups[index]);
            let x = coordinate_to_i32(x, &output, "x")?;
            let y = coordinate_to_i32(y, &output, "y")?;
            groups[index].position = Some((x, y));
            progress = true;
        }
        if !progress {
            break;
        }
    }
    Ok(())
}

fn auto_place_group(groups: &mut [GroupPlan], index: usize) -> Result<(), PlanError> {
    // Place at the right edge of the current rightmost positioned group,
    // aligned with its top edge. Stable group order breaks ties.
    let mut rightmost: Option<(i64, i32)> = None;
    for group in groups.iter() {
        if let Some((x, y)) = group.position {
            let right = i64::from(x) + i64::from(group.logical_size.0);
            let replace = match rightmost {
                None => true,
                Some((best_right, _)) => right > best_right,
            };
            if replace {
                rightmost = Some((right, y));
            }
        }
    }
    let (x_value, y) = rightmost.unwrap_or((0, 0));
    let output = group_label(&groups[index]);
    let x = coordinate_to_i32(x_value, &output, "x")?;
    groups[index].position = Some((x, y));
    Ok(())
}

fn rect_edges(position: (i32, i32), size: (i32, i32)) -> (i64, i64, i64, i64) {
    let left = i64::from(position.0);
    let top = i64::from(position.1);
    (left, top, left + i64::from(size.0), top + i64::from(size.1))
}

fn rects_overlap(
    a_position: (i32, i32),
    a_size: (i32, i32),
    b_position: (i32, i32),
    b_size: (i32, i32),
) -> bool {
    let (a_left, a_top, a_right, a_bottom) = rect_edges(a_position, a_size);
    let (b_left, b_top, b_right, b_bottom) = rect_edges(b_position, b_size);
    a_left < b_right && b_left < a_right && a_top < b_bottom && b_top < a_bottom
}

fn rects_adjacent(
    a_position: (i32, i32),
    a_size: (i32, i32),
    b_position: (i32, i32),
    b_size: (i32, i32),
) -> bool {
    let (a_left, a_top, a_right, a_bottom) = rect_edges(a_position, a_size);
    let (b_left, b_top, b_right, b_bottom) = rect_edges(b_position, b_size);
    let vertical_edge = a_right == b_left || b_right == a_left;
    let vertical_overlap = a_top.max(b_top) < a_bottom.min(b_bottom);
    let horizontal_edge = a_bottom == b_top || b_bottom == a_top;
    let horizontal_overlap = a_left.max(b_left) < a_right.min(b_right);
    (vertical_edge && vertical_overlap) || (horizontal_edge && horizontal_overlap)
}

fn layout_order_key<'a>(
    groups: &'a [GroupPlan],
    positions: &[(i32, i32)],
    index: usize,
) -> (i32, i32, &'a str) {
    (
        positions[index].1,
        positions[index].0,
        groups[index].anchor.as_str(),
    )
}

fn select_primary(
    state: &DisplayState,
    requests: &[OutputRequest],
    current_primary: Option<usize>,
    groups: &[GroupPlan],
    group_of: &HashMap<String, usize>,
    positions: &[(i32, i32)],
) -> Result<usize, PlanError> {
    // Explicit --primary flags: the last requested primary output's group wins.
    let mut explicit_primary: Option<usize> = None;
    for request in requests {
        if request.primary {
            if let Some(&index) = group_of.get(request.output.as_str()) {
                explicit_primary = Some(index);
            }
        }
    }
    if let Some(index) = explicit_primary {
        return Ok(index);
    }

    // Otherwise preserve primary based on the old primary logical monitor.
    if let Some(primary_index) = current_primary {
        let mut primary_groups: Vec<usize> = Vec::new();
        let mut first_surviving: Option<usize> = None;
        for member in &state.logical_monitors[primary_index].members {
            if let Some(&group_index) = group_of.get(member.connector.as_str()) {
                if first_surviving.is_none() {
                    first_surviving = Some(group_index);
                }
                if !primary_groups.contains(&group_index) {
                    primary_groups.push(group_index);
                }
            }
        }
        if !primary_groups.is_empty() {
            let inherited_candidates: Vec<usize> = primary_groups
                .iter()
                .copied()
                .filter(|&index| {
                    groups[index].inherited_from_primary && !groups[index].explicit_placement
                })
                .collect();
            if inherited_candidates.len() == 1 {
                return Ok(inherited_candidates[0]);
            }
            if let Some(index) = first_surviving {
                return Ok(index);
            }
        }
    }

    // No surviving old primary: first group in final layout order.
    (0..groups.len())
        .min_by(|&a, &b| {
            layout_order_key(groups, positions, a).cmp(&layout_order_key(groups, positions, b))
        })
        .ok_or(PlanError::AllOutputsDisabled)
}

fn logical_monitor_matches(
    planned: &PlannedLogicalMonitor,
    current: &LogicalMonitor,
    state: &DisplayState,
) -> bool {
    if planned.x != current.x || planned.y != current.y {
        return false;
    }
    let scale_diff = (planned.scale - current.scale).abs();
    if scale_diff.is_nan() || scale_diff >= NOOP_SCALE_TOLERANCE {
        return false;
    }
    if planned.transform != current.transform || planned.primary != current.primary {
        return false;
    }
    if planned.monitors.len() != current.members.len() {
        return false;
    }
    for planned_monitor in &planned.monitors {
        let Some(current_member) = current
            .members
            .iter()
            .find(|member| member.connector == planned_monitor.connector)
        else {
            return false;
        };
        let Some(current_mode) = state
            .monitor(&current_member.connector)
            .and_then(Monitor::current_mode)
        else {
            return false;
        };
        if current_mode.id != planned_monitor.mode_id {
            return false;
        }
    }
    for current_member in &current.members {
        if !planned
            .monitors
            .iter()
            .any(|planned_monitor| planned_monitor.connector == current_member.connector)
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: i32, height: i32, refresh: f64, scales: &[f64]) -> MonitorMode {
        MonitorMode {
            id: "m".to_string(),
            width,
            height,
            refresh_rate: refresh,
            preferred_scale: 1.0,
            supported_scales: scales.to_vec(),
            is_current: false,
            is_preferred: false,
            is_interlaced: false,
        }
    }

    #[test]
    fn logical_size_swaps_rotates_scales_and_rounds() {
        let landscape = mode(1920, 1080, 60.0, &[1.0]);
        assert_eq!(
            logical_size_for(&landscape, 1.0, Transform::Normal, LayoutMode::Logical),
            Ok((1920, 1080))
        );
        assert_eq!(
            logical_size_for(&landscape, 1.0, Transform::Left, LayoutMode::Logical),
            Ok((1080, 1920))
        );
        assert_eq!(
            logical_size_for(&landscape, 2.0, Transform::Normal, LayoutMode::Logical),
            Ok((960, 540))
        );
        // Physical layout mode does not divide by scale.
        assert_eq!(
            logical_size_for(&landscape, 2.0, Transform::Normal, LayoutMode::Physical),
            Ok((1920, 1080))
        );
        // Logical UI scaling mode is treated as logical for geometry.
        assert_eq!(
            logical_size_for(
                &landscape,
                2.0,
                Transform::Normal,
                LayoutMode::LogicalUiScaling
            ),
            Ok((960, 540))
        );
        // 1280 / 3 = 426.67 rounds to 427.
        let small = mode(1280, 720, 60.0, &[1.0]);
        assert_eq!(
            logical_size_for(&small, 3.0, Transform::Normal, LayoutMode::Logical),
            Ok((427, 240))
        );
    }

    #[test]
    fn logical_size_rejects_non_positive_geometry() {
        let zero = mode(0, 1080, 60.0, &[1.0]);
        assert!(logical_size_for(&zero, 1.0, Transform::Normal, LayoutMode::Logical).is_err());
        let tiny = mode(1280, 720, 60.0, &[1.0]);
        assert!(logical_size_for(&tiny, 1e9, Transform::Normal, LayoutMode::Logical).is_err());
        assert!(logical_size_for(&tiny, f64::NAN, Transform::Normal, LayoutMode::Logical).is_err());
    }

    #[test]
    fn rect_overlap_and_adjacency_rules() {
        let a_pos = (0, 0);
        let a_size = (100, 100);

        // Side-by-side touching with positive overlap is adjacent, not overlapping.
        assert!(!rects_overlap(a_pos, a_size, (100, 0), (50, 100)));
        assert!(rects_adjacent(a_pos, a_size, (100, 0), (50, 100)));
        // Partial overlap along the shared edge is adjacent.
        assert!(rects_adjacent(a_pos, a_size, (100, 50), (50, 100)));
        assert!(!rects_adjacent(a_pos, a_size, (100, 100), (50, 100)));
        // Corner-only contact is neither overlapping nor adjacent.
        assert!(!rects_overlap(a_pos, a_size, (100, 100), (50, 50)));
        assert!(!rects_adjacent(a_pos, a_size, (100, 100), (50, 50)));
        // A gap is not adjacent.
        assert!(!rects_adjacent(a_pos, a_size, (101, 0), (50, 100)));
        // Positive-area overlap is detected.
        assert!(rects_overlap(a_pos, a_size, (99, 99), (50, 50)));
        assert!(rects_overlap(a_pos, a_size, (10, 10), (50, 50)));
        // Stacked touching monitors are adjacent.
        assert!(rects_adjacent(a_pos, a_size, (0, 100), (100, 50)));
        assert!(!rects_adjacent(a_pos, a_size, (0, 100), (0, 50)));
    }

    #[test]
    fn scale_support_uses_tolerance_and_empty_is_unrestricted() {
        let unrestricted = mode(1920, 1080, 60.0, &[]);
        assert!(mode_supports_scale(&unrestricted, 1.75));

        let scaled = mode(1920, 1080, 60.0, &[1.0, 2.0]);
        assert!(mode_supports_scale(&scaled, 1.00005));
        assert!(!mode_supports_scale(&scaled, 1.5));
    }

    #[test]
    fn fallback_scale_prefers_preferred_then_one_then_first_supported() {
        let mut preferred = mode(1920, 1080, 60.0, &[1.0, 1.5]);
        preferred.preferred_scale = 1.5;
        assert_eq!(fallback_scale_for_mode(&preferred), Some(1.5));

        let mut default_one = mode(1920, 1080, 60.0, &[1.0, 1.5]);
        default_one.preferred_scale = 2.0;
        assert_eq!(fallback_scale_for_mode(&default_one), Some(1.0));

        let mut first = mode(1920, 1080, 60.0, &[1.25, 1.5]);
        first.preferred_scale = 2.0;
        assert_eq!(fallback_scale_for_mode(&first), Some(1.25));

        // Empty supported_scales is unrestricted, so the preferred/default
        // scale is valid.
        let unrestricted = mode(1920, 1080, 60.0, &[]);
        assert_eq!(fallback_scale_for_mode(&unrestricted), Some(1.0));

        // Malformed non-empty lists must not silently fall back to 1.0 or an
        // invalid entry.
        let malformed = mode(1920, 1080, 60.0, &[f64::NAN, -1.0, 0.0]);
        assert_eq!(fallback_scale_for_mode(&malformed), None);

        let partially_valid = mode(1920, 1080, 60.0, &[f64::NAN, -1.0, 1.5]);
        assert_eq!(fallback_scale_for_mode(&partially_valid), Some(1.5));
    }

    #[test]
    fn position_constraints_must_agree_inside_a_group() {
        let mut constraint = None;
        record_position_constraint(
            &mut constraint,
            "DP-1",
            PositionConstraint::Absolute { x: 0, y: 0 },
            "DP-1, DP-2",
        )
        .expect("first constraint is accepted");
        record_position_constraint(
            &mut constraint,
            "DP-2",
            PositionConstraint::Absolute { x: 0, y: 0 },
            "DP-1, DP-2",
        )
        .expect("identical constraint is accepted");

        let error = record_position_constraint(
            &mut constraint,
            "DP-2",
            PositionConstraint::Absolute { x: 100, y: 0 },
            "DP-1, DP-2",
        )
        .expect_err("distinct position constraints must conflict");
        let text = error.to_string();
        assert!(text.contains("conflicting position options"));
        assert!(text.contains("DP-1"));
        assert!(text.contains("DP-2"));
        assert!(text.contains("--pos 0x0"));
        assert!(text.contains("--pos 100x0"));
    }

    #[test]
    fn relative_position_matches_direction_formulas() {
        let anchor_pos = (100, 200);
        let anchor_size = (300, 400);
        let size = (50, 60);
        assert_eq!(
            relative_position(anchor_pos, anchor_size, size, RelativePosition::RightOf),
            (400, 200)
        );
        assert_eq!(
            relative_position(anchor_pos, anchor_size, size, RelativePosition::LeftOf),
            (50, 200)
        );
        assert_eq!(
            relative_position(anchor_pos, anchor_size, size, RelativePosition::Above),
            (100, 140)
        );
        assert_eq!(
            relative_position(anchor_pos, anchor_size, size, RelativePosition::Below),
            (100, 600)
        );
    }
}
