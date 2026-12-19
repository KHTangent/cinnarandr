//! D-Bus access to Muffin's DisplayConfig interface.

use std::collections::HashMap;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

use crate::model::{
    DisplayState, LayoutMode, LogicalMember, LogicalMonitor, Monitor, MonitorMode, StateProperties,
    Transform,
};
use crate::planner::PlannedConfig;

pub const BUS_NAME: &str = "org.cinnamon.Muffin.DisplayConfig";
pub const OBJECT_PATH: &str = "/org/cinnamon/Muffin/DisplayConfig";
pub const INTERFACE: &str = "org.cinnamon.Muffin.DisplayConfig";
pub const GET_CURRENT_STATE: &str = "GetCurrentState";
pub const APPLY_MONITORS_CONFIG: &str = "ApplyMonitorsConfig";

/// Method selector for `ApplyMonitorsConfig`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyMethod {
    /// Method 0: validate the configuration without applying it.
    Verify,
    /// Method 1: apply temporarily.
    Temporary,
    /// Method 2: apply persistently after Cinnamon's confirmation dialog.
    Persistent,
}

impl ApplyMethod {
    /// Wire value for the `method` argument of `ApplyMonitorsConfig`.
    pub fn code(self) -> u32 {
        match self {
            Self::Verify => 0,
            Self::Temporary => 1,
            Self::Persistent => 2,
        }
    }
}

const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";
const NAME_HAS_NO_OWNER: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";
const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";

/// Errors returned by the Muffin DisplayConfig client.
#[derive(Debug, thiserror::Error)]
pub enum MuffinError {
    #[error("failed to connect to the D-Bus session bus: {0}")]
    Connection(#[source] zbus::Error),

    #[error(
        "Muffin DisplayConfig is not available ({}); is Cinnamon running in a Wayland session?",
        describe_dbus_error(.name, .message)
    )]
    ServiceUnavailable {
        name: String,
        message: Option<String>,
    },

    #[error("D-Bus method error: {}", describe_dbus_error(.name, .message))]
    Method {
        name: String,
        message: Option<String>,
    },

    #[error("D-Bus protocol error: {0}")]
    Protocol(String),

    #[error("failed to decode GetCurrentState reply: {0}")]
    Decode(String),
}

impl MuffinError {
    /// Whether Muffin rejected the configuration because its serial was stale.
    ///
    /// Muffin uses `org.freedesktop.DBus.Error.AccessDenied` with a message
    /// mentioning "stale" for serial mismatches; other access-denied errors are
    /// not retried.
    pub fn is_stale_serial(&self) -> bool {
        match self {
            Self::Method { name, message } => {
                name == ACCESS_DENIED
                    && message
                        .as_deref()
                        .is_some_and(|text| text.to_ascii_lowercase().contains("stale"))
            }
            _ => false,
        }
    }
}

fn describe_dbus_error(name: &str, message: &Option<String>) -> String {
    match message.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        Some(message) => format!("{name}: {message}"),
        None => name.to_owned(),
    }
}

type RawProperties = HashMap<String, OwnedValue>;
type RawIdentity = (String, String, String, String);
type RawMode = (String, i32, i32, f64, f64, Vec<f64>, RawProperties);
type RawMonitor = (RawIdentity, Vec<RawMode>, RawProperties);
type RawLogicalMonitor = (i32, i32, f64, u32, bool, Vec<RawIdentity>, RawProperties);
type RawState = (u32, Vec<RawMonitor>, Vec<RawLogicalMonitor>, RawProperties);

type PropertyMap = HashMap<String, OwnedValue>;
type ApplyMonitor = (String, String, PropertyMap);
type ApplyLogicalMonitor = (i32, i32, f64, u32, bool, Vec<ApplyMonitor>);
type ApplyBody = (u32, u32, Vec<ApplyLogicalMonitor>, PropertyMap);

/// Open a blocking connection to the user's session D-Bus.
pub fn connect_session() -> Result<Connection, MuffinError> {
    Connection::session().map_err(MuffinError::Connection)
}

/// Read the current display state from Muffin.
///
/// The connection is passed in so callers can reuse it for subsequent calls
/// such as `ApplyMonitorsConfig`.
pub fn get_current_state(connection: &Connection) -> Result<DisplayState, MuffinError> {
    let proxy = Proxy::new(connection, BUS_NAME, OBJECT_PATH, INTERFACE).map_err(map_zbus_error)?;
    let reply = proxy
        .call_method(GET_CURRENT_STATE, &())
        .map_err(map_zbus_error)?;
    let raw: RawState = reply
        .body()
        .deserialize()
        .map_err(|err| MuffinError::Decode(err.to_string()))?;
    decode_state(raw)
}

/// Build the `ApplyMonitorsConfig` request body.
///
/// Muffin's signature is `(uua(iiduba(ssa{sv}))a{sv})`: serial, method code,
/// logical monitors, and global properties. Each logical monitor is
/// `(x, y, scale, transform, primary, monitors)`, and each monitor is
/// `(connector, mode_id, properties)`.
fn build_apply_body(serial: u32, method: ApplyMethod, config: &PlannedConfig) -> ApplyBody {
    let logical_monitors = config
        .logical_monitors
        .iter()
        .map(|logical| {
            let monitors = logical
                .monitors
                .iter()
                .map(|monitor| {
                    let mut properties = PropertyMap::new();
                    if let Some(enable_underscanning) = monitor.enable_underscanning {
                        properties.insert(
                            "enable_underscanning".to_string(),
                            OwnedValue::from(enable_underscanning),
                        );
                    }
                    (
                        monitor.connector.clone(),
                        monitor.mode_id.clone(),
                        properties,
                    )
                })
                .collect();
            (
                logical.x,
                logical.y,
                logical.scale,
                logical.transform.code(),
                logical.primary,
                monitors,
            )
        })
        .collect();

    let mut properties = PropertyMap::new();
    if let Some(layout_mode) = config.layout_mode {
        properties.insert("layout-mode".to_string(), OwnedValue::from(layout_mode));
    }

    (serial, method.code(), logical_monitors, properties)
}

/// Apply a planned monitor configuration through Muffin's
/// `ApplyMonitorsConfig` method.
pub fn apply_monitors_config(
    connection: &Connection,
    serial: u32,
    method: ApplyMethod,
    config: &PlannedConfig,
) -> Result<(), MuffinError> {
    let body = build_apply_body(serial, method, config);
    connection
        .call_method(
            Some(BUS_NAME),
            OBJECT_PATH,
            Some(INTERFACE),
            APPLY_MONITORS_CONFIG,
            &body,
        )
        .map_err(map_zbus_error)?;
    Ok(())
}

fn map_zbus_error(error: zbus::Error) -> MuffinError {
    match error {
        zbus::Error::MethodError(name, message, _) => {
            let name = name.to_string();
            if name == SERVICE_UNKNOWN || name == NAME_HAS_NO_OWNER {
                MuffinError::ServiceUnavailable { name, message }
            } else {
                MuffinError::Method { name, message }
            }
        }
        other => MuffinError::Protocol(other.to_string()),
    }
}

// D-Bus signatures from org.cinnamon.Muffin.DisplayConfig.GetCurrentState:
//   u serial
//   a((ssss)a(siiddada{sv})a{sv}) monitors
//   a(iiduba(ssss)a{sv}) logical_monitors
//   a{sv} properties
//
// The raw tuple aliases above mirror that reply one-to-one. Mode IDs are
// strings (`s`) in this API version even though older Muffin docs describe them
// differently. Nested `a{sv}` values are kept as OwnedValue and decoded into
// typed model fields below; unknown property keys are ignored.
fn decode_state(raw: RawState) -> Result<DisplayState, MuffinError> {
    let (serial, raw_monitors, raw_logical_monitors, raw_properties) = raw;
    let monitors = raw_monitors
        .into_iter()
        .map(decode_monitor)
        .collect::<Result<Vec<_>, _>>()?;
    let logical_monitors = raw_logical_monitors
        .into_iter()
        .map(decode_logical_monitor)
        .collect::<Result<Vec<_>, _>>()?;
    let properties = decode_state_properties(&raw_properties)?;
    Ok(DisplayState {
        serial,
        monitors,
        logical_monitors,
        properties,
    })
}

fn decode_monitor(raw: RawMonitor) -> Result<Monitor, MuffinError> {
    let ((connector, vendor, product, serial), raw_modes, properties) = raw;
    let modes = raw_modes
        .into_iter()
        .map(decode_mode)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Monitor {
        connector,
        vendor,
        product,
        serial,
        modes,
        display_name: optional_string(&properties, "display-name")?,
        is_builtin: optional_bool(&properties, "is-builtin")?.unwrap_or(false),
        width_mm: optional_i32(&properties, "width-mm")?,
        height_mm: optional_i32(&properties, "height-mm")?,
        // Absence of is-underscanning means underscanning is unsupported.
        is_underscanning: optional_bool(&properties, "is-underscanning")?,
        max_screen_size: optional_i32_pair(&properties, "max-screen-size")?,
    })
}

fn decode_mode(raw: RawMode) -> Result<MonitorMode, MuffinError> {
    let (id, width, height, refresh_rate, preferred_scale, supported_scales, properties) = raw;
    Ok(MonitorMode {
        id,
        width,
        height,
        refresh_rate,
        preferred_scale,
        supported_scales,
        is_current: optional_bool(&properties, "is-current")?.unwrap_or(false),
        is_preferred: optional_bool(&properties, "is-preferred")?.unwrap_or(false),
        is_interlaced: optional_bool(&properties, "is-interlaced")?.unwrap_or(false),
    })
}

fn decode_logical_monitor(raw: RawLogicalMonitor) -> Result<LogicalMonitor, MuffinError> {
    let (x, y, scale, raw_transform, primary, raw_members, _properties) = raw;
    let transform = Transform::from_code(raw_transform)
        .ok_or_else(|| MuffinError::Decode(format!("unknown transform code {raw_transform}")))?;
    let members = raw_members
        .into_iter()
        .map(|(connector, vendor, product, serial)| LogicalMember {
            connector,
            vendor,
            product,
            serial,
        })
        .collect();
    Ok(LogicalMonitor {
        x,
        y,
        scale,
        transform,
        primary,
        members,
    })
}

fn decode_state_properties(properties: &RawProperties) -> Result<StateProperties, MuffinError> {
    let layout_mode = match optional_u32(properties, "layout-mode")? {
        Some(code) => Some(
            LayoutMode::from_code(code)
                .ok_or_else(|| MuffinError::Decode(format!("unknown layout-mode value {code}")))?,
        ),
        None => None,
    };
    Ok(StateProperties {
        supports_mirroring: optional_bool(properties, "supports-mirroring")?.unwrap_or(true),
        layout_mode,
        supports_changing_layout_mode: optional_bool(properties, "supports-changing-layout-mode")?
            .unwrap_or(false),
        global_scale_required: optional_bool(properties, "global-scale-required")?.unwrap_or(false),
        max_screen_size: optional_i32_pair(properties, "max-screen-size")?,
        legacy_ui_scaling_factor: optional_i32(properties, "legacy-ui-scaling-factor")?,
    })
}

fn property_error(key: &str, error: impl std::fmt::Display) -> MuffinError {
    MuffinError::Decode(format!("property {key:?}: {error}"))
}

fn optional_bool(properties: &RawProperties, key: &str) -> Result<Option<bool>, MuffinError> {
    match properties.get(key) {
        Some(value) => value
            .downcast_ref::<bool>()
            .map(Some)
            .map_err(|error| property_error(key, error)),
        None => Ok(None),
    }
}

fn optional_string(properties: &RawProperties, key: &str) -> Result<Option<String>, MuffinError> {
    match properties.get(key) {
        Some(value) => value
            .downcast_ref::<String>()
            .map(Some)
            .map_err(|error| property_error(key, error)),
        None => Ok(None),
    }
}

fn optional_i32(properties: &RawProperties, key: &str) -> Result<Option<i32>, MuffinError> {
    match properties.get(key) {
        Some(value) => value
            .downcast_ref::<i32>()
            .map(Some)
            .map_err(|error| property_error(key, error)),
        None => Ok(None),
    }
}

fn optional_u32(properties: &RawProperties, key: &str) -> Result<Option<u32>, MuffinError> {
    match properties.get(key) {
        Some(value) => value
            .downcast_ref::<u32>()
            .map(Some)
            .map_err(|error| property_error(key, error)),
        None => Ok(None),
    }
}

fn optional_i32_pair(
    properties: &RawProperties,
    key: &str,
) -> Result<Option<(i32, i32)>, MuffinError> {
    match properties.get(key) {
        Some(value) => value
            .downcast_ref::<(i32, i32)>()
            .map(Some)
            .map_err(|error| property_error(key, error)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::{PlannedLogicalMonitor, PlannedMonitor};
    use zbus::zvariant::{DynamicType, Str, Structure};

    fn properties(entries: &[(&str, OwnedValue)]) -> RawProperties {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.try_clone().expect("clone value")))
            .collect()
    }

    #[test]
    fn stale_serial_only_matches_access_denied_with_stale_message() {
        let stale = MuffinError::Method {
            name: ACCESS_DENIED.to_string(),
            message: Some("The configuration is stale".to_string()),
        };
        assert!(stale.is_stale_serial());

        let case_insensitive = MuffinError::Method {
            name: ACCESS_DENIED.to_string(),
            message: Some("STALE serial supplied".to_string()),
        };
        assert!(case_insensitive.is_stale_serial());

        let plain_access_denied = MuffinError::Method {
            name: ACCESS_DENIED.to_string(),
            message: Some("Permission denied".to_string()),
        };
        assert!(!plain_access_denied.is_stale_serial());

        let other_name = MuffinError::Method {
            name: "org.freedesktop.DBus.Error.InvalidArgs".to_string(),
            message: Some("stale".to_string()),
        };
        assert!(!other_name.is_stale_serial());

        let no_message = MuffinError::Method {
            name: ACCESS_DENIED.to_string(),
            message: None,
        };
        assert!(!no_message.is_stale_serial());

        let service_error = MuffinError::ServiceUnavailable {
            name: ACCESS_DENIED.to_string(),
            message: Some("stale".to_string()),
        };
        assert!(!service_error.is_stale_serial());

        assert!(!MuffinError::Protocol("stale".to_string()).is_stale_serial());
        assert!(!MuffinError::Decode("stale".to_string()).is_stale_serial());
    }

    #[test]
    fn service_unavailable_has_friendly_message() {
        let error = MuffinError::ServiceUnavailable {
            name: SERVICE_UNKNOWN.to_string(),
            message: Some("The name is not activatable".to_string()),
        };
        let text = error.to_string();
        assert!(text.contains("Muffin DisplayConfig is not available"));
        assert!(text.contains("is Cinnamon running in a Wayland session?"));
        assert!(text.contains(SERVICE_UNKNOWN));
        assert!(text.contains("The name is not activatable"));
    }

    #[test]
    fn method_error_display_includes_name_and_optional_message() {
        let with_message = MuffinError::Method {
            name: ACCESS_DENIED.to_string(),
            message: Some("  denied for now  ".to_string()),
        };
        assert_eq!(
            with_message.to_string(),
            "D-Bus method error: org.freedesktop.DBus.Error.AccessDenied: denied for now"
        );

        let without_message = MuffinError::Method {
            name: ACCESS_DENIED.to_string(),
            message: None,
        };
        assert_eq!(
            without_message.to_string(),
            "D-Bus method error: org.freedesktop.DBus.Error.AccessDenied"
        );
    }

    fn sample_raw_state(monitor_properties: RawProperties) -> RawState {
        let mode_properties = properties(&[
            ("is-current", OwnedValue::from(true)),
            ("is-preferred", OwnedValue::from(true)),
            ("is-interlaced", OwnedValue::from(false)),
            ("future-flag", OwnedValue::from(7i32)),
        ]);
        let mode = (
            "mode-1".to_string(),
            1920,
            1080,
            59.94,
            1.0,
            vec![1.0, 1.25],
            mode_properties,
        );
        let monitor = (
            (
                "DP-1".to_string(),
                "Dell Inc.".to_string(),
                "DELL U2415".to_string(),
                "ABC123".to_string(),
            ),
            vec![mode],
            monitor_properties,
        );
        let logical_member = (
            "DP-1".to_string(),
            "Dell Inc.".to_string(),
            "DELL U2415".to_string(),
            "ABC123".to_string(),
        );
        let logical = (0, 0, 1.25, 1, true, vec![logical_member], HashMap::new());
        let state_properties = properties(&[
            ("supports-mirroring", OwnedValue::from(false)),
            ("layout-mode", OwnedValue::from(2u32)),
            ("supports-changing-layout-mode", OwnedValue::from(true)),
            ("global-scale-required", OwnedValue::from(true)),
            ("legacy-ui-scaling-factor", OwnedValue::from(2i32)),
            ("some-unknown-property", OwnedValue::from(true)),
        ]);
        (42, vec![monitor], vec![logical], state_properties)
    }

    #[test]
    fn decodes_nested_state_and_properties() {
        let monitor_properties = properties(&[
            ("display-name", OwnedValue::from(Str::from("Left Monitor"))),
            ("is-builtin", OwnedValue::from(false)),
            ("width-mm", OwnedValue::from(527i32)),
            ("height-mm", OwnedValue::from(296i32)),
            ("is-underscanning", OwnedValue::from(true)),
            (
                "max-screen-size",
                OwnedValue::try_from(Structure::from((8192i32, 8192i32))).expect("pair property"),
            ),
            ("unrecognized", OwnedValue::from(Str::from("ignored"))),
        ]);
        let state = decode_state(sample_raw_state(monitor_properties)).expect("decode raw state");

        assert_eq!(state.serial, 42);
        assert_eq!(state.monitors.len(), 1);
        let monitor = &state.monitors[0];
        assert_eq!(monitor.connector, "DP-1");
        assert_eq!(monitor.vendor, "Dell Inc.");
        assert_eq!(monitor.product, "DELL U2415");
        assert_eq!(monitor.serial, "ABC123");
        assert_eq!(monitor.display_name.as_deref(), Some("Left Monitor"));
        assert!(!monitor.is_builtin);
        assert_eq!(monitor.width_mm, Some(527));
        assert_eq!(monitor.height_mm, Some(296));
        assert_eq!(monitor.is_underscanning, Some(true));
        assert_eq!(monitor.max_screen_size, Some((8192, 8192)));
        assert_eq!(monitor.modes.len(), 1);

        let mode = &monitor.modes[0];
        assert_eq!(mode.id, "mode-1");
        assert_eq!((mode.width, mode.height), (1920, 1080));
        assert_eq!(mode.refresh_rate, 59.94);
        assert_eq!(mode.preferred_scale, 1.0);
        assert_eq!(mode.supported_scales, vec![1.0, 1.25]);
        assert!(mode.is_current);
        assert!(mode.is_preferred);
        assert!(!mode.is_interlaced);

        assert_eq!(state.logical_monitors.len(), 1);
        let logical = &state.logical_monitors[0];
        assert_eq!((logical.x, logical.y), (0, 0));
        assert_eq!(logical.scale, 1.25);
        assert_eq!(logical.transform, Transform::Left);
        assert!(logical.primary);
        assert_eq!(logical.members.len(), 1);
        assert_eq!(logical.members[0].connector, "DP-1");

        assert!(!state.properties.supports_mirroring);
        assert_eq!(state.properties.layout_mode, Some(LayoutMode::Physical));
        assert!(state.properties.supports_changing_layout_mode);
        assert!(state.properties.global_scale_required);
        assert_eq!(state.properties.legacy_ui_scaling_factor, Some(2));
        assert_eq!(state.properties.max_screen_size, None);
    }

    #[test]
    fn missing_properties_use_documented_defaults() {
        let raw = (7u32, Vec::new(), Vec::new(), HashMap::new());
        let state = decode_state(raw).expect("decode empty state");
        assert_eq!(state.serial, 7);
        assert!(state.monitors.is_empty());
        assert!(state.logical_monitors.is_empty());
        assert!(state.properties.supports_mirroring);
        assert_eq!(state.properties.layout_mode, None);
        assert!(!state.properties.supports_changing_layout_mode);
        assert!(!state.properties.global_scale_required);
        assert_eq!(state.properties.legacy_ui_scaling_factor, None);
    }

    #[test]
    fn invalid_property_and_enum_values_are_decode_errors() {
        let bad_mode_properties = properties(&[("is-current", OwnedValue::from(1i32))]);
        let raw = (
            1u32,
            vec![(
                (
                    "DP-1".to_string(),
                    "V".to_string(),
                    "P".to_string(),
                    "S".to_string(),
                ),
                vec![(
                    "m".to_string(),
                    1920,
                    1080,
                    60.0,
                    1.0,
                    vec![1.0],
                    bad_mode_properties,
                )],
                HashMap::new(),
            )],
            Vec::new(),
            HashMap::new(),
        );
        let error = decode_state(raw).expect_err("wrong property type should fail");
        assert!(matches!(error, MuffinError::Decode(_)));
        assert!(error.to_string().contains("is-current"));

        let raw = (
            1u32,
            Vec::new(),
            vec![(0, 0, 1.0, 9, true, Vec::new(), HashMap::new())],
            HashMap::new(),
        );
        let error = decode_state(raw).expect_err("unknown transform should fail");
        assert!(matches!(error, MuffinError::Decode(_)));
        assert!(error.to_string().contains("unknown transform code 9"));

        let raw = (
            1u32,
            Vec::new(),
            Vec::new(),
            properties(&[("layout-mode", OwnedValue::from(9u32))]),
        );
        let error = decode_state(raw).expect_err("unknown layout mode should fail");
        assert!(matches!(error, MuffinError::Decode(_)));
        assert!(error.to_string().contains("unknown layout-mode value 9"));
    }

    fn planned_config(layout_mode: Option<u32>) -> PlannedConfig {
        PlannedConfig {
            logical_monitors: vec![
                PlannedLogicalMonitor {
                    x: 0,
                    y: 0,
                    scale: 1.5,
                    transform: Transform::Left,
                    primary: true,
                    monitors: vec![
                        PlannedMonitor {
                            connector: "DP-1".to_string(),
                            mode_id: "1920x1080@60".to_string(),
                            enable_underscanning: Some(true),
                        },
                        PlannedMonitor {
                            connector: "DP-2".to_string(),
                            mode_id: "1920x1080@59.94".to_string(),
                            enable_underscanning: Some(false),
                        },
                    ],
                },
                PlannedLogicalMonitor {
                    x: 1280,
                    y: 0,
                    scale: 1.0,
                    transform: Transform::Normal,
                    primary: false,
                    monitors: vec![PlannedMonitor {
                        connector: "HDMI-1".to_string(),
                        mode_id: "1280x720@60".to_string(),
                        enable_underscanning: None,
                    }],
                },
            ],
            layout_mode,
        }
    }

    fn bool_property(properties: &PropertyMap, key: &str) -> Option<bool> {
        properties
            .get(key)
            .map(|value| value.downcast_ref::<bool>().expect("boolean property"))
    }

    fn u32_property(properties: &PropertyMap, key: &str) -> Option<u32> {
        properties
            .get(key)
            .map(|value| value.downcast_ref::<u32>().expect("u32 property"))
    }

    #[test]
    fn apply_method_codes_are_zero_one_two() {
        assert_eq!(ApplyMethod::Verify.code(), 0);
        assert_eq!(ApplyMethod::Temporary.code(), 1);
        assert_eq!(ApplyMethod::Persistent.code(), 2);
    }

    #[test]
    fn apply_body_signature_matches_muffin_interface() {
        let body = build_apply_body(42, ApplyMethod::Temporary, &planned_config(Some(1)));
        assert_eq!(
            DynamicType::signature(&body).to_string(),
            "(uua(iiduba(ssa{sv}))a{sv})"
        );
    }

    #[test]
    fn apply_body_maps_logical_monitors_and_monitors() {
        let config = planned_config(Some(2));
        let (serial, method, logical_monitors, properties) =
            build_apply_body(42, ApplyMethod::Persistent, &config);

        assert_eq!(serial, 42);
        assert_eq!(method, 2);
        assert_eq!(u32_property(&properties, "layout-mode"), Some(2));
        assert_eq!(properties.len(), 1);
        assert_eq!(logical_monitors.len(), 2);

        let (x, y, scale, transform, primary, monitors) = &logical_monitors[0];
        assert_eq!((*x, *y), (0, 0));
        assert_eq!(*scale, 1.5);
        assert_eq!(*transform, Transform::Left.code());
        assert!(primary);
        assert_eq!(monitors.len(), 2);

        let (connector, mode_id, monitor_properties) = &monitors[0];
        assert_eq!(connector, "DP-1");
        assert_eq!(mode_id, "1920x1080@60");
        assert_eq!(
            bool_property(monitor_properties, "enable_underscanning"),
            Some(true)
        );
        assert_eq!(monitor_properties.len(), 1);

        let (connector, mode_id, monitor_properties) = &monitors[1];
        assert_eq!(connector, "DP-2");
        assert_eq!(mode_id, "1920x1080@59.94");
        assert_eq!(
            bool_property(monitor_properties, "enable_underscanning"),
            Some(false)
        );
        assert_eq!(monitor_properties.len(), 1);

        let (x, y, scale, transform, primary, monitors) = &logical_monitors[1];
        assert_eq!((*x, *y), (1280, 0));
        assert_eq!(*scale, 1.0);
        assert_eq!(*transform, Transform::Normal.code());
        assert!(!primary);
        assert_eq!(monitors.len(), 1);
        let (connector, mode_id, monitor_properties) = &monitors[0];
        assert_eq!(connector, "HDMI-1");
        assert_eq!(mode_id, "1280x720@60");
        assert!(monitor_properties.is_empty());
    }

    #[test]
    fn apply_body_omits_absent_underscanning_and_layout_mode_properties() {
        let config = planned_config(None);
        let (_serial, _method, logical_monitors, properties) =
            build_apply_body(7, ApplyMethod::Verify, &config);

        assert!(properties.is_empty());
        let (_x, _y, _scale, _transform, _primary, monitors) = &logical_monitors[1];
        let (_connector, _mode_id, monitor_properties) = &monitors[0];
        assert!(monitor_properties.is_empty());
    }
}
