//! SNIA LTFS 2.5.1 §§10.4–10.5. Prepare and independently check a fresh
//! format's host and lock fields where MAM is supported. Never use missing
//! attributes to infer a blank medium or as a condition for inspection.

use super::host::{Mirrors, encode_formatter};
use super::{Advisory, Problem, check_uuid, mam_lock};
use crate::standard::Label;

/// Raw value without SCSI framing, scoped to a physical partition number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub partition: u8,
    pub id: u16,
    pub value: Vec<u8>,
}

const LOCK: u16 = 0x1623;

pub(super) fn lock_attribute(partition: u8, advisory: Advisory) -> Attribute {
    Attribute {
        partition,
        id: LOCK,
        value: vec![advisory.mam_value()],
    }
}

/// From a successful observation on this load. Reject duplicate or
/// misdirected lock bytes even when another value appears to be valid.
pub fn read_lock(ip: u8, fields: &[Attribute]) -> Result<Option<&[u8]>, Problem> {
    if ip > 1 || fields.len() > 512 {
        return Err(Problem::InvalidLocation);
    }
    let mut locks = fields.iter().filter(|v| v.id == LOCK);
    let Some(lock) = locks.next() else {
        return Ok(None);
    };
    if lock.partition != ip || locks.next().is_some() {
        return Err(Problem::ConflictingMemory);
    }
    mam_lock(&lock.value)?;
    Ok(Some(&lock.value))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatPlan {
    required: Vec<Attribute>,
    optional: Vec<Attribute>,
    omitted: Vec<u16>,
}

impl FormatPlan {
    /// Use the validated label read from physical partition zero. The
    /// value-byte budget is shared, net of framing and transport overhead.
    /// No mandatory field may be sacrificed for an optional mirror.
    pub fn new(
        partition_zero: &Label,
        vendor: &str,
        product: &str,
        version: &str,
        mirrors: Mirrors<'_>,
        value_bytes: usize,
    ) -> Result<Self, Problem> {
        let label = partition_zero;
        check_uuid(&label.uuid)?;
        if label.index_partition == label.data_partition
            || !label.index_partition.is_ascii_lowercase()
            || !label.data_partition.is_ascii_lowercase()
            || ![label.index_partition, label.data_partition].contains(&label.partition)
        {
            return Err(Problem::InvalidLocation);
        }
        if mirrors
            .medium_uuid
            .is_some_and(|id| !id.eq_ignore_ascii_case(&label.uuid))
        {
            return Err(Problem::ConflictingMemory);
        }
        let ip = u8::from(label.partition != label.index_partition);
        let host = |(id, value)| Attribute {
            partition: 0,
            id,
            value,
        };
        let mut required: Vec<_> = encode_formatter(label, vendor, product, version)?
            .into_iter()
            .map(host)
            .collect();
        required.push(lock_attribute(ip, Advisory::Unlocked));
        let cost = required.iter().map(|f| f.value.len()).sum::<usize>();
        let mut remaining = value_bytes
            .checked_sub(cost)
            .ok_or(Problem::InsufficientMemory)?;
        let mut optional = Vec::new();
        let mut omitted = Vec::new();
        let mut localized = false;
        let mut candidates = mirrors.encode()?;
        // Keep the marker adjacent to the text even for a pool-only label.
        candidates.sort_by_key(|(id, _)| !matches!(*id, 0x0805 | 0x0803 | 0x0808));
        for (id, value) in candidates {
            // Reserve room for at least one complete text with the UTF-8
            // marker. No partial values or text in an undeclared encoding.
            let fits = match id {
                0x0805 => remaining >= value.len() + super::host::TEXT_BYTES,
                0x0803 | 0x0808 => localized && remaining >= value.len(),
                _ => remaining >= value.len(),
            };
            if fits {
                localized |= id == 0x0805;
                remaining -= value.len();
                optional.push(host((id, value)));
            } else {
                omitted.push(id);
            }
        }
        Ok(Self {
            required,
            optional,
            omitted,
        })
    }

    pub fn required(&self) -> &[Attribute] {
        &self.required
    }

    pub fn optional(&self) -> &[Attribute] {
        &self.optional
    }

    pub fn omitted(&self) -> &[u16] {
        &self.omitted
    }

    /// Check all planned fields, independently of response order. Extra
    /// unrequested attributes are ignored. A readback is not a mount test.
    pub fn check_readback(&self, observed: &[Attribute]) -> Result<(), Problem> {
        if observed.len() > 512 {
            return Err(Problem::InvalidHostFields);
        }
        for expected in self.required.iter().chain(&self.optional) {
            let mut matching = observed.iter().filter(|a| a.id == expected.id);
            if matching.next() != Some(expected) || matching.next().is_some() {
                return Err(Problem::ConflictingMemory);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coherency::host::Pool;

    fn label(partition: char) -> Label {
        Label {
            uuid: "5fc5647e-c35b-4867-a798-2b9bf5be5377".into(),
            index_partition: 'm',
            data_partition: 'p',
            partition,
            version: "2.4.0".into(),
            ..Label::default()
        }
    }

    fn plan(label: &Label, budget: usize) -> Result<FormatPlan, Problem> {
        FormatPlan::new(
            label,
            "Company",
            "Writer",
            "1.2",
            Mirrors {
                volume_name: Some("Week 1"),
                barcode: Some("ABC123L8"),
                medium_uuid: Some(&label.uuid),
                ..Mirrors::default()
            },
            budget,
        )
    }

    #[test]
    fn format_reserves_all_required_values_before_optional_mirrors() {
        let label = label('p');
        assert_eq!(plan(&label, 64), Err(Problem::InsufficientMemory));
        let minimum = plan(&label, 65).unwrap();
        assert_eq!(minimum.required().len(), 5);
        assert!(minimum.optional().is_empty());
        assert_eq!(minimum.omitted(), &[0x0805, 0x0803, 0x0806, 0x0820]);
        for extra in [32, 68, 160, 161, 229] {
            let p = plan(&label, 65 + extra).unwrap();
            assert_eq!(p.required(), minimum.required());
            assert!(p.optional().iter().map(|f| f.value.len()).sum::<usize>() <= extra);
            let has = |id| p.optional().iter().any(|f| f.id == id);
            assert_eq!(has(0x0803), extra >= 161);
            assert_eq!(has(0x0805), has(0x0803));
            assert_eq!(has(0x0806), extra != 161);
            assert_eq!(has(0x0820), matches!(extra, 68 | 160 | 229));
        }
        let pool = FormatPlan::new(
            &label,
            "Company",
            "Writer",
            "1.2",
            Mirrors {
                barcode: Some("ABC123L8"),
                pool: Pool {
                    name: Some("Série"),
                    uuid: None,
                },
                ..Mirrors::default()
            },
            65 + 161,
        )
        .unwrap();
        assert_eq!(pool.omitted(), &[0x0806]);
        assert_eq!(pool.optional()[0].id, 0x0805);
        assert_eq!(pool.optional()[1].id, 0x0808);
    }

    #[test]
    fn format_lock_follows_ip_while_host_attributes_stay_on_zero() {
        for (partition, ip) in [('m', 0), ('p', 1)] {
            let p = plan(&label(partition), usize::MAX).unwrap();
            let mut observed = p.required().to_vec();
            observed.extend_from_slice(p.optional());
            observed.reverse();
            assert_eq!(p.check_readback(&observed), Ok(()));
            assert_eq!(read_lock(ip, &observed), Ok(Some(&[0][..])));
            for item in &observed {
                if item.id != 0x1623 {
                    assert_eq!(item.partition, 0);
                }
                if item.id == 0x080b {
                    assert_eq!(item.value, b"2.4.0           ");
                }
            }
            let mut lock = observed.remove(observed.iter().position(|v| v.id == 0x1623).unwrap());
            assert_eq!(read_lock(ip, &observed), Ok(None));
            assert!(p.check_readback(&observed).is_err());
            for bytes in [vec![1], vec![3], vec![6], vec![0, 0], vec![]] {
                lock.value = bytes;
                observed.push(lock.clone());
                assert!(p.check_readback(&observed).is_err());
                observed.pop();
            }
            lock.value = vec![0];
            observed.push(lock.clone());
            observed.push(lock);
            assert!(p.check_readback(&observed).is_err());
            assert!(read_lock(ip, &observed).is_err());
            observed.pop();
            observed.last_mut().unwrap().partition = 1 - ip;
            assert!(p.check_readback(&observed).is_err());
            assert!(read_lock(ip, &observed).is_err());
        }
        assert_eq!(plan(&label('x'), 200), Err(Problem::InvalidLocation));
        assert!(read_lock(2, &[]).is_err());
    }
}
