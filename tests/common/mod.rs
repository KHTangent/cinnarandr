//! Shared display-state fixtures for integration tests.

#![allow(dead_code)]

use cinnarandr::model::{
    DisplayState, LayoutMode, LogicalMember, LogicalMonitor, Monitor, MonitorMode, StateProperties,
    Transform,
};

/// Build a mode with default flags and `[1.0]` supported scales.
pub fn mode(id: &str, width: i32, height: i32, refresh_rate: f64) -> MonitorMode {
    MonitorMode {
        id: id.to_string(),
        width,
        height,
        refresh_rate,
        preferred_scale: 1.0,
        supported_scales: vec![1.0],
        is_current: false,
        is_preferred: false,
        is_interlaced: false,
    }
}

/// Mark a mode as current.
pub fn current(mut mode: MonitorMode) -> MonitorMode {
    mode.is_current = true;
    mode
}

/// Mark a mode as preferred.
pub fn preferred(mut mode: MonitorMode) -> MonitorMode {
    mode.is_preferred = true;
    mode
}

/// Mark a mode as interlaced.
pub fn interlaced(mut mode: MonitorMode) -> MonitorMode {
    mode.is_interlaced = true;
    mode
}

/// Set a mode's supported scales.
pub fn scales(mut mode: MonitorMode, supported: &[f64]) -> MonitorMode {
    mode.supported_scales = supported.to_vec();
    mode
}

/// Set a mode's preferred scale.
pub fn preferred_scale(mut mode: MonitorMode, scale: f64) -> MonitorMode {
    mode.preferred_scale = scale;
    mode
}

/// Build a monitor with standard identity fields.
pub fn monitor(connector: &str, modes: Vec<MonitorMode>) -> Monitor {
    Monitor {
        connector: connector.to_string(),
        vendor: "Vendor".to_string(),
        product: format!("{connector} panel"),
        serial: format!("{connector}-serial"),
        modes,
        display_name: None,
        is_builtin: matches!(connector, "LVDS1" | "eDP-1"),
        width_mm: Some(300),
        height_mm: Some(200),
        is_underscanning: None,
        max_screen_size: None,
    }
}

/// Build a logical monitor member entry.
pub fn member(connector: &str) -> LogicalMember {
    LogicalMember {
        connector: connector.to_string(),
        vendor: "Vendor".to_string(),
        product: format!("{connector} panel"),
        serial: format!("{connector}-serial"),
    }
}

/// Build a logical monitor.
pub fn logical(
    x: i32,
    y: i32,
    scale: f64,
    transform: Transform,
    primary: bool,
    members: &[&str],
) -> LogicalMonitor {
    LogicalMonitor {
        x,
        y,
        scale,
        transform,
        primary,
        members: members.iter().map(|connector| member(connector)).collect(),
    }
}

/// Standard state properties with layout mode support enabled.
pub fn properties() -> StateProperties {
    StateProperties {
        supports_mirroring: true,
        layout_mode: Some(LayoutMode::Logical),
        supports_changing_layout_mode: true,
        global_scale_required: false,
        max_screen_size: None,
        legacy_ui_scaling_factor: None,
    }
}

/// Find a mutable mode in a fixture state.
pub fn mode_mut<'a>(
    state: &'a mut DisplayState,
    connector: &str,
    mode_id: &str,
) -> &'a mut MonitorMode {
    state
        .monitors
        .iter_mut()
        .find(|monitor| monitor.connector == connector)
        .expect("fixture monitor exists")
        .modes
        .iter_mut()
        .find(|mode| mode.id == mode_id)
        .expect("fixture mode exists")
}

/// Default fixture: LVDS1 (primary, 1920x1080) and LVDS2 (active, 2560x1440)
/// side by side, plus disabled HDMI-1 and DP-1 outputs.
pub fn default_state() -> DisplayState {
    let mut lvds1 = monitor(
        "LVDS1",
        vec![
            current(scales(mode("lvds1-1080p60", 1920, 1080, 60.0), &[1.0, 2.0])),
            preferred(scales(
                mode("lvds1-1080p5994", 1920, 1080, 59.94),
                &[1.0, 2.0],
            )),
            scales(mode("lvds1-1440p60", 2560, 1440, 60.0), &[1.0, 2.0]),
            scales(mode("lvds1-720p60", 1280, 720, 60.0), &[1.0, 2.0, 3.0]),
        ],
    );
    lvds1.is_underscanning = Some(true);
    lvds1.display_name = Some("Laptop Panel".to_string());

    let mut lvds2 = monitor(
        "LVDS2",
        vec![
            preferred(current(scales(
                mode("lvds2-1440p60", 2560, 1440, 60.0),
                &[1.0, 2.0],
            ))),
            scales(mode("lvds2-1080p60", 1920, 1080, 60.0), &[1.0, 2.0]),
            scales(mode("lvds2-1080p75", 1920, 1080, 75.0), &[1.0, 2.0]),
            scales(mode("lvds2-1080p5994", 1920, 1080, 59.94), &[1.0, 2.0]),
            scales(mode("lvds2-720p60", 1280, 720, 60.0), &[1.0, 2.0, 3.0]),
        ],
    );
    lvds2.is_underscanning = Some(false);
    lvds2.display_name = Some("Desk Monitor".to_string());

    let mut hdmi = monitor(
        "HDMI-1",
        vec![
            preferred(scales(mode("hdmi-720p60", 1280, 720, 60.0), &[1.0, 2.0])),
            scales(mode("hdmi-1080p60", 1920, 1080, 60.0), &[1.0, 2.0]),
            scales(mode("hdmi-1080p50", 1920, 1080, 50.0), &[1.0, 2.0]),
        ],
    );
    hdmi.is_underscanning = Some(true);

    // DP-1 has is_underscanning = None (unsupported / property absent).
    let dp1 = monitor(
        "DP-1",
        vec![
            preferred(scales(
                mode("dp-1080p60", 1920, 1080, 60.0),
                &[1.0, 1.5, 2.0],
            )),
            scales(mode("dp-1080p75", 1920, 1080, 75.0), &[1.0, 1.5, 2.0]),
            scales(mode("dp-1440p60", 2560, 1440, 60.0), &[1.0, 1.5, 2.0]),
        ],
    );

    DisplayState {
        serial: 42,
        monitors: vec![lvds1, lvds2, hdmi, dp1],
        logical_monitors: vec![
            logical(0, 0, 1.0, Transform::Normal, true, &["LVDS1"]),
            logical(1920, 0, 1.0, Transform::Normal, false, &["LVDS2"]),
        ],
        properties: properties(),
    }
}

/// Mirrored fixture: LVDS1 and LVDS2 share one 2560x1440 logical monitor at
/// the origin, with LVDS1 and LVDS2 both currently using their 1440p modes.
pub fn mirrored_state() -> DisplayState {
    let mut state = default_state();
    for mode in &mut state.monitors[0].modes {
        mode.is_current = mode.id == "lvds1-1440p60";
    }
    state.logical_monitors = vec![logical(
        0,
        0,
        1.0,
        Transform::Normal,
        true,
        &["LVDS1", "LVDS2"],
    )];
    state
}

/// Default fixture plus an active HDMI-1 at x=4480 using hdmi-1080p60.
pub fn three_active_state() -> DisplayState {
    let mut state = default_state();
    for monitor in &mut state.monitors {
        if monitor.connector == "HDMI-1" {
            for mode in &mut monitor.modes {
                mode.is_current = mode.id == "hdmi-1080p60";
            }
        }
    }
    state
        .logical_monitors
        .push(logical(4480, 0, 1.0, Transform::Normal, false, &["HDMI-1"]));
    state
}

/// Mirrored fixture plus an active HDMI-1 at x=2560 using hdmi-1080p60.
pub fn three_active_mirrored_state() -> DisplayState {
    let mut state = mirrored_state();
    for monitor in &mut state.monitors {
        if monitor.connector == "HDMI-1" {
            for mode in &mut monitor.modes {
                mode.is_current = mode.id == "hdmi-1080p60";
            }
        }
    }
    state
        .logical_monitors
        .push(logical(2560, 0, 1.0, Transform::Normal, false, &["HDMI-1"]));
    state
}
