mod common;

use cinnarandr::model::{DisplayState, LayoutMode, Transform};
use cinnarandr::planner::{
    plan, ModeRequest, OutputRequest, Placement, PlanError, PlannedConfig, PlannedLogicalMonitor,
    PlannedMonitor, RelativePosition,
};
use common::*;

trait RequestExt {
    fn mode(self, mode: ModeRequest) -> Self;
    fn same_as(self, anchor: &str) -> Self;
    fn left_of(self, anchor: &str) -> Self;
    fn right_of(self, anchor: &str) -> Self;
    fn above(self, anchor: &str) -> Self;
    fn below(self, anchor: &str) -> Self;
    fn pos(self, x: i32, y: i32) -> Self;
    fn off(self) -> Self;
    fn primary(self) -> Self;
    fn rotate(self, transform: Transform) -> Self;
    fn scale(self, scale: f64) -> Self;
}

impl RequestExt for OutputRequest {
    fn mode(mut self, mode: ModeRequest) -> Self {
        self.mode = Some(mode);
        self
    }

    fn same_as(mut self, anchor: &str) -> Self {
        self.placement = Some(Placement::SameAs(anchor.to_string()));
        self
    }

    fn left_of(mut self, anchor: &str) -> Self {
        self.placement = Some(Placement::Relative {
            anchor: anchor.to_string(),
            direction: RelativePosition::LeftOf,
        });
        self
    }

    fn right_of(mut self, anchor: &str) -> Self {
        self.placement = Some(Placement::Relative {
            anchor: anchor.to_string(),
            direction: RelativePosition::RightOf,
        });
        self
    }

    fn above(mut self, anchor: &str) -> Self {
        self.placement = Some(Placement::Relative {
            anchor: anchor.to_string(),
            direction: RelativePosition::Above,
        });
        self
    }

    fn below(mut self, anchor: &str) -> Self {
        self.placement = Some(Placement::Relative {
            anchor: anchor.to_string(),
            direction: RelativePosition::Below,
        });
        self
    }

    fn pos(mut self, x: i32, y: i32) -> Self {
        self.placement = Some(Placement::Absolute { x, y });
        self
    }

    fn off(mut self) -> Self {
        self.off = true;
        self
    }

    fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    fn rotate(mut self, transform: Transform) -> Self {
        self.rotate = Some(transform);
        self
    }

    fn scale(mut self, scale: f64) -> Self {
        self.scale = Some(scale);
        self
    }
}

fn request(output: &str) -> OutputRequest {
    OutputRequest {
        output: output.to_string(),
        mode: None,
        off: false,
        placement: None,
        primary: false,
        rotate: None,
        scale: None,
    }
}

fn res(width: u32, height: u32, refresh_rate: Option<f64>) -> ModeRequest {
    ModeRequest::Resolution {
        width,
        height,
        refresh_rate,
    }
}

fn logical_for<'a>(config: &'a PlannedConfig, connector: &str) -> &'a PlannedLogicalMonitor {
    let mut found: Option<&PlannedLogicalMonitor> = None;
    for logical in &config.logical_monitors {
        if logical
            .monitors
            .iter()
            .any(|monitor| monitor.connector == connector)
        {
            assert!(
                found.is_none(),
                "connector {connector} appears in more than one logical monitor"
            );
            found = Some(logical);
        }
    }
    found.unwrap_or_else(|| panic!("connector {connector} is not present in the plan"))
}

fn monitor_for<'a>(
    config: &'a PlannedConfig,
    connector: &str,
) -> (&'a PlannedLogicalMonitor, &'a PlannedMonitor) {
    let logical = logical_for(config, connector);
    let monitor = logical
        .monitors
        .iter()
        .find(|monitor| monitor.connector == connector)
        .expect("monitor present in its logical group");
    (logical, monitor)
}

fn assert_single_primary(config: &PlannedConfig) {
    assert_eq!(
        config
            .logical_monitors
            .iter()
            .filter(|logical| logical.primary)
            .count(),
        1,
        "exactly one logical monitor must be primary"
    );
}

fn assert_unique_connectors(config: &PlannedConfig) {
    let mut seen: Vec<&str> = Vec::new();
    for logical in &config.logical_monitors {
        assert!(
            !logical.monitors.is_empty(),
            "logical monitor must have at least one member"
        );
        for monitor in &logical.monitors {
            assert!(
                !seen.contains(&monitor.connector.as_str()),
                "connector {} appears more than once",
                monitor.connector
            );
            seen.push(monitor.connector.as_str());
        }
    }
}

fn expect_error(state: &DisplayState, requests: &[OutputRequest]) -> PlanError {
    match plan(state, requests) {
        Ok(config) => panic!("expected plan error, got {config:?}"),
        Err(error) => error,
    }
}

fn assert_error_contains(error: &PlanError, expected: &[&str]) {
    let text = error.to_string();
    for needle in expected {
        assert!(
            text.contains(needle),
            "error {text:?} should contain {needle:?}"
        );
    }
}

fn assert_logical_positions(config: &PlannedConfig, expected: &[(&str, (i32, i32))]) {
    for &(connector, (x, y)) in expected {
        let logical = logical_for(config, connector);
        assert_eq!(
            (logical.x, logical.y),
            (x, y),
            "unexpected position for {connector}"
        );
    }
}

#[test]
fn mirror_from_extended_keeps_anchor_mode_and_picks_compatible_member() {
    let state = default_state();
    let config = plan(&state, &[request("LVDS1").same_as("LVDS2")]).expect("mirror should plan");

    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert_eq!((logical.x, logical.y), (0, 0));
    assert_eq!(logical.scale, 1.0);
    assert_eq!(logical.transform, Transform::Normal);
    assert!(logical.primary);
    assert_eq!(config.layout_mode, Some(1));
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let connectors: Vec<&str> = logical
        .monitors
        .iter()
        .map(|monitor| monitor.connector.as_str())
        .collect();
    assert_eq!(connectors, vec!["LVDS2", "LVDS1"]);
    assert_eq!(logical.monitors[0].mode_id, "lvds2-1440p60");
    assert_eq!(logical.monitors[1].mode_id, "lvds1-1440p60");
    assert_eq!(logical.monitors[0].enable_underscanning, Some(false));
    assert_eq!(logical.monitors[1].enable_underscanning, Some(true));
    assert!(!config.is_noop(&state));
}

#[test]
fn mirror_rejects_conflicting_explicit_modes_and_incompatible_auto() {
    let state = default_state();

    // The root has an explicit mode request, which is canonical; the joining
    // member's explicit mode gives a different logical size.
    let explicit = expect_error(
        &state,
        &[
            request("LVDS2").mode(res(1280, 720, Some(60.0))),
            request("LVDS1")
                .same_as("LVDS2")
                .mode(res(1920, 1080, None)),
        ],
    );
    assert_error_contains(
        &explicit,
        &[
            "LVDS1",
            "cannot mirror LVDS2",
            "1280x720",
            "1920x1080",
            "matching --mode",
        ],
    );

    // An explicit --auto on a joining member drives the canonical size and is
    // not silently overridden when the other member cannot match it.
    let mut no_auto_match = default_state();
    no_auto_match.monitors[1].modes.retain(|mode| {
        mode.id != "lvds2-1080p60" && mode.id != "lvds2-1080p75" && mode.id != "lvds2-1080p5994"
    });
    let auto = expect_error(
        &no_auto_match,
        &[request("LVDS1").same_as("LVDS2").mode(ModeRequest::Auto)],
    );
    assert_error_contains(
        &auto,
        &[
            "LVDS2",
            "cannot mirror LVDS1",
            "no mode on this output matches",
            "1920x1080",
        ],
    );

    let mut no_match = default_state();
    no_match.monitors[0]
        .modes
        .retain(|mode| mode.id != "lvds1-1440p60");
    let error = expect_error(&no_match, &[request("LVDS1").same_as("LVDS2")]);
    assert_error_contains(
        &error,
        &[
            "LVDS1",
            "cannot mirror LVDS2",
            "no mode on this output matches",
            "2560x1440",
        ],
    );
}

#[test]
fn mirror_with_scale_uses_shared_scale_support() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS2").scale(2.0),
            request("LVDS1").same_as("LVDS2"),
        ],
    )
    .expect("scale 2 mirror should plan");

    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert_eq!(logical.scale, 2.0);
    assert_eq!(logical.transform, Transform::Normal);
    assert_eq!(
        logical
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS2", "lvds2-1440p60"), ("LVDS1", "lvds1-1440p60"),]
    );

    // All members share the logical-monitor scale, so a 1280x720 mode at scale
    // 2 is 640x360 and cannot mirror a 2560x1440 anchor at scale 2 (1280x720).
    let mut limited = default_state();
    limited.monitors[0]
        .modes
        .retain(|mode| mode.id == "lvds1-720p60");
    let error = expect_error(
        &limited,
        &[
            request("LVDS2").scale(2.0),
            request("LVDS1").same_as("LVDS2"),
        ],
    );
    assert_error_contains(
        &error,
        &[
            "LVDS1",
            "LVDS2",
            "1280x720",
            "no mode on this output matches",
        ],
    );

    // An explicit member mode that does not support the group scale reports
    // the mode's supported scales when another member supplies the canonical
    // mode.
    let mut unsupported = default_state();
    mode_mut(&mut unsupported, "LVDS1", "lvds1-1440p60").supported_scales = vec![1.0];
    let error = expect_error(
        &unsupported,
        &[
            request("LVDS2").mode(res(2560, 1440, None)).scale(2.0),
            request("LVDS1")
                .same_as("LVDS2")
                .mode(res(2560, 1440, None)),
        ],
    );
    assert_error_contains(
        &error,
        &[
            "LVDS1",
            "cannot mirror LVDS2",
            "does not support scale 2",
            "available scales: 1",
        ],
    );

    // When the non-root member supplies the canonical mode, its unsupported
    // explicit scale reports the requester and the canonical mode's output.
    let error = expect_error(
        &unsupported,
        &[
            request("LVDS2").scale(2.0),
            request("LVDS1")
                .same_as("LVDS2")
                .mode(res(2560, 1440, None)),
        ],
    );
    assert_error_contains(
        &error,
        &[
            "LVDS1",
            "does not support scale 2",
            "requested by LVDS2",
            "available scales: 1",
        ],
    );

    let error = expect_error(
        &unsupported,
        &[
            request("LVDS2").scale(2.0),
            request("LVDS1").same_as("LVDS2"),
        ],
    );
    assert_error_contains(&error, &["LVDS1", "cannot mirror LVDS2", "scale 2"]);
}

#[test]
fn unmirror_splits_group_and_keeps_primary_and_position() {
    let state = mirrored_state();
    let config = plan(&state, &[request("LVDS1").right_of("LVDS2")])
        .expect("splitting a mirror group should plan");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let (lvds2, lvds2_monitor) = monitor_for(&config, "LVDS2");
    let (lvds1, lvds1_monitor) = monitor_for(&config, "LVDS1");
    assert_eq!((lvds2.x, lvds2.y), (0, 0));
    assert!(lvds2.primary);
    assert_eq!(lvds2_monitor.mode_id, "lvds2-1440p60");
    assert_eq!((lvds1.x, lvds1.y), (2560, 0));
    assert!(!lvds1.primary);
    assert_eq!(lvds1_monitor.mode_id, "lvds1-1440p60");
    assert!(!config.is_noop(&state));
}

#[test]
fn relative_placements_compute_geometry_in_all_directions() {
    let state = default_state();

    let right = plan(&state, &[request("LVDS2").right_of("LVDS1")]).expect("right-of plans");
    assert_logical_positions(&right, &[("LVDS1", (0, 0)), ("LVDS2", (1920, 0))]);
    assert!(right.is_noop(&state));

    let left = plan(&state, &[request("LVDS2").left_of("LVDS1")]).expect("left-of plans");
    assert_logical_positions(&left, &[("LVDS2", (0, 0)), ("LVDS1", (2560, 0))]);
    let (lvds1, _) = monitor_for(&left, "LVDS1");
    assert!(
        lvds1.primary,
        "old primary keeps primary across normalization"
    );
    assert_single_primary(&left);

    let above = plan(&state, &[request("LVDS2").above("LVDS1")]).expect("above plans");
    assert_logical_positions(&above, &[("LVDS2", (0, 0)), ("LVDS1", (0, 1440))]);

    let below = plan(&state, &[request("LVDS2").below("LVDS1")]).expect("below plans");
    assert_logical_positions(&below, &[("LVDS1", (0, 0)), ("LVDS2", (0, 1080))]);
}

#[test]
fn rotated_and_scaled_relative_geometry_uses_final_sizes() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS2")
                .right_of("LVDS1")
                .rotate(Transform::Left)
                .scale(2.0),
            request("HDMI-1")
                .right_of("LVDS2")
                .mode(res(1280, 720, None)),
        ],
    )
    .expect("rotated/scaled chain should plan");

    // LVDS2: 2560x1440 rotated left then divided by 2 -> 720x1280.
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert_eq!(lvds2.transform, Transform::Left);
    assert_eq!(lvds2.scale, 2.0);
    assert_logical_positions(
        &config,
        &[
            ("LVDS1", (0, 0)),
            ("LVDS2", (1920, 0)),
            ("HDMI-1", (2640, 0)),
        ],
    );
    assert_single_primary(&config);

    let above = plan(
        &state,
        &[request("LVDS2")
            .above("LVDS1")
            .rotate(Transform::Left)
            .scale(2.0)],
    )
    .expect("rotated scaled above should plan");
    assert_logical_positions(&above, &[("LVDS2", (0, 0)), ("LVDS1", (0, 1280))]);
}

#[test]
fn negative_and_offset_layouts_are_normalized_to_origin() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS1").pos(100, 50),
            request("LVDS2").pos(2020, 50),
        ],
    )
    .expect("offset adjacent layout should plan");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_logical_positions(&config, &[("LVDS1", (0, 0)), ("LVDS2", (1920, 0))]);
    assert!(config.is_noop(&state));
}

#[test]
fn gapped_and_overlapping_positions_are_rejected() {
    let state = default_state();

    let gap = expect_error(&state, &[request("LVDS2").pos(3000, 0)]);
    assert_error_contains(
        &gap,
        &[
            "adjacent without gaps",
            "Muffin rejects separated displays",
            "LVDS1 at 1920x1080+0+0",
            "LVDS2 at 2560x1440+3000+0",
            "--pos",
        ],
    );

    let overlap = expect_error(&state, &[request("LVDS2").pos(100, 0)]);
    assert_error_contains(
        &overlap,
        &[
            "overlap",
            "LVDS1 at 1920x1080+0+0",
            "LVDS2 at 2560x1440+100+0",
            "non-overlapping positions",
        ],
    );

    let offset_gap = expect_error(
        &state,
        &[request("LVDS1").pos(100, 0), request("LVDS2").pos(2100, 0)],
    );
    assert_error_contains(&offset_gap, &["adjacent without gaps", "LVDS1", "LVDS2"]);
}

#[test]
fn mode_selection_without_rate_prefers_marked_then_highest_refresh() {
    let state = default_state();

    let lvds1 = plan(&state, &[request("LVDS1").mode(res(1920, 1080, None))])
        .expect("preferred 1080p mode should resolve");
    let (_, monitor) = monitor_for(&lvds1, "LVDS1");
    assert_eq!(monitor.mode_id, "lvds1-1080p5994");

    let lvds2 = plan(&state, &[request("LVDS2").mode(res(1920, 1080, None))])
        .expect("highest refresh 1080p mode should resolve");
    let (logical, monitor) = monitor_for(&lvds2, "LVDS2");
    assert_eq!(monitor.mode_id, "lvds2-1080p75");
    assert_eq!((logical.x, logical.y), (1920, 0));
}

#[test]
fn mode_selection_with_rate_uses_closest_within_one_hz() {
    let state = default_state();

    for (refresh, expected) in [
        (59.94, "lvds2-1080p5994"),
        (60.0, "lvds2-1080p60"),
        (59.97, "lvds2-1080p60"),
        (59.96, "lvds2-1080p5994"),
        (59.0, "lvds2-1080p5994"),
    ] {
        let config = plan(
            &state,
            &[request("LVDS2").mode(res(1920, 1080, Some(refresh)))],
        )
        .expect("mode should resolve");
        let (_, monitor) = monitor_for(&config, "LVDS2");
        assert_eq!(monitor.mode_id, expected, "requested {refresh} Hz");
    }

    let too_far = expect_error(
        &state,
        &[request("LVDS2").mode(res(1920, 1080, Some(50.0)))],
    );
    assert_error_contains(
        &too_far,
        &["1920x1080@50", "1920x1080 rates", "60", "75", "59.94"],
    );

    let unknown = expect_error(&state, &[request("LVDS2").mode(res(3840, 2160, None))]);
    assert_error_contains(
        &unknown,
        &[
            "LVDS2",
            "3840x2160",
            "available",
            "2560x1440",
            "1920x1080",
            "1280x720",
        ],
    );

    let unknown_with_rate = expect_error(
        &state,
        &[request("LVDS2").mode(res(3840, 2160, Some(60.0)))],
    );
    assert_error_contains(&unknown_with_rate, &["LVDS2", "3840x2160", "available"]);
}

#[test]
fn auto_and_bare_enable_use_preferred_and_auto_place_right_of_rightmost() {
    let state = default_state();

    let auto_active = plan(&state, &[request("LVDS2").mode(ModeRequest::Auto)])
        .expect("auto on active output should plan");
    let (_, monitor) = monitor_for(&auto_active, "LVDS2");
    assert_eq!(monitor.mode_id, "lvds2-1440p60");
    assert!(auto_active.is_noop(&state));

    let auto_disabled = plan(&state, &[request("HDMI-1").mode(ModeRequest::Auto)])
        .expect("auto on disabled output should plan");
    let (logical, monitor) = monitor_for(&auto_disabled, "HDMI-1");
    assert_eq!(monitor.mode_id, "hdmi-720p60");
    assert_eq!((logical.x, logical.y), (4480, 0));
    assert_eq!(logical.scale, 1.0);
    assert_eq!(logical.transform, Transform::Normal);
    assert!(!logical.primary);
    assert_unique_connectors(&auto_disabled);

    let bare_disabled =
        plan(&state, &[request("HDMI-1")]).expect("bare clause on disabled output should plan");
    assert_eq!(bare_disabled, auto_disabled);
}

#[test]
fn explicit_unsupported_scale_errors_and_implicit_scale_falls_back() {
    let state = default_state();
    let unsupported = expect_error(&state, &[request("LVDS2").scale(1.5)]);
    assert_error_contains(
        &unsupported,
        &[
            "LVDS2",
            "2560x1440@60",
            "does not support scale 1.5",
            "available scales: 1, 2",
        ],
    );

    // Inherited scale 2 is unsupported by the new mode; preferred_scale 1.5 is.
    let mut preferred_fallback = default_state();
    preferred_fallback.logical_monitors[1].scale = 2.0;
    let mode = mode_mut(&mut preferred_fallback, "LVDS2", "lvds2-1080p75");
    mode.supported_scales = vec![1.0, 1.5];
    mode.preferred_scale = 1.5;
    let config = plan(
        &preferred_fallback,
        &[request("LVDS2").mode(res(1920, 1080, Some(75.0)))],
    )
    .expect("preferred scale fallback should plan");
    let (logical, _) = monitor_for(&config, "LVDS2");
    assert_eq!(logical.scale, 1.5);

    // preferred_scale 2 is unsupported, 1.0 is supported.
    let mut one_fallback = default_state();
    one_fallback.logical_monitors[1].scale = 3.0;
    let mode = mode_mut(&mut one_fallback, "LVDS2", "lvds2-1080p75");
    mode.supported_scales = vec![1.0, 1.5];
    mode.preferred_scale = 2.0;
    let config = plan(
        &one_fallback,
        &[request("LVDS2").mode(res(1920, 1080, Some(75.0)))],
    )
    .expect("1.0 scale fallback should plan");
    let (logical, _) = monitor_for(&config, "LVDS2");
    assert_eq!(logical.scale, 1.0);

    // Neither preferred_scale 1.0 nor 1.0 is supported; the first supported
    // scale 1.25 is chosen.
    let mut first_fallback = default_state();
    first_fallback.logical_monitors[1].scale = 2.0;
    let mode = mode_mut(&mut first_fallback, "LVDS2", "lvds2-1080p75");
    mode.supported_scales = vec![1.25, 1.5];
    mode.preferred_scale = 1.0;
    let config = plan(
        &first_fallback,
        &[request("LVDS2").mode(res(1920, 1080, Some(75.0)))],
    )
    .expect("first supported scale fallback should plan");
    let (logical, _) = monitor_for(&config, "LVDS2");
    assert_eq!(logical.scale, 1.25);
}

#[test]
fn off_removes_mirror_members_and_groups_but_not_all_outputs() {
    let mirrored = mirrored_state();
    let config =
        plan(&mirrored, &[request("LVDS1").off()]).expect("off one mirror member should plan");
    assert_eq!(config.logical_monitors.len(), 1);
    let (logical, monitor) = monitor_for(&config, "LVDS2");
    assert_eq!((logical.x, logical.y), (0, 0));
    assert!(logical.primary);
    assert_eq!(monitor.mode_id, "lvds2-1440p60");
    assert!(!logical_for(&config, "LVDS2").monitors.is_empty());
    assert!(config
        .logical_monitors
        .iter()
        .all(|logical| logical.monitors.iter().all(|m| m.connector != "LVDS1")));

    let state = default_state();
    let config =
        plan(&state, &[request("LVDS2").off()]).expect("off non-primary group should plan");
    assert_eq!(config.logical_monitors.len(), 1);
    assert!(logical_for(&config, "LVDS1").primary);
    assert!(config
        .logical_monitors
        .iter()
        .all(|logical| logical.monitors.iter().all(|m| m.connector != "LVDS2")));

    let error = expect_error(&state, &[request("LVDS1").off(), request("LVDS2").off()]);
    assert_error_contains(&error, &["disable all outputs", "at least one"]);

    let three = three_active_mirrored_state();
    let config = plan(&three, &[request("LVDS1").off(), request("LVDS2").off()])
        .expect("turning off a mirror group should leave HDMI-1 active");
    assert_eq!(config.logical_monitors.len(), 1);
    let (logical, monitor) = monitor_for(&config, "HDMI-1");
    assert_eq!((logical.x, logical.y), (0, 0));
    assert!(logical.primary);
    assert_eq!(monitor.mode_id, "hdmi-1080p60");
}

#[test]
fn off_conflicts_with_other_options() {
    let state = default_state();
    let cases = [
        request("LVDS1").off().mode(ModeRequest::Auto),
        request("LVDS1").off().same_as("LVDS2"),
        request("LVDS1").off().left_of("LVDS2"),
        request("LVDS1").off().pos(0, 0),
        request("LVDS1").off().primary(),
        request("LVDS1").off().rotate(Transform::Left),
        request("LVDS1").off().scale(1.0),
    ];
    for case in cases {
        let error = expect_error(&state, &[case]);
        assert_error_contains(&error, &["LVDS1", "--off", "cannot be combined"]);
    }
}

#[test]
fn explicit_primary_last_request_wins() {
    let state = default_state();

    let config = plan(
        &state,
        &[request("LVDS1").primary(), request("LVDS2").primary()],
    )
    .expect("explicit primary should plan");
    assert!(logical_for(&config, "LVDS2").primary);
    assert!(!logical_for(&config, "LVDS1").primary);
    assert_single_primary(&config);

    let config = plan(
        &state,
        &[request("LVDS2").primary(), request("LVDS1").primary()],
    )
    .expect("explicit primary should plan");
    assert!(logical_for(&config, "LVDS1").primary);
    assert!(!logical_for(&config, "LVDS2").primary);
    assert_single_primary(&config);

    let config = plan(
        &state,
        &[
            request("HDMI-1").mode(ModeRequest::Auto).primary(),
            request("LVDS1").same_as("LVDS2"),
        ],
    )
    .expect("primary on enabled output should plan");
    // The only explicit --primary flag wins over the old primary.
    assert!(logical_for(&config, "HDMI-1").primary);
    assert!(!logical_for(&config, "LVDS2").primary);
    assert_single_primary(&config);
}

#[test]
fn primary_preserved_when_unaffected() {
    let state = default_state();
    let config = plan(
        &state,
        &[request("LVDS2").mode(res(1920, 1080, Some(60.0)))],
    )
    .expect("mode change should plan");

    let (lvds1, _) = monitor_for(&config, "LVDS1");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert!(lvds1.primary);
    assert!(!lvds2.primary);
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert_eq!((lvds2.x, lvds2.y), (1920, 0));
    assert_single_primary(&config);
}

#[test]
fn splitting_primary_group_keeps_primary_with_inherited_position_group() {
    let state = mirrored_state();
    let config =
        plan(&state, &[request("LVDS2").left_of("LVDS1")]).expect("split with left-of should plan");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    let (lvds1, _) = monitor_for(&config, "LVDS1");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert!(lvds1.primary);
    assert!(!lvds2.primary);
    assert_eq!((lvds1.x, lvds1.y), (2560, 0));
    assert_eq!((lvds2.x, lvds2.y), (0, 0));
}

#[test]
fn split_primary_group_falls_back_to_first_surviving_member_order() {
    let mut state = mirrored_state();
    state.logical_monitors[0].members = vec![member("LVDS2"), member("LVDS1")];
    let config = plan(
        &state,
        &[request("LVDS1").pos(0, 0), request("LVDS2").pos(2560, 0)],
    )
    .expect("explicitly placed split should plan");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    let (lvds1, _) = monitor_for(&config, "LVDS1");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert!(lvds2.primary);
    assert!(!lvds1.primary);
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert_eq!((lvds2.x, lvds2.y), (2560, 0));
}

#[test]
fn disabling_primary_group_promotes_layout_order_first() {
    let state = default_state();
    let config = plan(&state, &[request("LVDS1").off()]).expect("off primary should plan");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert!(lvds2.primary);
    assert_eq!((lvds2.x, lvds2.y), (0, 0));
    assert_single_primary(&config);

    let three = three_active_state();
    let config = plan(
        &three,
        &[request("LVDS1").off(), request("HDMI-1").left_of("LVDS2")],
    )
    .expect("disabling old primary should promote layout-order first");
    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    let (hdmi, _) = monitor_for(&config, "HDMI-1");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert_eq!((hdmi.x, hdmi.y), (0, 0));
    assert!(hdmi.primary);
    assert_eq!((lvds2.x, lvds2.y), (1920, 0));
    assert!(!lvds2.primary);
}

#[test]
fn shared_rotation_on_mirrored_group_affects_geometry_and_modes() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS1").same_as("LVDS2").rotate(Transform::Left),
            request("HDMI-1").below("LVDS2").mode(res(1280, 720, None)),
        ],
    )
    .expect("rotated mirror plus below output should plan");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    let (mirror, _) = monitor_for(&config, "LVDS2");
    assert_eq!(mirror.transform, Transform::Left);
    assert_eq!((mirror.x, mirror.y), (0, 0));
    assert!(mirror.primary);
    assert_eq!(
        mirror
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS2", "lvds2-1440p60"), ("LVDS1", "lvds1-1440p60"),]
    );
    // Rotated 2560x1440 becomes 1440x2560, so the output below starts at y=2560.
    let (hdmi, _) = monitor_for(&config, "HDMI-1");
    assert_eq!((hdmi.x, hdmi.y), (0, 2560));
    assert!(!hdmi.primary);
}

#[test]
fn cli_rotations_are_accepted_and_flipped_transforms_are_rejected() {
    let state = default_state();
    for transform in [
        Transform::Normal,
        Transform::Left,
        Transform::Right,
        Transform::Inverted,
    ] {
        let config = plan(&state, &[request("LVDS2").rotate(transform)])
            .unwrap_or_else(|error| panic!("{transform:?} should plan: {error}"));
        let (logical, _) = monitor_for(&config, "LVDS2");
        assert_eq!(logical.transform, transform);
    }

    for transform in [
        Transform::Flipped,
        Transform::FlippedLeft,
        Transform::FlippedInverted,
        Transform::FlippedRight,
    ] {
        let error = expect_error(&state, &[request("LVDS1").rotate(transform)]);
        assert_error_contains(&error, &["LVDS1", "--rotate", "flipped"]);
    }
}

#[test]
fn conflicting_rotations_and_scales_in_mirror_group_error() {
    let state = default_state();

    let rotate = expect_error(
        &state,
        &[
            request("LVDS1").same_as("LVDS2").rotate(Transform::Left),
            request("LVDS2").rotate(Transform::Right),
        ],
    );
    assert_error_contains(
        &rotate,
        &[
            "conflicting --rotate",
            "LVDS1",
            "LVDS2",
            "--rotate left",
            "--rotate right",
        ],
    );

    let scale = expect_error(
        &state,
        &[
            request("LVDS1").same_as("LVDS2").scale(1.0),
            request("LVDS2").scale(2.0),
        ],
    );
    assert_error_contains(
        &scale,
        &[
            "conflicting --scale",
            "LVDS1",
            "LVDS2",
            "scale 1",
            "scale 2",
        ],
    );

    let config = plan(
        &state,
        &[
            request("LVDS1")
                .same_as("LVDS2")
                .rotate(Transform::Left)
                .scale(2.0),
            request("LVDS2").rotate(Transform::Left).scale(2.0),
        ],
    )
    .expect("identical scale/rotation in a mirror group should plan");
    let (logical, _) = monitor_for(&config, "LVDS2");
    assert_eq!(logical.transform, Transform::Left);
    assert_eq!(logical.scale, 2.0);
    assert_single_primary(&config);
}

#[test]
fn multi_clause_plan_combines_modes_mirroring_and_extend() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS2").mode(res(1920, 1080, None)),
            request("LVDS1").same_as("LVDS2"),
            request("HDMI-1")
                .right_of("LVDS2")
                .mode(ModeRequest::Auto)
                .primary(),
        ],
    )
    .expect("multi-clause plan should succeed");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    assert_unique_connectors(&config);
    assert_eq!(config.layout_mode, Some(1));

    let (mirror, _) = monitor_for(&config, "LVDS2");
    assert_eq!((mirror.x, mirror.y), (0, 0));
    assert_eq!(mirror.transform, Transform::Normal);
    assert_eq!(mirror.scale, 1.0);
    assert!(!mirror.primary);
    assert_eq!(
        mirror
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS2", "lvds2-1080p75"), ("LVDS1", "lvds1-1080p60"),]
    );

    let (hdmi, hdmi_monitor) = monitor_for(&config, "HDMI-1");
    assert_eq!((hdmi.x, hdmi.y), (1920, 0));
    assert!(hdmi.primary);
    assert_eq!(hdmi_monitor.mode_id, "hdmi-720p60");
    assert!(!config.is_noop(&state));
}

#[test]
fn noop_detection_ignores_order_and_detects_changes() {
    let state = default_state();
    let planned = plan(&state, &[request("LVDS1")]).expect("baseline plan should succeed");
    assert!(planned.is_noop(&state));

    let mut reordered = planned.clone();
    reordered.logical_monitors.reverse();
    assert!(reordered.is_noop(&state));

    let mut changed_x = planned.clone();
    changed_x.logical_monitors[0].x += 1;
    assert!(!changed_x.is_noop(&state));

    let mut changed_y = planned.clone();
    changed_y.logical_monitors[0].y += 1;
    assert!(!changed_y.is_noop(&state));

    let mut changed_scale = planned.clone();
    changed_scale.logical_monitors[0].scale = 1.0001;
    assert!(!changed_scale.is_noop(&state));

    let mut changed_transform = planned.clone();
    changed_transform.logical_monitors[0].transform = Transform::Left;
    assert!(!changed_transform.is_noop(&state));

    let mut changed_primary = planned.clone();
    changed_primary.logical_monitors[0].primary = false;
    changed_primary.logical_monitors[1].primary = true;
    assert!(!changed_primary.is_noop(&state));

    let mut changed_mode = planned.clone();
    changed_mode.logical_monitors[0].monitors[0].mode_id = "other-mode".to_string();
    assert!(!changed_mode.is_noop(&state));

    let mut changed_layout = planned.clone();
    changed_layout.layout_mode = Some(2);
    assert!(!changed_layout.is_noop(&state));

    let mut missing_logical = planned.clone();
    missing_logical.logical_monitors.pop();
    assert!(!missing_logical.is_noop(&state));

    let mirrored = mirrored_state();
    let mirrored_plan = plan(&mirrored, &[request("LVDS1").same_as("LVDS2")])
        .expect("mirrored plan should succeed");
    let order: Vec<&str> = mirrored_plan.logical_monitors[0]
        .monitors
        .iter()
        .map(|monitor| monitor.connector.as_str())
        .collect();
    assert_eq!(order, vec!["LVDS2", "LVDS1"]);
    assert!(mirrored_plan.is_noop(&mirrored));

    let mut member_reordered = mirrored_plan.clone();
    member_reordered.logical_monitors[0].monitors.reverse();
    assert!(member_reordered.is_noop(&mirrored));

    let mut missing_mode = default_state();
    for mode in &mut missing_mode.monitors[1].modes {
        mode.is_current = false;
    }
    assert!(!planned.is_noop(&missing_mode));

    let mut no_layout_change = default_state();
    no_layout_change.properties.supports_changing_layout_mode = false;
    let config = plan(&no_layout_change, &[request("LVDS1")]).expect("plan should succeed");
    assert_eq!(config.layout_mode, None);
    assert!(config.is_noop(&no_layout_change));

    let mut no_layout = default_state();
    no_layout.properties.layout_mode = None;
    let config = plan(&no_layout, &[request("LVDS1")]).expect("plan should succeed");
    assert_eq!(config.layout_mode, None);
    assert!(config.is_noop(&no_layout));
}

#[test]
fn mirroring_unsupported_rejects_mirror_but_allows_extend() {
    let mut state = default_state();
    state.properties.supports_mirroring = false;

    let error = expect_error(&state, &[request("LVDS1").same_as("LVDS2")]);
    assert_error_contains(&error, &["mirroring is not supported", "LVDS1", "LVDS2"]);

    let config = plan(&state, &[request("LVDS2").right_of("LVDS1")])
        .expect("extend should still be allowed");
    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    assert!(config.is_noop(&state));
}

#[test]
fn global_scale_required_rejects_mismatched_and_allows_equal_scales() {
    let mut state = default_state();
    state.properties.global_scale_required = true;

    let error = expect_error(&state, &[request("LVDS2").scale(2.0)]);
    assert_error_contains(
        &error,
        &[
            "global-scale-required",
            "same scale",
            "LVDS1",
            "LVDS2",
            "scale 1",
            "scale 2",
        ],
    );

    let config = plan(
        &state,
        &[
            request("LVDS1").scale(2.0),
            request("LVDS2").scale(2.0).right_of("LVDS1"),
        ],
    )
    .expect("equal global scales should plan");
    assert_eq!(config.logical_monitors.len(), 2);
    let (lvds1, _) = monitor_for(&config, "LVDS1");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert_eq!(lvds1.scale, 2.0);
    assert_eq!(lvds2.scale, 2.0);
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert_eq!((lvds2.x, lvds2.y), (960, 0));
}

#[test]
fn layout_mode_property_and_geometry_variants() {
    let state = default_state();
    let config = plan(&state, &[request("LVDS1")]).expect("default logical plan");
    assert_eq!(config.layout_mode, Some(1));

    // Physical layout mode ignores scale when computing logical sizes.
    let mut physical = default_state();
    physical.properties.layout_mode = Some(LayoutMode::Physical);
    let config = plan(
        &physical,
        &[
            request("LVDS2").scale(2.0),
            request("HDMI-1")
                .right_of("LVDS2")
                .mode(res(1280, 720, None)),
        ],
    )
    .expect("physical layout plan should succeed");
    assert_eq!(config.layout_mode, Some(2));
    // LVDS2 is unscaled at 2560 wide despite scale 2, so HDMI-1 starts at 4480.
    let (hdmi, _) = monitor_for(&config, "HDMI-1");
    assert_eq!((hdmi.x, hdmi.y), (4480, 0));
    assert_eq!(logical_for(&config, "LVDS2").scale, 2.0);

    let mut ui_scaling = default_state();
    ui_scaling.properties.layout_mode = Some(LayoutMode::LogicalUiScaling);
    let config = plan(&ui_scaling, &[request("LVDS2").scale(2.0)])
        .expect("logical-ui-scaling plan should succeed");
    assert_eq!(config.layout_mode, Some(3));
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert_eq!(lvds2.scale, 2.0);
    assert_eq!((lvds2.x, lvds2.y), (1920, 0));

    // Without change support the outgoing property is omitted even when the
    // current layout mode is physical; geometry still uses the effective mode.
    let mut physical_fixed = default_state();
    physical_fixed.properties.layout_mode = Some(LayoutMode::Physical);
    physical_fixed.properties.supports_changing_layout_mode = false;
    let config = plan(
        &physical_fixed,
        &[
            request("LVDS2").scale(2.0),
            request("HDMI-1")
                .right_of("LVDS2")
                .mode(res(1280, 720, None)),
        ],
    )
    .expect("fixed physical layout plan should succeed");
    assert_eq!(config.layout_mode, None);
    let (hdmi, _) = monitor_for(&config, "HDMI-1");
    assert_eq!(hdmi.x, 4480);
}

#[test]
fn logical_mode_rounds_scaled_sizes_for_relative_geometry() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS2").mode(res(1280, 720, Some(60.0))).scale(3.0),
            request("HDMI-1")
                .right_of("LVDS2")
                .mode(res(1280, 720, None)),
        ],
    )
    .expect("scaled rounding plan should succeed");

    // 1280 / 3 rounds to 427, so HDMI-1 starts at 1920 + 427.
    let (lvds2, lvds2_monitor) = monitor_for(&config, "LVDS2");
    assert_eq!(lvds2.scale, 3.0);
    assert_eq!(lvds2_monitor.mode_id, "lvds2-720p60");
    assert_eq!((lvds2.x, lvds2.y), (1920, 0));
    let (hdmi, _) = monitor_for(&config, "HDMI-1");
    assert_eq!((hdmi.x, hdmi.y), (2347, 0));
}

#[test]
fn anchor_disabled_unknown_and_enabled_in_same_command() {
    let state = default_state();

    let disabled_mirror = expect_error(&state, &[request("LVDS1").same_as("HDMI-1")]);
    assert_error_contains(
        &disabled_mirror,
        &[
            "cannot mirror with \"HDMI-1\"",
            "requested by LVDS1",
            "disabled",
            "enable it",
        ],
    );

    let disabled_relative = expect_error(&state, &[request("LVDS1").left_of("HDMI-1")]);
    assert_error_contains(
        &disabled_relative,
        &["cannot position LVDS1", "HDMI-1", "disabled"],
    );

    let unknown = expect_error(&state, &[request("LVDS1").same_as("DP-9")]);
    assert_error_contains(
        &unknown,
        &[
            "unknown anchor output \"DP-9\"",
            "LVDS1",
            "available: LVDS1, LVDS2, HDMI-1, DP-1",
        ],
    );

    let disabled_by_off = expect_error(
        &state,
        &[request("LVDS2").off(), request("LVDS1").same_as("LVDS2")],
    );
    assert_error_contains(
        &disabled_by_off,
        &["cannot mirror with \"LVDS2\"", "disabled"],
    );

    let config = plan(
        &state,
        &[
            request("HDMI-1").mode(ModeRequest::Auto),
            request("LVDS2").off(),
            request("LVDS1").same_as("HDMI-1"),
        ],
    )
    .expect("anchor enabled by another clause should be valid");
    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert_eq!((logical.x, logical.y), (0, 0));
    assert_eq!(logical.scale, 1.0);
    assert!(logical.primary);
    assert_eq!(
        logical
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("HDMI-1", "hdmi-720p60"), ("LVDS1", "lvds1-720p60"),]
    );
    assert_single_primary(&config);
}

#[test]
fn unknown_output_duplicate_and_empty_requests_are_errors() {
    let state = default_state();

    let empty = expect_error(&state, &[]);
    assert_error_contains(&empty, &["no output changes specified"]);

    let unknown = expect_error(&state, &[request("DP-9")]);
    assert_error_contains(
        &unknown,
        &[
            "unknown output \"DP-9\"",
            "available: LVDS1, LVDS2, HDMI-1, DP-1",
        ],
    );

    let duplicate = expect_error(
        &state,
        &[request("LVDS1").scale(1.0), request("LVDS1").off()],
    );
    assert_error_contains(&duplicate, &["duplicate", "LVDS1"]);

    let empty_state = DisplayState {
        serial: 1,
        monitors: Vec::new(),
        logical_monitors: Vec::new(),
        properties: properties(),
    };
    let no_outputs = expect_error(&empty_state, &[request("LVDS1")]);
    assert_error_contains(
        &no_outputs,
        &["unknown output \"LVDS1\"", "available: (none)"],
    );
}

#[test]
fn invalid_option_values_are_rejected() {
    let state = default_state();

    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = expect_error(&state, &[request("LVDS1").scale(scale)]);
        assert_error_contains(&error, &["LVDS1", "--scale", "finite positive"]);
    }

    for rate in [0.0, -5.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = expect_error(
            &state,
            &[request("LVDS1").mode(res(1920, 1080, Some(rate)))],
        );
        assert_error_contains(&error, &["LVDS1", "refresh rate", "finite positive"]);
    }

    for (width, height) in [(0, 1080), (1920, 0), (0, 0)] {
        let error = expect_error(&state, &[request("LVDS1").mode(res(width, height, None))]);
        assert_error_contains(&error, &["LVDS1", "resolution", "positive"]);
    }
}

#[test]
fn relative_cycles_and_self_relative_placements_are_rejected() {
    let state = default_state();

    let cycle = expect_error(
        &state,
        &[
            request("LVDS1").right_of("LVDS2"),
            request("LVDS2").left_of("LVDS1"),
        ],
    );
    assert_error_contains(&cycle, &["cycle", "LVDS1", "LVDS2"]);

    let self_relative = expect_error(&state, &[request("LVDS1").left_of("LVDS1")]);
    assert_error_contains(
        &self_relative,
        &[
            "LVDS1",
            "cannot be positioned relative",
            "same mirrored group",
        ],
    );

    // LVDS1 mirrors with LVDS2 while LVDS2 tries to position itself relative
    // to LVDS1; both end up in the same logical monitor.
    let mirrored_relative = expect_error(
        &state,
        &[
            request("LVDS1").same_as("LVDS2"),
            request("LVDS2").left_of("LVDS1"),
        ],
    );
    assert_error_contains(
        &mirrored_relative,
        &["LVDS2", "LVDS1", "same mirrored group"],
    );
}

#[test]
fn underscanning_is_copied_and_every_active_output_appears_once() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS1").same_as("LVDS2"),
            request("HDMI-1").mode(ModeRequest::Auto),
            request("DP-1").mode(ModeRequest::Auto),
        ],
    )
    .expect("all outputs plan should succeed");

    assert_eq!(config.logical_monitors.len(), 3);
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let (mirror, _) = monitor_for(&config, "LVDS2");
    assert_eq!((mirror.x, mirror.y), (0, 0));
    assert!(mirror.primary);
    assert_eq!(mirror.monitors[0].enable_underscanning, Some(false));
    assert_eq!(mirror.monitors[1].enable_underscanning, Some(true));

    let (hdmi_logical, hdmi_monitor) = monitor_for(&config, "HDMI-1");
    assert_eq!((hdmi_logical.x, hdmi_logical.y), (2560, 0));
    assert_eq!(hdmi_monitor.enable_underscanning, Some(true));

    let (dp_logical, dp_monitor) = monitor_for(&config, "DP-1");
    assert_eq!((dp_logical.x, dp_logical.y), (3840, 0));
    assert_eq!(dp_monitor.enable_underscanning, None);
}

#[test]
fn off_and_enable_mix_omits_disabled_outputs() {
    let state = default_state();
    let config = plan(
        &state,
        &[
            request("LVDS2").off(),
            request("HDMI-1").mode(ModeRequest::Auto),
        ],
    )
    .expect("mixed off/enable plan should succeed");

    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let connectors: Vec<&str> = config
        .logical_monitors
        .iter()
        .flat_map(|logical| logical.monitors.iter())
        .map(|monitor| monitor.connector.as_str())
        .collect();
    assert_eq!(connectors.len(), 2);
    assert!(connectors.contains(&"LVDS1"));
    assert!(connectors.contains(&"HDMI-1"));
    assert!(!connectors.contains(&"LVDS2"));
    assert!(!connectors.contains(&"DP-1"));

    let (lvds1, _) = monitor_for(&config, "LVDS1");
    let (hdmi, _) = monitor_for(&config, "HDMI-1");
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert!(lvds1.primary);
    assert_eq!((hdmi.x, hdmi.y), (1920, 0));
    assert!(!hdmi.primary);
}

#[test]
fn coordinate_overflow_and_invalid_sizes_are_errors() {
    let state = default_state();
    let overflow = expect_error(
        &state,
        &[
            request("LVDS1").pos(i32::MAX, 0),
            request("LVDS2").right_of("LVDS1"),
        ],
    );
    assert_error_contains(
        &overflow,
        &[
            "coordinate overflow while positioning LVDS2",
            "outside the supported range",
        ],
    );

    let mut zero_mode = default_state();
    mode_mut(&mut zero_mode, "LVDS2", "lvds2-1440p60").width = 0;
    let error = expect_error(&zero_mode, &[request("LVDS2")]);
    assert_error_contains(
        &error,
        &[
            "logical monitor sizes must be positive",
            "LVDS2",
            "mode dimensions 0x1440 are not positive",
        ],
    );

    let mut huge_scale = default_state();
    mode_mut(&mut huge_scale, "LVDS2", "lvds2-720p60")
        .supported_scales
        .clear();
    let error = expect_error(
        &huge_scale,
        &[request("LVDS2").mode(res(1280, 720, Some(60.0))).scale(1e9)],
    );
    assert_error_contains(
        &error,
        &[
            "logical monitor sizes must be positive",
            "LVDS2",
            "logical size 0x0 is not positive",
        ],
    );
}

#[test]
fn non_root_mode_change_on_existing_mirror_keeps_group_and_adjusts_root() {
    let state = mirrored_state();
    let config = plan(&state, &[request("LVDS2").mode(res(1280, 720, Some(60.0)))])
        .expect("mode change on one mirror member should keep the group");
    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert_eq!((logical.x, logical.y), (0, 0));
    assert_eq!(logical.scale, 1.0);
    assert_eq!(logical.transform, Transform::Normal);
    assert!(logical.primary);
    assert_eq!(
        logical
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS1", "lvds1-720p60"), ("LVDS2", "lvds2-720p60"),]
    );
    assert_single_primary(&config);
    assert_unique_connectors(&config);
    assert!(!config.is_noop(&state));
}

#[test]
fn non_mode_clauses_on_existing_mirror_stay_grouped() {
    let state = mirrored_state();

    let primary = plan(&state, &[request("LVDS2").primary()]).expect("primary should not split");
    assert_eq!(primary.logical_monitors.len(), 1);
    assert!(primary.logical_monitors[0].primary);
    assert_eq!(primary.logical_monitors[0].monitors.len(), 2);
    assert!(primary.is_noop(&state));

    let scale = plan(&state, &[request("LVDS2").scale(1.0)]).expect("scale should not split");
    assert_eq!(scale.logical_monitors.len(), 1);
    assert_eq!(scale.logical_monitors[0].scale, 1.0);
    assert_eq!(scale.logical_monitors[0].monitors.len(), 2);
    assert!(scale.is_noop(&state));

    let rotate =
        plan(&state, &[request("LVDS2").rotate(Transform::Left)]).expect("rotate should not split");
    assert_eq!(rotate.logical_monitors.len(), 1);
    assert_eq!(rotate.logical_monitors[0].transform, Transform::Left);
    assert_eq!(rotate.logical_monitors[0].monitors.len(), 2);
    assert!(rotate.logical_monitors[0].primary);
    assert_single_primary(&rotate);
    assert!(!rotate.is_noop(&state));
}

#[test]
fn explicit_mode_on_joining_member_drives_canonical_and_adjusts_anchor() {
    let state = default_state();
    let config = plan(
        &state,
        &[request("LVDS1").same_as("LVDS2").mode(res(1280, 720, None))],
    )
    .expect("joining member mode should drive the mirror group");
    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert!(logical.primary);
    assert_eq!(
        logical
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS2", "lvds2-720p60"), ("LVDS1", "lvds1-720p60"),]
    );
    assert_single_primary(&config);
    assert_unique_connectors(&config);
}

#[test]
fn conflicting_explicit_modes_inside_mirror_group_error() {
    let state = mirrored_state();
    let error = expect_error(
        &state,
        &[
            request("LVDS1").mode(res(1280, 720, Some(60.0))),
            request("LVDS2").mode(res(1920, 1080, Some(60.0))),
        ],
    );
    assert_error_contains(
        &error,
        &[
            "LVDS2",
            "cannot mirror LVDS1",
            "1280x720",
            "1920x1080",
            "matching --mode",
        ],
    );
}

#[test]
fn splitting_mirror_group_via_relative_leaves_remaining_member_grouped() {
    let state = three_active_mirrored_state();
    let config = plan(&state, &[request("LVDS2").right_of("HDMI-1")])
        .expect("relative placement should split LVDS2 from the mirror");
    assert_eq!(config.logical_monitors.len(), 3);
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let (lvds1, lvds1_monitor) = monitor_for(&config, "LVDS1");
    let (hdmi, hdmi_monitor) = monitor_for(&config, "HDMI-1");
    let (lvds2, lvds2_monitor) = monitor_for(&config, "LVDS2");
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert!(lvds1.primary);
    assert_eq!(lvds1.monitors.len(), 1);
    assert_eq!(lvds1_monitor.mode_id, "lvds1-1440p60");
    assert_eq!((hdmi.x, hdmi.y), (2560, 0));
    assert!(!hdmi.primary);
    assert_eq!(hdmi_monitor.mode_id, "hdmi-1080p60");
    assert_eq!((lvds2.x, lvds2.y), (4480, 0));
    assert!(!lvds2.primary);
    assert_eq!(lvds2_monitor.mode_id, "lvds2-1440p60");
}

#[test]
fn splitting_mirror_group_via_same_as_leaves_remaining_member_grouped() {
    let state = three_active_mirrored_state();
    let config = plan(&state, &[request("LVDS2").same_as("HDMI-1")])
        .expect("same-as to another output should move LVDS2 out of the mirror");
    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let (lvds1, lvds1_monitor) = monitor_for(&config, "LVDS1");
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert!(lvds1.primary);
    assert_eq!(lvds1.monitors.len(), 1);
    assert_eq!(lvds1_monitor.mode_id, "lvds1-1440p60");

    let (hdmi_group, hdmi_monitor) = monitor_for(&config, "HDMI-1");
    assert_eq!((hdmi_group.x, hdmi_group.y), (2560, 0));
    assert!(!hdmi_group.primary);
    assert_eq!(hdmi_group.monitors.len(), 2);
    assert_eq!(
        hdmi_group
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("HDMI-1", "hdmi-1080p60"), ("LVDS2", "lvds2-1080p75"),]
    );
    assert_eq!(hdmi_monitor.mode_id, "hdmi-1080p60");
}

#[test]
fn off_member_and_off_first_member_keep_remaining_mirror_members_grouped() {
    let state = mirrored_state();

    let config = plan(&state, &[request("LVDS2").off()]).expect("off non-first mirror member");
    assert_eq!(config.logical_monitors.len(), 1);
    let (lvds1, lvds1_monitor) = monitor_for(&config, "LVDS1");
    assert_eq!((lvds1.x, lvds1.y), (0, 0));
    assert!(lvds1.primary);
    assert_eq!(lvds1.monitors.len(), 1);
    assert_eq!(lvds1_monitor.mode_id, "lvds1-1440p60");

    let config = plan(&state, &[request("LVDS1").off()]).expect("off first mirror member");
    assert_eq!(config.logical_monitors.len(), 1);
    let (lvds2, lvds2_monitor) = monitor_for(&config, "LVDS2");
    assert_eq!((lvds2.x, lvds2.y), (0, 0));
    assert!(lvds2.primary);
    assert_eq!(lvds2.monitors.len(), 1);
    assert_eq!(lvds2_monitor.mode_id, "lvds2-1440p60");

    // With a three-member mirror group, turning one member off keeps the
    // remaining two grouped together.
    let mut three_member = mirrored_state();
    for mode in &mut three_member.monitors[3].modes {
        mode.is_current = mode.id == "dp-1440p60";
    }
    three_member.logical_monitors[0]
        .members
        .push(member("DP-1"));
    let config = plan(&three_member, &[request("DP-1").off()])
        .expect("off one member of a three-member mirror group");
    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert!(logical.primary);
    assert_eq!(
        logical
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS1", "lvds1-1440p60"), ("LVDS2", "lvds2-1440p60"),]
    );
    assert_single_primary(&config);
    assert_unique_connectors(&config);
}

#[test]
fn disabled_non_anchor_ignores_stale_current_mode() {
    let mut state = default_state();
    for mode in &mut state.monitors[2].modes {
        mode.is_current = mode.id == "hdmi-1080p50";
    }
    let config = plan(&state, &[request("HDMI-1").same_as("LVDS1")])
        .expect("mirroring a disabled output with a stale current mode should plan");
    assert_eq!(config.logical_monitors.len(), 2);
    assert_single_primary(&config);
    assert_unique_connectors(&config);

    let (group, hdmi_monitor) = monitor_for(&config, "HDMI-1");
    assert_eq!((group.x, group.y), (0, 0));
    assert!(group.primary);
    assert_eq!(
        group
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS1", "lvds1-1080p60"), ("HDMI-1", "hdmi-1080p60"),]
    );
    assert_eq!(hdmi_monitor.mode_id, "hdmi-1080p60");
    let (lvds2, _) = monitor_for(&config, "LVDS2");
    assert_eq!((lvds2.x, lvds2.y), (1920, 0));
}

#[test]
fn unsupported_scale_attribution_names_requester_and_mode_output() {
    let state = default_state();
    let error = expect_error(&state, &[request("LVDS1").same_as("LVDS2").scale(1.5)]);
    assert_error_contains(
        &error,
        &[
            "LVDS2",
            "2560x1440@60",
            "does not support scale 1.5",
            "requested by LVDS1",
            "available scales: 1, 2",
        ],
    );

    let same_member = expect_error(&state, &[request("LVDS2").scale(1.5)]);
    assert_error_contains(
        &same_member,
        &[
            "LVDS2",
            "does not support scale 1.5",
            "requested by LVDS2",
            "available scales: 1, 2",
        ],
    );
}

#[test]
fn malformed_supported_scales_produces_error_instead_of_unsupported_scale() {
    let mut state = default_state();
    state.logical_monitors[1].scale = 2.0;
    let mode = mode_mut(&mut state, "LVDS2", "lvds2-1080p75");
    mode.supported_scales = vec![f64::NAN, -1.0, 0.0];
    mode.preferred_scale = 1.0;
    let error = expect_error(
        &state,
        &[request("LVDS2").mode(res(1920, 1080, Some(75.0)))],
    );
    assert_error_contains(
        &error,
        &[
            "LVDS2",
            "1920x1080@75",
            "does not offer any valid scale",
            "available scales: NaN, -1, 0",
        ],
    );

    let mut partially_valid = default_state();
    partially_valid.logical_monitors[1].scale = 2.0;
    let mode = mode_mut(&mut partially_valid, "LVDS2", "lvds2-1080p75");
    mode.supported_scales = vec![f64::NAN, -1.0, 1.5];
    mode.preferred_scale = 1.0;
    let config = plan(
        &partially_valid,
        &[request("LVDS2").mode(res(1920, 1080, Some(75.0)))],
    )
    .expect("valid entries in a malformed scale list should still be usable");
    let (logical, monitor) = monitor_for(&config, "LVDS2");
    assert_eq!(monitor.mode_id, "lvds2-1080p75");
    assert_eq!(logical.scale, 1.5);
}

#[test]
fn explicit_same_as_without_mode_request_keeps_root_behavior() {
    let state = default_state();
    let config = plan(&state, &[request("LVDS2").same_as("LVDS1")])
        .expect("same-as without mode request should plan");
    assert_eq!(config.logical_monitors.len(), 1);
    let logical = &config.logical_monitors[0];
    assert!(logical.primary);
    assert_eq!(
        logical
            .monitors
            .iter()
            .map(|monitor| (monitor.connector.as_str(), monitor.mode_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("LVDS1", "lvds1-1080p60"), ("LVDS2", "lvds2-1080p75"),]
    );
    assert_single_primary(&config);
}

#[test]
fn self_same_as_keeps_existing_mirror_group_together() {
    let state = mirrored_state();
    let config =
        plan(&state, &[request("LVDS1").same_as("LVDS1")]).expect("self same-as should be a no-op");
    assert_eq!(config.logical_monitors.len(), 1);
    assert_eq!(
        config.logical_monitors[0]
            .monitors
            .iter()
            .map(|monitor| monitor.connector.as_str())
            .collect::<Vec<_>>(),
        vec!["LVDS1", "LVDS2"]
    );
    assert!(config.is_noop(&state));
    assert_single_primary(&config);
}
