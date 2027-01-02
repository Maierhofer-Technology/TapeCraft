//! One operation catalog for the desktop, JSON CLI and MCP transports.
mod image;
mod paths;
mod setup;
mod tape;
pub use paths::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use setup::SUPPORT;
use tapecraft_archive as archive;
pub use tapecraft_image::XML_VERSIONS;
pub use tapecraft_ltfs::validate_volume;
use tapecraft_scsi as scsi;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_LTFS_COMMENT_BYTES: usize = 65_536;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field {
    Image,
    XmlVersion,
    Generation,
    ItemPath,
    SegmentBytes,
    Change,
    Comment,
    Placement,
    IncrementalInterval,
    NewPath,
    PlanId,
    Source,
    IndexFile,
    DriveId,
    VolumeId,
    VolumeName,
    VolumeUuid,
    Reference,
    Catalog,
    Query,
    Page,
    Compression,
    Confirmation,
    Archive,
    Destination,
    Drive,
    Medium,
    Version,
}

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::XmlVersion => "xml_version",
            Self::Generation => "generation",
            Self::ItemPath => "item_path",
            Self::SegmentBytes => "segment_bytes",
            Self::Change => "change",
            Self::Comment => "comment",
            Self::Placement => "placement",
            Self::IncrementalInterval => "incremental_interval",
            Self::NewPath => "new_path",
            Self::PlanId => "plan_id",
            Self::Source => "source",
            Self::IndexFile => "index_file",
            Self::DriveId => "drive_id",
            Self::VolumeId => "volume_id",
            Self::VolumeName => "volume_name",
            Self::VolumeUuid => "volume_uuid",
            Self::Reference => "reference",
            Self::Catalog => "catalog",
            Self::Query => "query",
            Self::Page => "page",
            Self::Compression => "compression",
            Self::Confirmation => "confirmation",
            Self::Archive => "archive",
            Self::Destination => "destination",
            Self::Drive => "drive",
            Self::Medium => "medium",
            Self::Version => "version",
        }
    }

    fn schema(self, action: Action) -> Value {
        match self {
            Self::Source if matches!(action, PlanLtfs | ApplyLtfs) => {
                json!({"type":"string","description":"Absolute folder for append, absolute file for add/replace, empty otherwise."})
            }
            Self::Source if action == CreateSpannedLtfs => {
                json!({"type":"string","minLength":1,"description":"Absolute path of a single regular file."})
            }
            Self::VolumeId if action == CreateSpannedLtfs => {
                json!({"type":"string","pattern":"^[A-Z0-9]{3}[0-9]{3}$","description":"First VOLSER, e.g. ARC001. CLN is reserved. The final three digits increment up to 999."})
            }
            Self::Image if action == RestoreSpannedLtfs => {
                json!({"type":"string","minLength":1,"description":"Absolute directory containing 2–32 volume folders, each with index.tap and data.tap."})
            }
            Self::ItemPath if matches!(action, CreateSpannedLtfs | RestoreSpannedLtfs) => {
                json!({"type":"string","minLength":1,"description":"Original relative LTFS file path without segment suffix."})
            }
            Self::Query if action == BrowseLtfs => {
                json!({"type":"string","description":"Filter by path, empty for all."})
            }
            Self::Image => {
                json!({"type":"string","minLength":1,"description":"Absolute directory containing index.tap and data.tap."})
            }
            Self::XmlVersion => {
                json!({"type":"string","enum":XML_VERSIONS,
                    "description":"LTFS label and initial Full Index versions. Use 2.4.0 for exchange with the open reference software. Choose 2.5.0 only when all writers support it."})
            }
            Self::Generation => {
                json!({"type":"string","pattern":"^([1-9][0-9]*)?$","description":"Generation number or empty for latest."})
            }
            Self::ItemPath => {
                json!({"type":"string","description":"Relative LTFS path with / separators. Empty for whole-volume restore, commit, lock changes, sync or recovery."})
            }
            Self::SegmentBytes => {
                json!({"type":"integer","minimum":1,"description":"Maximum bytes per volume. Choose a size that splits the source into 2–32 segments."})
            }
            Self::Change => {
                json!({"type":"string","enum":["append","add","replace","rename","delete","commit","sync","recover","lock","unlock","permlock"],
                    "description":"Commit records a comment. Sync copies without advancing the generation. Recover copies confirmed prefixes. Lock changes affect only the new copy's advisory LTFS lock. A permanent lock cannot be cleared on that copy."})
            }
            Self::Comment => {
                json!({"type":"string","maxLength":MAX_LTFS_COMMENT_BYTES,"description":"NFC index comment up to 65536 UTF-8 bytes. Required for commit. Leave empty for sync, lock changes or recovery."})
            }
            Self::Placement => {
                json!({"type":"string","enum":["data","index"],"description":"Partition for new file contents. Index placement applies only to append, add or replace."})
            }
            Self::IncrementalInterval => {
                json!({"type":"integer","minimum":0,"maximum":32,"description":"Maximum consecutive Incremental Indexes between Full Indexes during append on LTFS 2.5.0. Use zero to disable."})
            }
            Self::NewPath => {
                json!({"type":"string","description":"New relative path for rename. Empty otherwise."})
            }
            Self::PlanId => {
                json!({"type":"string","pattern":"^[a-f0-9]{64}$","description":"Exact SHA-256 plan ID returned by plan_ltfs."})
            }
            Self::Drive => json!({"type":"integer","minimum":5,"maximum":10}),
            Self::Medium => json!({"type":"string","enum":["5","6","7","8","9","10","M8"]}),
            Self::DriveId => {
                json!({"type":"string","minLength":1,"description":"Exact current drive ID from discover_drives."})
            }
            Self::Compression => json!({"type":"string","enum":["off","hardware"],"default":"off"}),
            Self::VolumeId => {
                json!({"type":"string","pattern":"^[A-Z0-9]{6}$","description":"VOL1 serial. Match the first six barcode characters, excluding L8. CLN is reserved."})
            }
            Self::VolumeName => {
                json!({"type":"string","minLength":1,"maxLength":64,"description":"Portable LTFS volume name, NFC, at most 64 UTF-8 bytes."})
            }
            Self::Catalog => {
                json!({"type":"string","description":"Existing absolute catalog folder. Optional on tape operations. Leave empty to skip caching."})
            }
            Self::VolumeUuid => {
                json!({"type":"string","minLength":36,"maxLength":36,"description":"Full LTFS UUID as displayed in the tape catalog."})
            }
            Self::Reference => {
                json!({"type":"string","minLength":1,"description":"Absolute path of a local .tapecraft catalog reference."})
            }
            Self::Query => {
                json!({"type":"string","description":"Search path, VOLSER, barcode, name or UUID. Empty lists tapes."})
            }
            Self::Page => json!({"type":"integer","minimum":1,"maximum":u32::MAX}),
            Self::Confirmation => json!({"type":"string","const":"WRITE BLANK LTO-8"}),
            _ => json!({"type":"string","minLength":1,"description":match self {
                Self::Destination => "New absolute directory path. Its parent must already exist.",
                Self::Archive => "Absolute path of a TapeCraft archive folder.",
                Self::IndexFile => "Absolute path of an LTFS label, Full Index or Incremental Index XML file.",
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
    fn optional_default(&self, field: Field) -> Option<Value> {
        match (self.action, field) {
            (IndexTape | ReadTape | WriteTape, Catalog) | (PlanLtfs | ApplyLtfs, Comment) => {
                Some(json!(""))
            }
            (CreateLtfs | CreateSpannedLtfs, XmlVersion) => Some(json!(XML_VERSIONS[0])),
            (PlanLtfs | ApplyLtfs, Placement) => Some(json!("data")),
            (PlanLtfs | ApplyLtfs, IncrementalInterval) => Some(json!(0)),
            _ => None,
        }
    }

    pub fn writes(&self) -> bool {
        self.fields.contains(&Field::Destination)
            || matches!(
                self.action,
                Action::InstallUpdate | Action::WriteTape | Action::IndexTape
            )
    }
    pub fn tool(&self) -> Value {
        let mut properties = serde_json::Map::new();
        let mut required = Vec::new();
        for &field in self.fields {
            let mut schema = field.schema(self.action);
            if let Some(value) = self.optional_default(field) {
                schema["default"] = value;
            } else {
                required.push(field.key());
            }
            properties.insert(field.key().into(), schema);
        }
        json!({"name":self.name, "title":self.label, "description":self.help,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{
            "readOnlyHint":!self.writes(),
            "destructiveHint":matches!(self.action, Action::InstallUpdate | Action::WriteTape),
            "openWorldHint":matches!(self.action, Action::CheckUpdate | Action::InstallUpdate)
        }})
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Discover,
    Diagnose,
    ReadCartridge,
    IndexTape,
    SearchCatalog,
    ExportCatalog,
    RestoreItem,
    WriteTape,
    ReadTape,
    Compatibility,
    IndexVolume,
    InspectLtfs,
    BrowseLtfs,
    RestoreLtfs,
    RestoreSpannedLtfs,
    CreateLtfs,
    CreateSpannedLtfs,
    PlanLtfs,
    ApplyLtfs,
    CopyFiles,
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
        action: ReadCartridge,
        name: "read_cartridge",
        label: "Check media",
        help: "Query the selected drive for cartridge status and show generation compatibility. Status counters cannot prove a blank tape.",
        fields: &[DriveId],
    },
    Spec {
        action: Compatibility,
        name: "check_media",
        label: "Check generations",
        help: "Compare an LTO drive and cartridge generation. This does not probe a device.",
        fields: &[Drive, Medium],
    },
    Spec {
        action: IndexTape,
        name: "index_tape",
        label: "Index tape",
        help: "Read a TapeCraft LTFS index from an LTO-8 drive on macOS. Moves the tape. File contents are not verified.",
        fields: &[DriveId, Catalog],
    },
    Spec {
        action: SearchCatalog,
        name: "search_catalog",
        label: "Search catalog",
        help: "List tapes or search cached LTFS names and paths offline. 50 results per page. No tape access.",
        fields: &[Catalog, Query, Page],
    },
    Spec {
        action: ExportCatalog,
        name: "export_catalog",
        label: "Export catalog",
        help: "Create a searchable tree of .tapecraft references in a new local folder. File names are visible. No tape access.",
        fields: &[Catalog, VolumeUuid, Destination],
    },
    Spec {
        action: RestoreItem,
        name: "restore_item",
        label: "Restore item",
        help: "Check the tape UUID and restore a file or folder recursively to a new directory. Streams the full tape on macOS and checks SHA-256.",
        fields: &[DriveId, Reference, Destination],
    },
    Spec {
        action: WriteTape,
        name: "write_tape",
        label: "Write tape",
        help: "Format a blank LTO-8 data cartridge and write one LTFS generation on macOS. This changes the tape irreversibly. No encryption or appending.",
        fields: &[
            DriveId,
            Source,
            VolumeId,
            VolumeName,
            Compression,
            Catalog,
            Confirmation,
        ],
    },
    Spec {
        action: ReadTape,
        name: "read_tape",
        label: "Read tape",
        help: "Restore the initial TapeCraft LTFS generation from LTO-8 on macOS into a new local folder and verify SHA-256. Moves the tape.",
        fields: &[DriveId, Destination, Catalog],
    },
    Spec {
        action: IndexVolume,
        name: "index_volume",
        label: "Index volume",
        help: "List files and sizes without reading payloads. Save catalog.json to a new folder. Choose a separate disk yourself. TapeCraft cannot identify tape mounts.",
        fields: &[Source, Destination],
    },
    Spec {
        action: InspectLtfs,
        name: "inspect_ltfs_index",
        label: "Read LTFS index",
        help: "Inspect LTFS labels and Full Indexes (XML 2.2.0–2.5.0) or an Incremental Index (2.5.0). An incremental index shows changes only. No payloads are read.",
        fields: &[IndexFile],
    },
    Spec {
        action: CopyFiles,
        name: "copy_files",
        label: "Copy files",
        help: "Copy plain files to or from a mounted volume. Reopen the copy and compare SHA-256 hashes. No archive or sidecar is added.",
        fields: &[Source, Destination],
    },
    Spec {
        action: Create,
        name: "create_archive",
        label: "Create archive",
        help: "Create a TapeCraft folder on disk or a mounted volume. Files go in data/ with SHA-256 checksums in manifest.json. Write tape does this automatically.",
        fields: &[Source, Destination],
    },
    Spec {
        action: Inspect,
        name: "inspect_archive",
        label: "Inspect archive",
        help: "Choose the TapeCraft folder containing data/ and manifest.json. Inspect checks paths and sizes without reading file contents.",
        fields: &[Archive],
    },
    Spec {
        action: Verify,
        name: "verify_archive",
        label: "Verify archive",
        help: "Read all files in the TapeCraft folder’s data/ directory and compare their SHA-256 checksums with manifest.json.",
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
        action: BrowseLtfs,
        name: "browse_ltfs",
        label: "Browse LTFS",
        help: "Browse two captured LTFS partitions by generation and path. Empty generation selects latest. No device access.",
        fields: &[Image, Generation, Query, Page],
    },
    Spec {
        action: RestoreLtfs,
        name: "restore_ltfs",
        label: "Restore LTFS",
        help: "Extract a file or folder from an LTFS image into a new folder. Leave item path empty for the entire tree. Links are never followed.",
        fields: &[Image, Generation, ItemPath, Destination],
    },
    Spec {
        action: RestoreSpannedLtfs,
        name: "restore_spanned_ltfs",
        label: "Restore spanned file",
        help: "Reassemble a file from a folder of LTFS volume pairs. Use the original relative path without -LTFSsegN. Checks offsets, links and readback.",
        fields: &[Image, ItemPath, Destination],
    },
    Spec {
        action: CreateLtfs,
        name: "create_ltfs",
        label: "Create LTFS",
        help: "Create an offline two-partition LTFS image with a plain file tree and verify it. Does not write a cartridge.",
        fields: &[Source, VolumeId, VolumeName, XmlVersion, Destination],
    },
    Spec {
        action: CreateSpannedLtfs,
        name: "create_spanned_ltfs",
        label: "Create spanned file",
        help: "Split one file across 2–32 offline LTFS volumes and verify the result. Each volume gets its own folder.",
        fields: &[
            Source,
            ItemPath,
            VolumeId,
            VolumeName,
            XmlVersion,
            SegmentBytes,
            Destination,
        ],
    },
    Spec {
        action: PlanLtfs,
        name: "plan_ltfs",
        label: "Plan LTFS update",
        help: "Preview a new generation, a verified copy or recovery. Review the change and bytes before applying the returned plan ID.",
        fields: &[
            Image,
            Change,
            Source,
            ItemPath,
            NewPath,
            Comment,
            Placement,
            IncrementalInterval,
        ],
    },
    Spec {
        action: ApplyLtfs,
        name: "apply_ltfs",
        label: "Apply LTFS update",
        help: "Recheck a reviewed plan and create a new LTFS image. Logical deletion retains historical data. Input partitions are never modified.",
        fields: &[
            Image,
            Change,
            Source,
            ItemPath,
            NewPath,
            Comment,
            Placement,
            IncrementalInterval,
            PlanId,
            Destination,
        ],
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
    image: Option<String>,
    xml_version: Option<String>,
    generation: Option<String>,
    item_path: Option<String>,
    segment_bytes: Option<u64>,
    change: Option<String>,
    comment: Option<String>,
    placement: Option<String>,
    incremental_interval: Option<u64>,
    new_path: Option<String>,
    plan_id: Option<String>,
    source: Option<String>,
    index_file: Option<String>,
    drive_id: Option<String>,
    volume_id: Option<String>,
    volume_name: Option<String>,
    volume_uuid: Option<String>,
    reference: Option<String>,
    catalog: Option<String>,
    query: Option<String>,
    page: Option<u32>,
    compression: Option<String>,
    confirmation: Option<String>,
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

pub fn reference_info(path: &str) -> Result<Value, String> {
    Ok(json!(Access::local().reference(path)?))
}

pub fn execute(name: &str, args: Value, access: &Access) -> Result<Outcome, String> {
    let spec = COMMANDS
        .iter()
        .find(|spec| spec.name == name)
        .ok_or("Unknown TapeCraft command")?;
    access.check_action(spec.action)?;
    let mut args = args;
    let object = args.as_object_mut().ok_or("Arguments must be an object")?;
    for &field in spec.fields {
        if let Some(value) = spec.optional_default(field) {
            object.entry(field.key()).or_insert(value);
        }
    }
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
    let source = || access.input(input.source.as_deref().unwrap_or_default());
    let archive_path = || access.input(input.archive.as_deref().unwrap_or_default());
    Ok(match spec.action {
        Discover => {
            let drives = scsi::discover()?;
            report(
                match drives.len() {
                    0 => "No tape drives reported".to_owned(),
                    1 => "1 tape drive detected".to_owned(),
                    count => format!("{count} tape drives detected"),
                },
                "os_inventory",
                json!({"drives":drives,"physical_io":false}),
            )
        }
        Diagnose => setup::diagnose(),
        SearchCatalog => {
            let root = access.input(input.catalog.as_deref().ok_or("Choose a catalog folder.")?)?;
            let page = input.page.ok_or("Choose a page.")?;
            let mut result = tapecraft_catalog::search(
                &root,
                input.query.as_deref().ok_or("Specify a query.")?,
                page,
            )?;
            result["physical_io"] = json!(false);
            result["page"] = json!(page);
            report(
                format!(
                    "{} matches · {} tapes · page {page}",
                    result["match_count"], result["tape_count"]
                ),
                "tape_catalog",
                result,
            )
        }
        ExportCatalog => {
            let root = access.input(input.catalog.as_deref().ok_or("Choose a catalog folder.")?)?;
            let uuid = input.volume_uuid.as_deref().ok_or("Choose an LTFS UUID.")?;
            if uuid.len() != 36 {
                return Err("Use the full LTFS UUID.".into());
            }
            let mut result = tapecraft_catalog::export(&root, uuid, &destination()?)?;
            result["physical_io"] = json!(false);
            report(
                format!("Exported {} local references", result["reference_count"]),
                "catalog_export",
                result,
            )
        }
        ReadCartridge | IndexTape | WriteTape | ReadTape | RestoreItem => {
            return tape::run(spec.action, input, access);
        }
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
        IndexVolume => {
            let catalog = archive::index_volume(&source()?, &destination()?)?;
            let count = catalog.files.len();
            let dirs = catalog.directories.len();
            let preview = &catalog.files[..count.min(50)];
            report(
                format!(
                    "Saved catalog.json · {count} files · {dirs} folders · {} bytes",
                    catalog.total_bytes
                ),
                "filesystem_catalog",
                json!({"file_count": count, "directory_count": dirs, "total_bytes": catalog.total_bytes,
                    "preview": preview, "truncated": count > preview.len(), "catalog": "catalog.json",
                    "payload_read": false}),
            )
        }
        BrowseLtfs | RestoreLtfs | RestoreSpannedLtfs | CreateLtfs | CreateSpannedLtfs
        | PlanLtfs | ApplyLtfs => {
            return image::run(spec.action, input, access);
        }
        InspectLtfs => {
            let xml = access.index_xml(input.index_file.as_deref().unwrap_or_default())?;
            image::inspect(&xml)?
        }
        CopyFiles => files(
            archive::copy_files(&source()?, &destination()?)?,
            "Copied and checked · filesystem readback",
            "filesystem_copy",
        ),
        Create => files(
            archive::create(&source()?, &destination()?)?,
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
