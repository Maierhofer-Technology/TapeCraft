//! SNIA Annex F.1. Segment references name objects in a selected image set.
//! They are never dereferenced as host filesystem paths.
use super::*;
use std::collections::BTreeMap;

fn selection(volume: &Volume, item: &str) -> Result<Index> {
    if !volume.consistent {
        return Err("Only consistent LTFS pairs can be used as a segment set.".into());
    }
    let mut index = volume.head().clone();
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
    if !index
        .entries
        .iter()
        .any(|e| e.xattrs.iter().any(|a| a.key == "ltfs.spannedFileOffset"))
    {
        return Err("Each selected volume must contain a segment of the requested file.".into());
    }
    Ok(index)
}

pub fn restore_spanned(root: &Path, item: &str, dest: &Path) -> Result<Value> {
    let root = archive::canonical_directory(root)?;
    if item.is_empty() || item.len() > 4096 || item.split('/').count() > 60 {
        return Err("Expected the original relative LTFS file path.".into());
    }
    for leaf in item.split('/') {
        archive::new_child(&root, leaf.as_ref())?;
    }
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
        let volume = Volume::open(&child)?;
        let index = selection(&volume, item)?;
        budget = budget
            .checked_sub(write_index(&index)?.len())
            .ok_or("Segment set exceeds metadata budget.")?;
        if volumes.insert(volume.id, (child, index)).is_some() {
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
    let segments = annex::spanning(&inputs, item)?;
    if segments.len() > 1024 {
        return Err("Too many segments.".into());
    }
    let total = segments
        .iter()
        .try_fold(0u64, |sum, s| sum.checked_add(s.length))
        .filter(|n| *n <= archive::tape::MAX_BYTES)
        .ok_or("Selection exceeds 10 TB.")?;
    ensure_space(dest.parent().ok_or("Missing destination parent.")?, total)?;
    let mut output = Output::begin(&root, dest)?;
    let mut file = output.create_file(leaf)?;
    let mut hashes = Vec::new();
    let mut verified = 0;
    for s in &segments {
        let (dir, index) = volumes.get(&s.volume_id).ok_or("Missing LTFS volume.")?;
        let mut volume = Volume::open(dir)?;
        if volume.id != s.volume_id || selection(&volume, item)? != *index {
            return Err("Volume set changed while restoring.".into());
        }
        let e = index
            .entries
            .iter()
            .find(|e| e.path == s.path)
            .ok_or("Missing LTFS segment.")?;
        if e.open_for_write {
            return Err("Cannot restore an unfinished segment.".into());
        }
        if e.xattrs.iter().any(|a| a.key == HASH) {
            verified += 1;
        }
        hashes.push(extract(&mut volume.parts, e, Some(&mut file))?);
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
        let mut remaining = segment.length;
        while remaining > 0 {
            let bytes = &mut buf[..remaining.min(BLOCK as u64) as usize];
            readback.read_exact(bytes).map_err(error)?;
            hash.update(&*bytes);
            part.update(&*bytes);
            remaining -= bytes.len() as u64;
        }
        if format!("{:x}", part.finalize()) != expected {
            return Err("Segment SHA-256 readback failed.".into());
        }
    }
    output.commit();
    Ok(
        json!({"segment_count":segments.len(),"volume_count":volumes.len(),"restored_files":1,
        "restored_bytes":total,"physical_io":false,"verified_index_hashes":verified,
        "readback_verified":true,"sha256":format!("{:x}",hash.finalize()),
        "warning":"Check the assembled length and SHA-256 against an independent record. Missing final segments may be undetectable if their references were also lost."}),
    )
}
