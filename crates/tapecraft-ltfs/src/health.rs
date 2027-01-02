//! SNIA LTFS 2.5.1, Tables C.2 and C.5. Project supplied observations for one medium.
//! Never derive these virtual attributes from a stored index or image size.

use serde::Serialize;
use std::collections::BTreeMap;

/// Optional C.2 control for a caller with an explicit, authorized diagnostic
/// request. Never dispatch names found in XML. A matching write triggers
/// exactly one capture regardless of its bytes. Neither a destination nor
/// any other device parameter comes from the value. None means unhandled.
pub fn write_drive_control<E>(
    key: &str,
    _value: &[u8],
    capture_dump: impl FnOnce() -> Result<(), E>,
) -> Option<Result<(), E>> {
    (key == "ltfs.driveCaptureDump").then(capture_dump)
}

/// A separate latch per loaded medium. No observation yet means UNKNOWN.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StorageAlerts(Option<u64>);

impl StorageAlerts {
    /// Merge a successful TapeAlert read, even when the drive reports zero.
    pub fn observe(&mut self, flags: u64) {
        self.0 = Some(self.0.unwrap_or_default() | flags);
    }

    /// Model a write to the virtual attribute. A mask cannot create a reading.
    pub fn clear(&mut self, mask: u64) {
        if let Some(flags) = &mut self.0 {
            *flags &= !mask;
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct PartitionCapacity {
    pub available_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// Lifetime totals in one direction, after compression. If either component
/// is unavailable, leave the corresponding MediaHealth observation absent.
#[derive(Debug, Clone, Copy)]
pub struct Transferred {
    pub data_bytes: u64,
    pub filemark_bytes: u64,
}

impl Transferred {
    fn megabytes(self) -> u64 {
        // C.5 says MB for traffic. Use decimal MB and round once after adding
        // the marks. Even two u64 maxima fit back into u64 after division.
        let bytes = u128::from(self.data_bytes) + u128::from(self.filemark_bytes);
        bytes.div_ceil(1_000_000) as u64
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Errors {
    pub permanent: Option<u64>,
    pub previous_load_permanent: Option<u64>,
    pub recovered: Option<u64>,
}

/// None means the device cannot supply this observation. Counters are for
/// the medium's lifetime unless explicitly scoped to the previous load.
#[derive(Debug, Default)]
pub struct MediaHealth {
    pub index: PartitionCapacity,
    pub data: PartitionCapacity,
    pub beginning_passes: Option<u64>,
    pub middle_passes: Option<u64>,
    pub loads: Option<u64>,
    pub datasets_read: Option<u64>,
    pub datasets_written: Option<u64>,
    pub read: Option<Transferred>,
    pub written: Option<Transferred>,
    pub read_errors: Errors,
    pub write_errors: Errors,
    /// Zero is a reported unknown condition. One is best and 255 is worst.
    pub efficiency: Option<u8>,
    pub encrypted: Option<bool>,
    pub alerts: StorageAlerts,
}

/// Numeric values include the entire u64 range and the signed sentinel -1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum MediaValue {
    Number(i128),
    Boolean(bool),
    Text(&'static str),
}

impl MediaHealth {
    /// Omit unreported capacities and encryption, which have no C.5 sentinel.
    /// The caller can serialize the projection without storing it in XML.
    pub fn attributes(&self) -> BTreeMap<&'static str, MediaValue> {
        use MediaValue::{Boolean, Number, Text};

        let mut values = BTreeMap::new();
        for (key, bytes) in [
            (
                "ltfs.mediaDataPartitionAvailableSpace",
                self.data.available_bytes,
            ),
            (
                "ltfs.mediaDataPartitionTotalCapacity",
                self.data.total_bytes,
            ),
            (
                "ltfs.mediaIndexPartitionAvailableSpace",
                self.index.available_bytes,
            ),
            (
                "ltfs.mediaIndexPartitionTotalCapacity",
                self.index.total_bytes,
            ),
        ] {
            if let Some(bytes) = bytes {
                values.insert(key, Number(i128::from(bytes / 1_048_576)));
            }
        }
        for (key, count) in [
            ("ltfs.mediaBeginningMediumPasses", self.beginning_passes),
            ("ltfs.mediaMiddleMediumPasses", self.middle_passes),
            ("ltfs.mediaLoads", self.loads),
            ("ltfs.mediaDatasetsRead", self.datasets_read),
            ("ltfs.mediaDatasetsWritten", self.datasets_written),
            ("ltfs.mediaMBRead", self.read.map(Transferred::megabytes)),
            (
                "ltfs.mediaMBWritten",
                self.written.map(Transferred::megabytes),
            ),
            ("ltfs.mediaEfficiency", self.efficiency.map(u64::from)),
            ("ltfs.mediaPermanentReadErrors", self.read_errors.permanent),
            (
                "ltfs.mediaPermanentWriteErrors",
                self.write_errors.permanent,
            ),
            (
                "ltfs.mediaPreviousPermanentReadErrors",
                self.read_errors.previous_load_permanent,
            ),
            (
                "ltfs.mediaPreviousPermanentWriteErrors",
                self.write_errors.previous_load_permanent,
            ),
            ("ltfs.mediaRecoveredReadErrors", self.read_errors.recovered),
            (
                "ltfs.mediaRecoveredWriteErrors",
                self.write_errors.recovered,
            ),
        ] {
            values.insert(key, Number(count.map_or(-1, i128::from)));
        }
        if let Some(encrypted) = self.encrypted {
            values.insert("ltfs.mediaEncrypted", Boolean(encrypted));
        }
        values.insert(
            "ltfs.mediaStorageAlert",
            self.alerts
                .0
                .map_or(Text("UNKNOWN"), |bits| Number(i128::from(bits))),
        );
        values
    }
}

#[cfg(test)]
mod tests {
    use super::MediaValue::{Boolean, Number, Text};
    use super::*;

    #[test]
    fn drive_dump_requires_an_explicit_write_and_propagates_failure() {
        let mut captures = 0;
        let mut write = |name: &str, value: &[u8]| {
            write_drive_control(name, value, || {
                captures += 1;
                if captures == 1 { Ok(()) } else { Err("busy") }
            })
        };
        for key in [
            "ltfs.driveCaptureDump.extra",
            "ltfs.driveEncryptionState",
            "driveCaptureDump",
        ] {
            assert_eq!(write(key, b"ltfs.driveCaptureDump"), None);
        }
        assert_eq!(write("ltfs.driveCaptureDump", b""), Some(Ok(())));
        assert_eq!(
            write("ltfs.driveCaptureDump", &[0xff, 0]),
            Some(Err("busy"))
        );
        assert_eq!(captures, 2);
    }

    #[test]
    fn partition_capacity_reports_independent_whole_mib() {
        let values = MediaHealth {
            index: PartitionCapacity {
                available_bytes: Some(1_048_575),
                total_bytes: Some(1_048_576),
            },
            data: PartitionCapacity {
                available_bytes: Some(2 * 1_048_576),
                total_bytes: Some(3 * 1_048_576),
            },
            encrypted: Some(false),
            ..MediaHealth::default()
        }
        .attributes();
        assert_eq!(values.len(), 20);
        assert_eq!(values["ltfs.mediaIndexPartitionAvailableSpace"], Number(0));
        assert_eq!(values["ltfs.mediaIndexPartitionTotalCapacity"], Number(1));
        assert_eq!(values["ltfs.mediaDataPartitionAvailableSpace"], Number(2));
        assert_eq!(values["ltfs.mediaDataPartitionTotalCapacity"], Number(3));
    }

    #[test]
    fn usage_separates_unavailable_from_zero() {
        let missing = MediaHealth::default().attributes();
        assert_eq!(missing.len(), 15);
        for (key, value) in missing {
            assert_eq!(
                value,
                if key == "ltfs.mediaStorageAlert" {
                    Text("UNKNOWN")
                } else {
                    Number(-1)
                }
            );
        }
        let values = MediaHealth {
            beginning_passes: Some(0),
            middle_passes: Some(3),
            loads: Some(4),
            datasets_read: Some(u64::MAX),
            ..MediaHealth::default()
        }
        .attributes();
        assert_eq!(values["ltfs.mediaBeginningMediumPasses"], Number(0));
        assert_eq!(values["ltfs.mediaMiddleMediumPasses"], Number(3));
        assert_eq!(values["ltfs.mediaLoads"], Number(4));
        assert_eq!(
            values["ltfs.mediaDatasetsRead"],
            Number(i128::from(u64::MAX))
        );
        assert_eq!(values["ltfs.mediaDatasetsWritten"], Number(-1));
        assert!(!values.contains_key("ltfs.mediaDataPartitionTotalCapacity"));
    }

    #[test]
    fn traffic_rounds_after_including_filemarks() {
        let values = MediaHealth {
            read: Some(Transferred {
                data_bytes: 999_999,
                filemark_bytes: 1,
            }),
            written: Some(Transferred {
                data_bytes: 1_000_000,
                filemark_bytes: 1,
            }),
            ..MediaHealth::default()
        }
        .attributes();
        assert_eq!(values["ltfs.mediaMBRead"], Number(1));
        assert_eq!(values["ltfs.mediaMBWritten"], Number(2));
        assert_eq!(
            Transferred {
                data_bytes: 0,
                filemark_bytes: 0
            }
            .megabytes(),
            0
        );
        assert_eq!(
            Transferred {
                data_bytes: u64::MAX,
                filemark_bytes: u64::MAX
            }
            .megabytes(),
            36_893_488_147_420
        );
    }

    #[test]
    fn condition_and_alerts_preserve_unknowns_and_latched_bits() {
        let mut health = MediaHealth::default();
        health.alerts.clear(u64::MAX);
        let missing = health.attributes();
        assert_eq!(missing["ltfs.mediaEfficiency"], Number(-1));
        assert_eq!(missing["ltfs.mediaStorageAlert"], Text("UNKNOWN"));
        assert!(!missing.contains_key("ltfs.mediaEncrypted"));
        for rating in [0, 1, 255] {
            health.efficiency = Some(rating);
            assert_eq!(
                health.attributes()["ltfs.mediaEfficiency"],
                Number(i128::from(rating))
            );
        }
        for encrypted in [false, true] {
            health.encrypted = Some(encrypted);
            assert_eq!(
                health.attributes()["ltfs.mediaEncrypted"],
                Boolean(encrypted)
            );
        }
        health.alerts.observe(1 << 63);
        health.alerts.observe(3);
        health.alerts.observe(0);
        for _ in 0..2 {
            assert_eq!(
                health.attributes()["ltfs.mediaStorageAlert"],
                Number((1 << 63) | 3)
            );
        }
        health.alerts.clear(5);
        assert_eq!(
            health.attributes()["ltfs.mediaStorageAlert"],
            Number((1 << 63) | 2)
        );
        health.alerts.clear(u64::MAX);
        assert_eq!(health.attributes()["ltfs.mediaStorageAlert"], Number(0));
    }

    #[test]
    fn errors_separate_direction_scope_and_recovery() {
        let values = MediaHealth {
            read_errors: Errors {
                permanent: Some(7),
                previous_load_permanent: Some(2),
                recovered: None,
            },
            write_errors: Errors {
                permanent: Some(9),
                previous_load_permanent: Some(0),
                recovered: Some(12),
            },
            ..MediaHealth::default()
        }
        .attributes();
        assert_eq!(values["ltfs.mediaPermanentReadErrors"], Number(7));
        assert_eq!(values["ltfs.mediaPermanentWriteErrors"], Number(9));
        assert_eq!(values["ltfs.mediaPreviousPermanentReadErrors"], Number(2));
        assert_eq!(values["ltfs.mediaPreviousPermanentWriteErrors"], Number(0));
        assert_eq!(values["ltfs.mediaRecoveredReadErrors"], Number(-1));
        assert_eq!(values["ltfs.mediaRecoveredWriteErrors"], Number(12));
    }
}
