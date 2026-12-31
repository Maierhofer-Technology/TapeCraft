//! SNIA LTFS 2.5.1 §§10.1 and 10.3. Audit a single observed refresh.
//! Inputs are supplied by the caller. No I/O, authorization or inference
//! of consistency from the cache. Lifetime VCR uniqueness is a device property.

use super::{Identity, Problem, Vci, check_uuid, usable_vcr};

/// Each event requires a new medium-wide VCR. Only formatting may replace
/// the LTFS volume identity within one physical load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    FirstWriteOnMount,
    FirstWriteAfterVcrRead,
    Overwrite,
    Format,
}

/// Independently verified final Index Construct on a complete partition.
#[derive(Clone, Copy, Debug)]
pub struct Tail {
    pub generation: u64,
    pub block: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Refresh<'a> {
    pub change: Change,
    pub before: Identity<'a>,
    /// The VCR returned after the flush, with the highest complete generation.
    pub sampled: Identity<'a>,
    /// Nonzero event ordinals in this load. Include *all* logical object
    /// writes through readback in last_write, including intervening marks.
    pub last_write: u64,
    pub flush_complete: u64,
    pub vcr_read: u64,
    pub first_vci_write: u64,
    /// None means an unfinished partition, never a guess from an old VCI.
    pub index: Option<Tail>,
    pub data: Option<Tail>,
}

impl Refresh<'_> {
    /// Check the reacquired identity and readback of exactly the VCI updates
    /// issued in this transaction. An untouched stale attribute is omitted.
    pub fn check(
        &self,
        current: Identity<'_>,
        index_update: Option<&[u8]>,
        data_update: Option<&[u8]>,
    ) -> Result<(), Problem> {
        let before = self.before;
        let sample = self.sampled;
        check_uuid(sample.volume_uuid)?;
        if sample.drive.trim().is_empty()
            || sample.load_epoch == 0
            || before.drive != sample.drive
            || before.load_epoch != sample.load_epoch
            || (self.change != Change::Format
                && !before.volume_uuid.eq_ignore_ascii_case(sample.volume_uuid))
            || current.drive != sample.drive
            || current.load_epoch != sample.load_epoch
            || !current.volume_uuid.eq_ignore_ascii_case(sample.volume_uuid)
            || current.generation != sample.generation
            || current.vcr != sample.vcr
        {
            return Err(Problem::Changed);
        }
        if self.last_write == 0
            || self.last_write >= self.flush_complete
            || self.flush_complete >= self.vcr_read
            || self.vcr_read >= self.first_vci_write
        {
            return Err(Problem::RecoveryRequired);
        }
        // VCRs are opaque. A numerically smaller replacement can be valid.
        // An unknown pre-format VCR is never evidence that a tape was blank.
        let unknown_before_format = self.change == Change::Format
            && (1..=255).contains(&before.vcr.len())
            && before.vcr.iter().all(|&b| b == 0);
        if !usable_vcr(sample.vcr)
            || sample.vcr == before.vcr
            || (!usable_vcr(before.vcr) && !unknown_before_format)
        {
            return Err(Problem::InvalidChangeReference);
        }
        let mut latest = None;
        for (tail, update) in [(self.index, index_update), (self.data, data_update)] {
            let (tail, bytes) = match (tail, update) {
                (Some(tail), Some(bytes)) => (tail, bytes),
                (None, None) => continue,
                _ => return Err(Problem::ConflictingMemory),
            };
            let record = Vci::decode(bytes)?;
            if record.vcr != sample.vcr
                || !record.volume_uuid.eq_ignore_ascii_case(sample.volume_uuid)
                || record.generation != tail.generation
                || record.block != tail.block
            {
                return Err(Problem::ConflictingMemory);
            }
            latest = latest.max(Some(tail.generation));
        }
        if latest != Some(sample.generation) {
            return Err(Problem::InvalidLocation);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coherency::{Cache, assess_cache};

    const AFTER: Identity<'static> = Identity {
        drive: "drive",
        load_epoch: 7,
        volume_uuid: "ab421f81-4713-4f3e-a788-0d01748e627b",
        generation: 4,
        vcr: &[0, 7],
    };
    const IP: Tail = Tail {
        generation: 4,
        block: 22,
    };
    const DP: Tail = Tail {
        generation: 3,
        block: 110,
    };
    const UPDATE: Refresh<'static> = Refresh {
        change: Change::FirstWriteAfterVcrRead,
        before: Identity {
            generation: 3,
            vcr: &[1, 2],
            ..AFTER
        },
        sampled: AFTER,
        last_write: 10,
        flush_complete: 11,
        vcr_read: 12,
        first_vci_write: 13,
        index: Some(IP),
        data: Some(DP),
    };

    fn encoded(tail: Tail, identity: Identity<'_>) -> Vec<u8> {
        Vci {
            volume_uuid: identity.volume_uuid,
            vcr: identity.vcr,
            generation: tail.generation,
            block: tail.block,
        }
        .encode()
        .unwrap()
    }

    #[test]
    fn a_changed_vcr_requires_same_load_and_post_flush_sampling() {
        let ip = encoded(IP, AFTER);
        let dp = encoded(DP, AFTER);
        let check = |r: Refresh<'_>, id: Identity<'_>| r.check(id, Some(&ip), Some(&dp));
        for change in [
            Change::FirstWriteOnMount,
            Change::FirstWriteAfterVcrRead,
            Change::Overwrite,
            Change::Format,
        ] {
            let mut r = Refresh { change, ..UPDATE };
            assert_eq!(check(r, AFTER), Ok(()));
            r.before.vcr = AFTER.vcr;
            assert_eq!(check(r, AFTER), Err(Problem::InvalidChangeReference));
        }
        for vcr in [&[][..], &[0, 0], &[255, 255]] {
            let sampled = Identity { vcr, ..AFTER };
            assert_eq!(
                check(Refresh { sampled, ..UPDATE }, sampled),
                Err(Problem::InvalidChangeReference)
            );
        }
        for r in [
            Refresh {
                flush_complete: 0,
                ..UPDATE
            },
            Refresh {
                vcr_read: 10,
                ..UPDATE
            },
            Refresh {
                first_vci_write: 12,
                ..UPDATE
            },
            Refresh {
                last_write: 14,
                ..UPDATE
            },
        ] {
            assert_eq!(check(r, AFTER), Err(Problem::RecoveryRequired));
        }
        for changed in [
            Identity {
                drive: "other",
                ..AFTER
            },
            Identity {
                load_epoch: 8,
                ..AFTER
            },
            Identity {
                vcr: &[0, 8],
                ..AFTER
            },
            Identity {
                volume_uuid: "ab421f81-4713-4f3e-a788-0d01748e627c",
                ..AFTER
            },
        ] {
            assert_eq!(check(UPDATE, changed), Err(Problem::Changed));
        }
        let mut r = UPDATE;
        r.before.vcr = &[0, 0];
        assert_eq!(check(r, AFTER), Err(Problem::InvalidChangeReference));
        r.before.volume_uuid = "";
        assert_eq!(check(r, AFTER), Err(Problem::Changed));
        r.change = Change::Format;
        assert_eq!(check(r, AFTER), Ok(()));
        r.before.load_epoch += 1;
        assert_eq!(check(r, AFTER), Err(Problem::Changed));
    }

    #[test]
    fn refresh_checks_every_complete_partition_and_skips_an_open_tail() {
        let ip = encoded(IP, AFTER);
        let dp = encoded(DP, AFTER);
        let stale = encoded(DP, UPDATE.before);
        let check = |r: Refresh<'_>, dp: Option<&[u8]>| r.check(AFTER, Some(&ip), dp);
        assert_eq!(check(UPDATE, Some(&dp)), Ok(()));
        for incorrect in [
            None,
            Some(&ip[..]),
            Some(&stale),
            Some(&encoded(
                Tail {
                    block: DP.block + 1,
                    ..DP
                },
                AFTER,
            )),
            Some(&encoded(
                Tail {
                    generation: 4,
                    ..DP
                },
                AFTER,
            )),
        ] {
            assert_eq!(check(UPDATE, incorrect), Err(Problem::ConflictingMemory));
        }
        let open = Refresh {
            data: None,
            ..UPDATE
        };
        assert_eq!(check(open, None), Ok(()));
        assert_eq!(check(open, Some(&dp)), Err(Problem::ConflictingMemory));
        assert_eq!(
            assess_cache(AFTER.volume_uuid, AFTER.vcr, Some(&ip), Some(&stale)),
            Cache::ScanBoth
        );
        assert_eq!(
            Refresh {
                index: None,
                ..open
            }
            .check(AFTER, None, None),
            Err(Problem::InvalidLocation)
        );
    }
}
