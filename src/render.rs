//! Human-readable rendering of the current display state.

use crate::model::{DisplayState, LogicalMonitor, Monitor, MonitorMode};
use crate::planner::PlannedConfig;

/// Render an `xrandr`-like listing of the current display state.
pub fn render_state(state: &DisplayState) -> String {
    let mut output = String::new();
    render_header(state, &mut output);
    for monitor in &state.monitors {
        render_monitor(state, monitor, &mut output);
    }
    render_logical_monitors(state, &mut output);
    output
}

/// Render a planned configuration summary for `--dry-run`.
pub fn render_planned_config(config: &PlannedConfig) -> String {
    let mut output = String::from("Planned configuration:\n");
    for logical in &config.logical_monitors {
        let mut flags = vec![
            format!("scale {}", format_number(logical.scale)),
            format!("rotation {}", logical.transform.name()),
        ];
        if logical.primary {
            flags.push("primary".to_string());
        }
        output.push_str(&format!(
            "  logical monitor at ({}, {}), {}\n",
            logical.x,
            logical.y,
            flags.join(", ")
        ));
        for monitor in &logical.monitors {
            output.push_str(&format!("    {}: {}\n", monitor.connector, monitor.mode_id));
        }
    }
    if let Some(layout_mode) = config.layout_mode {
        output.push_str(&format!("  layout-mode: {layout_mode}\n"));
    }
    output
}

fn render_header(state: &DisplayState, output: &mut String) {
    let layout = state.properties.effective_layout_mode().name();
    if state.logical_monitors.is_empty() {
        output.push_str(&format!(
            "Screen: 0x0 (no logical monitors), layout {layout}, serial {}\n",
            state.serial
        ));
    } else if let Some((_x, _y, width, height)) = state.logical_bounds() {
        output.push_str(&format!(
            "Screen: {width}x{height}, layout {layout}, serial {}\n",
            state.serial
        ));
    } else {
        output.push_str(&format!(
            "Screen: unknown, layout {layout}, serial {}\n",
            state.serial
        ));
    }
}

fn render_monitor(state: &DisplayState, monitor: &Monitor, output: &mut String) {
    let logical = state.logical_monitor_for(&monitor.connector);
    let status = match logical {
        Some(logical) => {
            let offset = format!("{}{}", format_offset(logical.x), format_offset(logical.y));
            match logical.logical_size(state) {
                Some((width, height)) => format!("{width}x{height}{offset}"),
                None => format!("?x?{offset}"),
            }
        }
        None => "disabled".to_string(),
    };
    output.push_str(&format!(
        "{} connected {}{}\n",
        monitor.connector,
        status,
        format_monitor_names(monitor)
    ));

    if let Some(logical) = logical {
        let current = monitor
            .current_mode()
            .map(format_mode_label)
            .unwrap_or_else(|| "unknown".to_string());
        let mut details = vec![
            format!("current: {current}"),
            format!("rotation {}", logical.transform.name()),
            format!("scale {}", format_number(logical.scale)),
        ];
        if logical.primary {
            details.push("primary".to_string());
        }
        let group = logical.member_connectors();
        let others: Vec<&str> = group
            .iter()
            .copied()
            .filter(|connector| *connector != monitor.connector)
            .collect();
        if !others.is_empty() {
            details.push(format!("mirrored with {}", others.join(", ")));
            details.push(format!("mirror group: {}", group.join(", ")));
        }
        output.push_str(&format!("  {}\n", details.join(", ")));
    }

    if monitor.modes.is_empty() {
        output.push_str("  modes: none\n");
    } else {
        output.push_str("  modes:\n");
        for mode in &monitor.modes {
            let current_marker = if mode.is_current { '*' } else { ' ' };
            let preferred_marker = if mode.is_preferred { '+' } else { ' ' };
            output.push_str(&format!(
                "    {current_marker}{preferred_marker} {} scales: {}\n",
                format_mode_label(mode),
                format_supported_scales(mode)
            ));
        }
    }
}

fn render_logical_monitors(state: &DisplayState, output: &mut String) {
    output.push_str("Logical monitors:\n");
    if state.logical_monitors.is_empty() {
        output.push_str("  none\n");
        return;
    }
    for logical in &state.logical_monitors {
        render_logical_monitor(state, logical, output);
    }
}

fn render_logical_monitor(state: &DisplayState, logical: &LogicalMonitor, output: &mut String) {
    let members = logical.member_connectors();
    let member_text = if members.is_empty() {
        "(no members)".to_string()
    } else {
        members.join(", ")
    };
    let offset = format!("{}{}", format_offset(logical.x), format_offset(logical.y));
    let geometry = match logical.logical_size(state) {
        Some((width, height)) => format!("{width}x{height}{offset}"),
        None => format!("?x?{offset}"),
    };
    let mut flags = vec![
        format!("scale {}", format_number(logical.scale)),
        format!("rotation {}", logical.transform.name()),
    ];
    if logical.primary {
        flags.push("primary".to_string());
    }
    output.push_str(&format!(
        "  {member_text}: {geometry}, {}\n",
        flags.join(", ")
    ));
}

fn format_monitor_names(monitor: &Monitor) -> String {
    let display_name = monitor
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let product = monitor.product.trim();
    let product = if product.is_empty() {
        None
    } else {
        Some(product)
    };
    match (display_name, product) {
        (Some(name), Some(product)) if name != product => {
            format!(" \"{name}\" (product \"{product}\")")
        }
        (Some(name), _) => format!(" \"{name}\""),
        (None, Some(product)) => format!(" \"{product}\""),
        (None, None) => String::new(),
    }
}

fn format_mode_label(mode: &MonitorMode) -> String {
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

fn format_supported_scales(mode: &MonitorMode) -> String {
    if mode.supported_scales.is_empty() {
        return "none".to_string();
    }
    mode.supported_scales
        .iter()
        .map(|scale| format_number(*scale))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_offset(offset: i32) -> String {
    if offset < 0 {
        offset.to_string()
    } else {
        format!("+{offset}")
    }
}

/// Format a floating-point display value, trimming trailing zeros.
///
/// Examples: `59.94`, `60`, `1.25`. Non-finite values are rendered by Rust's
/// standard formatting instead of panicking.
pub fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let mut formatted = format!("{value:.4}");
    if formatted.contains('.') {
        while formatted.ends_with('0') {
            formatted.pop();
        }
        if formatted.ends_with('.') {
            formatted.pop();
        }
    }
    if formatted == "-0" {
        "0".to_string()
    } else {
        formatted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LayoutMode, LogicalMember, MonitorMode, StateProperties, Transform};

    fn mode(
        id: &str,
        width: i32,
        height: i32,
        refresh_rate: f64,
        is_current: bool,
        is_preferred: bool,
    ) -> MonitorMode {
        MonitorMode {
            id: id.to_string(),
            width,
            height,
            refresh_rate,
            preferred_scale: 1.0,
            supported_scales: vec![1.0],
            is_current,
            is_preferred,
            is_interlaced: false,
        }
    }

    fn monitor(connector: &str, product: &str, modes: Vec<MonitorMode>) -> Monitor {
        Monitor {
            connector: connector.to_string(),
            vendor: "Dell Inc.".to_string(),
            product: product.to_string(),
            serial: format!("{connector}-serial"),
            modes,
            display_name: None,
            is_builtin: false,
            width_mm: Some(527),
            height_mm: Some(296),
            is_underscanning: Some(false),
            max_screen_size: None,
        }
    }

    fn member(connector: &str, product: &str) -> LogicalMember {
        LogicalMember {
            connector: connector.to_string(),
            vendor: "Dell Inc.".to_string(),
            product: product.to_string(),
            serial: format!("{connector}-serial"),
        }
    }

    fn fixture() -> DisplayState {
        let mut dp1_mode_1 = mode("dp1-1", 2560, 1440, 59.94, true, true);
        dp1_mode_1.supported_scales = vec![1.25, 1.5, 2.0];
        let dp1_mode_2 = mode("dp1-2", 1920, 1080, 60.0, false, false);
        let mut dp1 = monitor("DP-1", "DELL U2415", vec![dp1_mode_1, dp1_mode_2]);
        dp1.display_name = Some("Left Monitor".to_string());

        let mut dp2_mode_1 = mode("dp2-1", 2560, 1440, 60.0, true, false);
        dp2_mode_1.supported_scales = vec![1.25, 1.5];
        let dp2_mode_2 = mode("dp2-2", 1920, 1080, 59.94, false, false);
        let dp2 = monitor("DP-2", "DELL U2415", vec![dp2_mode_1, dp2_mode_2]);

        let mut dp3_mode = mode("dp3-1", 1920, 1080, 60.0, true, true);
        dp3_mode.supported_scales = vec![1.0];
        let mut dp3 = monitor("DP-3", "Side Display", vec![dp3_mode]);
        dp3.display_name = Some("Side Display".to_string());

        let mut hdmi_mode = mode("hdmi-1", 1280, 720, 60.0, false, true);
        hdmi_mode.supported_scales = vec![1.0];
        let hdmi = monitor("HDMI-1", "Living Room TV", vec![hdmi_mode]);

        DisplayState {
            serial: 42,
            monitors: vec![dp1, dp2, dp3, hdmi],
            logical_monitors: vec![
                LogicalMonitor {
                    x: 0,
                    y: 0,
                    scale: 1.25,
                    transform: Transform::Normal,
                    primary: true,
                    members: vec![member("DP-1", "DELL U2415"), member("DP-2", "DELL U2415")],
                },
                LogicalMonitor {
                    x: 2048,
                    y: 0,
                    scale: 1.0,
                    transform: Transform::Left,
                    primary: false,
                    members: vec![member("DP-3", "Side Display")],
                },
            ],
            properties: StateProperties {
                layout_mode: Some(LayoutMode::Logical),
                ..StateProperties::default()
            },
        }
    }

    #[test]
    fn renders_fixture_outputs_modes_mirroring_and_layout() {
        let text = render_state(&fixture());

        assert!(text.starts_with("Screen: 3128x1920, layout logical, serial 42\n"));
        assert!(
            text.contains("DP-1 connected 2048x1152+0+0 \"Left Monitor\" (product \"DELL U2415\")")
        );
        assert!(text.contains(
            "  current: 2560x1440@59.94, rotation normal, scale 1.25, primary, mirrored with DP-2, mirror group: DP-1, DP-2"
        ));
        assert!(text.contains("*+ 2560x1440@59.94 scales: 1.25, 1.5, 2"));
        assert!(text.contains("     1920x1080@60 scales: 1"));

        assert!(text.contains("DP-2 connected 2048x1152+0+0 \"DELL U2415\""));
        assert!(text.contains(
            "  current: 2560x1440@60, rotation normal, scale 1.25, primary, mirrored with DP-1, mirror group: DP-1, DP-2"
        ));
        assert!(text.contains("*  2560x1440@60 scales: 1.25, 1.5"));

        assert!(text.contains("DP-3 connected 1080x1920+2048+0 \"Side Display\""));
        assert!(text.contains("  current: 1920x1080@60, rotation left, scale 1\n"));
        assert!(text.contains("*+ 1920x1080@60 scales: 1"));

        assert!(text.contains("HDMI-1 connected disabled \"Living Room TV\""));
        let hdmi_start = text.find("HDMI-1 connected").expect("HDMI-1 block");
        let logical_start = text.find("Logical monitors:").expect("logical section");
        let hdmi_block = &text[hdmi_start..logical_start];
        assert!(!hdmi_block.contains("current:"));
        assert!(hdmi_block.contains("+ 1280x720@60 scales: 1"));

        let dp1_pos = text.find("DP-1 connected").expect("DP-1 position");
        let dp2_pos = text.find("DP-2 connected").expect("DP-2 position");
        let dp3_pos = text.find("DP-3 connected").expect("DP-3 position");
        let hdmi_pos = text.find("HDMI-1 connected").expect("HDMI-1 position");
        assert!(dp1_pos < dp2_pos && dp2_pos < dp3_pos && dp3_pos < hdmi_pos);

        assert!(
            text.contains("  DP-1, DP-2: 2048x1152+0+0, scale 1.25, rotation normal, primary\n")
        );
        assert!(text.contains("  DP-3: 1080x1920+2048+0, scale 1, rotation left\n"));
    }

    #[test]
    fn renders_empty_state_safely() {
        let state = DisplayState {
            serial: 7,
            monitors: Vec::new(),
            logical_monitors: Vec::new(),
            properties: StateProperties::default(),
        };
        assert_eq!(
            render_state(&state),
            "Screen: 0x0 (no logical monitors), layout logical, serial 7\nLogical monitors:\n  none\n"
        );
    }

    #[test]
    fn renders_edge_cases_without_panicking() {
        let mut interlaced = mode("m-interlaced", 1920, 1080, 59.94, false, false);
        interlaced.is_interlaced = true;
        interlaced.supported_scales.clear();
        let empty_monitor = monitor("DP-1", "", Vec::new());
        let odd_monitor = Monitor {
            connector: "DP-2".to_string(),
            vendor: String::new(),
            product: "  ".to_string(),
            serial: String::new(),
            modes: vec![interlaced],
            display_name: Some("  ".to_string()),
            is_builtin: true,
            width_mm: None,
            height_mm: None,
            is_underscanning: None,
            max_screen_size: None,
        };
        let state = DisplayState {
            serial: 3,
            monitors: vec![empty_monitor, odd_monitor],
            logical_monitors: vec![
                LogicalMonitor {
                    x: -100,
                    y: 0,
                    scale: f64::NAN,
                    transform: Transform::FlippedRight,
                    primary: false,
                    members: vec![member("DP-1", "")],
                },
                LogicalMonitor {
                    x: 0,
                    y: -20,
                    scale: 1.0,
                    transform: Transform::Inverted,
                    primary: true,
                    members: Vec::new(),
                },
            ],
            properties: StateProperties {
                layout_mode: Some(LayoutMode::Physical),
                ..StateProperties::default()
            },
        };
        let text = render_state(&state);

        assert!(text.starts_with("Screen: unknown, layout physical, serial 3\n"));
        assert!(text.contains("DP-1 connected ?x?-100+0\n"));
        assert!(text.contains("current: unknown, rotation flipped-right, scale NaN"));
        assert!(text.contains("  modes: none\n"));
        assert!(text.contains("DP-2 connected disabled\n"));
        assert!(text.contains("  1920x1080@59.94 [interlaced] scales: none"));
        assert!(text.contains("  (no members): ?x?+0-20, scale 1, rotation inverted, primary"));
    }

    #[test]
    fn flips_and_fractional_values_render_cleanly() {
        let mut state = fixture();
        state.logical_monitors[1].transform = Transform::FlippedLeft;
        state.logical_monitors[1].scale = 1.3333333;
        let text = render_state(&state);
        assert!(text.contains("rotation flipped-left, scale 1.3333\n"));
        assert!(text.contains("DP-3 connected 810x1440+2048+0"));
        assert!(text.contains("  DP-3: 810x1440+2048+0, scale 1.3333, rotation flipped-left\n"));
    }

    #[test]
    fn renders_planned_configuration_summary() {
        use crate::planner::{PlannedLogicalMonitor, PlannedMonitor};

        let config = PlannedConfig {
            logical_monitors: vec![
                PlannedLogicalMonitor {
                    x: 0,
                    y: 0,
                    scale: 1.0,
                    transform: Transform::Normal,
                    primary: true,
                    monitors: vec![
                        PlannedMonitor {
                            connector: "DP-1".to_string(),
                            mode_id: "1920x1080@60".to_string(),
                            enable_underscanning: Some(false),
                        },
                        PlannedMonitor {
                            connector: "DP-2".to_string(),
                            mode_id: "1920x1080@60".to_string(),
                            enable_underscanning: None,
                        },
                    ],
                },
                PlannedLogicalMonitor {
                    x: 1920,
                    y: 0,
                    scale: 1.5,
                    transform: Transform::Left,
                    primary: false,
                    monitors: vec![PlannedMonitor {
                        connector: "HDMI-1".to_string(),
                        mode_id: "1280x720@59.94".to_string(),
                        enable_underscanning: None,
                    }],
                },
            ],
            layout_mode: Some(1),
        };
        let text = render_planned_config(&config);
        assert!(text.starts_with("Planned configuration:\n"));
        assert!(text.contains(
            "  logical monitor at (0, 0), scale 1, rotation normal, primary\n    DP-1: 1920x1080@60\n    DP-2: 1920x1080@60\n"
        ));
        assert!(text.contains(
            "  logical monitor at (1920, 0), scale 1.5, rotation left\n    HDMI-1: 1280x720@59.94\n"
        ));
        assert!(text.contains("  layout-mode: 1\n"));

        let without_layout = PlannedConfig {
            logical_monitors: Vec::new(),
            layout_mode: None,
        };
        assert_eq!(
            render_planned_config(&without_layout),
            "Planned configuration:\n"
        );
    }

    #[test]
    fn format_number_trims_trailing_zeros() {
        assert_eq!(format_number(59.94), "59.94");
        assert_eq!(format_number(60.0), "60");
        assert_eq!(format_number(1.25), "1.25");
        assert_eq!(format_number(1.3333333), "1.3333");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(-2.5), "-2.5");
        assert_eq!(format_number(100.0), "100");
        assert_eq!(format_number(f64::NAN), "NaN");
        assert_eq!(format_number(f64::INFINITY), "inf");
    }
}
