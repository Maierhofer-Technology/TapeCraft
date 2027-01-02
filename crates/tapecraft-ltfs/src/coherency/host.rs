//! SNIA LTFS 2.5.1 §10.4 and Annex F.4. Host-type MAM attribute values
//! for physical partition zero. No SCSI framing, device access or mount
//! requirement. Missing or unreadable MAM does not invalidate an index.

use super::{Problem, check_uuid};
use crate::standard::{Index, Label, check_index_version};
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;

const INVALID: Problem = Problem::InvalidHostFields;
const CONFLICT: Problem = Problem::ConflictingMemory;
pub(super) const TEXT_BYTES: usize = 160;
const UTF8: u8 = 0x81;

/// Attribute IDs paired with their exact wire values. Keep mandatory and
/// optional sets separate so a formatter can prioritize the former.
pub type Fields = Vec<(u16, Vec<u8>)>;

fn padded(value: &str, width: usize) -> Result<Vec<u8>, Problem> {
    if value.len() > width || !value.bytes().all(|b| (32..=126).contains(&b)) {
        return Err(INVALID);
    }
    let mut field = vec![b' '; width];
    field[..value.len()].copy_from_slice(value.as_bytes());
    Ok(field)
}

/// §10.4.8. Start with the label version. Only pass a verified target
/// checkpoint after an explicit format migration. An ordinary append with
/// a different index version does not by itself establish a migration.
pub fn application_format(
    label: &Label,
    migration: Option<&Index>,
) -> Result<(u16, Vec<u8>), Problem> {
    let version = if let Some(target) = migration {
        check_uuid(&label.uuid)?;
        if target.incremental || !label.uuid.eq_ignore_ascii_case(&target.uuid) {
            return Err(CONFLICT);
        }
        &target.version
    } else {
        &label.version
    };
    check_index_version(&label.version, None, version).map_err(|_| INVALID)?;
    Ok((0x080b, padded(version, 16)?))
}

/// Mandatory Table 19 values for a new volume in a supported format.
/// Supply the company and product version used in the creator.
pub fn encode_formatter(
    label: &Label,
    vendor: &str,
    product: &str,
    version: &str,
) -> Result<Fields, Problem> {
    if !vendor.is_ascii()
        || vendor.trim().is_empty()
        || product.len() > 27
        || version.trim().is_empty()
        || version.ends_with(' ')
    {
        return Err(INVALID);
    }
    Ok(vec![
        (0x0800, padded(&vendor[..vendor.len().min(8)], 8)?),
        (0x0801, padded(&format!("LTFS {product}"), 32)?),
        (0x0802, padded(version, 8)?),
        application_format(label, None)?,
    ])
}

/// Annex C.4. Supply the original six bytes from a validated VOL1 and the
/// selected index. Pass an empty slice for absent or unreadable MAM. Never
/// substitute the running application or a later barcode for format-time data.
pub fn identity_attributes<'a>(
    serial: &'a str,
    index: &'a Index,
    physical_partition: u8,
    fields: &[(u16, &'a [u8])],
) -> Result<BTreeMap<&'static str, &'a str>, Problem> {
    if serial.len() != 6
        || !serial.bytes().all(|b| (32..=126).contains(&b))
        || physical_partition != 0
        || fields.len() > 256
    {
        return Err(INVALID);
    }
    check_uuid(&index.uuid)?;
    let mut values = BTreeMap::from([
        ("ltfs.volumeSerial", serial),
        ("ltfs.volumeName", &index.volume_name),
        ("ltfs.volumeUUID", &index.uuid),
    ]);
    for &(id, bytes) in fields {
        let (name, width) = match id {
            0x0800 => ("ltfs.mamApplicationVendor", 8),
            0x0802 => ("ltfs.mamApplicationVersion", 8),
            0x0806 => ("ltfs.mamBarcode", 32),
            0x080b => ("ltfs.mamApplicationFormatVersion", 16),
            _ => continue,
        };
        if bytes.len() != width || !bytes.iter().all(|b| (32..=126).contains(b)) {
            return Err(INVALID);
        }
        let value = std::str::from_utf8(bytes.trim_ascii_end()).map_err(|_| INVALID)?;
        if values.insert(name, value).is_some() {
            return Err(INVALID);
        }
    }
    Ok(values)
}

/// Annex C.4 note 3. The only write for a new sticker is 0806h on
/// physical partition zero. No VOL1, XML or other MAM data is rewritten.
pub fn barcode_change(value: &str) -> Result<super::memory::Attribute, Problem> {
    Ok(super::memory::Attribute {
        partition: 0,
        id: 0x0806,
        value: padded(value, 32)?,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pool<'a> {
    pub name: Option<&'a str>,
    pub uuid: Option<&'a str>,
}

impl<'a> Pool<'a> {
    /// Extract only the two permitted membership attributes from a
    /// validated, materialized Full Index. Additional information is MAM-only.
    pub fn from_index(index: &'a Index) -> Result<Self, Problem> {
        if index.incremental {
            return Err(INVALID);
        }
        let mut pool = Self::default();
        for entry in &index.entries {
            for attr in &entry.xattrs {
                let Some(key) = attr.key.strip_prefix("ltfs.mediaPool.") else {
                    continue;
                };
                if !entry.path.is_empty() || !entry.directory || entry.uid != 1 || attr.binary {
                    return Err(INVALID);
                }
                let text = std::str::from_utf8(&attr.value).map_err(|_| INVALID)?;
                match key {
                    "name" if pool.name.is_none() => pool.name = Some(text),
                    "uuid" if pool.uuid.is_none() => {
                        check_uuid(text)?;
                        pool.uuid = Some(text);
                    }
                    _ => return Err(INVALID),
                }
            }
        }
        Ok(pool)
    }

    /// Missing identifiers leave membership undecided even for equal names.
    pub fn same_pool(self, other: Pool<'_>) -> Option<bool> {
        let (a, b) = (self.uuid?, other.uuid?);
        check_uuid(a).ok()?;
        check_uuid(b).ok()?;
        Some(a.eq_ignore_ascii_case(b))
    }
}

/// Optional Table 19 fields. The physical barcode is distinct from VOL1.
/// A decoded name may be shorter than its counterpart in the index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mirrors<'a> {
    pub volume_name: Option<&'a str>,
    pub barcode: Option<&'a str>,
    pub medium_uuid: Option<&'a str>,
    pub pool: Pool<'a>,
    pub additional_info: Option<&'a str>,
}

fn read_text(bytes: &[u8], ascii: bool) -> Result<&str, Problem> {
    let end = bytes.iter().position(|&b| b == 0).ok_or(INVALID)?;
    let value = &bytes[..end];
    if ascii && !value.is_ascii() {
        return Err(INVALID);
    }
    std::str::from_utf8(value).map_err(|_| INVALID)
}

fn read_uuid(bytes: &[u8]) -> Result<&str, Problem> {
    let value = std::str::from_utf8(bytes).map_err(|_| Problem::InvalidUuid)?;
    check_uuid(value)?;
    Ok(value)
}

fn pool_part(value: &str) -> Result<&str, Problem> {
    if value.contains(['[', ']', '\0']) {
        return Err(INVALID);
    }
    Ok(value)
}

// Reserve the terminal NUL and the entire suffix before truncating a name.
// Never split a combining sequence or a multi-code-point emoji.
fn prefix(name: &str, suffix_len: usize) -> Result<&str, Problem> {
    let limit = (TEXT_BYTES - 1).checked_sub(suffix_len).ok_or(INVALID)?;
    if name.contains('\0') {
        return Err(INVALID);
    }
    let mut end = 0;
    for cluster in name.graphemes(true) {
        if end + cluster.len() > limit {
            break;
        }
        end += cluster.len();
    }
    Ok(&name[..end])
}

fn encode_text(name: &str, suffix: &str) -> Result<Vec<u8>, Problem> {
    let start = prefix(name, suffix.len())?;
    let mut bytes = vec![0; TEXT_BYTES];
    bytes[..start.len()].copy_from_slice(start.as_bytes());
    bytes[start.len()..start.len() + suffix.len()].copy_from_slice(suffix.as_bytes());
    Ok(bytes)
}

impl<'a> Mirrors<'a> {
    /// Derive the available mirrors for a fresh format. Names remain full
    /// length until encoding. The physical barcode and any pool suffix
    /// must come from outside the index.
    pub fn from_index(label: &Label, index: &'a Index) -> Result<Self, Problem> {
        check_uuid(&label.uuid)?;
        if !label.uuid.eq_ignore_ascii_case(&index.uuid) {
            return Err(CONFLICT);
        }
        Ok(Self {
            volume_name: Some(&index.volume_name),
            medium_uuid: Some(&index.uuid),
            pool: Pool::from_index(index)?,
            ..Self::default()
        })
    }

    /// Read optional fields independently of the mandatory formatter check.
    /// Reject duplicate values and unknown encodings instead of guessing.
    pub fn decode(partition: u8, fields: &[(u16, &'a [u8])]) -> Result<Self, Problem> {
        if partition != 0 || fields.len() > 256 {
            return Err(INVALID);
        }
        let get = |id, size| {
            let mut matching = fields.iter().filter(|(key, _)| *key == id);
            let value = matching.next().map(|(_, v)| *v);
            if matching.next().is_some() || value.is_some_and(|v| v.len() != size) {
                return Err(INVALID);
            }
            Ok(value)
        };
        let ascii = match get(0x0805, 1)? {
            None | Some([0]) => true,
            Some([UTF8]) => false,
            _ => return Err(INVALID),
        };
        let text = |id| {
            get(id, TEXT_BYTES)?
                .map(|b| read_text(b, ascii))
                .transpose()
        };
        let uuid = |id| get(id, 36)?.map(read_uuid).transpose();
        let mut result = Self {
            volume_name: text(0x0803)?,
            medium_uuid: uuid(0x0820)?,
            ..Self::default()
        };
        if let Some(bytes) = get(0x0806, 32)? {
            if !bytes.iter().all(|b| (32..=126).contains(b)) {
                return Err(INVALID);
            }
            result.barcode =
                Some(std::str::from_utf8(bytes.trim_ascii_end()).map_err(|_| INVALID)?);
        }
        result.pool.uuid = uuid(0x0821)?;
        if let Some(pool) = text(0x0808)? {
            if let Some((name, tail)) = pool.split_once('[') {
                let info = pool_part(tail.strip_suffix(']').ok_or(INVALID)?)?;
                result.additional_info = Some(info);
                if !name.is_empty() {
                    result.pool.name = Some(pool_part(name)?);
                }
            } else {
                result.pool.name = Some(pool_part(pool)?);
            }
        }
        Ok(result)
    }

    /// Encode only requested optional values, declaring UTF-8 before either
    /// text field. The caller must handle both text fields together on a
    /// change of localization. No omitted attribute is implicitly cleared.
    pub fn encode(&self) -> Result<Fields, Problem> {
        let mut fields = Fields::new();
        let has_pool = self.pool.name.is_some() || self.additional_info.is_some();
        if self.volume_name.is_some() || has_pool {
            fields.push((0x0805, vec![UTF8]));
        }
        if let Some(name) = self.volume_name {
            fields.push((0x0803, encode_text(name, "")?));
        }
        if let Some(barcode) = self.barcode {
            let change = barcode_change(barcode)?;
            fields.push((change.id, change.value));
        }
        if has_pool {
            let name = pool_part(self.pool.name.unwrap_or(""))?;
            let suffix = match self.additional_info {
                Some(info) if info.len() <= TEXT_BYTES - 3 => format!("[{}]", pool_part(info)?),
                Some(_) => return Err(INVALID),
                None => String::new(),
            };
            fields.push((0x0808, encode_text(name, &suffix)?));
        }
        for (id, value) in [(0x0820, self.medium_uuid), (0x0821, self.pool.uuid)] {
            if let Some(uuid) = value {
                check_uuid(uuid)?;
                fields.push((id, uuid.as_bytes().to_vec()));
            }
        }
        Ok(fields)
    }

    /// Compare full names or their encoded prefixes with the label and
    /// current Full Index. Missing optional fields do not prove a match.
    pub fn check_against(&self, label: &Label, index: &Index) -> Result<(), Problem> {
        let pool = Mirrors::from_index(label, index)?.pool;
        if let Some(id) = self.pool.uuid {
            check_uuid(id)?;
        }
        if self
            .medium_uuid
            .is_some_and(|id| !id.eq_ignore_ascii_case(&label.uuid))
            || self.pool.same_pool(pool) == Some(false)
        {
            return Err(CONFLICT);
        }
        if let Some(stored) = self.volume_name
            && stored != index.volume_name
            && stored != prefix(&index.volume_name, 0)?
        {
            return Err(CONFLICT);
        }
        if let (Some(stored), Some(name)) = (self.pool.name, pool.name) {
            let reserved = self.additional_info.map_or(0, |info| info.len() + 2);
            if stored != name && stored != prefix(name, reserved)? {
                return Err(CONFLICT);
            }
        }
        Ok(())
    }

    /// Compute the matching optional values for a proposed index rename.
    /// Preserve any MAM-only suffix, physical barcode and identifiers.
    /// A rename cannot silently move a volume to a different pool.
    pub fn renamed(&self, label: &Label, before: &Index, after: &Index) -> Result<Fields, Problem> {
        self.check_against(label, before)?;
        let old = Pool::from_index(before)?;
        let new = Pool::from_index(after)?;
        if !label.uuid.eq_ignore_ascii_case(&after.uuid)
            || old.uuid.is_some() != new.uuid.is_some()
            || old.same_pool(new) == Some(false)
        {
            return Err(CONFLICT);
        }
        let mut next = *self;
        if self.volume_name.is_some() {
            next.volume_name = Some(&after.volume_name);
        }
        if old.name != new.name {
            // An empty string explicitly clears the name portion in memory.
            next.pool.name = Some(new.name.unwrap_or(""));
        }
        next.encode()
    }
}

#[cfg(test)]
mod tests;
