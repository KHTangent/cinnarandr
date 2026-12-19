//! Private session bus + in-process mock `org.cinnamon.Muffin.DisplayConfig`
//! service for integration tests.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cinnarandr::model::{DisplayState, Monitor, MonitorMode};
use zbus::zvariant::{OwnedValue, Str};

pub const BUS_NAME: &str = "org.cinnamon.Muffin.DisplayConfig";
pub const OBJECT_PATH: &str = "/org/cinnamon/Muffin/DisplayConfig";

pub type Props = HashMap<String, OwnedValue>;
pub type RawMode = (String, i32, i32, f64, f64, Vec<f64>, Props);
pub type RawMonitor = ((String, String, String, String), Vec<RawMode>, Props);
pub type RawLogical = (
    i32,
    i32,
    f64,
    u32,
    bool,
    Vec<(String, String, String, String)>,
    Props,
);
pub type RawState = (u32, Vec<RawMonitor>, Vec<RawLogical>, Props);
pub type ApplyMonitor = (String, String, Props);
pub type ApplyLogical = (i32, i32, f64, u32, bool, Vec<ApplyMonitor>);

/// Convert a typed display-state fixture into the raw wire form that Muffin's
/// `GetCurrentState` returns.
pub fn raw_state(state: &DisplayState) -> RawState {
    let monitors = state.monitors.iter().map(raw_monitor).collect();
    let logical_monitors = state
        .logical_monitors
        .iter()
        .map(|logical| {
            let members = logical
                .members
                .iter()
                .map(|member| {
                    (
                        member.connector.clone(),
                        member.vendor.clone(),
                        member.product.clone(),
                        member.serial.clone(),
                    )
                })
                .collect();
            (
                logical.x,
                logical.y,
                logical.scale,
                logical.transform.code(),
                logical.primary,
                members,
                Props::new(),
            )
        })
        .collect();

    let mut properties = Props::new();
    if let Some(layout_mode) = state.properties.layout_mode {
        properties.insert(
            "layout-mode".to_string(),
            OwnedValue::from(layout_mode.code()),
        );
    }
    if state.properties.supports_changing_layout_mode {
        properties.insert(
            "supports-changing-layout-mode".to_string(),
            OwnedValue::from(true),
        );
    }
    if !state.properties.supports_mirroring {
        properties.insert("supports-mirroring".to_string(), OwnedValue::from(false));
    }
    if state.properties.global_scale_required {
        properties.insert("global-scale-required".to_string(), OwnedValue::from(true));
    }

    (state.serial, monitors, logical_monitors, properties)
}

fn raw_monitor(monitor: &Monitor) -> RawMonitor {
    let modes = monitor.modes.iter().map(raw_mode).collect();
    let mut properties = Props::new();
    if monitor.is_builtin {
        properties.insert("is-builtin".to_string(), OwnedValue::from(true));
    }
    if let Some(name) = &monitor.display_name {
        properties.insert(
            "display-name".to_string(),
            OwnedValue::from(Str::from(name.as_str())),
        );
    }
    if let Some(underscanning) = monitor.is_underscanning {
        properties.insert(
            "is-underscanning".to_string(),
            OwnedValue::from(underscanning),
        );
    }
    if let Some(width_mm) = monitor.width_mm {
        properties.insert("width-mm".to_string(), OwnedValue::from(width_mm));
    }
    if let Some(height_mm) = monitor.height_mm {
        properties.insert("height-mm".to_string(), OwnedValue::from(height_mm));
    }
    (
        (
            monitor.connector.clone(),
            monitor.vendor.clone(),
            monitor.product.clone(),
            monitor.serial.clone(),
        ),
        modes,
        properties,
    )
}

fn raw_mode(mode: &MonitorMode) -> RawMode {
    let mut properties = Props::new();
    if mode.is_current {
        properties.insert("is-current".to_string(), OwnedValue::from(true));
    }
    if mode.is_preferred {
        properties.insert("is-preferred".to_string(), OwnedValue::from(true));
    }
    if mode.is_interlaced {
        properties.insert("is-interlaced".to_string(), OwnedValue::from(true));
    }
    (
        mode.id.clone(),
        mode.width,
        mode.height,
        mode.refresh_rate,
        mode.preferred_scale,
        mode.supported_scales.clone(),
        properties,
    )
}

/// Read a boolean-valued property from a recorded property map.
pub fn bool_prop(properties: &Props, key: &str) -> Option<bool> {
    properties
        .get(key)
        .map(|value| value.downcast_ref::<bool>().expect("boolean property"))
}

/// Read a u32-valued property from a recorded property map.
pub fn u32_prop(properties: &Props, key: &str) -> Option<u32> {
    properties
        .get(key)
        .map(|value| value.downcast_ref::<u32>().expect("u32 property"))
}

/// A scripted D-Bus error returned by the next `ApplyMonitorsConfig` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptedError {
    /// Muffin's stale-serial rejection (`AccessDenied` with "stale" in the
    /// message).
    Stale,
    /// `AccessDenied` without "stale" in the message.
    AccessDenied(String),
    /// `InvalidArgs`.
    InvalidArgs(String),
}

impl ScriptedError {
    fn to_fdo_error(&self) -> zbus::fdo::Error {
        match self {
            Self::Stale => zbus::fdo::Error::AccessDenied(
                "The requested configuration is based on stale information".to_string(),
            ),
            Self::AccessDenied(message) => {
                zbus::fdo::Error::AccessDenied(format!("Permission denied: {message}"))
            }
            Self::InvalidArgs(message) => zbus::fdo::Error::InvalidArgs(message.clone()),
        }
    }
}

/// One recorded `ApplyMonitorsConfig` call.
#[derive(Debug, Clone)]
pub struct RecordedApply {
    pub serial: u32,
    pub method: u32,
    pub logical_monitors: Vec<ApplyLogical>,
    pub properties: Props,
}

struct MockState {
    raw: RawState,
    base_serial: u32,
    bump_serial: bool,
    reads: u32,
    applies: Vec<RecordedApply>,
    failures: VecDeque<ScriptedError>,
}

struct Mock {
    state: Arc<Mutex<MockState>>,
}

#[zbus::interface(name = "org.cinnamon.Muffin.DisplayConfig")]
impl Mock {
    fn get_current_state(&self) -> RawState {
        let mut state = self.state.lock().expect("mock state lock");
        let reads = state.reads;
        state.reads += 1;
        let mut raw = state.raw.clone();
        if state.bump_serial {
            raw.0 = state.base_serial + reads;
        }
        raw
    }

    fn apply_monitors_config(
        &self,
        serial: u32,
        method: u32,
        logical_monitors: Vec<ApplyLogical>,
        properties: Props,
    ) -> zbus::fdo::Result<()> {
        let mut state = self.state.lock().expect("mock state lock");
        state.applies.push(RecordedApply {
            serial,
            method,
            logical_monitors,
            properties,
        });
        if let Some(failure) = state.failures.pop_front() {
            return Err(failure.to_fdo_error());
        }
        Ok(())
    }
}

static BUS_COUNTER: AtomicU64 = AtomicU64::new(0);

fn create_bus_dir() -> PathBuf {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..100 {
        let sequence = BUS_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("cinnarandr-testbus-{pid}-{sequence}"));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return dir,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!(
                "failed to create private bus directory {}: {error}",
                dir.display()
            ),
        }
    }
    panic!(
        "failed to create a unique private bus directory under {}",
        base.display()
    );
}

/// Removes the child daemon and its socket directory if `TestBus::start` fails
/// or panics before transferring ownership to the returned `TestBus`.
struct StartupCleanup {
    child: Option<Child>,
    dir: Option<PathBuf>,
}

impl Drop for StartupCleanup {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(dir) = self.dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// A private `dbus-daemon --session` owned by one test, listening on a socket
/// inside a per-bus temporary directory. Kills and reaps the daemon and removes
/// its socket directory on drop.
pub struct TestBus {
    address: String,
    child: Child,
    _stdout: BufReader<ChildStdout>,
    dir: PathBuf,
}

impl TestBus {
    pub fn start() -> Self {
        let dir = create_bus_dir();
        let socket_path = dir.join("bus");
        let address_arg = format!("unix:path={}", socket_path.display());
        let mut guard = StartupCleanup {
            child: None,
            dir: Some(dir),
        };
        let child = Command::new("dbus-daemon")
            .args([
                "--session",
                "--address",
                &address_arg,
                "--print-address=1",
                "--print-pid=1",
                "--nofork",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn private dbus-daemon");
        let child_pid = child.id();
        guard.child = Some(child);
        let stdout = guard
            .child
            .as_mut()
            .expect("daemon child stored in guard")
            .stdout
            .take()
            .expect("dbus-daemon stdout");
        let mut reader = BufReader::new(stdout);
        let mut address = String::new();
        reader.read_line(&mut address).expect("read bus address");
        let mut pid_line = String::new();
        reader.read_line(&mut pid_line).expect("read bus pid");
        let address = address.trim().to_string();
        assert!(
            address.starts_with("unix:path="),
            "unexpected private bus address {address:?}"
        );
        let pid: u32 = pid_line
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("unexpected dbus-daemon pid line {pid_line:?}"));
        assert_eq!(
            pid, child_pid,
            "dbus-daemon reported pid {pid} but child pid is {child_pid}"
        );
        let child = guard.child.take().expect("daemon child stored in guard");
        let dir = guard.dir.take().expect("bus directory stored in guard");
        Self {
            address,
            child,
            _stdout: reader,
            dir,
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Run the compiled binary against this private bus.
    pub fn run(&self, args: &[&str]) -> CliOutput {
        let output = Command::new(env!("CARGO_BIN_EXE_cinnarandr"))
            .args(args)
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .stdin(Stdio::null())
            .output()
            .expect("run cinnarandr binary");
        CliOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Handle to inspect and script the mock service's recorded state.
#[derive(Clone)]
pub struct MockHandle {
    state: Arc<Mutex<MockState>>,
}

impl MockHandle {
    /// Queue scripted failures for subsequent `ApplyMonitorsConfig` calls.
    pub fn script(&self, failures: impl IntoIterator<Item = ScriptedError>) {
        let mut state = self.state.lock().expect("mock state lock");
        state.failures.clear();
        state.failures.extend(failures);
    }

    pub fn apply_calls(&self) -> Vec<RecordedApply> {
        self.state.lock().expect("mock state lock").applies.clone()
    }

    pub fn apply_count(&self) -> usize {
        self.state.lock().expect("mock state lock").applies.len()
    }

    pub fn state_reads(&self) -> u32 {
        self.state.lock().expect("mock state lock").reads
    }
}

struct MockService {
    _connection: zbus::blocking::Connection,
}

/// A running mock service on a private bus, plus a handle to its recordings.
/// Dropping it closes the service connection (before the bus itself is torn
/// down by `MockRig`).
pub struct MockRig {
    bus: TestBus,
    service: Option<MockService>,
    mock: MockHandle,
}

impl MockRig {
    /// Start a private bus and mock service returning clones of `state`.
    pub fn start(state: &DisplayState) -> Self {
        Self::start_with_serial_mode(state, false)
    }

    /// Like [`MockRig::start`], optionally incrementing the serial returned by
    /// every `GetCurrentState` read starting from the fixture serial.
    pub fn start_with_bump(state: &DisplayState, bump_serial: bool) -> Self {
        Self::start_with_serial_mode(state, bump_serial)
    }

    fn start_with_serial_mode(state: &DisplayState, bump_serial: bool) -> Self {
        let bus = TestBus::start();
        let raw = raw_state(state);
        let base_serial = raw.0;
        let inner = Arc::new(Mutex::new(MockState {
            raw,
            base_serial,
            bump_serial,
            reads: 0,
            applies: Vec::new(),
            failures: VecDeque::new(),
        }));
        let mock_service = Mock {
            state: Arc::clone(&inner),
        };
        let connection = zbus::blocking::connection::Builder::address(bus.address())
            .expect("mock builder address")
            .name(BUS_NAME)
            .expect("mock builder name")
            .serve_at(OBJECT_PATH, mock_service)
            .expect("mock builder serve_at")
            .build()
            .expect("build mock service connection");
        wait_for_name_owner(bus.address(), BUS_NAME);
        Self {
            bus,
            service: Some(MockService {
                _connection: connection,
            }),
            mock: MockHandle { state: inner },
        }
    }

    pub fn run(&self, args: &[&str]) -> CliOutput {
        self.bus.run(args)
    }

    pub fn script(&self, failures: impl IntoIterator<Item = ScriptedError>) {
        self.mock.script(failures);
    }

    pub fn apply_calls(&self) -> Vec<RecordedApply> {
        self.mock.apply_calls()
    }

    pub fn apply_count(&self) -> usize {
        self.mock.apply_count()
    }

    pub fn state_reads(&self) -> u32 {
        self.mock.state_reads()
    }
}

impl Drop for MockRig {
    fn drop(&mut self) {
        // Close the service connection while the private bus is still alive.
        drop(self.service.take());
    }
}

fn wait_for_name_owner(address: &str, name: &str) {
    let connection = zbus::blocking::connection::Builder::address(address)
        .expect("probe builder address")
        .build()
        .expect("probe connection");
    let proxy = zbus::blocking::Proxy::new(
        &connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .expect("bus driver proxy");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let owned: bool = proxy
            .call("NameHasOwner", &(name,))
            .expect("NameHasOwner call");
        if owned {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "bus name {name} was not acquired within 5 seconds"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Captured result of running the compiled CLI binary.
#[derive(Debug)]
pub struct CliOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CliOutput {
    pub fn expect_code(&self, expected: i32) -> &Self {
        assert_eq!(
            self.code,
            Some(expected),
            "expected exit code {expected}\nstdout: {:?}\nstderr: {:?}",
            self.stdout,
            self.stderr
        );
        self
    }

    pub fn expect_stdout_empty(&self) -> &Self {
        assert!(
            self.stdout.is_empty(),
            "expected empty stdout, got {:?}",
            self.stdout
        );
        self
    }

    pub fn expect_stderr_empty(&self) -> &Self {
        assert!(
            self.stderr.is_empty(),
            "expected empty stderr, got {:?}",
            self.stderr
        );
        self
    }

    pub fn expect_stdout_contains(&self, needle: &str) -> &Self {
        assert!(
            self.stdout.contains(needle),
            "stdout should contain {needle:?}, got:\n{}",
            self.stdout
        );
        self
    }

    pub fn expect_stdout_not_contains(&self, needle: &str) -> &Self {
        assert!(
            !self.stdout.contains(needle),
            "stdout should not contain {needle:?}, got:\n{}",
            self.stdout
        );
        self
    }

    pub fn expect_stderr_contains(&self, needle: &str) -> &Self {
        assert!(
            self.stderr.contains(needle),
            "stderr should contain {needle:?}, got:\n{}",
            self.stderr
        );
        self
    }

    pub fn expect_stderr_not_contains(&self, needle: &str) -> &Self {
        assert!(
            !self.stderr.contains(needle),
            "stderr should not contain {needle:?}, got:\n{}",
            self.stderr
        );
        self
    }
}
