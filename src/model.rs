//! Typed model of Muffin's current display configuration.

/// Current display state reported by `GetCurrentState`.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayState {
    pub serial: u32,
    pub monitors: Vec<Monitor>,
    pub logical_monitors: Vec<LogicalMonitor>,
    pub properties: StateProperties,
}

/// A connected physical monitor and its available modes.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub connector: String,
    pub vendor: String,
    pub product: String,
    pub serial: String,
    pub modes: Vec<MonitorMode>,
    pub display_name: Option<String>,
    pub is_builtin: bool,
    pub width_mm: Option<i32>,
    pub height_mm: Option<i32>,
    /// `None` means underscanning is not supported (the property was absent).
    pub is_underscanning: Option<bool>,
    pub max_screen_size: Option<(i32, i32)>,
}

/// A mode supported by a monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorMode {
    pub id: String,
    pub width: i32,
    pub height: i32,
    pub refresh_rate: f64,
    pub preferred_scale: f64,
    pub supported_scales: Vec<f64>,
    pub is_current: bool,
    pub is_preferred: bool,
    pub is_interlaced: bool,
}

/// A logical monitor (a region of the compositor's coordinate space).
#[derive(Debug, Clone, PartialEq)]
pub struct LogicalMonitor {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub transform: Transform,
    pub primary: bool,
    pub members: Vec<LogicalMember>,
}

/// A monitor participating in a logical monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalMember {
    pub connector: String,
    pub vendor: String,
    pub product: String,
    pub serial: String,
}

/// Wayland transform reported by Muffin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transform {
    /// Transform 0: normal.
    Normal,
    /// Transform 1: 90 degrees counter-clockwise (`xrandr --rotate left`).
    Left,
    /// Transform 2: 180 degrees (`xrandr --rotate inverted`).
    Inverted,
    /// Transform 3: 270 degrees counter-clockwise (`xrandr --rotate right`).
    Right,
    /// Transform 4: flipped.
    Flipped,
    /// Transform 5: 90 degrees flipped.
    FlippedLeft,
    /// Transform 6: 180 degrees flipped.
    FlippedInverted,
    /// Transform 7: 270 degrees flipped.
    FlippedRight,
}

impl Transform {
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Normal),
            1 => Some(Self::Left),
            2 => Some(Self::Inverted),
            3 => Some(Self::Right),
            4 => Some(Self::Flipped),
            5 => Some(Self::FlippedLeft),
            6 => Some(Self::FlippedInverted),
            7 => Some(Self::FlippedRight),
            _ => None,
        }
    }

    pub fn code(self) -> u32 {
        match self {
            Self::Normal => 0,
            Self::Left => 1,
            Self::Inverted => 2,
            Self::Right => 3,
            Self::Flipped => 4,
            Self::FlippedLeft => 5,
            Self::FlippedInverted => 6,
            Self::FlippedRight => 7,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Left => "left",
            Self::Inverted => "inverted",
            Self::Right => "right",
            Self::Flipped => "flipped",
            Self::FlippedLeft => "flipped-left",
            Self::FlippedInverted => "flipped-inverted",
            Self::FlippedRight => "flipped-right",
        }
    }

    /// Parse any transform name, including flipped transforms reported by Muffin.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "left" => Some(Self::Left),
            "inverted" => Some(Self::Inverted),
            "right" => Some(Self::Right),
            "flipped" => Some(Self::Flipped),
            "flipped-left" => Some(Self::FlippedLeft),
            "flipped-inverted" => Some(Self::FlippedInverted),
            "flipped-right" => Some(Self::FlippedRight),
            _ => None,
        }
    }

    /// Parse the rotations accepted by the `--rotate` CLI option.
    ///
    /// Flipped transforms can be reported by Muffin but are not settable through
    /// the CLI.
    pub fn from_cli_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "left" => Some(Self::Left),
            "inverted" => Some(Self::Inverted),
            "right" => Some(Self::Right),
            _ => None,
        }
    }

    /// Whether this transform swaps the mode's width and height.
    pub fn swaps_dimensions(self) -> bool {
        matches!(
            self,
            Self::Left | Self::Right | Self::FlippedLeft | Self::FlippedRight
        )
    }
}

/// Layout mode reported by Muffin's `layout-mode` property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayoutMode {
    /// Layout mode 1: logical, geometry divided by each logical monitor's scale.
    Logical,
    /// Layout mode 2: physical, geometry not divided by scale.
    Physical,
    /// Layout mode 3: logical with global UI scaling.
    LogicalUiScaling,
}

impl LayoutMode {
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            1 => Some(Self::Logical),
            2 => Some(Self::Physical),
            3 => Some(Self::LogicalUiScaling),
            _ => None,
        }
    }

    pub fn code(self) -> u32 {
        match self {
            Self::Logical => 1,
            Self::Physical => 2,
            Self::LogicalUiScaling => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Logical => "logical",
            Self::Physical => "physical",
            Self::LogicalUiScaling => "logical-ui-scaling",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "logical" => Some(Self::Logical),
            "physical" => Some(Self::Physical),
            "logical-ui-scaling" | "logical-with-ui-scaling" | "logical-with-global-ui-scaling" => {
                Some(Self::LogicalUiScaling)
            }
            _ => None,
        }
    }

    /// Whether logical monitor sizes are divided by the logical monitor scale.
    pub fn scales_logical_size(self) -> bool {
        !matches!(self, Self::Physical)
    }
}

/// Global properties returned by `GetCurrentState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateProperties {
    /// Defaults to true when Muffin omits the property.
    pub supports_mirroring: bool,
    /// Absence means the layout mode cannot be changed; logical is assumed.
    pub layout_mode: Option<LayoutMode>,
    pub supports_changing_layout_mode: bool,
    pub global_scale_required: bool,
    pub max_screen_size: Option<(i32, i32)>,
    pub legacy_ui_scaling_factor: Option<i32>,
}

impl Default for StateProperties {
    fn default() -> Self {
        Self {
            supports_mirroring: true,
            layout_mode: None,
            supports_changing_layout_mode: false,
            global_scale_required: false,
            max_screen_size: None,
            legacy_ui_scaling_factor: None,
        }
    }
}

impl StateProperties {
    /// The layout mode to use for geometry calculations and display.
    pub fn effective_layout_mode(&self) -> LayoutMode {
        self.layout_mode.unwrap_or(LayoutMode::Logical)
    }
}

impl DisplayState {
    /// Find a connected monitor by connector name.
    pub fn monitor(&self, connector: &str) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.connector == connector)
    }

    /// Find a mode of a monitor by its Muffin mode ID.
    pub fn mode(&self, connector: &str, mode_id: &str) -> Option<&MonitorMode> {
        self.monitor(connector)?.mode(mode_id)
    }

    /// The mode currently active on a monitor, if any.
    pub fn current_mode(&self, connector: &str) -> Option<&MonitorMode> {
        self.monitor(connector)?.current_mode()
    }

    /// The logical monitor containing a connector, if it is active.
    pub fn logical_monitor_for(&self, connector: &str) -> Option<&LogicalMonitor> {
        self.logical_monitors
            .iter()
            .find(|logical| logical.contains(connector))
    }

    /// Whether a connector is part of an active logical monitor.
    pub fn is_active(&self, connector: &str) -> bool {
        self.logical_monitor_for(connector).is_some()
    }

    /// Total logical bounds as `(x, y, width, height)`.
    ///
    /// Returns `None` when there are no logical monitors or when no logical
    /// monitor has a computable size.
    pub fn logical_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let mut bounds: Option<(i32, i32, i32, i32)> = None;
        for logical in &self.logical_monitors {
            let Some((width, height)) = logical.logical_size(self) else {
                continue;
            };
            let max_x = logical.x.saturating_add(width);
            let max_y = logical.y.saturating_add(height);
            bounds = Some(match bounds {
                Some((min_x, min_y, old_max_x, old_max_y)) => (
                    min_x.min(logical.x),
                    min_y.min(logical.y),
                    old_max_x.max(max_x),
                    old_max_y.max(max_y),
                ),
                None => (logical.x, logical.y, max_x, max_y),
            });
        }
        let (min_x, min_y, max_x, max_y) = bounds?;
        Some((
            min_x,
            min_y,
            max_x.saturating_sub(min_x),
            max_y.saturating_sub(min_y),
        ))
    }
}

impl Monitor {
    /// Find one of this monitor's modes by its Muffin mode ID.
    pub fn mode(&self, id: &str) -> Option<&MonitorMode> {
        self.modes.iter().find(|mode| mode.id == id)
    }

    /// The mode currently active on this monitor, if any.
    pub fn current_mode(&self) -> Option<&MonitorMode> {
        self.modes.iter().find(|mode| mode.is_current)
    }

    /// The mode marked preferred by Muffin, if any.
    pub fn preferred_mode(&self) -> Option<&MonitorMode> {
        self.modes.iter().find(|mode| mode.is_preferred)
    }
}

impl LogicalMonitor {
    /// Whether this logical monitor includes the given connector.
    pub fn contains(&self, connector: &str) -> bool {
        self.members
            .iter()
            .any(|member| member.connector == connector)
    }

    /// Member connector names in the order reported by Muffin.
    pub fn member_connectors(&self) -> Vec<&str> {
        self.members
            .iter()
            .map(|member| member.connector.as_str())
            .collect()
    }

    /// Logical size `(width, height)` computed like Muffin.
    ///
    /// Uses the current mode of the first member that has one, swaps width and
    /// height for rotated transforms, and divides by the scale in logical layout
    /// modes. Returns `None` if no member has a current mode or the scale is not
    /// usable.
    pub fn logical_size(&self, state: &DisplayState) -> Option<(i32, i32)> {
        let mode = self.members.iter().find_map(|member| {
            state
                .monitor(&member.connector)
                .and_then(Monitor::current_mode)
        })?;
        let mut width = mode.width;
        let mut height = mode.height;
        if self.transform.swaps_dimensions() {
            std::mem::swap(&mut width, &mut height);
        }
        if state
            .properties
            .effective_layout_mode()
            .scales_logical_size()
        {
            if !self.scale.is_finite() || self.scale <= 0.0 {
                return None;
            }
            width = (f64::from(width) / self.scale).round() as i32;
            height = (f64::from(height) / self.scale).round() as i32;
        }
        Some((width, height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_codes_and_names_round_trip() {
        for code in 0..=7 {
            let transform = Transform::from_code(code).expect("known transform code");
            assert_eq!(transform.code(), code);
            assert_eq!(Transform::from_name(transform.name()), Some(transform));
        }
        assert_eq!(Transform::from_code(8), None);
        assert_eq!(Transform::from_name("sideways"), None);
        assert_eq!(Transform::from_name(" LEFT "), Some(Transform::Left));
    }

    #[test]
    fn flipped_transforms_are_not_cli_rotations() {
        assert_eq!(Transform::from_cli_name("normal"), Some(Transform::Normal));
        assert_eq!(Transform::from_cli_name("left"), Some(Transform::Left));
        assert_eq!(Transform::from_cli_name("right"), Some(Transform::Right));
        assert_eq!(
            Transform::from_cli_name("inverted"),
            Some(Transform::Inverted)
        );
        assert_eq!(Transform::from_cli_name("flipped"), None);
        assert_eq!(Transform::from_cli_name("flipped-left"), None);
    }

    #[test]
    fn transform_dimension_swaps() {
        for transform in [
            Transform::Normal,
            Transform::Inverted,
            Transform::Flipped,
            Transform::FlippedInverted,
        ] {
            assert!(!transform.swaps_dimensions());
        }
        for transform in [
            Transform::Left,
            Transform::Right,
            Transform::FlippedLeft,
            Transform::FlippedRight,
        ] {
            assert!(transform.swaps_dimensions());
        }
    }

    #[test]
    fn layout_modes_round_trip() {
        for code in 1..=3 {
            let mode = LayoutMode::from_code(code).expect("known layout mode");
            assert_eq!(mode.code(), code);
            assert_eq!(LayoutMode::from_name(mode.name()), Some(mode));
        }
        assert_eq!(LayoutMode::from_code(0), None);
        assert_eq!(LayoutMode::from_code(4), None);
        assert_eq!(LayoutMode::from_name("nonsense"), None);
        assert_eq!(
            LayoutMode::from_name("logical-with-ui-scaling"),
            Some(LayoutMode::LogicalUiScaling)
        );
    }

    fn mode(id: &str, width: i32, height: i32, current: bool) -> MonitorMode {
        MonitorMode {
            id: id.to_string(),
            width,
            height,
            refresh_rate: 60.0,
            preferred_scale: 1.0,
            supported_scales: vec![1.0],
            is_current: current,
            is_preferred: false,
            is_interlaced: false,
        }
    }

    fn monitor(connector: &str, modes: Vec<MonitorMode>) -> Monitor {
        Monitor {
            connector: connector.to_string(),
            vendor: "Vendor".to_string(),
            product: "Product".to_string(),
            serial: "123".to_string(),
            modes,
            display_name: None,
            is_builtin: false,
            width_mm: None,
            height_mm: None,
            is_underscanning: None,
            max_screen_size: None,
        }
    }

    fn member(connector: &str) -> LogicalMember {
        LogicalMember {
            connector: connector.to_string(),
            vendor: "Vendor".to_string(),
            product: "Product".to_string(),
            serial: "123".to_string(),
        }
    }

    fn fixture(layout_mode: LayoutMode) -> DisplayState {
        DisplayState {
            serial: 7,
            monitors: vec![
                monitor("DP-1", vec![mode("m1", 2560, 1440, true)]),
                monitor("DP-2", vec![mode("m1", 1920, 1080, true)]),
            ],
            logical_monitors: vec![
                LogicalMonitor {
                    x: 0,
                    y: 0,
                    scale: 2.0,
                    transform: Transform::Normal,
                    primary: true,
                    members: vec![member("DP-1")],
                },
                LogicalMonitor {
                    x: 1280,
                    y: 0,
                    scale: 1.0,
                    transform: Transform::Left,
                    primary: false,
                    members: vec![member("DP-2")],
                },
            ],
            properties: StateProperties {
                layout_mode: Some(layout_mode),
                ..StateProperties::default()
            },
        }
    }

    #[test]
    fn lookups_find_monitors_modes_and_membership() {
        let state = fixture(LayoutMode::Logical);
        assert_eq!(
            state.monitor("DP-1").map(|m| m.connector.as_str()),
            Some("DP-1")
        );
        assert!(state.monitor("HDMI-1").is_none());
        assert_eq!(state.mode("DP-1", "m1").map(|m| m.width), Some(2560));
        assert!(state.mode("DP-1", "missing").is_none());
        assert_eq!(state.current_mode("DP-2").map(|m| m.height), Some(1080));
        assert!(state.current_mode("HDMI-1").is_none());
        assert!(state.is_active("DP-1"));
        assert!(!state.is_active("HDMI-1"));
        assert_eq!(state.logical_monitor_for("DP-2").map(|l| l.x), Some(1280));
        assert_eq!(
            state.monitor("DP-1").map(|m| m.preferred_mode()),
            Some(None)
        );
    }

    #[test]
    fn logical_size_uses_rotation_scale_and_layout_mode() {
        let logical_state = fixture(LayoutMode::Logical);
        assert_eq!(
            logical_state.logical_monitors[0].logical_size(&logical_state),
            Some((1280, 720))
        );
        // 1920x1080 rotated becomes 1080x1920; scale 1 leaves it unchanged.
        assert_eq!(
            logical_state.logical_monitors[1].logical_size(&logical_state),
            Some((1080, 1920))
        );
        assert_eq!(
            logical_state.logical_bounds(),
            Some((0, 0, 1280 + 1080, 1920))
        );

        let physical_state = fixture(LayoutMode::Physical);
        // Physical mode ignores scale, but still applies rotation.
        assert_eq!(
            physical_state.logical_monitors[0].logical_size(&physical_state),
            Some((2560, 1440))
        );
        assert_eq!(
            physical_state.logical_monitors[1].logical_size(&physical_state),
            Some((1080, 1920))
        );
    }

    #[test]
    fn logical_size_handles_missing_modes_and_bad_scales() {
        let mut state = fixture(LayoutMode::Logical);
        state.logical_monitors[0].scale = 0.0;
        assert_eq!(state.logical_monitors[0].logical_size(&state), None);

        state.logical_monitors[0].scale = f64::NAN;
        assert_eq!(state.logical_monitors[0].logical_size(&state), None);

        // Removing the current mode makes the size unavailable instead of panicking.
        state.monitors[1].modes[0].is_current = false;
        assert_eq!(state.logical_monitors[1].logical_size(&state), None);
        assert_eq!(state.logical_bounds(), None);
    }

    #[test]
    fn empty_state_has_no_bounds() {
        let state = DisplayState {
            serial: 1,
            monitors: Vec::new(),
            logical_monitors: Vec::new(),
            properties: StateProperties::default(),
        };
        assert_eq!(state.logical_bounds(), None);
        assert!(state.properties.supports_mirroring);
        assert_eq!(
            state.properties.effective_layout_mode(),
            LayoutMode::Logical
        );
    }
}
