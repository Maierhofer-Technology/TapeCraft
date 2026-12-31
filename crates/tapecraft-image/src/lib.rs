//! Device-free LTFS volume access. Inputs are two regular SIMH record
//! captures. No device handle, physical command or implicit repair exists.
mod attributes;
mod history;
mod records;
mod recovery;
mod spanned;
pub use spanned::restore_spanned;
mod update;
use history::{Volume, partition, unique_paths};
use records::{NAMES, Partition};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tapecraft_archive::{self as archive, Output};
use tapecraft_ltfs::{BLOCK, standard::*};
pub use update::{Change, apply, create, create_version, plan};

type Result<T> = std::result::Result<T, String>;
const HASH: &str = "ltfs.hash.sha256sum";
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn regular(path: &Path) -> Result<File> {
    if !archive::checked_metadata(path)?.is_file() {
        return Err("Expected a regular file.".into());
    }
    File::open(path).map_err(error)
}

fn digest(file: &mut impl Read) -> Result<String> {
    let mut sha = Sha256::new();
    io::copy(file, &mut sha).map_err(error)?;
    Ok(format!("{:x}", sha.finalize()))
}

fn check_hashes(e: &Entry) -> Result<()> {
    for attr in &e.xattrs {
        if let Some(algo) = attr.key.strip_prefix("ltfs.hash.") {
            let n = match algo {
                "crc32sum" => 8,
                "md5sum" => 32,
                "sha1sum" => 40,
                "sha256sum" => 64,
                "sha512sum" => 128,
                _ => return Err("Reserved LTFS hash type.".into()),
            };
            if e.directory
                || e.symlink.is_some()
                || attr.binary
                || attr.value.len() != n
                || !attr.value.iter().all(u8::is_ascii_hexdigit)
            {
                return Err("Malformed LTFS checksum attribute.".into());
            }
        }
        if attr.key.starts_with("ltfs.mediaPool.")
            && (!e.path.is_empty()
                || attr.binary
                || !matches!(
                    attr.key.as_str(),
                    "ltfs.mediaPool.name" | "ltfs.mediaPool.uuid"
                ))
        {
            return Err("Invalid LTFS media pool entry.".into());
        }
        if attr.key == "ltfs.mediaPool.uuid"
            && (attr.value.len() != 36
                || !attr.value.iter().enumerate().all(|(i, c)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        *c == b'-'
                    } else {
                        c.is_ascii_hexdigit()
                    }
                }))
        {
            return Err("Invalid LTFS media pool UUID.".into());
        }
    }
    Ok(())
}

pub fn browse(root: &Path, generation: Option<u64>, query: &str, page: u32) -> Result<Value> {
    if page == 0 || query.len() > 4096 {
        return Err("Use a positive page and a query up to 4096 bytes.".into());
    }
    let volume = Volume::open(root)?;
    let index = volume.selected(generation)?;
    let mut info = volume.describe(index)?;
    info["ltfs"] = attributes::volume(&volume, index);
    let q = query.to_lowercase();
    let mut items = index
        .entries
        .iter()
        .filter(|e| !e.path.is_empty() && (q.is_empty() || e.path.to_lowercase().contains(&q)))
        .collect::<Vec<_>>();
    items.sort_by_key(|e| &e.path);
    let offset = (page as usize - 1).saturating_mul(50);
    let preview=items.iter().skip(offset).take(50).map(|e|json!({
        "path":e.path,"directory":e.directory,"bytes":e.length,"uid":e.uid,"link":e.symlink,
        "readonly":e.readonly,"open_for_write":e.open_for_write,"modify_time":e.modify_time,
        "extents":e.extents.len(),"attributes":e.xattrs.len(),
        "ltfs":attributes::object(e),
        "permission_audit":match annex::permissions(e){Ok(p)=>json!(p),Err(_)=>json!("Unrecognized or invalid permission metadata")},
        "sha256":e.xattrs.iter().find(|a|a.key==HASH).map(|a|String::from_utf8_lossy(&a.value))
    })).collect::<Vec<_>>();
    info["match_count"] = json!(items.len());
    info["page"] = json!(page);
    info["truncated"] = json!(items.len() > offset.saturating_add(50));
    info["preview"] = json!(preview);
    Ok(info)
}

fn under(path: &str, root: &str) -> bool {
    root.is_empty() || path == root || path.strip_prefix(root).is_some_and(|s| s.starts_with('/'))
}

fn ensure_space(parent: &Path, required: u64) -> Result<()> {
    let free = fs2::available_space(parent).map_err(error)?;
    if required > free {
        return Err(format!(
            "Insufficient space. Need {required} bytes, {free} available."
        ));
    }
    Ok(())
}

struct Checked<'a> {
    file: Option<&'a mut File>,
    hash: Sha256,
}

impl Checked<'_> {
    fn hole(&mut self, n: u64) -> Result<()> {
        use io::{Seek, SeekFrom};
        if n > 0 {
            if let Some(f) = &mut self.file {
                f.seek(SeekFrom::Current(n as i64)).map_err(error)?;
            }
            io::copy(&mut io::repeat(0).take(n), &mut self.hash).map_err(error)?;
        }
        Ok(())
    }
}

impl Write for Checked<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(f) = &mut self.file {
            f.write_all(bytes)?;
        }
        self.hash.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if let Some(f) = &mut self.file {
            f.flush()?;
        }
        Ok(())
    }
}

/// Seek over holes and hash their logical zeros. Readback of the destination
/// is independent of any SHA-256 attribute recorded by the producer.
fn extract(parts: &mut [Partition; 2], e: &Entry, file: Option<&mut File>) -> Result<String> {
    if e.directory || e.symlink.is_some() || e.length > archive::tape::MAX_BYTES {
        return Err("Select a regular file within the extraction limit.".into());
    }
    let mut checked = Checked {
        file,
        hash: Sha256::new(),
    };
    let mut pos = 0;
    for ext in &e.extents {
        checked.hole(
            ext.file_offset
                .checked_sub(pos)
                .ok_or("Overlapping LTFS file offsets.")?,
        )?;
        partition(parts, ext.start.partition)?.extent(ext, u64::MAX, Some(&mut checked))?;
        pos = ext
            .file_offset
            .checked_add(ext.byte_count)
            .ok_or("File too large.")?;
    }
    checked.hole(
        e.length
            .checked_sub(pos)
            .ok_or("Extent past end of file.")?,
    )?;
    if let Some(f) = checked.file {
        use std::io::Seek;
        let end = f.stream_position().map_err(error)?;
        f.set_len(end).map_err(error)?;
    }
    let sha = format!("{:x}", checked.hash.finalize());
    if let Some(expected) = e.xattrs.iter().find(|a| a.key == HASH)
        && !expected.value.eq_ignore_ascii_case(sha.as_bytes())
    {
        return Err(format!("LTFS SHA-256 mismatch for {}.", e.path));
    }
    Ok(sha)
}

pub fn restore(root: &Path, generation: Option<u64>, item: &str, dest: &Path) -> Result<Value> {
    let mut volume = Volume::open(root)?;
    let index = volume.selected(generation)?;
    let mut info = volume.describe(index)?;
    if !index.entries.iter().any(|e| e.path == item) {
        return Err("No such LTFS selection.".into());
    }
    let mut selected = index
        .entries
        .iter()
        .filter(|e| !e.path.is_empty() && under(&e.path, item))
        .cloned()
        .collect::<Vec<_>>();
    selected.sort_by(|a, b| a.path.cmp(&b.path));
    let cut = item.rfind('/').map_or(0, |i| i + 1);
    let mut total = 0u64;
    let mut count = 0;
    let mut checks = 0;
    for e in &selected {
        if e.symlink.is_some() {
            return Err("Selection contains a symbolic link. Choose regular files or folders without links.".into());
        }
        if e.open_for_write {
            return Err("Selection contains an unfinished file.".into());
        }
        total = total
            .checked_add(e.length)
            .filter(|n| *n <= archive::tape::MAX_BYTES)
            .ok_or("Selection exceeds 10 TB.")?;
        if !e.directory {
            count += 1;
        }
        if e.xattrs.iter().any(|a| a.key == HASH) {
            checks += 1;
        }
    }
    ensure_space(dest.parent().ok_or("Missing destination parent.")?, total)?;
    let mut output = Output::begin(&volume.root, dest)?;
    for e in &selected {
        let local = &e.path[cut..];
        if e.directory {
            output.create_directory(local)?;
        } else {
            let mut f = output.create_file(local)?;
            let expected = extract(&mut volume.parts, e, Some(&mut f))?;
            f.sync_all().map_err(error)?;
            drop(f);
            if digest(&mut regular(&output.root().join(local))?)? != expected {
                return Err("Destination SHA-256 readback failed.".into());
            }
        }
    }
    output.commit();
    info["restored_files"] = json!(count);
    info["restored_bytes"] = json!(total);
    info["verified_index_hashes"] = json!(checks);
    info["readback_verified"] = json!(true);
    Ok(info)
}

#[cfg(test)]
mod tests;
