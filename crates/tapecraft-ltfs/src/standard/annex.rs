//! Optional offline checks for SNIA LTFS 2.5.1 Annex F.1 and F.2.
//! References and permissions are metadata only. Never resolve a link, look
//! up a principal, grant access or apply a mode from an untrusted index.

use super::{Entry, FIELD_LIMIT, Index, LIMIT, Name, Result, Xattr, check_name, check_tree};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Segment {
    pub volume_id: String,
    pub path: String,
    pub offset: u64,
    pub length: u64,
}

fn decimal(s: &str) -> Result<u64> {
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return Err("Invalid LTFS decimal value.".into());
    }
    s.parse().map_err(|_| "Invalid LTFS decimal value.".into())
}

fn value(attr: &Xattr) -> Result<&str> {
    if attr.value.len() > FIELD_LIMIT {
        return Err(LIMIT.into());
    }
    if attr.binary {
        return Err("Expected LTFS text attribute.".into());
    }
    std::str::from_utf8(&attr.value).map_err(|_| "Expected LTFS UTF-8 attribute.".into())
}

/// Validate one base path against the complete set of supplied volume IDs
/// and materialized Full Indexes. Return the ordered segments, without
/// reading data. A set can only prove completeness relative to its recorded
/// offsets and references, not an independently known original file length.
pub fn spanning(volumes: &[(&str, &Index)], path: &str) -> Result<Vec<Segment>> {
    const OFFSET: &str = "ltfs.spannedFileOffset";
    const INVALID: &str = "Invalid LTFS spanned file set.";
    if path.len() > super::MAX_PATH {
        return Err(LIMIT.into());
    }
    for component in path.split('/') {
        check_name(component, Name::Component)?;
    }
    let prefix = format!("{path}-LTFSseg");
    let mut ids = HashSet::new();
    let mut uuids = HashSet::new();
    let mut links = HashMap::new();
    let mut segments = BTreeMap::new();
    let mut budget = super::MAX_NODES;
    for &(id, index) in volumes {
        check_name(id, Name::Component)?;
        if index.incremental || !ids.insert(id) || !uuids.insert(index.uuid.to_ascii_lowercase()) {
            return Err(INVALID.into());
        }
        check_tree(index)?;
        budget = budget.checked_sub(index.entries.len()).ok_or(LIMIT)?;
        for entry in &index.entries {
            let Some(suffix) = entry.path.strip_prefix(&prefix) else {
                continue;
            };
            let attr = entry.xattrs.iter().find(|a| a.key == OFFSET);
            if attr.is_none() && !suffix.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let n = decimal(suffix)?;
            if n == 0 || suffix.starts_with('0') || entry.directory || entry.open_for_write {
                return Err(INVALID.into());
            }
            if let Some(target) = &entry.symlink {
                if attr.is_some() {
                    return Err(INVALID.into());
                }
                links.insert((id, n), target.as_str());
            } else {
                let segment = Segment {
                    volume_id: id.into(),
                    path: entry.path.clone(),
                    offset: decimal(value(attr.ok_or(INVALID)?)?)?,
                    length: entry.length,
                };
                if segments.insert(n, segment).is_some() {
                    return Err(INVALID.into());
                }
            }
        }
    }

    if segments.len() < 2 {
        return Err("Expected at least two LTFS segments.".into());
    }
    let mut offset = 0u64;
    for (number, (&n, segment)) in (1u64..).zip(&segments) {
        if n != number || offset != segment.offset {
            return Err("LTFS segment gap or overlap.".into());
        }
        offset = offset.checked_add(segment.length).ok_or(INVALID)?;
        // Adjacent segments moved to the same volume supersede their
        // colliding references (Annex F.1.6.3).
        for neighbor in [number - 1, number + 1] {
            if let Some(other) = segments.get(&neighbor)
                && other.volume_id != segment.volume_id
                && !links.contains_key(&(segment.volume_id.as_str(), neighbor))
            {
                return Err("Missing LTFS adjacent segment reference.".into());
            }
        }
    }
    for ((_, n), target) in links {
        let segment = segments.get(&n).ok_or(INVALID)?;
        if target != format!("/{}/{}", segment.volume_id, segment.path) {
            return Err("Incorrect LTFS segment reference.".into());
        }
    }
    Ok(segments.into_values().collect())
}

/// Structural audit only. The original, unmodified ACLs live in Entry.xattrs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Permission {
    Unix { uid: u64, gid: u64, mode: u16 },
    PosixAcl { entries: usize },
    NfsV4Acl { entries: usize },
    NtfsAcl { entries: usize },
}

const BAD_ACL: &str = "Invalid LTFS permission attribute.";

fn flags(s: &str, alphabet: &[u8; 3]) -> bool {
    s.len() == 3
        && s.bytes()
            .zip(alphabet)
            .all(|(c, &allowed)| c == b'-' || c == allowed)
}

fn hex32(s: &str) -> Result<u32> {
    let digits = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(BAD_ACL.into());
    }
    u32::from_str_radix(digits, 16).map_err(|_| BAD_ACL.into())
}

fn acl(text: &str, kind: &str) -> Result<Permission> {
    let mut fields = text.split(';');
    let next = |field: Option<&str>| field.filter(|s| !s.is_empty()).ok_or(BAD_ACL).map(|_| ());
    match kind {
        "unix" | "posixacl" => {
            let uid = decimal(fields.next().ok_or(BAD_ACL)?)?;
            let gid = decimal(fields.next().ok_or(BAD_ACL)?)?;
            let mode = fields.next().ok_or(BAD_ACL)?;
            if kind == "unix" {
                if fields.next().is_some()
                    || !(3..=4).contains(&mode.len())
                    || !mode.bytes().all(|c| matches!(c, b'0'..=b'7'))
                {
                    return Err(BAD_ACL.into());
                }
                return Ok(Permission::Unix {
                    uid,
                    gid,
                    mode: u16::from_str_radix(mode, 8).map_err(|_| BAD_ACL)?,
                });
            }
            if !mode.is_empty() && !flags(mode, b"sst") {
                return Err(BAD_ACL.into());
            }
        }
        "ntfsacl" => {
            next(fields.next())?;
            next(fields.next())?;
        }
        "nfsv4acl" => (),
        _ => return Err("Unsupported LTFS permission type.".into()),
    }
    let mut entries = 0;
    let mut principals = HashSet::new();
    for ace in fields {
        if kind == "posixacl" {
            let principal = ace.strip_prefix("default:");
            let mut parts = principal.unwrap_or(ace).split(':');
            let class = parts.next().ok_or(BAD_ACL)?;
            let id = match parts.next().ok_or(BAD_ACL)? {
                "" => None,
                id => Some(decimal(id)?),
            };
            if !matches!(class, "user" | "group" | "mask" | "other")
                || (id.is_some() && matches!(class, "mask" | "other"))
                || !flags(parts.next().ok_or(BAD_ACL)?, b"rwx")
                || parts.next().is_some()
                || !principals.insert((principal.is_some(), class, id))
            {
                return Err(BAD_ACL.into());
            }
        } else {
            let mut parts = ace.splitn(4, ':');
            for _ in 0..3 {
                hex32(parts.next().ok_or(BAD_ACL)?)?;
            }
            next(parts.next())?;
        }
        entries += 1;
    }
    if entries == 0 {
        return Err(BAD_ACL.into());
    }
    match kind {
        "posixacl" => Ok(Permission::PosixAcl { entries }),
        "nfsv4acl" => Ok(Permission::NfsV4Acl { entries }),
        _ => Ok(Permission::NtfsAcl { entries }),
    }
}

/// Check the four Annex F.2 encodings. Unknown types remain opaque in the
/// index and explicitly fail this audit.
pub fn permissions(entry: &Entry) -> Result<Vec<Permission>> {
    let mut types = HashSet::new();
    let mut result = Vec::new();
    for attr in &entry.xattrs {
        if let Some(kind) = attr.key.strip_prefix("ltfs.permissions.") {
            if !types.insert(kind) {
                return Err(BAD_ACL.into());
            }
            result.push(acl(value(attr)?, kind)?);
        }
    }
    Ok(result)
}
