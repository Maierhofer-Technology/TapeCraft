//! SNIA Annex F.1. Segment references name objects in a selected image set.
//! They are never dereferenced as host filesystem paths.
use super::*;
use std::collections::BTreeMap;

mod create;
pub use create::create_spanned;

const MAX_SEGMENTS: usize = 1024;
const POOL_UUID: &str = "ltfs.mediaPool.uuid";

// F.4.1 allows membership to be omitted. For a selected set we require
// either a common UUID on EVERY volume or no UUIDs. Pool names can change.
// The volume reader has already validated each UUID as ASCII hex and dashes.
fn common_pool(volumes: &[(&str, &Index)]) -> Result<Option<String>> {
    let mut identities = volumes.iter().map(|(_, index)| {
        index
            .entries
            .iter()
            .find(|e| e.path.is_empty())?
            .xattrs
            .iter()
            .find(|a| a.key == POOL_UUID)
            .map(|a| String::from_utf8_lossy(&a.value).to_ascii_lowercase())
    });
    let first = identities.next().ok_or("Missing LTFS volumes.")?;
    if identities.any(|next| next != first) {
        return Err("Inconsistent LTFS media pool UUIDs. Select one complete set.".into());
    }
    Ok(first)
}

fn blocks(
    input: &mut impl Read,
    buffer: &mut [u8],
    mut left: u64,
    mut visit: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    while left != 0 {
        let count = left.min(buffer.len() as u64) as usize;
        input.read_exact(&mut buffer[..count]).map_err(error)?;
        visit(&buffer[..count])?;
        left -= count as u64;
    }
    Ok(())
}

fn original_path(item: &str) -> Result<()> {
    update::portable(item)?;
    if item
        .rsplit_once("-LTFSseg")
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("Supply the original file path without a -LTFSsegN suffix.".into());
    }
    Ok(())
}

fn selection(mut volume: Volume, item: &str) -> Result<(String, Index, [Partition; 2])> {
    if !volume.consistent {
        return Err("Only consistent LTFS pairs can be used as a segment set.".into());
    }
    let (_, mut index) = volume.states.pop_last().ok_or("Missing LTFS index.")?;
    let prefix = format!("{item}-LTFSseg");
    if index.entries.iter().any(|e| e.path == item) {
        return Err("The set also contains the unsplit item. Select a single source.".into());
    }
    index.entries.retain(|e| {
        under(item, &e.path)
            || e.path
                .strip_prefix(&prefix)
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
    });
    // At most one entry per segment on a volume (file or reference),
    // plus the path's ancestor directories. Release unrelated tree capacity.
    if index.entries.len() > MAX_SEGMENTS + 60 {
        return Err("Too many segments.".into());
    }
    index.entries.shrink_to_fit();
    if !index
        .entries
        .iter()
        .any(|e| e.xattrs.iter().any(|a| a.key == "ltfs.spannedFileOffset"))
    {
        return Err("Each selected volume must contain a segment of the requested file.".into());
    }
    Ok((volume.id, index, volume.parts))
}

pub fn restore_spanned(root: &Path, item: &str, dest: &Path) -> Result<Value> {
    let root = archive::canonical_directory(root)?;
    original_path(item)?;
    let leaf = item.rsplit('/').next().ok_or("Missing file name.")?;
    let mut volumes = BTreeMap::new();
    let mut budget = tapecraft_ltfs::MAX_INDEX_BYTES;
    for entry in std::fs::read_dir(&root).map_err(error)? {
        let entry = entry.map_err(error)?;
        if entry.file_name() == ".DS_Store" {
            continue;
        }
        if volumes.len() >= 32 {
            return Err("Select at most 32 LTFS volume folders.".into());
        }
        let child = archive::new_child(&root, &entry.file_name())?;
        let (id, index, _) = selection(Volume::open(&child)?, item)?;
        budget = budget
            .checked_sub(write_index(&index)?.len())
            .and_then(|b| b.checked_sub(index.entries.iter().map(|e| e.path.len()).sum()))
            .ok_or("Segment set exceeds metadata budget.")?;
        if volumes.insert(id, (child, index)).is_some() {
            return Err("Ambiguous VOLSER in LTFS segment set.".into());
        }
    }
    if volumes.len() < 2 {
        return Err("Select at least two LTFS volume folders.".into());
    }
    let inputs = volumes
        .iter()
        .map(|(id, (_, index))| (id.as_str(), index))
        .collect::<Vec<_>>();
    let pool = common_pool(&inputs)?;
    let segments = annex::spanning(&inputs, item)?;
    if segments.len() > MAX_SEGMENTS {
        return Err("Too many segments.".into());
    }
    let total = segments
        .iter()
        .try_fold(0u64, |sum, s| sum.checked_add(s.length))
        .filter(|n| *n <= archive::tape::MAX_BYTES)
        .ok_or("Selection exceeds 10 TB.")?;
    let mut output = Output::begin(&root, dest)?;
    ensure_space(output.root(), total)?;
    let mut file = output.create_file(leaf)?;
    let mut hashes = Vec::new();
    let mut verified = 0;
    for group in segments.chunk_by(|a, b| a.volume_id == b.volume_id) {
        let id = &group[0].volume_id;
        let (dir, index) = volumes.get(id).ok_or("Missing LTFS volume.")?;
        let (actual, selected, mut parts) = selection(Volume::open(dir)?, item)?;
        if actual != *id || selected != *index {
            return Err("Volume set changed while restoring.".into());
        }
        for s in group {
            let e = index
                .entries
                .iter()
                .find(|e| e.path == s.path)
                .ok_or("Missing LTFS segment.")?;
            if e.open_for_write {
                return Err("Cannot restore an unfinished segment.".into());
            }
            verified += verified_hashes(e).count();
            hashes.push(extract(&mut parts, e, Some(&mut file))?);
        }
    }
    file.sync_all().map_err(error)?;
    drop(file);
    let mut readback = regular(&output.root().join(leaf))?;
    if readback.metadata().map_err(error)?.len() != total {
        return Err("Unexpected assembled file length.".into());
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0; BLOCK];
    for (segment, expected) in segments.iter().zip(hashes) {
        let mut part = Sha256::new();
        blocks(&mut readback, &mut buf, segment.length, |bytes| {
            hash.update(bytes);
            part.update(bytes);
            Ok(())
        })?;
        if format!("{:x}", part.finalize()) != expected {
            return Err("Segment SHA-256 readback failed.".into());
        }
    }
    output.commit();
    Ok(
        json!({"segment_count":segments.len(),"volume_count":volumes.len(),"restored_files":1,
        "restored_bytes":total,"physical_io":false,"verified_index_hashes":verified,
        "readback_verified":true,"sha256":format!("{:x}",hash.finalize()),"media_pool_uuid":pool,
        "warning":"Check the assembled length and SHA-256 against an independent record. Missing final segments may be undetectable if their references were also lost."}),
    )
}

#[cfg(test)]
mod examples;
