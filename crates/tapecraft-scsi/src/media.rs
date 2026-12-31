//! Explicit, read-only cartridge status. Generation support and measurements
//! answer different questions. Neither grants permission to write.
use crate::{Drive, MEDIUM_M8, can_read, can_write};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Row {
    pub medium: &'static str,
    pub read: Option<bool>,
    pub write: Option<bool>,
    /// Read support for the corresponding WORM cartridge, not overwrite support.
    pub worm: Option<bool>,
}

pub fn matrix(generation: Option<u8>) -> Vec<Row> {
    let drive = generation.filter(|g| (5..=10).contains(g));
    [
        ("5", 5),
        ("6", 6),
        ("7", 7),
        ("M8", MEDIUM_M8),
        ("8", 8),
        ("9", 9),
        ("10", 10),
        ("cleaning", 0),
    ]
    .into_iter()
    .map(|(medium, code)| {
        let data = drive.filter(|_| code != 0);
        let read = data.map(|d| can_read(d, code));
        Row {
            medium,
            read,
            write: data.map(|d| can_write(d, code)),
            worm: match (data, code) {
                (Some(_), MEDIUM_M8) => Some(false),
                (Some(10), 10) => None,
                _ => read,
            },
        }
    })
    .collect()
}

#[derive(Debug, Serialize)]
pub struct Media {
    pub state: &'static str,
    pub kind: &'static str,
    /// A physical generation or MEDIUM_M8 for confirmed Type M density.
    pub generation: Option<u8>,
    pub write_protected: Option<bool>,
    pub partitions: Option<u8>,
    /// Native capacity counters are for partition zero only.
    pub remaining_mib: Option<u64>,
    pub maximum_mib: Option<u64>,
    pub loads: Option<u64>,
    /// Lifetime compressed data in MiB. Zero does not establish a blank tape.
    pub written_mb: Option<u64>,
    pub ltfs_hint: Option<bool>,
    pub sense: Option<String>,
}

impl Media {
    fn status(state: &'static str, sense: Option<String>) -> Self {
        Self {
            state,
            kind: if state == "cleaning" {
                "cleaning"
            } else {
                "unknown"
            },
            generation: None,
            write_protected: None,
            partitions: None,
            remaining_mib: None,
            maximum_mib: None,
            loads: None,
            written_mb: None,
            ltfs_hint: None,
            sense,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    state: String,
    mode_medium: Option<u8>,
    write_protected: Option<bool>,
    worm: Option<bool>,
    medium_type: Option<u8>,
    density: Option<u8>,
    formatted_density: Option<u8>,
    partitions: Option<u8>,
    remaining_mib: Option<u64>,
    maximum_mib: Option<u64>,
    loads: Option<u64>,
    written_mb: Option<u64>,
    ltfs_hint: Option<bool>,
    sense: Option<String>,
}

#[cfg(any(target_os = "macos", test))]
impl Raw {
    // IBM GA32-0928-05 tables 312-313 and GA32-0928-08 table 114.
    // A Type M cartridge uses LTO-7
    // physical media. Do not equate 0x88 in MODE SENSE with MEDIUM_M8.
    fn generation(&self) -> Option<u8> {
        let density = |d| match d {
            0x58 => Some(5),
            0x5a => Some(6),
            0x5c => Some(7),
            0x5d => Some(MEDIUM_M8),
            0x5e => Some(8),
            0x60 => Some(9),
            0x62 | 0x63 => Some(10),
            _ => None,
        };
        let mode = self.mode_medium.and_then(|m| match (m >> 4, m & 15) {
            (g @ 5..=9, 8 | 12) => Some(g),
            _ => None,
        });
        let physical = self.density.and_then(density);
        let formatted = self.formatted_density.and_then(density);
        let inferred = formatted.or(physical).or(mode)?;
        [mode, physical]
            .into_iter()
            .flatten()
            .all(|g| g == inferred || (g == 7 && inferred == MEDIUM_M8))
            .then_some(inferred)
    }

    fn decode(bytes: &[u8]) -> Result<Media, String> {
        const INVALID: &str = "Invalid cartridge status response.";
        let raw: Raw = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        let state = match raw.state.as_str() {
            "ready" if raw.medium_type == Some(1) => "cleaning",
            "ready" => "ready",
            "cleaning" => "cleaning",
            "no_medium" => "no_medium",
            "not_ready" => "not_ready",
            "busy" => "busy",
            "unavailable" => "unavailable",
            _ => return Err(INVALID.into()),
        };
        if let Some(sense) = &raw.sense
            && (sense.len() != 8
                || !sense.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 2 | 5) {
                        b == b'/'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                }))
        {
            return Err(INVALID.into());
        }
        if state != "ready" {
            return Ok(Media::status(state, raw.sense));
        }
        let kind = match (raw.worm, raw.medium_type) {
            (Some(true), _) | (_, Some(0x80)) => "worm",
            (_, Some(0)) | (Some(false), None) => "data",
            _ => "unknown",
        };
        Ok(Media {
            state,
            kind,
            generation: raw.generation(),
            write_protected: raw.write_protected,
            partitions: raw.partitions.filter(|n| *n != 0),
            remaining_mib: raw.remaining_mib,
            maximum_mib: raw.maximum_mib,
            loads: raw.loads,
            written_mb: raw.written_mb,
            ltfs_hint: raw.ltfs_hint,
            sense: raw.sense,
        })
    }
}

/// Keep the returned directory alive until the process exits. No PATH lookup,
/// shared cache, per-drive installer, user-provided executable or shell.
#[cfg(target_os = "macos")]
pub(crate) fn helper(
    name: &str,
    bytes: &[u8],
) -> Result<(tempfile::TempDir, std::process::Command), String> {
    use std::{
        fs,
        io::Write,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };
    if !matches!(name, "media" | "transport") {
        return Err("Unknown device helper.".into());
    }
    let private = || fs::Permissions::from_mode(0o700);
    let dir = tempfile::Builder::new()
        .prefix("tapecraft-")
        .rand_bytes(24)
        .permissions(private())
        .tempdir_in("/private/tmp")
        .map_err(|_| "Cannot create a private device workspace.")?;
    let path = dir.path().join(name);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| "Cannot stage the device helper.")?;
    file.write_all(bytes)
        .and_then(|_| file.set_permissions(private()))
        .map_err(|_| "Cannot prepare the device helper.")?;
    let mut cmd = std::process::Command::new(path);
    cmd.env_clear();
    Ok((dir, cmd))
}

/// Called only after an explicit selection. Never infer the loaded medium
/// from the drive generation or a missing operating system capability.
#[cfg(target_os = "macos")]
pub fn read(drive: &Drive) -> Result<Media, String> {
    let id = drive
        .id
        .strip_prefix("ioreg:0x")
        .ok_or("Expected a macOS tape drive ID.")?;
    if !(1..=16).contains(&id.len())
        || id.starts_with('0')
        || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err("Invalid macOS tape drive ID.".into());
    }
    let (_dir, mut cmd) = helper("media", include_bytes!(concat!(env!("OUT_DIR"), "/media")))?;
    // Seven commands including a possible initial UNIT ATTENTION retry.
    let response =
        crate::adapters::bounded(cmd.arg(&drive.id), std::time::Duration::from_secs(45), 4096)
            .map_err(|_| "The cartridge probe failed or timed out.")?;
    Raw::decode(&response)
}

#[cfg(not(target_os = "macos"))]
pub fn read(_drive: &Drive) -> Result<Media, String> {
    Ok(Media::status("unavailable", None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_distinguishes_data_worm_cleaning_and_unknown_generations() {
        let rows = matrix(Some(8));
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[2].worm, Some(true));
        assert_eq!(rows[3].medium, "M8");
        assert_eq!(rows[3].write, Some(true));
        assert_eq!(rows[3].worm, Some(false));
        assert_eq!(rows[5].read, Some(false));
        assert_eq!(rows[7].read, None);
        assert_eq!(matrix(Some(7))[0].read, Some(true));
        assert_eq!(matrix(Some(7))[0].write, Some(false));
        for g in [None, Some(4), Some(11)] {
            assert!(
                matrix(g)
                    .iter()
                    .all(|r| r.read.is_none() && r.write.is_none() && r.worm.is_none())
            );
        }
    }

    #[test]
    fn physical_mode_and_mam_are_distinct() {
        let data = Raw::decode(br#"{"state":"ready","mode_medium":136,"medium_type":0,"density":94,"write_protected":true,"written_mb":0}"#).unwrap();
        assert_eq!((data.generation, data.kind), (Some(8), "data"));
        assert_eq!(data.write_protected, Some(true));
        assert_eq!(data.ltfs_hint, None);
        let m8 = Raw::decode(
            br#"{"state":"ready","mode_medium":120,"density":92,"formatted_density":93}"#,
        )
        .unwrap();
        assert_eq!(m8.generation, Some(MEDIUM_M8));
        let worm = Raw::decode(br#"{"state":"ready","medium_type":128,"density":96}"#).unwrap();
        assert_eq!((worm.generation, worm.kind), (Some(9), "worm"));
        let conflict = Raw::decode(br#"{"state":"ready","mode_medium":136,"density":96}"#).unwrap();
        assert_eq!(conflict.generation, None);
        for density in [98, 99] {
            let data = serde_json::json!({"state":"ready","density":density});
            assert_eq!(
                Raw::decode(data.to_string().as_bytes()).unwrap().generation,
                Some(10)
            );
        }
    }

    #[test]
    fn a_non_ready_drive_never_reuses_previous_counters() {
        let missing =
            Raw::decode(br#"{"state":"no_medium","loads":7,"sense":"02/3a/00"}"#).unwrap();
        assert_eq!(missing.loads, None);
        assert_eq!(missing.sense.as_deref(), Some("02/3a/00"));
        let cleaner = Raw::decode(br#"{"state":"ready","medium_type":1,"density":94}"#).unwrap();
        assert_eq!((cleaner.state, cleaner.generation), ("cleaning", None));
        assert!(Raw::decode(br#"{"state":"ready","raw":"payload"}"#).is_err());
        assert!(Raw::decode(br#"{"state":"busy","sense":"bad"}"#).is_err());
        assert!(Raw::decode(br#"{"state":"blank"}"#).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn staged_helper_is_private_and_ephemeral() {
        use std::{fs, os::unix::fs::PermissionsExt};
        assert!(helper("../media", b"x").is_err());
        let (dir, command) = helper("media", b"fixture").unwrap();
        let path = std::path::Path::new(command.get_program());
        for p in [dir.path(), path] {
            assert_eq!(fs::metadata(p).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(fs::read(path).unwrap(), b"fixture");
        drop(dir);
        assert!(!path.exists());
    }
}
