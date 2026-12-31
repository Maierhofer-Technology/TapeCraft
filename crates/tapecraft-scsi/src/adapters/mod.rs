//! Controller evidence is independent of the global tape inventory.
//! A working adapter can have zero targets. An unrelated drive proves nothing
//! about the selected adapter.
use serde::Serialize;

#[cfg(any(target_os = "linux", all(test, not(windows))))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(any(windows, test))]
mod windows;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Model {
    Sas,
    /// PCI RAID or SCSI, potentially unrelated to SAS or tapes.
    Storage,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Pci,
    Thunderbolt,
    ThunderboltOnly,
    ApprovalRequired,
    CableFailed,
    Unknown,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Driver {
    Bound,
    Missing,
    ApprovalRequired,
    Problem,
    Unknown,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Adapter {
    pub model: Model,
    pub label: Option<String>,
    pub connection: Connection,
    pub speed_gbps: Option<u16>,
    pub driver: Driver,
    pub driver_name: Option<String>,
    pub driver_version: Option<String>,
    pub source: &'static str,
    /// Only a positive controller-wide report can establish an unplugged cable.
    pub no_sas_cable: Option<bool>,
}

impl Adapter {
    fn new(model: Model, connection: Connection, driver: Driver, source: &'static str) -> Self {
        Self {
            model,
            connection,
            driver,
            source,
            label: None,
            speed_gbps: None,
            driver_name: None,
            driver_version: None,
            no_sas_cable: None,
        }
    }
}

// Display hints never gate enumeration. In particular a vendor & device pair
// alone can be shared by unrelated retail products.
fn pci_model(vendor: u16, device: u16, sub_vendor: u16, sub_device: u16) -> Option<&'static str> {
    match (vendor, device, sub_vendor, sub_device) {
        (0x117c, 0x8070, 0x117c, 0x40ae) => Some("ATTO ThunderLink SH 3128"),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn thunderbolt_model(vendor: &str, product: &str) -> Option<&'static str> {
    if vendor
        .split_whitespace()
        .next()?
        .eq_ignore_ascii_case("ATTO")
        && product.eq_ignore_ascii_case("ThunderLink SH 3128")
    {
        return Some("ATTO ThunderLink SH 3128");
    }
    None
}

pub fn probe() -> Result<Vec<Adapter>, String> {
    #[cfg(target_os = "linux")]
    return linux::probe();
    #[cfg(target_os = "macos")]
    return macos::probe();
    #[cfg(windows)]
    return windows::probe();
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    Err("Adapter inventory is unavailable on this operating system.".into())
}

#[cfg(any(target_os = "macos", windows, test))]
pub(super) fn output(command: &mut std::process::Command) -> Result<Vec<u8>, String> {
    bounded(command, std::time::Duration::from_secs(8), 4 * 1024 * 1024)
}

#[cfg(any(target_os = "macos", windows, test))]
pub(crate) fn bounded(
    command: &mut std::process::Command,
    timeout: std::time::Duration,
    limit: u64,
) -> Result<Vec<u8>, String> {
    use std::{
        io::Read,
        process::Stdio,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let failure = "The system inventory tool did not finish successfully.";
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot start the system inventory tool.")?;
    let deadline = Instant::now() + timeout;
    let (tx, rx) = mpsc::channel();
    let pipe = child.stdout.take().expect("piped stdout");
    let reader = thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let data = pipe.take(limit + 1).read_to_end(&mut bytes).map(|_| bytes);
        let _ = tx.send(data);
    });
    let result = (|| {
        reader.map_err(|_| failure)?;
        // Drain concurrently. A pipe held by another process must not block
        // the UI worker or MCP after the inventory command exits.
        let bytes = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "System inventory timed out.")?
            .map_err(|_| failure)?;
        if bytes.len() as u64 > limit {
            return Err("System inventory exceeded the size limit.");
        }
        loop {
            if let Some(status) = child.try_wait().map_err(|_| failure)? {
                return status.success().then_some(bytes).ok_or(failure);
            }
            if Instant::now() >= deadline {
                return Err("System inventory timed out.");
            }
            thread::sleep(Duration::from_millis(10));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result.map_err(str::to_owned)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{process::Command, time::Duration};

    #[test]
    fn rejects_large_slow_and_failed_inventory() {
        let mut echo = Command::new("/bin/echo");
        echo.arg("fixture");
        assert_eq!(output(&mut echo).unwrap(), b"fixture\n");
        assert!(
            bounded(&mut echo, Duration::from_secs(1), 4)
                .unwrap_err()
                .contains("size")
        );
        assert!(
            bounded(
                Command::new("/bin/sleep").arg("3"),
                Duration::from_millis(50),
                100
            )
            .unwrap_err()
            .contains("timed out")
        );
        assert!(output(&mut Command::new("/usr/bin/false")).is_err());
    }
}
