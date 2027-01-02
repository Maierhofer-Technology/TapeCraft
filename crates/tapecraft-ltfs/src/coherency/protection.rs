//! SNIA LTFS 2.5.1 §§9.2.4, 10.5 and Annex C.4. The virtual lock word,
//! XML lock and 1623h byte use three different encodings. These operations
//! are metadata projections and proposals only. No transport authority.

use super::memory::{Attribute, lock_attribute, read_lock};
use super::{Advisory, Problem, Protection, WriteError, effective_lock};
use crate::standard::Index;

const LOCKED: u32 = 1;
const PERM_LOCKED: u32 = 2;
const PHYSICAL: u32 = 4;
const PRMWP: u32 = 8;
const PERSWP: u32 = 16;
const PWE: u32 = 32;
const DPPWE: u32 = 64;
const IPPWE: u32 = 128;

/// Supply known observations only. A drive mode known to be unsupported
/// is inactive. An unknown protection state cannot justify a lock edit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriveProtection {
    pub physical: bool,
    pub permanent: bool,
    pub persistent: bool,
}

/// An image has only XML observations. An observed device additionally
/// supplies protection modes and optionally MAM on the physical IP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LockState {
    protection: Protection,
    drive: Option<DriveProtection>,
    mam_partition: Option<u8>,
    conflict: bool,
}

/// Commit the XML change in a new checkpoint before mirroring it to MAM.
/// A lock-only change must leave the tree and all other volume data intact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LockChange {
    pub locked: bool,
    pub permanently_locked: bool,
    pub mirror: Option<Attribute>,
}

impl LockState {
    /// For an already validated index. No inference about a physical device.
    pub fn from_index(index: &Index) -> Self {
        Self {
            protection: Protection::Advisory(Advisory::from_index(index)),
            drive: None,
            mam_partition: None,
            conflict: false,
        }
    }

    /// Pass None only for a device without MAM support. An unreported
    /// attribute on a capable device is distinct from an unreadable one.
    /// On a failed read use from_index for inspection and do not propose edits.
    pub fn observed(
        index: &Index,
        drive: DriveProtection,
        index_partition: Option<u8>,
        fields: &[Attribute],
    ) -> Result<Self, Problem> {
        let raw = match index_partition {
            Some(ip) => read_lock(ip, fields)?,
            None if fields.is_empty() => None,
            None => return Err(Problem::ConflictingMemory),
        };
        let xml = Advisory::from_index(index);
        let protection = effective_lock(Some(xml), raw)?;
        Ok(Self {
            protection,
            drive: Some(drive),
            mam_partition: index_partition,
            conflict: raw.is_some_and(|bytes| bytes != [xml.mam_value()]),
        })
    }

    pub fn bits(self) -> u32 {
        let mut bits = match self.protection {
            Protection::Advisory(Advisory::Unlocked) => 0,
            Protection::Advisory(Advisory::Locked) => LOCKED,
            Protection::Advisory(Advisory::Permanent) => PERM_LOCKED,
            Protection::Failure(error) => {
                LOCKED
                    | match error {
                        WriteError::Unspecified => PWE,
                        WriteError::Data => DPPWE,
                        WriteError::Index => IPPWE,
                        WriteError::Both => DPPWE | IPPWE,
                    }
            }
        };
        if let Some(drive) = self.drive {
            if drive.physical {
                bits |= PHYSICAL;
            }
            if drive.permanent {
                bits |= PRMWP;
            }
            if drive.persistent {
                bits |= PERSWP;
            }
        }
        bits
    }

    /// Ignore attempts to set or clear observed physical and write error
    /// bits. TapeCraft does not change optional device modes PRMWP/PERSWP.
    /// The caller must separately check the target index version and
    /// physical write preconditions. No edit is returned for an unchanged lock.
    pub fn propose(self, requested: u32) -> Result<Option<LockChange>, Problem> {
        let target = match requested & (LOCKED | PERM_LOCKED) {
            0 => Advisory::Unlocked,
            LOCKED => Advisory::Locked,
            PERM_LOCKED => Advisory::Permanent,
            _ => return Err(Problem::InvalidLock),
        };
        if requested > 0xff {
            return Err(Problem::InvalidLock);
        }
        let Protection::Advisory(current) = self.protection else {
            return Err(Problem::RecoveryRequired);
        };
        if self.conflict {
            return Err(Problem::ConflictingMemory);
        }
        if (self.bits() ^ requested) & (PRMWP | PERSWP) != 0 {
            return Err(Problem::Protected);
        }
        if target == current {
            return Ok(None);
        }
        if current == Advisory::Permanent || self.bits() & (PHYSICAL | PRMWP | PERSWP) != 0 {
            return Err(Problem::Protected);
        }
        Ok(Some(LockChange {
            locked: target != Advisory::Unlocked,
            permanently_locked: target == Advisory::Permanent,
            mirror: self.mam_partition.map(|ip| lock_attribute(ip, target)),
        }))
    }
}

impl Advisory {
    fn from_index(index: &Index) -> Self {
        if index.permanently_locked {
            Self::Permanent
        } else if index.locked {
            Self::Locked
        } else {
            Self::Unlocked
        }
    }

    pub(super) fn mam_value(self) -> u8 {
        match self {
            Self::Unlocked => 0,
            Self::Locked => 1,
            Self::Permanent => 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: DriveProtection = DriveProtection {
        physical: false,
        permanent: false,
        persistent: false,
    };

    #[test]
    fn lock_word_combines_independent_controls_and_never_clears_errors() {
        for modes in 0..8 {
            let drive = DriveProtection {
                physical: modes & 1 != 0,
                permanent: modes & 2 != 0,
                persistent: modes & 4 != 0,
            };
            for xml in 0..=2 {
                let index = Index {
                    locked: xml != 0,
                    permanently_locked: xml == 2,
                    ..Index::default()
                };
                assert_eq!(LockState::from_index(&index).bits(), xml);
                for (raw, expected) in [
                    (0, xml),
                    (1, xml),
                    (2, 33),
                    (3, xml),
                    (4, 65),
                    (5, 129),
                    (6, 193),
                ] {
                    let memory = Attribute {
                        partition: 1,
                        id: 0x1623,
                        value: vec![raw],
                    };
                    let state = LockState::observed(&index, drive, Some(1), &[memory]).unwrap();
                    assert_eq!(state.bits(), (modes << 2) | expected);
                    assert_ne!(state.bits() & 3, 3);
                    if expected > 2 {
                        assert_eq!(state.propose(0), Err(Problem::RecoveryRequired));
                        assert_eq!(state.propose(1), Err(Problem::RecoveryRequired));
                    }
                }
            }
        }
        let unlocked = Index::default();
        for drive in [
            DriveProtection {
                physical: true,
                ..CLEAR
            },
            DriveProtection {
                persistent: true,
                ..CLEAR
            },
            DriveProtection {
                permanent: true,
                ..CLEAR
            },
        ] {
            let state = LockState::observed(&unlocked, drive, None, &[]).unwrap();
            assert_eq!(state.propose(1), Err(Problem::Protected));
            assert_eq!(state.propose(1 | state.bits()), Err(Problem::Protected));
        }
    }

    #[test]
    fn lock_only_change_matches_xml_and_ip_mirror() {
        let open = Index::default();
        let state = LockState::observed(&open, CLEAR, Some(1), &[]).unwrap();
        assert_eq!(state.propose(0), Ok(None));
        for reserved in [3, 256, u32::MAX] {
            assert_eq!(state.propose(reserved), Err(Problem::InvalidLock));
        }
        for mode in [8, 16] {
            assert_eq!(state.propose(mode), Err(Problem::Protected));
        }
        // Physical and permanent error flags are read-only even with no
        // physical protection and no write error on the actual volume.
        let stale_bits = 4 | 32 | 64 | 128;
        assert_eq!(state.propose(stale_bits), Ok(None));
        let lock = state.propose(stale_bits | 1).unwrap().unwrap();
        assert!(lock.locked && !lock.permanently_locked);
        let locked = Index {
            locked: lock.locked,
            ..open.clone()
        };
        let memory = [lock.mirror.unwrap()];
        assert_eq!(memory[0].value, [1]);
        let stale = LockState::observed(&open, CLEAR, Some(1), &memory).unwrap();
        assert_eq!(stale.bits(), 0);
        assert_eq!(stale.propose(1), Err(Problem::ConflictingMemory));
        let state = LockState::observed(&locked, CLEAR, Some(1), &memory).unwrap();
        let unlock = state.propose(0).unwrap().unwrap();
        assert!(!unlock.locked && !unlock.permanently_locked);
        assert_eq!(unlock.mirror.unwrap().value, [0]);
        let permanent = state.propose(2).unwrap().unwrap();
        assert!(permanent.locked && permanent.permanently_locked);
        let mirror = permanent.mirror.unwrap();
        assert_eq!(
            (mirror.partition, mirror.id, mirror.value),
            (1, 0x1623, vec![3])
        );
        let index = Index {
            permanently_locked: true,
            ..locked
        };
        assert_eq!(
            LockState::from_index(&index).propose(0),
            Err(Problem::Protected)
        );
        assert_eq!(
            LockState::from_index(&index).propose(1),
            Err(Problem::Protected)
        );
        let image = LockState::from_index(&open);
        assert!(image.propose(2).unwrap().unwrap().mirror.is_none());
    }
}
