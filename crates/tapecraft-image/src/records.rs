//! SIMH standard .tap transport, one file per partition. Byte positions in
//! these files are distinct from LTFS block numbers, which include marks.
use super::*;
use std::io::{BufReader, Seek, SeekFrom};
use tapecraft_ltfs::MAX_INDEX_BYTES;

pub(crate) const MAX_RECORD: u64 = 0xff_ffff;
pub(super) const MAX_RECORDS: usize = 24_000_000;
pub(crate) const NAMES: [&str; 2] = ["index.tap", "data.tap"];

pub(crate) struct Partition {
    file: File,
    offsets: Vec<u64>,
    lengths: Vec<u32>,
    pub end: u64,
    pub label: Label,
    pub vol1: Vec<u8>,
    pub indexes: Vec<Index>,
    pub complete: bool,
    pub remaining_xml: usize,
    metadata: Vec<std::ops::Range<usize>>,
}

fn word(file: &mut impl Read) -> Result<u32> {
    let mut bytes = [0; 4];
    file.read_exact(&mut bytes).map_err(error)?;
    Ok(u32::from_le_bytes(bytes))
}

impl Partition {
    pub fn open(path: &Path) -> Result<Self> {
        let file = regular(path)?;
        let size = file.metadata().map_err(error)?.len();
        let mut reader = BufReader::new(file);
        let mut end = 0;
        let mut offsets = Vec::new();
        let mut lengths = Vec::new();
        let mut truncated = false;
        while end < size {
            if size - end < 4 {
                truncated = true;
                break;
            }
            let n = word(&mut reader)?;
            if n == u32::MAX && end + 4 == size {
                break;
            }
            if u64::from(n) > MAX_RECORD || offsets.len() >= MAX_RECORDS {
                return Err("Unsupported, damaged or oversized partition record.".into());
            }
            let next = end + frame_size(n as u64);
            if next > size {
                truncated = true;
                break;
            }
            if n != 0 {
                reader.seek_relative(i64::from(n + n % 2)).map_err(error)?;
                if word(&mut reader)? != n {
                    return Err("Partition record length mismatch.".into());
                }
            }
            lengths.push(n);
            offsets.push(end);
            end = next;
        }
        let mut p = Self {
            file: reader.into_inner(),
            offsets,
            lengths,
            end,
            label: Label::default(),
            vol1: vec![],
            indexes: vec![],
            complete: false,
            remaining_xml: MAX_INDEX_BYTES * 2,
            metadata: std::iter::once(0..4).collect(),
        };
        p.vol1 = p.read_record(0, 80)?;
        check_vol1(&p.vol1)?;
        if p.length(1)? != 0 || p.length(3)? != 0 {
            return Err("Missing LTFS label file mark.".into());
        }
        p.label = parse_label(&p.read_record(2, 1 << 20)?)?;
        let block = p.label.block_size;
        if block > MAX_RECORD {
            return Err("LTFS block size exceeds standard .tap transport.".into());
        }
        let mut i = 4;
        let count = p.offsets.len();
        while i < count {
            let n = p.length(i)?;
            if n > block {
                return Err("Oversized LTFS logical record.".into());
            }
            if n != 0 {
                i += 1;
                continue;
            }
            // Both bookending marks belong to the index. Adjacent index
            // constructs therefore have two consecutive marks between them.
            let first = i + 1;
            let mut j = first;
            let mut bytes = 0;
            while j < count {
                let n = p.length(j)?;
                if n == 0 {
                    break;
                }
                if n > block || (j > first && p.length(j - 1)? != block) {
                    return Err("Invalid LTFS index record sequence.".into());
                }
                bytes += n as usize;
                if bytes > MAX_INDEX_BYTES {
                    return Err("Oversized LTFS index.".into());
                }
                j += 1;
            }
            if j == count {
                break;
            }
            if j == first {
                return Err("Unexpected empty LTFS index construct.".into());
            }
            p.remaining_xml = p
                .remaining_xml
                .checked_sub(bytes)
                .ok_or("Too much LTFS history metadata.")?;
            let mut xml = Vec::with_capacity(bytes);
            for k in first..j {
                xml.extend(p.read_record(k, block)?);
            }
            let index = parse_index(&xml)?;
            if !index.uuid.eq_ignore_ascii_case(&p.label.uuid)
                || index.location
                    != (Position {
                        partition: p.label.partition,
                        block: first as u64,
                    })
            {
                return Err("Invalid LTFS self pointer or volume UUID between index marks.".into());
            }
            p.metadata.push(i..j + 1);
            p.indexes.push(index);
            i = j + 1;
            p.complete = i == count && !truncated;
        }
        Ok(p)
    }

    pub fn count(&self) -> u64 {
        self.offsets.len() as u64
    }

    fn length(&self, i: usize) -> Result<u64> {
        self.lengths
            .get(i)
            .copied()
            .map(u64::from)
            .ok_or("Missing partition record.".into())
    }

    fn position(&mut self, i: usize, skip: u64) -> Result<()> {
        self.file
            .seek(SeekFrom::Start(self.offsets[i] + 4 + skip))
            .map_err(error)?;
        Ok(())
    }

    fn read_record(&mut self, i: usize, max: u64) -> Result<Vec<u8>> {
        let len = self.length(i)?;
        if len == 0 || len > max {
            return Err("Missing or oversized LTFS record.".into());
        }
        self.position(i, 0)?;
        let mut data = vec![0; len as usize];
        self.file.read_exact(&mut data).map_err(error)?;
        Ok(data)
    }

    /// Check bounds before streaming. Short blocks may terminate an extent
    /// but cannot be spliced together to satisfy an invalid byte count.
    pub fn extent(
        &mut self,
        e: &Extent,
        before: u64,
        mut output: Option<&mut dyn Write>,
    ) -> Result<()> {
        let mut i = usize::try_from(e.start.block).map_err(error)?;
        let mut skip = e.byte_offset;
        let mut left = e.byte_count;
        let mut buf = vec![0; if output.is_some() { BLOCK } else { 0 }];
        let limit = self.metadata.partition_point(|r| r.end <= i);
        while left != 0 {
            if i as u64 >= before || self.metadata.get(limit).is_some_and(|r| r.start <= i) {
                return Err("Extent points to metadata or future blocks.".into());
            }
            let len = self.length(i)?;
            if skip >= len || (left > len - skip && len != self.label.block_size) {
                return Err("Extent exceeds a short record or crosses a file mark.".into());
            }
            let n = left.min(len - skip);
            if let Some(sink) = output.as_mut() {
                self.position(i, skip)?;
                let mut remain = n;
                while remain != 0 {
                    let chunk = &mut buf[..remain.min(BLOCK as u64) as usize];
                    self.file.read_exact(chunk).map_err(error)?;
                    sink.write_all(chunk).map_err(error)?;
                    remain -= chunk.len() as u64;
                }
            }
            left -= n;
            skip = 0;
            i += 1;
        }
        Ok(())
    }

    /// Validate every emitted XML record against the plan, including
    /// intermediate states which a matching final Full cannot authenticate.
    pub fn verify_written(&mut self, earlier: &[Vec<u8>], full: &[u8]) -> Result<()> {
        let start = self
            .metadata
            .len()
            .checked_sub(earlier.len() + 1)
            .filter(|&i| i > 0)
            .ok_or("Missing LTFS checkpoint during readback.")?;
        let block = self.label.block_size;
        for (i, xml) in earlier.iter().map(Vec::as_slice).chain([full]).enumerate() {
            let range = self.metadata[start + i].clone();
            let chunks = xml.chunks(block as usize);
            if range.len() != chunks.len() + 2 {
                return Err("Unexpected LTFS checkpoint framing.".into());
            }
            for (record, expected) in (range.start + 1..range.end - 1).zip(chunks) {
                if self.read_record(record, block)? != expected {
                    return Err("LTFS checkpoint readback mismatch.".into());
                }
            }
        }
        Ok(())
    }

    pub fn after_index(&self, pos: Position) -> Result<u64> {
        let span = self
            .metadata
            .iter()
            .skip(1)
            .find(|r| self.label.partition == pos.partition && (r.start + 1) as u64 == pos.block)
            .ok_or("Missing confirmed LTFS index.")?;
        Ok(self.offsets.get(span.end).copied().unwrap_or(self.end))
    }

    pub fn prefix(&mut self, out: &mut impl Write) -> Result<String> {
        self.copy_bytes(self.end, out)
    }

    pub fn copy_bytes(&mut self, bytes: u64, out: &mut impl Write) -> Result<String> {
        self.file.rewind().map_err(error)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; BLOCK];
        let mut remain = bytes;
        while remain > 0 {
            let chunk = &mut buf[..remain.min(BLOCK as u64) as usize];
            self.file.read_exact(chunk).map_err(error)?;
            hash.update(&*chunk);
            out.write_all(chunk).map_err(error)?;
            remain -= chunk.len() as u64;
        }
        Ok(format!("{:x}", hash.finalize()))
    }
}

fn check_vol1(v: &[u8]) -> Result<()> {
    if v.len() != 80
        || &v[..4] != b"VOL1"
        || !v.iter().all(|c| (32..=126).contains(c))
        || &v[10..37] != b"L             LTFS         "
        || v[51..79] != [b' '; 28]
        || v[79] != b'4'
    {
        return Err("Invalid LTFS VOL1 record.".into());
    }
    Ok(())
}

pub fn frame_size(n: u64) -> u64 {
    if n == 0 { 4 } else { n + 8 + n % 2 }
}

pub fn record(f: &mut impl Write, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 > MAX_RECORD {
        return Err("Record too long.".into());
    }
    let size = (bytes.len() as u32).to_le_bytes();
    f.write_all(&size).map_err(error)?;
    if !bytes.is_empty() {
        f.write_all(bytes).map_err(error)?;
        if bytes.len() % 2 == 1 {
            f.write_all(&[0]).map_err(error)?;
        }
        f.write_all(&size).map_err(error)?;
    }
    Ok(())
}
