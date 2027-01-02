//! Annex F.1.1–F.1.5. A changed tail is published by splitting the updated
//! logical file into a fresh set. Never replace a volume or follow a reference.
use super::*;
use records::{frame_size, record};
use update::{creator, portable, timestamp, uuid, write_header};

struct Piece {
    segment: annex::Segment,
    label: Label,
    xml: [Vec<u8>; 2],
    sha256: String,
}

fn segments(item: &str, first_id: &str, total: u64, size: u64) -> Result<Vec<annex::Segment>> {
    original_path(item)?;
    if total > archive::tape::MAX_BYTES {
        return Err("File exceeds 10 TB.".into());
    }
    if size == 0 || !(2..=32).contains(&total.div_ceil(size)) {
        return Err("Choose a segment size that yields 2 to 32 volumes.".into());
    }
    let count = total.div_ceil(size);
    // validate_volume already checked six ASCII characters.
    let start = first_id[3..]
        .parse::<u64>()
        .map_err(|_| "End the first volume ID with three decimal digits.")?;
    if start + count > 1000 {
        return Err("The last volume ID would exceed suffix 999.".into());
    }
    let mut segments = Vec::new();
    for i in 0..count {
        let volume_id = format!("{}{:03}", &first_id[..3], start + i);
        let path = format!("{item}-LTFSseg{}", i + 1);
        portable(&path)?;
        if path.len() + 8 > 4096 || path.split('/').any(|name| name.len() > 255) {
            return Err("The LTFS segment name or reference is too long.".into());
        }
        let offset = i * size;
        segments.push(annex::Segment {
            volume_id,
            path,
            offset,
            length: size.min(total - offset),
        });
    }
    Ok(segments)
}

fn checkpoint(
    parts: &[annex::Segment],
    i: usize,
    label: &Label,
    name: &str,
    sha: &str,
    pool: &str,
) -> Result<[Vec<u8>; 2]> {
    let part = &parts[i];
    let mut entries = vec![Entry {
        directory: true,
        uid: 1,
        xattrs: vec![Xattr {
            key: POOL_UUID.into(),
            value: pool.as_bytes().to_vec(),
            binary: false,
        }],
        ..Entry::default()
    }];
    for (end, _) in part.path.match_indices('/') {
        entries.push(Entry {
            directory: true,
            uid: entries.len() as u64 + 1,
            path: part.path[..end].to_owned(),
            ..Entry::default()
        });
    }
    let text = |key: &str, value: String| Xattr {
        key: key.into(),
        value: value.into_bytes(),
        binary: false,
    };
    entries.push(Entry {
        uid: entries.len() as u64 + 1,
        path: part.path.clone(),
        length: part.length,
        xattrs: vec![
            text("ltfs.spannedFileOffset", part.offset.to_string()),
            text(HASH, sha.into()),
        ],
        extents: vec![Extent {
            start: Position {
                partition: label.data_partition,
                block: 4,
            },
            byte_count: part.length,
            ..Extent::default()
        }],
        ..Entry::default()
    });
    for (n, neighbor) in parts.iter().enumerate() {
        if i.abs_diff(n) != 1 {
            continue;
        }
        let target = format!("/{}/{}", neighbor.volume_id, neighbor.path);
        entries.push(Entry {
            path: neighbor.path.clone(),
            uid: entries.len() as u64 + 1,
            length: target.len() as u64,
            symlink: Some(target),
            ..Entry::default()
        });
    }
    // Both partitions start with VOL1, mark, label, mark. The Full Index
    // starts one mark after the last payload record (no payload on IP).
    let mut index = Index {
        version: label.version.clone(),
        uuid: label.uuid.clone(),
        generation: 1,
        creator: label.creator.clone(),
        update_time: label.format_time.clone(),
        volume_name: name.into(),
        location: Position {
            partition: label.data_partition,
            block: 5 + part.length.div_ceil(label.block_size),
        },
        highest_uid: entries.len() as u64,
        entries,
        ..Index::default()
    };
    let data = write_index(&index)?;
    index.previous = Some(index.location);
    index.location = Position {
        partition: label.index_partition,
        block: 5,
    };
    Ok([write_index(&index)?, data])
}

impl Piece {
    fn required_bytes(&self) -> Result<u64> {
        let block = self.label.block_size;
        let framed = |n: u64| {
            (n / block) * frame_size(block)
                + if n.is_multiple_of(block) {
                    0
                } else {
                    frame_size(n % block)
                }
        };
        let header = frame_size(80) + 8 + frame_size(write_label(&self.label)?.len() as u64);
        Ok(framed(self.segment.length)
            + self
                .xml
                .iter()
                .map(|x| header + 8 + framed(x.len() as u64))
                .sum::<u64>())
    }

    fn emit(&self, out: &mut Output, input: &mut impl Read, buffer: &mut [u8]) -> Result<()> {
        let id = &self.segment.volume_id;
        out.create_directory(id)?;
        for p in [1, 0] {
            let mut file = out.create_file(&format!("{id}/{}", NAMES[p]))?;
            let mut label = self.label.clone();
            if p == 1 {
                label.partition = label.data_partition;
            }
            write_header(&mut file, &label, id)?;
            if p == 1 {
                blocks(input, buffer, self.segment.length, |bytes| {
                    record(&mut file, bytes)
                })?;
            }
            record(&mut file, &[])?;
            for chunk in self.xml[p].chunks(BLOCK) {
                record(&mut file, chunk)?;
            }
            record(&mut file, &[])?;
            file.sync_all().map_err(error)?;
        }
        Ok(())
    }

    fn verify(&self, root: &Path) -> Result<Index> {
        let mut volume = Volume::open(&root.join(&self.segment.volume_id))?;
        for (p, xml) in volume.parts.iter_mut().zip(&self.xml) {
            p.verify_written(&[], xml)?;
        }
        let (_, index) = volume.states.pop_last().ok_or("Missing LTFS index.")?;
        if !volume.consistent
            || !volume.states.is_empty()
            || volume.id != self.segment.volume_id
            || volume.parts[0].label != self.label
            || write_index(&index)? != self.xml[0]
        {
            return Err("Spanned LTFS metadata readback failed.".into());
        }
        let entry = index
            .entries
            .iter()
            .find(|e| e.path == self.segment.path)
            .ok_or("Missing LTFS segment.")?;
        if extract(&mut volume.parts, entry, None)? != self.sha256 {
            return Err("Spanned LTFS payload readback failed.".into());
        }
        Ok(index)
    }
}

fn prepare(
    input: &mut impl Read,
    buffer: &mut [u8],
    parts: &[annex::Segment],
    volume_name: &str,
    version: &str,
    pool: &str,
) -> Result<(Vec<Piece>, String, u64)> {
    let mut whole = Sha256::new();
    let mut pieces = Vec::new();
    let mut required = 0;
    let time = timestamp()?;
    // Bind offsets and hashes to one initial pass. The second pass writes
    // exactly those ranges. Verify from disk against the original digests.
    for (i, segment) in parts.iter().enumerate() {
        let mut hash = Sha256::new();
        blocks(input, buffer, segment.length, |bytes| {
            whole.update(bytes);
            hash.update(bytes);
            Ok(())
        })?;
        let sha256 = format!("{:x}", hash.finalize());
        let label = Label {
            version: version.into(),
            creator: creator(),
            format_time: time.clone(),
            uuid: uuid()?,
            partition: 'a',
            index_partition: 'a',
            data_partition: 'b',
            block_size: BLOCK as u64,
            ..Label::default()
        };
        let xml = checkpoint(parts, i, &label, volume_name, &sha256, pool)?;
        let piece = Piece {
            segment: segment.clone(),
            label,
            xml,
            sha256,
        };
        required += piece.required_bytes()?;
        pieces.push(piece);
    }
    Ok((pieces, format!("{:x}", whole.finalize()), required))
}

fn write_verified(
    out: &mut Output,
    input: &mut impl Read,
    buffer: &mut [u8],
    item: &str,
    parts: &[annex::Segment],
    pieces: &[Piece],
) -> Result<()> {
    for piece in pieces {
        piece.emit(out, input, buffer)?;
    }
    if input.read(&mut [0]).map_err(error)? != 0 {
        return Err("Source changed during LTFS write.".into());
    }
    let indexes = pieces
        .iter()
        .map(|piece| piece.verify(out.root()))
        .collect::<Result<Vec<_>>>()?;
    let volumes = parts
        .iter()
        .zip(&indexes)
        .map(|(p, index)| (p.volume_id.as_str(), index))
        .collect::<Vec<_>>();
    if common_pool(&volumes)?.is_none() || annex::spanning(&volumes, item)? != parts {
        return Err("Unexpected LTFS segment set after readback.".into());
    }
    Ok(())
}

/// Split one local regular file into fresh, independently readable LTFS
/// pairs named by VOLSER. The segment limit applies to logical payload bytes.
pub fn create_spanned(
    source: &Path,
    item: &str,
    first_id: &str,
    volume_name: &str,
    version: &str,
    segment_bytes: u64,
    dest: &Path,
) -> Result<Value> {
    if !XML_VERSIONS.contains(&version) {
        return Err("Choose LTFS XML version 2.4.0 or 2.5.0.".into());
    }
    tapecraft_ltfs::validate_volume(first_id, volume_name)?;
    let mut input = regular(source)?;
    let original = input.metadata().map_err(error)?;
    let total = original.len();
    let parts = segments(item, first_id, total, segment_bytes)?;
    let mut out = Output::begin_file(source, dest)?;
    ensure_space(out.root(), total)?;
    let mut buffer = vec![0; BLOCK];
    let pool = uuid()?;
    let (pieces, sha256, required) =
        prepare(&mut input, &mut buffer, &parts, volume_name, version, &pool)?;
    ensure_space(out.root(), required)?;
    let mut fresh = regular(source)?;
    write_verified(&mut out, &mut fresh, &mut buffer, item, &parts, &pieces)?;
    let current = archive::checked_metadata(source)?;
    if !current.is_file()
        || current.len() != total
        || current.modified().ok() != original.modified().ok()
    {
        return Err("Source changed during LTFS write.".into());
    }
    let evidence = pieces
        .iter()
        .map(|piece| {
            let mut v = json!(piece.segment);
            v["uuid"] = json!(piece.label.uuid);
            v["sha256"] = json!(piece.sha256);
            v
        })
        .collect::<Vec<_>>();
    out.commit();
    Ok(json!({
        "item_path":item, "written_bytes":total, "segment_bytes":segment_bytes,
        "segment_count":parts.len(), "volume_count":parts.len(), "volume_name":volume_name,
        "xml_version":version, "physical_io":false, "readback_verified":true,
        "verified_index_hashes":parts.len(), "sha256":sha256,
        "segments":evidence, "media_pool_uuid":pool,
    }))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
