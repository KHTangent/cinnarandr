//! Integration tests against a private session bus and an in-process mock of
//! Muffin's `org.cinnamon.Muffin.DisplayConfig` service.

mod common;
mod dbus_support;

use cinnarandr::model::LayoutMode;
use common::{default_state, mirrored_state};
use dbus_support::{bool_prop, u32_prop, MockRig, ScriptedError, TestBus, BUS_NAME, OBJECT_PATH};

fn assert_mirror_payload(
    call: &dbus_support::RecordedApply,
    expected_serial: u32,
    expected_method: u32,
    expected_x: i32,
) {
    assert_eq!(call.serial, expected_serial);
    assert_eq!(call.method, expected_method);
    assert_eq!(u32_prop(&call.properties, "layout-mode"), Some(1));
    assert_eq!(call.properties.len(), 1);
    assert_eq!(call.logical_monitors.len(), 1);
    let (x, y, scale, transform, primary, monitors) = &call.logical_monitors[0];
    assert_eq!((*x, *y), (expected_x, 0));
    assert_eq!(*scale, 1.0);
    assert_eq!(*transform, 0);
    assert!(*primary);
    assert_eq!(monitors.len(), 2);

    let (connector, mode_id, properties) = &monitors[0];
    assert_eq!(connector, "LVDS2");
    assert_eq!(mode_id, "lvds2-1440p60");
    assert_eq!(bool_prop(properties, "enable_underscanning"), Some(false));
    assert_eq!(properties.len(), 1);

    let (connector, mode_id, properties) = &monitors[1];
    assert_eq!(connector, "LVDS1");
    assert_eq!(mode_id, "lvds1-1440p60");
    assert_eq!(bool_prop(properties, "enable_underscanning"), Some(true));
    assert_eq!(properties.len(), 1);
}

#[test]
fn list_via_mock_prints_state_without_applying() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&[]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Screen: 4480x1440, layout logical, serial 42")
        .expect_stdout_contains("LVDS1 connected 1920x1080+0+0")
        .expect_stdout_contains("current: 1920x1080@60")
        .expect_stdout_contains("LVDS2 connected 2560x1440+1920+0")
        .expect_stdout_contains("current: 2560x1440@60")
        .expect_stdout_contains("HDMI-1 connected disabled")
        .expect_stdout_contains("DP-1 connected disabled")
        .expect_stdout_contains("Logical monitors:")
        .expect_stdout_contains("  LVDS1: 1920x1080+0+0, scale 1, rotation normal, primary\n")
        .expect_stdout_contains("  LVDS2: 2560x1440+1920+0, scale 1, rotation normal\n");

    assert_eq!(rig.apply_count(), 0, "listing must not call Apply");
    assert_eq!(rig.state_reads(), 1);
}

#[test]
fn mirror_payload_uses_method_one_layout_mode_and_underscanning() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--output", "LVDS1", "--same-as", "LVDS2"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Configuration applied.");

    let calls = rig.apply_calls();
    assert_eq!(
        calls.len(),
        1,
        "expected exactly one ApplyMonitorsConfig call"
    );
    // The lone logical monitor inherits LVDS2's (1920, 0) position and is
    // then translated to the origin by the planner's D14 normalization.
    assert_mirror_payload(&calls[0], 42, 1, 0);
}

#[test]
fn enabling_dp1_omits_absent_underscanning_property() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&[
        "--output",
        "LVDS1",
        "--same-as",
        "LVDS2",
        "--output",
        "DP-1",
        "--mode",
        "1920x1080",
        "--right-of",
        "LVDS2",
    ]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Configuration applied.");

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.serial, 42);
    assert_eq!(call.method, 1);
    assert_eq!(u32_prop(&call.properties, "layout-mode"), Some(1));
    assert_eq!(call.logical_monitors.len(), 2);

    let (x, y, scale, transform, primary, monitors) = &call.logical_monitors[0];
    assert_eq!((*x, *y), (0, 0));
    assert_eq!(*scale, 1.0);
    assert_eq!(*transform, 0);
    assert!(*primary);
    let connectors: Vec<&str> = monitors.iter().map(|(c, _, _)| c.as_str()).collect();
    assert_eq!(connectors, vec!["LVDS2", "LVDS1"]);

    let (x, y, scale, transform, primary, monitors) = &call.logical_monitors[1];
    assert_eq!((*x, *y), (2560, 0));
    assert_eq!(*scale, 1.0);
    assert_eq!(*transform, 0);
    assert!(!*primary);
    assert_eq!(monitors.len(), 1);
    let (connector, mode_id, properties) = &monitors[0];
    assert_eq!(connector, "DP-1");
    assert_eq!(mode_id, "dp-1080p60");
    assert!(
        properties.is_empty(),
        "absent is-underscanning should produce an empty monitor property map, got {properties:?}"
    );
}

#[test]
fn layout_mode_is_omitted_when_not_supported_for_changes_or_absent() {
    let cases = [
        (
            "layout-mode present but changing unsupported",
            Some(LayoutMode::Logical),
            false,
        ),
        ("layout-mode absent while changing supported", None, true),
    ];

    for (label, layout_mode, supports_changing_layout_mode) in cases {
        let mut state = default_state();
        state.properties.layout_mode = layout_mode;
        state.properties.supports_changing_layout_mode = supports_changing_layout_mode;
        let rig = MockRig::start(&state);
        let out = rig.run(&["--output", "LVDS2", "--mode", "1280x720"]);

        out.expect_code(0)
            .expect_stderr_empty()
            .expect_stdout_contains("Configuration applied.");

        let calls = rig.apply_calls();
        assert_eq!(calls.len(), 1, "{label}");
        let call = &calls[0];
        assert_eq!(call.serial, 42, "{label}");
        assert_eq!(call.method, 1, "{label}");
        assert!(
            call.properties.is_empty(),
            "{label}: outgoing global properties should be empty, got {:?}",
            call.properties
        );
        assert_eq!(call.logical_monitors.len(), 2, "{label}");
        let (x, y, _, _, primary, monitors) = &call.logical_monitors[0];
        assert_eq!((*x, *y), (0, 0), "{label}");
        assert!(*primary, "{label}");
        let (connector, mode_id, _) = &monitors[0];
        assert_eq!(connector, "LVDS1", "{label}");
        assert_eq!(mode_id, "lvds1-1080p60", "{label}");

        let (x, y, _, _, primary, monitors) = &call.logical_monitors[1];
        assert_eq!((*x, *y), (1920, 0), "{label}");
        assert!(!*primary, "{label}");
        let (connector, mode_id, _) = &monitors[0];
        assert_eq!(connector, "LVDS2", "{label}");
        assert_eq!(mode_id, "lvds2-720p60", "{label}");
    }
}

#[test]
fn extend_from_mirror_splits_group_into_two_logical_monitors() {
    let rig = MockRig::start(&mirrored_state());
    let out = rig.run(&["--output", "LVDS1", "--right-of", "LVDS2"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Configuration applied.");

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.serial, 42);
    assert_eq!(call.method, 1);
    assert_eq!(u32_prop(&call.properties, "layout-mode"), Some(1));
    assert_eq!(call.properties.len(), 1);
    assert_eq!(call.logical_monitors.len(), 2);

    let (x, y, scale, transform, primary, monitors) = &call.logical_monitors[0];
    assert_eq!((*x, *y), (0, 0));
    assert_eq!(*scale, 1.0);
    assert_eq!(*transform, 0);
    assert!(*primary);
    assert_eq!(monitors.len(), 1);
    assert_eq!(monitors[0].0, "LVDS2");
    assert_eq!(monitors[0].1, "lvds2-1440p60");
    assert_eq!(
        bool_prop(&monitors[0].2, "enable_underscanning"),
        Some(false)
    );

    let (x, y, scale, transform, primary, monitors) = &call.logical_monitors[1];
    assert_eq!((*x, *y), (2560, 0));
    assert_eq!(*scale, 1.0);
    assert_eq!(*transform, 0);
    assert!(!*primary);
    assert_eq!(monitors.len(), 1);
    assert_eq!(monitors[0].0, "LVDS1");
    assert_eq!(monitors[0].1, "lvds1-1440p60");
    assert_eq!(
        bool_prop(&monitors[0].2, "enable_underscanning"),
        Some(true)
    );
}

#[test]
fn persistent_change_uses_method_two_and_prints_confirmation_hint() {
    let rig = MockRig::start(&mirrored_state());
    let out = rig.run(&["--persistent", "--output", "LVDS1", "--mode", "1280x720"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Persistent configuration applied")
        .expect_stdout_contains("Keep these display settings?")
        .expect_stdout_not_contains("Configuration applied.");

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.serial, 42);
    assert_eq!(call.method, 2);
    assert_eq!(u32_prop(&call.properties, "layout-mode"), Some(1));
    assert_eq!(call.properties.len(), 1);
    assert_eq!(call.logical_monitors.len(), 1);
    let (x, y, scale, transform, primary, monitors) = &call.logical_monitors[0];
    assert_eq!((*x, *y), (0, 0));
    assert_eq!(*scale, 1.0);
    assert_eq!(*transform, 0);
    assert!(*primary);
    let members: Vec<(&str, &str)> = monitors
        .iter()
        .map(|(connector, mode_id, _)| (connector.as_str(), mode_id.as_str()))
        .collect();
    assert_eq!(
        members,
        vec![("LVDS1", "lvds1-720p60"), ("LVDS2", "lvds2-720p60")]
    );
}

#[test]
fn persistent_noop_still_calls_apply_method_two() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--persistent", "--output", "LVDS1"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Persistent configuration applied")
        .expect_stdout_contains("Keep these display settings?")
        .expect_stdout_not_contains("No changes.");

    let calls = rig.apply_calls();
    assert_eq!(
        calls.len(),
        1,
        "persistent mode must send Apply even for a no-op plan"
    );
    let call = &calls[0];
    assert_eq!(call.serial, 42);
    assert_eq!(call.method, 2);
    assert_eq!(u32_prop(&call.properties, "layout-mode"), Some(1));
    assert_eq!(call.logical_monitors.len(), 2);
    let (x, y, _, _, primary, monitors) = &call.logical_monitors[0];
    assert_eq!((*x, *y), (0, 0));
    assert!(*primary);
    assert_eq!(monitors[0].0, "LVDS1");
    assert_eq!(monitors[0].1, "lvds1-1080p60");
    let (x, y, _, _, primary, monitors) = &call.logical_monitors[1];
    assert_eq!((*x, *y), (1920, 0));
    assert!(!*primary);
    assert_eq!(monitors[0].0, "LVDS2");
    assert_eq!(monitors[0].1, "lvds2-1440p60");
}

#[test]
fn dry_run_uses_method_zero_and_prints_plan_summary() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--dry-run", "--output", "LVDS1", "--same-as", "LVDS2"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Planned configuration:")
        .expect_stdout_contains("LVDS1")
        .expect_stdout_contains("LVDS2")
        .expect_stdout_contains("Dry run: configuration is valid and was not applied.")
        .expect_stdout_not_contains("Configuration applied.");

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 1);
    assert_mirror_payload(&calls[0], 42, 0, 0);
}

#[test]
fn dry_run_noop_still_calls_apply_method_zero() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--dry-run", "--output", "LVDS1"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Planned configuration:")
        .expect_stdout_contains("Dry run: configuration is valid and was not applied.")
        .expect_stdout_not_contains("No changes.");

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.serial, 42);
    assert_eq!(call.method, 0);
    assert_eq!(call.logical_monitors.len(), 2);
    let (x, y, _, _, primary, monitors) = &call.logical_monitors[0];
    assert_eq!((*x, *y), (0, 0));
    assert!(*primary);
    assert_eq!(monitors[0].0, "LVDS1");
    let (x, y, _, _, primary, monitors) = &call.logical_monitors[1];
    assert_eq!((*x, *y), (1920, 0));
    assert!(!*primary);
    assert_eq!(monitors[0].0, "LVDS2");
}

#[test]
fn temporary_noop_skips_apply() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--output", "LVDS1", "--mode", "1920x1080@60"]);

    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_not_contains("Configuration applied.");
    assert_eq!(out.stdout, "No changes.\n");
    assert_eq!(rig.apply_count(), 0, "temporary no-op must not call Apply");
    assert!(
        rig.state_reads() >= 1,
        "the planner must read the current state"
    );
}

#[test]
fn stale_serial_retries_with_fresh_read_and_succeeds() {
    let rig = MockRig::start_with_bump(&default_state(), true);
    rig.script([ScriptedError::Stale]);

    let out = rig.run(&["--output", "LVDS1", "--same-as", "LVDS2"]);
    out.expect_code(0)
        .expect_stderr_empty()
        .expect_stdout_contains("Configuration applied.");

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 2, "expected an initial attempt plus one retry");
    // The lone logical monitor inherits LVDS2's (1920, 0) position and is
    // then translated to the origin by the planner's D14 normalization.
    assert_mirror_payload(&calls[0], 42, 1, 0);
    assert_mirror_payload(&calls[1], 43, 1, 0);
    assert_eq!(
        rig.state_reads(),
        2,
        "each attempt must read a fresh serial"
    );
}

#[test]
fn stale_serial_three_times_exhausts_retries_and_reports_attempts() {
    let rig = MockRig::start_with_bump(&default_state(), true);
    rig.script([
        ScriptedError::Stale,
        ScriptedError::Stale,
        ScriptedError::Stale,
    ]);

    let out = rig.run(&["--output", "LVDS1", "--same-as", "LVDS2"]);

    out.expect_code(1)
        .expect_stdout_empty()
        .expect_stderr_contains("cinnarandr: ")
        .expect_stderr_contains("3 attempts")
        .expect_stderr_contains("stale")
        .expect_stderr_contains("org.freedesktop.DBus.Error.AccessDenied")
        .expect_stderr_contains("The requested configuration is based on stale information");
    assert!(
        out.stderr.starts_with("cinnarandr: "),
        "stderr should start with the program prefix, got {:?}",
        out.stderr
    );

    let calls = rig.apply_calls();
    assert_eq!(calls.len(), 3);
    // The lone logical monitor inherits LVDS2's (1920, 0) position and is
    // then translated to the origin by the planner's D14 normalization.
    assert_mirror_payload(&calls[0], 42, 1, 0);
    assert_mirror_payload(&calls[1], 43, 1, 0);
    assert_mirror_payload(&calls[2], 44, 1, 0);
    assert_eq!(rig.state_reads(), 3);
}

#[test]
fn non_stale_dbus_errors_are_not_retried() {
    let cases = [
        (
            ScriptedError::InvalidArgs("bad mode from mock".to_string()),
            "org.freedesktop.DBus.Error.InvalidArgs",
            "bad mode from mock",
        ),
        (
            ScriptedError::AccessDenied("not a serial problem".to_string()),
            "org.freedesktop.DBus.Error.AccessDenied",
            "Permission denied: not a serial problem",
        ),
    ];

    for (failure, expected_name, expected_message) in cases {
        let rig = MockRig::start_with_bump(&default_state(), true);
        rig.script([failure]);
        let out = rig.run(&["--output", "LVDS1", "--same-as", "LVDS2"]);

        out.expect_code(1)
            .expect_stdout_empty()
            .expect_stderr_contains("cinnarandr: ")
            .expect_stderr_contains(expected_name)
            .expect_stderr_contains(expected_message)
            .expect_stderr_not_contains("3 attempts");

        let calls = rig.apply_calls();
        assert_eq!(
            calls.len(),
            1,
            "{expected_name} must not be retried; calls: {calls:?}"
        );
        assert_eq!(calls[0].serial, 42);
        assert_eq!(calls[0].method, 1);
        assert_eq!(rig.state_reads(), 1);
    }
}

#[test]
fn plan_errors_never_reach_dbus_apply() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--output", "LVDS1", "--mode", "1366x768"]);

    out.expect_code(1)
        .expect_stdout_empty()
        .expect_stderr_contains("cinnarandr: ")
        .expect_stderr_contains("no mode 1366x768")
        .expect_stderr_contains("available")
        .expect_stderr_contains("LVDS1");
    assert_eq!(rig.apply_count(), 0);
    assert_eq!(
        rig.state_reads(),
        1,
        "planning reads state once but never applies"
    );
}

#[test]
fn usage_errors_exit_two_without_touching_dbus() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&["--output", "LVDS1", "--off", "--mode", "1280x720"]);

    out.expect_code(2)
        .expect_stdout_empty()
        .expect_stderr_contains("--off");
    assert!(
        !out.stderr.is_empty(),
        "usage error must explain the problem"
    );
    assert_eq!(rig.apply_count(), 0);
    assert_eq!(
        rig.state_reads(),
        0,
        "argument validation must happen before D-Bus"
    );
}

#[test]
fn duplicate_output_is_a_runtime_error_before_apply() {
    let rig = MockRig::start(&default_state());
    let out = rig.run(&[
        "--output",
        "LVDS1",
        "--mode",
        "1280x720",
        "--output",
        "LVDS1",
        "--same-as",
        "LVDS2",
    ]);

    out.expect_code(1)
        .expect_stdout_empty()
        .expect_stderr_contains("cinnarandr: ")
        .expect_stderr_contains("duplicate --output clause")
        .expect_stderr_contains("LVDS1");
    assert_eq!(rig.apply_count(), 0);
    assert_eq!(rig.state_reads(), 1);
}

#[test]
fn missing_service_reports_actionable_error_for_list_and_configure() {
    let bus = TestBus::start();

    for args in [&[][..], &["--output", "LVDS1", "--same-as", "LVDS2"][..]] {
        let out = bus.run(args);
        out.expect_code(1)
            .expect_stdout_empty()
            .expect_stderr_contains("cinnarandr: ")
            .expect_stderr_contains("Muffin DisplayConfig is not available")
            .expect_stderr_contains("Cinnamon running in a Wayland session");
        assert!(
            out.stderr.contains(BUS_NAME) || out.stderr.contains(OBJECT_PATH),
            "error should mention the Muffin D-Bus service: {:?}",
            out.stderr
        );
    }
}

#[test]
fn stale_serial_retry_preserves_method_for_dry_run_and_persistent() {
    let cases = [
        (
            "dry-run",
            &["--dry-run", "--output", "LVDS1", "--same-as", "LVDS2"][..],
            0u32,
            "Dry run: configuration is valid and was not applied.",
        ),
        (
            "persistent",
            &["--persistent", "--output", "LVDS1", "--same-as", "LVDS2"][..],
            2u32,
            "Keep these display settings?",
        ),
    ];

    for (label, args, method, expected_stdout) in cases {
        let rig = MockRig::start_with_bump(&default_state(), true);
        rig.script([ScriptedError::Stale]);
        let out = rig.run(args);

        out.expect_code(0)
            .expect_stderr_empty()
            .expect_stdout_contains(expected_stdout);

        let calls = rig.apply_calls();
        assert_eq!(calls.len(), 2, "{label}");
        assert_mirror_payload(&calls[0], 42, method, 0);
        assert_mirror_payload(&calls[1], 43, method, 0);
        assert_eq!(rig.state_reads(), 2, "{label}");
    }
}
