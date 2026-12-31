//! Device-independent SNIA LTFS 2.5.1 XML codec (§§6–9, Annexes A/B/H).
//! The XML version for this edition is 2.5.0. No metadata is an OS path or
//! authority for a device operation. Check partition membership, block sizes,
//! recorded bounds and the generation chain against the actual volume separately.

pub mod annex;
mod decode;
mod encode;
mod model;
mod placement;
mod text;
mod xmltree;

pub use decode::{parse_index, parse_label};
pub use encode::{write_index, write_label};
pub use model::*;

use crate::{MAX_INDEX_BYTES, MAX_PATH};
use std::collections::{HashMap, HashSet};
use text::{Name, check_name, check_string, timestamp};

const VERSION: &str = "2.5.0";
const LABEL_LIMIT: usize = 1024 * 1024;
const MAX_DEPTH: usize = 128;
const MAX_NODES: usize = 1_000_000;
const FIELD_LIMIT: usize = 4 * 1024 * 1024;
const LIMIT: &str = "LTFS metadata exceeds a supported limit.";
const INVALID: &str = "Invalid or ambiguous LTFS metadata.";
type Result<T> = std::result::Result<T, String>;

fn identity(version: &str, creator: &str, uuid: &str, time: &str) -> Result<()> {
    if !matches!(version, "" | VERSION) {
        return Err("Expected LTFS XML format version 2.5.0.".into());
    }
    check_string(creator)?;
    if creator.trim().is_empty() || creator.chars().count() > 1024 {
        return Err("Invalid LTFS creator.".into());
    }
    if uuid.len() != 36
        || uuid == "00000000-0000-0000-0000-000000000000"
        || !uuid.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    {
        return Err("Invalid LTFS volume UUID.".into());
    }
    timestamp(time)
}

fn check_label(label: &Label) -> Result<()> {
    identity(
        &label.version,
        &label.creator,
        &label.uuid,
        &label.format_time,
    )?;
    let partitions = [label.index_partition, label.data_partition];
    if label.block_size < 4096
        || label.index_partition == label.data_partition
        || !partitions.contains(&label.partition)
        || !partitions.iter().all(char::is_ascii_lowercase)
    {
        return Err("Invalid LTFS block size or partition assignments.".into());
    }
    Ok(())
}

fn check_header(index: &Index) -> Result<()> {
    identity(
        &index.version,
        &index.creator,
        &index.uuid,
        &index.update_time,
    )?;
    check_name(&index.volume_name, Name::Volume)?;
    if index.generation == 0
        || !index.location.partition.is_ascii_lowercase()
        || index.location.block < 5
        || (index.permanently_locked && !index.locked)
    {
        return Err(INVALID.into());
    }
    if index.incremental
        && (index.generation < 2
            || index.previous.is_none()
            || index.allow_policy_update.is_some()
            || index.policy.is_some())
    {
        return Err("Invalid LTFS incremental index preface.".into());
    }
    for p in [index.previous, index.previous_incremental]
        .into_iter()
        .flatten()
    {
        if !p.partition.is_ascii_lowercase()
            || p.block < 5
            || (p.partition == index.location.partition && p.block >= index.location.block)
            || (index.incremental && p.partition != index.location.partition)
        {
            return Err("Invalid LTFS index back pointer.".into());
        }
    }
    if let Some(incremental) = index.previous_incremental
        && index.previous.is_none_or(|full| {
            full.partition != incremental.partition || full.block >= incremental.block
        })
    {
        return Err("Invalid LTFS previous incremental location.".into());
    }
    if let Some(comment) = &index.comment {
        if comment.len() > 65_536 {
            return Err(LIMIT.into());
        }
        check_string(comment)?;
    }
    if let Some(policy) = &index.policy {
        for pattern in &policy.names {
            check_name(pattern, Name::Pattern)?;
        }
    }
    Ok(())
}

impl Entry {
    fn times(&self) -> [&str; 5] {
        [
            &self.creation_time,
            &self.change_time,
            &self.modify_time,
            &self.access_time,
            &self.backup_time,
        ]
    }

    /// Does this record contain enough fields for a new object? A partial
    /// change cannot replace an object of a different UID (Annex H.4).
    pub fn is_complete(&self) -> bool {
        !self.deleted
            && self.uid != 0
            && self.delta.is_none_or(|d| {
                d.readonly
                    && (if self.directory { d.contents } else { d.length })
                    && self.times().iter().all(|s| !s.is_empty())
            })
    }

    /// Merge a single matching object. The caller handles additions,
    /// deletions, subtree replacement and global UID checks. Failure leaves
    /// the original untouched, including when a shorter length loses extents.
    pub fn apply_delta(&mut self, change: &Entry) -> Result<()> {
        if !self.is_complete()
            || self.path != change.path
            || self.directory != change.directory
            || change.deleted
            || (change.uid != self.uid && change.uid != 0)
        {
            return Err("LTFS change does not match the existing object.".into());
        }
        change.check(true)?;
        // Navigation directories in Annex H.4 carry no metadata.
        if change.uid == 0 {
            return Ok(());
        }
        let mut next = self.clone();
        let d = change.delta.unwrap_or(Delta {
            length: !self.directory,
            readonly: true,
            open_for_write: !self.directory,
            extents: !self.directory,
            xattrs: true,
            contents: self.directory,
        });
        if d.length {
            next.length = change.length;
        }
        if d.readonly {
            next.readonly = change.readonly;
        }
        if d.open_for_write {
            next.open_for_write = change.open_for_write;
        }
        if d.extents || change.symlink.is_some() {
            next.extents.clone_from(&change.extents);
            next.symlink.clone_from(&change.symlink);
        }
        if d.xattrs {
            next.xattrs.clone_from(&change.xattrs);
        }
        for (old, value) in [
            &mut next.creation_time,
            &mut next.change_time,
            &mut next.modify_time,
            &mut next.access_time,
            &mut next.backup_time,
        ]
        .into_iter()
        .zip(change.times())
        {
            if !value.is_empty() {
                *old = value.to_owned();
            }
        }
        if !change.extensions.is_empty() {
            if !next.extensions.is_empty() && next.extensions != change.extensions {
                return Err("Cannot safely merge unknown LTFS extensions.".into());
            }
            next.extensions.clone_from(&change.extensions);
        }
        next.delta = None;
        next.check(false)?;
        *self = next;
        Ok(())
    }

    fn check(&self, incremental: bool) -> Result<()> {
        let root = self.path.is_empty();
        let times = self.times();
        let metadata = self.length != 0
            || self.readonly
            || self.open_for_write
            || !self.extents.is_empty()
            || self.symlink.is_some()
            || !self.xattrs.is_empty()
            || !self.extensions.is_empty()
            || times.iter().any(|time| !time.is_empty());
        if self.deleted {
            if !incremental || root || self.uid != 0 || metadata || self.delta.is_some() {
                return Err("Invalid LTFS deletion.".into());
            }
            return Ok(());
        }
        if root && !self.directory {
            return Err("Expected an LTFS root directory.".into());
        }
        if self.uid == 0 {
            if !incremental
                || !self.directory
                || metadata
                || self.delta.is_some_and(|d| {
                    d != Delta {
                        contents: true,
                        ..Delta::default()
                    }
                })
            {
                return Err("Missing LTFS file UID.".into());
            }
            return Ok(());
        }
        if root != (self.uid == 1) {
            return Err("Only the LTFS root may use UID 1.".into());
        }
        if self.directory
            && (!self.extents.is_empty()
                || self.length != 0
                || self.open_for_write
                || self.symlink.is_some())
        {
            return Err("File data on an LTFS directory.".into());
        }
        if let Some(d) = self.delta
            && (!incremental
                // Annex B.2 requires contents even though the XSD alone
                // cannot express the exception for a deleted directory.
                || self.directory != d.contents
                || (self.directory && (d.length || d.extents || d.open_for_write))
                || (!d.length && self.length != 0)
                || (!d.readonly && self.readonly)
                || (!d.open_for_write && self.open_for_write)
                || (!d.extents && !self.extents.is_empty())
                || (!d.xattrs && !self.xattrs.is_empty()))
        {
            return Err("Contradictory LTFS incremental fields.".into());
        }
        for time in times {
            if !time.is_empty() {
                timestamp(time)?;
            }
        }
        let length_known = self.delta.is_none_or(|d| d.length);
        if let Some(target) = &self.symlink {
            if !self.extents.is_empty()
                || self.delta.is_some_and(|d| d.extents)
                || (length_known && target.len() as u64 != self.length)
            {
                return Err("Invalid LTFS symbolic link or conflicting extents.".into());
            }
            text::check_target(target, &self.path)?;
        }
        let mut spans = Vec::with_capacity(self.extents.len());
        for extent in &self.extents {
            let end = extent
                .file_offset
                .checked_add(extent.byte_count)
                .ok_or(INVALID)?;
            if !extent.start.partition.is_ascii_lowercase()
                || extent.start.block < 4
                || extent.byte_count == 0
                || (length_known && end > self.length)
                || extent.byte_offset.checked_add(extent.byte_count).is_none()
            {
                return Err("Invalid LTFS data extent.".into());
            }
            spans.push((extent.file_offset, end));
        }
        spans.sort_unstable();
        if spans.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err("Overlapping LTFS file offsets.".into());
        }
        let mut keys = HashSet::new();
        for attr in &self.xattrs {
            check_name(&attr.key, Name::Key)?;
            if !keys.insert(&attr.key) {
                return Err("Duplicate LTFS extended attribute.".into());
            }
            if attr.value.len() > FIELD_LIMIT {
                return Err(LIMIT.into());
            }
            if !attr.binary {
                check_string(std::str::from_utf8(&attr.value).map_err(|_| INVALID)?)?;
            }
        }
        Ok(())
    }
}

type Children<'a> = HashMap<&'a str, Vec<&'a Entry>>;

fn check_tree(index: &Index) -> Result<(&Entry, Children<'_>)> {
    check_header(index)?;
    if index.entries.len() > 100_000 {
        return Err(LIMIT.into());
    }
    let mut entries = HashMap::new();
    let mut children = Children::new();
    let mut ids = HashSet::new();
    let mut budget = MAX_INDEX_BYTES;
    for entry in &index.entries {
        let path = entry.path.as_str();
        if path.starts_with('/') || path.ends_with('/') || path.contains("//") {
            return Err("Expected a relative LTFS path.".into());
        }
        budget = budget.checked_sub(path.len()).ok_or(LIMIT)?;
        if path.len() > MAX_PATH || path.split('/').count() > 60 {
            return Err(LIMIT.into());
        }
        if entries.insert(path, entry).is_some() || (entry.uid != 0 && !ids.insert(entry.uid)) {
            return Err("Duplicate LTFS path or file UID.".into());
        }
        if index.highest_uid != 0 && entry.uid > index.highest_uid {
            return Err("LTFS file UID exceeds the highest assigned UID.".into());
        }
        entry.check(index.incremental)?;
        if !path.is_empty() {
            let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
            check_name(name, Name::Component)?;
            children.entry(parent).or_default().push(entry);
        }
    }
    for parent in children.keys() {
        if !entries
            .get(parent)
            .is_some_and(|e| e.directory && !e.deleted && e.delta.is_none_or(|d| d.contents))
        {
            return Err("Missing or invalid LTFS parent directory.".into());
        }
    }
    Ok((
        *entries.get("").ok_or("Missing LTFS root directory.")?,
        children,
    ))
}

#[cfg(test)]
mod tests;
