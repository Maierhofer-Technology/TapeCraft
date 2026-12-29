//! One operation catalog for the desktop, JSON CLI and MCP transports.
mod paths;
mod setup;
pub use paths::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use setup::SUPPORT;
use tapecraft_archive as archive;
use tapecraft_scsi as scsi;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field {
    Source,
    Archive,
    Destination,
    Drive,
    Medium,
    Version,
}

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Archive => "archive",
            Self::Destination => "destination",
            Self::Drive => "drive",
            Self::Medium => "medium",
            Self::Version => "version",
        }
    }

    fn schema(self) -> Value {
        match self {
            Self::Drive => json!({"type":"integer","minimum":5,"maximum":10}),
            Self::Medium => json!({"type":"string","enum":["5","6","7","8","9","10","M8"]}),
            _ => json!({"type":"string","minLength":1,"description":match self {
                Self::Destination => "New absolute directory path. Its parent must already exist.",
                Self::Archive => "Absolute path of a TapeCraft archive folder.",
                Self::Version => "Exact release version returned by check_update.",
                _ => "Absolute path of an existing source folder.",
            }}),
        }
    }
}

pub struct Spec {
    pub action: Action,
    pub name: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub fields: &'static [Field],
}

impl Spec {
    pub fn writes(&self) -> bool {
        self.fields.contains(&Field::Destination) || self.action == Action::InstallUpdate
    }
    pub fn tool(&self) -> Value {
        let properties: serde_json::Map<_, _> = self
            .fields
            .iter()
            .map(|field| (field.key().into(), field.schema()))
            .collect();
        let required: Vec<_> = self.fields.iter().map(|f| f.key()).collect();
        json!({"name":self.name, "title":self.label, "description":self.help,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{
            "readOnlyHint":!self.writes(),
            "destructiveHint":self.action == Action::InstallUpdate,
            "openWorldHint":matches!(self.action, Action::CheckUpdate | Action::InstallUpdate)
        }})
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Discover,
    Diagnose,
    Compatibility,
    Create,
    Inspect,
    Verify,
    Restore,
    CheckUpdate,
    InstallUpdate,
}

use Action::*;
use Field::*;
pub const COMMANDS: &[Spec] = &[
    Spec {
        action: Discover,
        name: "discover_drives",
        label: "Find drives",
        help: "List tape devices reported by the operating system. No media commands are sent.",
        fields: &[],
    },
    Spec {
        action: Diagnose,
        name: "diagnose_adapters",
        label: "Set up adapter",
        help: "Check SAS controllers, drivers and the host tape inventory locally. Return setup guidance without installing software or opening a tape device.",
        fields: &[],
    },
    Spec {
        action: Compatibility,
        name: "check_media",
        label: "Check media",
        help: "Compare an LTO drive and cartridge generation. This does not probe a device.",
        fields: &[Drive, Medium],
    },
    Spec {
        action: Create,
        name: "create_archive",
        label: "Create archive",
        help: "Copy a folder to a new archive directory and verify its contents. Use a disk or a mounted volume.",
        fields: &[Source, Destination],
    },
    Spec {
        action: Inspect,
        name: "inspect_archive",
        label: "Inspect archive",
        help: "Review a TapeCraft manifest and file sizes without hashing the contents.",
        fields: &[Archive],
    },
    Spec {
        action: Verify,
        name: "verify_archive",
        label: "Verify archive",
        help: "Read the archive files and compare their SHA-256 checksums with the manifest.",
        fields: &[Archive],
    },
    Spec {
        action: Restore,
        name: "restore_archive",
        label: "Restore files",
        help: "Recover the archive to a new directory and check each file against the manifest.",
        fields: &[Archive, Destination],
    },
    Spec {
        action: CheckUpdate,
        name: "check_update",
        label: "Check for updates",
        help: "Check the latest published TapeCraft release online and compare it with the installed version.",
        fields: &[],
    },
    Spec {
        action: InstallUpdate,
        name: "install_update",
        label: "Install update",
        help: "Install the selected release. Confirm the exact version in the TapeCraft desktop app.",
        fields: &[Version],
    },
];

pub fn tools() -> Vec<Value> {
    COMMANDS.iter().map(Spec::tool).collect()
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: Option<String>,
    archive: Option<String>,
    destination: Option<String>,
    drive: Option<u8>,
    medium: Option<String>,
    version: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Outcome {
    pub summary: String,
    pub evidence: &'static str,
    pub details: Value,
}
fn report(summary: impl Into<String>, evidence: &'static str, details: Value) -> Outcome {
    Outcome {
        summary: summary.into(),
        evidence,
        details,
    }
}
fn files(manifest: archive::Manifest, text: &str, evidence: &'static str) -> Outcome {
    // Limit both GUI and automation previews. The complete manifest lives on disk.
    let count = manifest.files.len();
    let preview = &manifest.files[..count.min(50)];
    report(
        format!("{text} · {count} files · {} bytes", manifest.total_bytes),
        evidence,
        json!({"file_count":count,"total_bytes":manifest.total_bytes,"preview":preview,"truncated":count>preview.len()}),
    )
}

pub fn execute(name: &str, args: Value, access: &Access) -> Result<Outcome, String> {
    let spec = COMMANDS
        .iter()
        .find(|spec| spec.name == name)
        .ok_or("Unknown TapeCraft command")?;
    let object = args.as_object().ok_or("Arguments must be an object")?;
    if object.len() != spec.fields.len() || spec.fields.iter().any(|f| args[f.key()].is_null()) {
        if spec.fields.is_empty() {
            return Err("This command takes no arguments".into());
        }
        return Err(format!(
            "Expected exactly these fields: {}",
            spec.fields
                .iter()
                .map(|f| f.key())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let input: Arguments = serde_json::from_value(args).map_err(|e| e.to_string())?;
    let destination = || access.destination(input.destination.as_deref().unwrap_or_default());
    let archive_path = || access.input(input.archive.as_deref().unwrap_or_default());
    Ok(match spec.action {
        Discover => {
            let drives = scsi::discover()?;
            report(
                if drives.is_empty() {
                    "No tape drives reported".to_owned()
                } else {
                    format!("{} tape device(s) reported", drives.len())
                },
                "os_inventory",
                json!({"drives":drives,"physical_io":false}),
            )
        }
        Diagnose => setup::diagnose(),
        Compatibility => {
            let drive = input.drive.ok_or("Choose a drive generation")?;
            let label = input.medium.ok_or("Choose a cartridge")?;
            let medium = match label.as_str() {
                "M8" => scsi::MEDIUM_M8,
                "5" | "6" | "7" | "8" | "9" | "10" => {
                    label.parse().map_err(|_| "Invalid generation")?
                }
                _ => return Err("Cartridge must be LTO-5 to LTO-10 or M8".into()),
            };
            if !(5..=10).contains(&drive) {
                return Err("Drive must be LTO-5 to LTO-10".into());
            }
            let read = scsi::can_read(drive, medium);
            let write = scsi::can_write(drive, medium);
            report(
                if write {
                    "Read and write"
                } else if read {
                    "Read only"
                } else {
                    "Incompatible generations"
                },
                "generation_table",
                json!({"drive":drive,"medium":label,"read":read,"write":write}),
            )
        }
        Create => files(
            archive::create(
                &access.input(input.source.as_deref().unwrap_or_default())?,
                &destination()?,
            )?,
            "Created and verified",
            "filesystem",
        ),
        Inspect => files(
            archive::inspect(&archive_path()?)?,
            "Inspected · checksums not tested",
            "filesystem",
        ),
        Verify => files(
            archive::verify(&archive_path()?)?,
            "Checksums match",
            "filesystem",
        ),
        Restore => files(
            archive::restore(&archive_path()?, &destination()?)?,
            "Restored and checked",
            "filesystem",
        ),
        CheckUpdate => {
            let release = tapecraft_update::check()?;
            let summary = release["summary"]
                .as_str()
                .ok_or("Missing release summary")?
                .to_owned();
            report(summary, "release", release)
        }
        InstallUpdate => {
            let version = input.version.as_deref().ok_or("Choose a release version")?;
            access.authorize_install(version)?;
            tapecraft_update::install(version)?;
            report(
                format!("Update to TapeCraft {version} started"),
                "release",
                json!({"version":version}),
            )
        }
    })
}
