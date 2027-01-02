//! Offline LTFS coherency and append preflight. No transport or authorization.
//!
//! SNIA LTFS 2.5.1 §§9.2.4, 9.2.19, 10 and Tables 17–22. IBM GA32-0928-05
//! §§6.5.2.2.1, 6.5.2.2.6 and Table 317. All slices are attribute *values*,
//! excluding SCSI framing. Read-only inspection never requires good MAM.
//! TapeCraft applies a narrower safety policy to a proposed append.

pub mod host;
pub mod memory;
pub mod protection;
pub mod refresh;

const CLIENT_BYTES: usize = 43;
const MIB: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Problem {
    InvalidUuid,
    InvalidChangeReference,
    InvalidLocation,
    InvalidCoherencyRecord,
    InvalidHostFields,
    InvalidLock,
    RecoveryRequired,
    NotExclusive,
    WrongMedium,
    Protected,
    Changed,
    ConflictingMemory,
    InvalidBudget,
    InsufficientMemory,
    UnknownCapacity,
    IndexPartitionFull,
    DataPartitionFull,
}

fn check_uuid(uuid: &str) -> Result<(), Problem> {
    if uuid.len() == 36
        && uuid != "00000000-0000-0000-0000-000000000000"
        && uuid.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    {
        Ok(())
    } else {
        Err(Problem::InvalidUuid)
    }
}

/// §10.1. Zero is also used for unknown. It never proves a blank cartridge.
/// Compare VCRs as opaque bytes, never as ordered counters.
pub fn usable_vcr(value: &[u8]) -> bool {
    (1..=255).contains(&value.len())
        && value.iter().any(|&b| b != 0)
        && value.iter().any(|&b| b != 0xff)
}

/// A single partition's Volume Coherency Information. The transport must
/// supply the partition context separately. The block addresses the first
/// XML record, not its preceding file mark.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vci<'a> {
    pub vcr: &'a [u8],
    pub generation: u64,
    pub block: u64,
    pub volume_uuid: &'a str,
}

impl<'a> Vci<'a> {
    fn check(&self) -> Result<(), Problem> {
        check_uuid(self.volume_uuid)?;
        if !usable_vcr(self.vcr) {
            return Err(Problem::InvalidChangeReference);
        }
        if self.generation == 0 || self.block < 5 {
            return Err(Problem::InvalidLocation);
        }
        Ok(())
    }

    /// The length of an opaque VCR occupies one byte. Only ACSI version
    /// one is supported. A future record requires verification from indexes.
    pub fn decode(value: &'a [u8]) -> Result<Self, Problem> {
        let invalid = Problem::InvalidCoherencyRecord;
        let (&len, rest) = value.split_first().ok_or(invalid)?;
        let (vcr, fixed) = rest.split_at_checked(len as usize).ok_or(invalid)?;
        if fixed.len() != 18 + CLIENT_BYTES || fixed[16..18] != (CLIENT_BYTES as u16).to_be_bytes()
        {
            return Err(invalid);
        }
        let client = &fixed[18..];
        if &client[..5] != b"LTFS\0" || client[41..] != [0, 1] {
            return Err(invalid);
        }
        let decoded = Self {
            vcr,
            generation: u64::from_be_bytes(fixed[..8].try_into().map_err(|_| invalid)?),
            block: u64::from_be_bytes(fixed[8..16].try_into().map_err(|_| invalid)?),
            volume_uuid: std::str::from_utf8(&client[5..41]).map_err(|_| invalid)?,
        };
        decoded.check()?;
        Ok(decoded)
    }

    /// For a complete partition only. Sample the device VCR after flushing
    /// all records and marks and before further writes. Refresh every complete
    /// partition with that same VCR. This function only builds bytes.
    pub fn encode(&self) -> Result<Vec<u8>, Problem> {
        self.check()?;
        let mut bytes = Vec::with_capacity(19 + self.vcr.len() + CLIENT_BYTES);
        bytes.push(self.vcr.len() as u8);
        bytes.extend(self.vcr);
        bytes.extend(self.generation.to_be_bytes());
        bytes.extend(self.block.to_be_bytes());
        bytes.extend((CLIENT_BYTES as u16).to_be_bytes());
        bytes.extend(b"LTFS\0");
        bytes.extend(self.volume_uuid.as_bytes());
        bytes.extend([0, 1]);
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cache<'a> {
    /// An optional read optimization only. Still check identity, index
    /// type, generation and self-pointer at the indicated position.
    Current { index: Vci<'a>, data: Vci<'a> },
    /// Missing, stale, unsupported or malformed. Inspect both partitions.
    ScanBoth,
    /// An apparently current cache belongs to another volume.
    Conflict,
}

/// §10.3. Never infer a consistent volume using just one current partition.
pub fn assess_cache<'a>(
    volume_uuid: &str,
    current_vcr: &[u8],
    index_value: Option<&'a [u8]>,
    data_value: Option<&'a [u8]>,
) -> Cache<'a> {
    if check_uuid(volume_uuid).is_err() || !usable_vcr(current_vcr) {
        return Cache::ScanBoth;
    }
    let current = |bytes| Vci::decode(bytes).ok().filter(|v| v.vcr == current_vcr);
    let index = index_value.and_then(current);
    let data = data_value.and_then(current);
    if [index, data]
        .into_iter()
        .flatten()
        .any(|v| !v.volume_uuid.eq_ignore_ascii_case(volume_uuid))
    {
        return Cache::Conflict;
    }
    match (index, data) {
        (Some(index), Some(data)) => Cache::Current { index, data },
        _ => Cache::ScanBoth,
    }
}

/// §10.4. Check the four mandatory ASCII fields read back after a fresh
/// format with MAM support. This check is not a condition for mounting.
/// The partition number here is physical zero, even if it is the DP.
pub fn check_formatter(
    physical_partition: u8,
    fields: &[(u16, &[u8])],
    vendor: &str,
    product_version: &str,
) -> Result<(), Problem> {
    let invalid = Problem::InvalidHostFields;
    if physical_partition != 0
        || fields.len() > 256
        || !vendor.is_ascii()
        || !product_version.is_ascii()
    {
        return Err(invalid);
    }
    let ascii = |key, width| {
        let mut found = fields.iter().filter(|(k, _)| *k == key);
        let (_, value) = found.next().ok_or(invalid)?;
        if found.next().is_some()
            || value.len() != width
            || !value.iter().all(|b| (32..=126).contains(b))
        {
            return Err(invalid);
        }
        Ok(*value)
    };
    let company = ascii(0x0800, 8)?;
    let name = ascii(0x0801, 32)?;
    let version = ascii(0x0802, 8)?;
    let format = ascii(0x080b, 16)?;
    if vendor.trim().is_empty()
        || product_version.trim().is_empty()
        || company.trim_ascii_end() != vendor.as_bytes()[..vendor.len().min(8)].trim_ascii_end()
        || !name.starts_with(b"LTFS ")
        || version.trim_ascii_end() != product_version.as_bytes()
        || format.trim_ascii_end() != crate::standard::VERSION.as_bytes()
    {
        return Err(invalid);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Advisory {
    Unlocked,
    Locked,
    Permanent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteError {
    Unspecified,
    Data,
    Index,
    Both,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protection {
    Advisory(Advisory),
    Failure(WriteError),
}

/// §10.5. Attribute 1623h belongs to the index partition. A permanent
/// write error takes precedence over XML. Value 2 is the legacy signal.
pub fn mam_lock(value: &[u8]) -> Result<Protection, Problem> {
    use Protection::{Advisory as Lock, Failure};
    Ok(match value {
        [0] => Lock(Advisory::Unlocked),
        [1] => Lock(Advisory::Locked),
        [2] => Failure(WriteError::Unspecified),
        [3] => Lock(Advisory::Permanent),
        [4] => Failure(WriteError::Data),
        [5] => Failure(WriteError::Index),
        [6] => Failure(WriteError::Both),
        _ => return Err(Problem::InvalidLock),
    })
}

/// For a validated XML index, an absent lock element means Unlocked.
/// Without a trusted index, an ordinary MAM value cannot clear protection.
pub fn effective_lock(xml: Option<Advisory>, memory: Option<&[u8]>) -> Result<Protection, Problem> {
    if let Some(lock @ Protection::Failure(_)) = memory.map(mam_lock).transpose()? {
        return Ok(lock);
    }
    xml.map(Protection::Advisory)
        .ok_or(Problem::RecoveryRequired)
}

/// Native capacity of one partition. Compression gains never increase the
/// budget. Use a fresh measurement at the verified append point.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capacity {
    pub remaining_mib: u64,
    pub maximum_mib: u64,
}

impl Capacity {
    fn available(self) -> Result<u64, Problem> {
        if self.maximum_mib == 0
            || self.remaining_mib > self.maximum_mib
            || self.maximum_mib.checked_mul(MIB).is_none()
        {
            return Err(Problem::UnknownCapacity);
        }
        Ok(self.remaining_mib * MIB)
    }
}

/// Byte bounds supplied by the layout planner for one proposed append.
/// Both reserves must include marks, framing, rounding and the applicable
/// transport safety margin. Do not count overwritten blocks as free space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budget {
    pub payload_bytes: u64,
    pub dp_index_bytes: u64,
    pub ip_index_bytes: u64,
    pub data_reserve_bytes: u64,
    pub index_reserve_bytes: u64,
}

impl Budget {
    pub fn check(self, index: Capacity, data: Capacity) -> Result<(), Problem> {
        if self.dp_index_bytes == 0
            || self.ip_index_bytes == 0
            || self.data_reserve_bytes == 0
            || self.index_reserve_bytes == 0
        {
            return Err(Problem::InvalidBudget);
        }
        let ip = self
            .ip_index_bytes
            .checked_add(self.index_reserve_bytes)
            .ok_or(Problem::InvalidBudget)?;
        let dp = self
            .payload_bytes
            .checked_add(self.dp_index_bytes)
            .and_then(|n| n.checked_add(self.data_reserve_bytes))
            .ok_or(Problem::InvalidBudget)?;
        if ip > index.available()? {
            return Err(Problem::IndexPartitionFull);
        }
        if dp > data.available()? {
            return Err(Problem::DataPartitionFull);
        }
        Ok(())
    }
}

/// Identity captured for review and independently reacquired before append.
/// load_epoch is a nonzero, transport-owned medium-change token for this drive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity<'a> {
    pub drive: &'a str,
    pub load_epoch: u64,
    pub volume_uuid: &'a str,
    pub generation: u64,
    pub vcr: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Medium {
    Rewritable,
    Worm,
    Cleaning,
    Unknown,
}

/// The caller must establish these observations independently. A cached
/// VCI pair, a label, or a previous session never proves complete tails.
#[derive(Clone, Copy, Debug)]
pub struct Evidence<'a> {
    pub current: Identity<'a>,
    pub exclusive: bool,
    pub medium: Medium,
    /// Aggregate physical, persistent and permanent device write protection.
    pub write_protected: Option<bool>,
    /// Both partitions were fully checked, with matching final Full indexes,
    /// valid self and back pointers, and known end positions in this session.
    pub consistent_full_pair: bool,
    pub index_block: u64,
    pub data_block: u64,
    pub index_lock: Option<Advisory>,
    pub mam_lock: Option<&'a [u8]>,
    pub index_vci: Option<&'a [u8]>,
    pub data_vci: Option<&'a [u8]>,
    pub index_capacity: Option<Capacity>,
    pub data_capacity: Option<Capacity>,
}

/// A conservative offline check for an ordinary append. It grants no
/// authority and performs no recovery. Any interruption invalidates the
/// observations. Require a fresh scan and separate consent before changes.
pub fn check_append(
    reviewed: Identity<'_>,
    live: &Evidence<'_>,
    budget: Budget,
) -> Result<(), Problem> {
    if !live.exclusive {
        return Err(Problem::NotExclusive);
    }
    if live.medium != Medium::Rewritable {
        return Err(Problem::WrongMedium);
    }
    if live.write_protected != Some(false) {
        return Err(Problem::Protected);
    }
    let now = live.current;
    check_uuid(now.volume_uuid)?;
    if !usable_vcr(now.vcr) {
        return Err(Problem::InvalidChangeReference);
    }
    if now.drive.trim().is_empty()
        || now.load_epoch == 0
        || now.drive != reviewed.drive
        || now.load_epoch != reviewed.load_epoch
        || !now.volume_uuid.eq_ignore_ascii_case(reviewed.volume_uuid)
        || now.generation != reviewed.generation
        || now.vcr != reviewed.vcr
    {
        return Err(Problem::Changed);
    }
    if !live.consistent_full_pair
        || live.index_block < 5
        || live.data_block < 5
        || matches!(now.generation, 0 | u64::MAX)
    {
        return Err(Problem::RecoveryRequired);
    }
    match effective_lock(live.index_lock, live.mam_lock)? {
        Protection::Failure(_) => return Err(Problem::RecoveryRequired),
        Protection::Advisory(Advisory::Unlocked) => (),
        _ => return Err(Problem::Protected),
    }
    // A conflicting user lock does not override the XML state on read,
    // but we refuse to append until an operator resolves the discrepancy.
    if live.mam_lock.is_some_and(|lock| lock != [0]) {
        return Err(Problem::ConflictingMemory);
    }
    // Absence or a stale hint is harmless after a verified scan. Even a
    // single current hint that contradicts a verified tail blocks mutation.
    for (value, block) in [
        (live.index_vci, live.index_block),
        (live.data_vci, live.data_block),
    ] {
        if let Some(value) = value {
            let vci = Vci::decode(value)?;
            if !vci.volume_uuid.eq_ignore_ascii_case(now.volume_uuid)
                || (vci.vcr == now.vcr && (vci.generation != now.generation || vci.block != block))
            {
                return Err(Problem::ConflictingMemory);
            }
        }
    }
    budget.check(
        live.index_capacity.ok_or(Problem::UnknownCapacity)?,
        live.data_capacity.ok_or(Problem::UnknownCapacity)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const UUID: &str = "ab421f81-4713-4f3e-a788-0d01748e627b";
    const OTHER: &str = "ab421f81-4713-4f3e-a788-0d01748e627c";
    const VCR: &[u8] = &[0, 0x11, 0x22, 0x33];
    const VCI: Vci<'static> = Vci {
        vcr: VCR,
        generation: 3,
        block: 5,
        volume_uuid: UUID,
    };
    const ID: Identity<'static> = Identity {
        drive: "drive-1",
        load_epoch: 7,
        volume_uuid: UUID,
        generation: 3,
        vcr: VCR,
    };
    const SPACE: Capacity = Capacity {
        remaining_mib: 1,
        maximum_mib: 2,
    };
    const COST: Budget = Budget {
        payload_bytes: 4096,
        dp_index_bytes: 2048,
        ip_index_bytes: 3072,
        data_reserve_bytes: 1024,
        index_reserve_bytes: 1024,
    };
    const LIVE: Evidence<'static> = Evidence {
        current: ID,
        exclusive: true,
        medium: Medium::Rewritable,
        write_protected: Some(false),
        consistent_full_pair: true,
        index_block: 5,
        data_block: 72,
        index_lock: Some(Advisory::Unlocked),
        mam_lock: Some(&[0]),
        index_vci: None,
        data_vci: None,
        index_capacity: Some(SPACE),
        data_capacity: Some(SPACE),
    };

    #[test]
    fn vci_matches_independent_big_endian_vector_and_checks_all_lengths() {
        let vci = Vci {
            generation: 0x0102_0304_0506_0708,
            block: 0x1112_1314_1516_1718,
            ..VCI
        };
        let mut bytes = vec![
            4, 0, 17, 34, 51, 1, 2, 3, 4, 5, 6, 7, 8, 17, 18, 19, 20, 21, 22, 23, 24, 0, 43,
        ];
        bytes.extend(b"LTFS\0ab421f81-4713-4f3e-a788-0d01748e627b\0\x01");
        assert_eq!(vci.encode().unwrap(), bytes);
        assert_eq!(Vci::decode(&bytes).unwrap(), vci);
        for end in 0..bytes.len() {
            assert!(Vci::decode(&bytes[..end]).is_err());
        }
        for i in [0, 21, 22, 23, 27, 28, 64, 65] {
            let mut corrupted = bytes.clone();
            corrupted[i] = 0xff;
            assert!(Vci::decode(&corrupted).is_err());
        }
        bytes.push(0);
        assert!(Vci::decode(&bytes).is_err());
        for vcr in [&[][..], &[0; 4], &[255; 4], &[42; 256]] {
            assert!(!usable_vcr(vcr));
            assert_eq!(
                Vci { vcr, ..VCI }.encode(),
                Err(Problem::InvalidChangeReference)
            );
        }
        for vci in [
            Vci {
                generation: 0,
                ..VCI
            },
            Vci { block: 0, ..VCI },
        ] {
            assert_eq!(vci.encode(), Err(Problem::InvalidLocation));
        }
        let max = Vci {
            vcr: &[42; 255],
            ..VCI
        };
        assert_eq!(Vci::decode(&max.encode().unwrap()).unwrap(), max);
    }

    #[test]
    fn cache_does_not_infer_consistency_from_one_fresh_partition() {
        let ip = VCI.encode().unwrap();
        let data = Vci { block: 72, ..VCI };
        let dp = data.encode().unwrap();
        assert_eq!(
            assess_cache(&UUID.to_ascii_uppercase(), VCR, Some(&ip), Some(&dp)),
            Cache::Current { index: VCI, data }
        );
        let stale = Vci { vcr: &[1], ..VCI }.encode().unwrap();
        for missing in [None, Some(&stale[..]), Some(&[1][..])] {
            assert_eq!(assess_cache(UUID, VCR, Some(&ip), missing), Cache::ScanBoth);
            assert_eq!(assess_cache(UUID, VCR, missing, Some(&dp)), Cache::ScanBoth);
        }
        assert_eq!(
            assess_cache(UUID, &[0; 4], Some(&ip), Some(&dp)),
            Cache::ScanBoth
        );
        assert_eq!(assess_cache(OTHER, VCR, None, Some(&dp)), Cache::Conflict);
    }

    #[test]
    fn formatter_checks_mandatory_fields_on_physical_zero() {
        let fields: [(u16, &[u8]); 4] = [
            (0x0800, b"ExampleV"),
            (0x0801, b"LTFS                            "),
            (0x0802, b"3.0     "),
            (0x080b, b"2.5.0           "),
        ];
        let check = |values: &[(u16, &[u8])]| check_formatter(0, values, "ExampleVendor", "3.0");
        assert_eq!(check(&fields), Ok(()));
        assert!(check_formatter(1, &fields, "ExampleVendor", "3.0").is_err());
        assert!(check(&fields[1..]).is_err());
        let mut duplicate = fields.to_vec();
        duplicate.push(fields[0]);
        assert!(check(&duplicate).is_err());
        for i in 0..fields.len() {
            let mut short = fields;
            short[i].1 = &fields[i].1[1..];
            assert!(check(&short).is_err());
        }
        let mut wrong = fields;
        wrong[3].1 = b"2.5.1           ";
        assert!(check(&wrong).is_err());
        wrong[3] = fields[3];
        wrong[1].1 = b"LTFSX                           ";
        assert!(check(&wrong).is_err());
    }

    #[test]
    fn index_is_authoritative_except_on_permanent_write_error() {
        for locked in [Advisory::Locked, Advisory::Permanent] {
            assert_eq!(
                effective_lock(Some(locked), Some(&[0])),
                Ok(Protection::Advisory(locked))
            );
            let live = Evidence {
                index_lock: Some(locked),
                ..LIVE
            };
            assert_eq!(check_append(ID, &live, COST), Err(Problem::Protected));
        }
        assert_eq!(
            effective_lock(None, Some(&[0])),
            Err(Problem::RecoveryRequired)
        );
        for (code, error) in [
            (2, WriteError::Unspecified),
            (4, WriteError::Data),
            (5, WriteError::Index),
            (6, WriteError::Both),
        ] {
            let raw = [code];
            assert_eq!(
                effective_lock(LIVE.index_lock, Some(&raw)),
                Ok(Protection::Failure(error))
            );
            let live = Evidence {
                mam_lock: Some(&raw),
                ..LIVE
            };
            assert_eq!(
                check_append(ID, &live, COST),
                Err(Problem::RecoveryRequired)
            );
        }
        for reserved in [&[][..], &[0, 1], &[7], &[255]] {
            assert_eq!(mam_lock(reserved), Err(Problem::InvalidLock));
        }
        for code in [1, 3] {
            let raw = [code];
            assert_eq!(
                effective_lock(LIVE.index_lock, Some(&raw)),
                Ok(Protection::Advisory(Advisory::Unlocked))
            );
            assert_eq!(
                check_append(
                    ID,
                    &Evidence {
                        mam_lock: Some(&raw),
                        ..LIVE
                    },
                    COST
                ),
                Err(Problem::ConflictingMemory)
            );
        }
    }

    #[test]
    fn requires_same_load_and_verified_ends_even_with_matching_cache() {
        let ip = VCI.encode().unwrap();
        let dp = Vci { block: 72, ..VCI }.encode().unwrap();
        let mut live = Evidence {
            index_vci: Some(&ip),
            data_vci: Some(&dp),
            ..LIVE
        };
        assert_eq!(check_append(ID, &live, COST), Ok(()));
        live.consistent_full_pair = false;
        assert_eq!(
            check_append(ID, &live, COST),
            Err(Problem::RecoveryRequired)
        );
        live.consistent_full_pair = true;
        live.data_vci = Some(&ip);
        assert_eq!(
            check_append(ID, &live, COST),
            Err(Problem::ConflictingMemory)
        );
        for changed in [
            Identity {
                drive: "drive-2",
                ..ID
            },
            Identity {
                generation: 4,
                ..ID
            },
            Identity {
                volume_uuid: OTHER,
                ..ID
            },
            Identity { vcr: &[1], ..ID },
            Identity {
                load_epoch: 8,
                ..ID
            },
        ] {
            assert_eq!(check_append(changed, &LIVE, COST), Err(Problem::Changed));
        }
        let stale = Vci {
            vcr: &[1],
            generation: 1,
            ..VCI
        }
        .encode()
        .unwrap();
        live.data_vci = Some(&stale);
        assert_eq!(check_append(ID, &live, COST), Ok(()));
        live.consistent_full_pair = false;
        assert_eq!(
            check_append(ID, &live, COST),
            Err(Problem::RecoveryRequired)
        );
    }

    #[test]
    fn refuses_unsafe_or_unknown_write_conditions() {
        assert_eq!(check_append(ID, &LIVE, COST), Ok(()));
        for live in [
            Evidence {
                exclusive: false,
                ..LIVE
            },
            Evidence {
                medium: Medium::Worm,
                ..LIVE
            },
            Evidence {
                medium: Medium::Cleaning,
                ..LIVE
            },
            Evidence {
                medium: Medium::Unknown,
                ..LIVE
            },
            Evidence {
                write_protected: None,
                ..LIVE
            },
            Evidence {
                write_protected: Some(true),
                ..LIVE
            },
            Evidence {
                index_capacity: None,
                ..LIVE
            },
            Evidence {
                data_capacity: None,
                ..LIVE
            },
            Evidence {
                index_lock: None,
                ..LIVE
            },
            Evidence {
                index_block: 0,
                ..LIVE
            },
            Evidence {
                current: Identity { vcr: &[0], ..ID },
                ..LIVE
            },
        ] {
            assert!(check_append(ID, &live, COST).is_err());
        }
    }

    #[test]
    fn budgets_each_partition_in_native_bytes_including_both_full_indexes() {
        let budget = Budget {
            ip_index_bytes: MIB - COST.index_reserve_bytes,
            payload_bytes: MIB - COST.data_reserve_bytes - COST.dp_index_bytes,
            ..COST
        };
        assert_eq!(budget.check(SPACE, SPACE), Ok(()));
        assert_eq!(
            Budget {
                ip_index_bytes: budget.ip_index_bytes + 1,
                ..budget
            }
            .check(SPACE, SPACE),
            Err(Problem::IndexPartitionFull)
        );
        assert_eq!(
            Budget {
                dp_index_bytes: budget.dp_index_bytes + 1,
                ..budget
            }
            .check(SPACE, SPACE),
            Err(Problem::DataPartitionFull)
        );
        for invalid in [
            Budget {
                payload_bytes: u64::MAX,
                ..COST
            },
            Budget {
                index_reserve_bytes: 0,
                ..COST
            },
            Budget {
                ip_index_bytes: u64::MAX,
                ..COST
            },
            Budget {
                dp_index_bytes: 0,
                ..COST
            },
        ] {
            assert_eq!(invalid.check(SPACE, SPACE), Err(Problem::InvalidBudget));
        }
        for invalid in [
            Capacity {
                maximum_mib: u64::MAX,
                ..SPACE
            },
            Capacity {
                remaining_mib: 3,
                ..SPACE
            },
        ] {
            assert_eq!(COST.check(invalid, SPACE), Err(Problem::UnknownCapacity));
        }
    }
}
