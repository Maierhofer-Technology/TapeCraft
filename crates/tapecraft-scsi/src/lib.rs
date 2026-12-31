//! Discovery consults OS metadata only. Cartridge queries and explicit physical
//! transfers are separate operations and never part of inventory.

use serde::{Deserialize, Serialize};
pub mod adapters;
pub mod media;
#[cfg(target_os = "macos")]
pub mod transport;

#[cfg(any(target_os = "linux", all(test, not(windows))))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(any(windows, test))]
mod windows;

/// An inventory entry. Multipath devices may appear more than once.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Drive {
    /// Transient local drive selector. It cannot identify or authorize a cartridge.
    pub id: String,
    pub vendor: String,
    pub model: String,
    /// Best-effort inference from the model name, never a capability probe.
    pub generation: Option<u8>,
}

/// Application code for LTO-7 media already formatted as Type M.
/// This is neither an SCSI density code nor a drive generation.
pub const MEDIUM_M8: u8 = 0x88;

/// Generation compatibility for LTO-5 through LTO-10 data cartridges.
/// Write protection, WORM, format and drive readiness must be checked separately.
/// See <https://www.lto.org/lto-generation-compatibility/>.
pub const fn can_write(drive: u8, medium: u8) -> bool {
    matches!(
        (drive, medium),
        (5, 5) | (6, 5 | 6) | (7, 6 | 7) | (8, 7 | 8 | MEDIUM_M8) | (9, 8 | 9) | (10, 10)
    )
}

/// Within the supported range, only LTO-7 has an extra read-only generation.
pub const fn can_read(drive: u8, medium: u8) -> bool {
    can_write(drive, medium) || (drive == 7 && medium == 5)
}

/// List locally visible LTO models, including those with ambiguous generations.
/// An empty list means no recognizable device was reported by the OS.
pub fn discover() -> Result<Vec<Drive>, String> {
    #[cfg(target_os = "linux")]
    return linux::scan(std::path::Path::new("/sys/bus/scsi/devices"));
    #[cfg(target_os = "macos")]
    return macos::discover();
    #[cfg(windows)]
    return windows::discover();
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    Err("Tape discovery is unavailable on this operating system.".into())
}

impl Drive {
    fn from_model(id: String, vendor: &str, model: &str) -> Option<Self> {
        // Match standardized product families, not arbitrary numbers such as model
        // numbers, capacities or SCSI addresses. Unknown generations stay unknown.
        let upper = model.to_ascii_uppercase();
        let mut words = upper
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .peekable();
        let mut family = false;
        let mut generation = None;
        while let Some(word) = words.next() {
            let Some(suffix) = ["LTO", "ULTRIUM", "ULT3580"]
                .iter()
                .find_map(|prefix| word.strip_prefix(prefix))
            else {
                continue;
            };
            if !suffix.is_empty() && !suffix.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            family = true;
            let mut field = if suffix.is_empty() {
                words.peek().copied().unwrap_or_default()
            } else {
                suffix
            };
            if matches!(field, "GEN" | "GENERATION") {
                words.next();
                field = words.peek().copied().unwrap_or_default();
            }
            let value = field
                .strip_prefix("TD")
                .or_else(|| field.strip_prefix("HH"))
                .unwrap_or(field);
            let number = match value {
                "A" if field != value => 10,
                "10" => 10,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => value.as_bytes()[0] - b'0',
                _ => continue,
            };
            if generation.is_some_and(|prior| prior != number) {
                generation = None;
                break;
            }
            generation = Some(number);
        }
        family.then(|| Drive {
            id,
            vendor: vendor.trim().to_owned(),
            model: model.trim().to_owned(),
            generation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_compatibility_matrix() {
        let media = [5, 6, 7, MEDIUM_M8, 8, 9, 10];
        for (drive, row) in [
            (5, "W------"),
            (6, "WW-----"),
            (7, "RWW----"),
            (8, "--WWW--"),
            (9, "----WW-"),
            (10, "------W"),
        ] {
            for (medium, expected) in media.into_iter().zip(row.bytes()) {
                assert_eq!(can_write(drive, medium), expected == b'W');
                assert_eq!(can_read(drive, medium), expected != b'-');
            }
        }
        for invalid in [0, 4, 11, 255] {
            assert!(!can_read(invalid, invalid));
            assert!(!can_read(invalid, 5));
            assert!(!can_read(5, invalid));
        }
        assert!(!can_read(MEDIUM_M8, MEDIUM_M8));
    }

    #[test]
    fn recognizes_inquiry_and_friendly_names_without_guessing_from_digits() {
        for (model, expected) in [
            ("Ultrium 5-SCSI", Some(5)),
            ("HH LTO Gen 6", Some(6)),
            ("ULTRIUM-HH7", Some(7)),
            ("ULT3580-TD8", Some(8)),
            ("lto9", Some(9)),
            ("ULT3580-TDA", Some(10)),
            ("LTO-10", Some(10)),
            ("Ultrium 6250", None),
            ("LTO-11", None),
            ("LTO-8 / LTO-9", None),
        ] {
            assert_eq!(
                Drive::from_model(String::new(), "", model)
                    .unwrap()
                    .generation,
                expected,
                "{model}"
            );
        }
        for other in ["DLT 8000", "DAT 72", "ALTO 6", "TS1150", ""] {
            assert!(Drive::from_model(String::new(), "", other).is_none());
        }
    }
}
