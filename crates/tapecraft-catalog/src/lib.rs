//! Offline search over immutable TapeCraft LTFS metadata. A catalog is a
//! local observation, never authority to access a drive or restore a file.

mod reference;
mod store;

pub use reference::{Reference, export, read_reference};

use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use tapecraft_archive::{Manifest, tape};
use tapecraft_ltfs::{self as ltfs, MAX_INDEX_BYTES, Payload, Plan};
use unicode_normalization::UnicodeNormalization;

const PAGE: u64 = 50;
const INVALID: &str = "Invalid TapeCraft index or manifest.";
const MISMATCH: &str = "Different metadata for this volume UUID and generation. Catalog unchanged.";

/// A preflight in the caller's existing folder, not a reservation. The caller
/// must keep the catalog stable between this check and the write.
pub fn ensure_unused(root: &Path, volume_id: &str) -> Result<(), String> {
    ltfs::validate_volume(volume_id, "Catalog")?;
    store::scan(root, |snapshot, _| {
        if snapshot.plan.volume_id == volume_id {
            return Err("Volume ID already exists in this catalog. Choose another ID.".into());
        }
        Ok(())
    })?
    .check_capacity(1, 1)
}

/// Add an index or attach the manifest from a successful payload readback.
/// Existing observations are immutable, even when two tapes share a VOLSER.
pub fn save(root: &Path, plan: &Plan, verified: Option<&Manifest>) -> Result<String, String> {
    let candidate = Snapshot::parse(&plan.vol1, &plan.label_a, &plan.label_b, &plan.index_a)?;
    if &candidate.plan != plan {
        return Err(INVALID.into());
    }
    let evidence = verified.map(|m| candidate.encode_manifest(m)).transpose()?;
    drop(candidate);

    let mut existing = false;
    let mut has_evidence = false;
    let mut conflict = false;
    let catalog = store::scan(root, |snapshot, manifest| {
        if snapshot
            .plan
            .volume_uuid
            .eq_ignore_ascii_case(&plan.volume_uuid)
        {
            if &snapshot.plan != plan
                || (manifest.is_some() && verified.is_some() && manifest != verified)
            {
                return Err(MISMATCH.into());
            }
            existing = true;
            has_evidence = manifest.is_some();
        } else if snapshot.plan.volume_id == plan.volume_id {
            conflict = true;
        }
        Ok(())
    })?;
    if !existing || (evidence.is_some() && !has_evidence) {
        catalog.append(plan, existing, evidence.as_deref())?;
    }
    let mut status = if has_evidence || verified.is_some() {
        String::from("Catalog contains the index and verified manifest.")
    } else {
        String::from("Catalog contains the index only.")
    };
    if conflict {
        status.push_str(" Volume ID conflict. A different UUID uses this ID.");
    }
    Ok(status)
}

/// The one archive tree supported by direct recovery and offline search.
/// Both callers validate the original labels and index before trusting counts.
pub struct Snapshot {
    pub plan: Plan,
    pub directories: Vec<String>,
    pub files: Vec<Payload>,
    pub manifest_bytes: usize,
    pub total: u64,
}

impl Snapshot {
    pub fn parse(vol1: &[u8], a: &[u8], b: &[u8], index: &[u8]) -> Result<Self, String> {
        let (plan, directories, files) = ltfs::read_plan(vol1, a, b, index)?;
        let mut directories = directories.into_iter();
        let mut files = files.into_iter();
        let first = files.next().ok_or(INVALID)?;
        if first.path != "manifest.json"
            || !(1..=MAX_INDEX_BYTES as u64).contains(&first.bytes)
            || directories.next().as_deref() != Some("data")
        {
            return Err(INVALID.into());
        }
        let relative = |p: String| p.strip_prefix("data/").map(str::to_owned).ok_or(INVALID);
        let directories = directories.map(relative).collect::<Result<Vec<_>, _>>()?;
        let mut files: Vec<_> = files.collect();
        let mut total = 0u64;
        for file in &mut files {
            file.path = relative(std::mem::take(&mut file.path))?;
            total = total.checked_add(file.bytes).ok_or(INVALID)?;
        }
        if !files.is_sorted_by(|a, b| a.path < b.path) || total > tape::MAX_BYTES {
            return Err(INVALID.into());
        }
        Ok(Self {
            plan,
            directories,
            files,
            manifest_bytes: first.bytes as usize,
            total,
        })
    }

    pub fn decode_manifest(&self, bytes: &[u8]) -> Result<Manifest, String> {
        if bytes.len() != self.manifest_bytes {
            return Err(INVALID.into());
        }
        // Canonical manifests contain no quoted characters in portable paths.
        // Bound array expansion before deserializing a potentially hostile JSON.
        let quotes = 10 + 2 * self.directories.len() + 10 * self.files.len();
        if bytes.iter().filter(|&&b| b == b'"').count() != quotes {
            return Err(INVALID.into());
        }
        let manifest = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if self.encode_manifest(&manifest)? != bytes {
            return Err(INVALID.into());
        }
        Ok(manifest)
    }

    fn encode_manifest(&self, manifest: &Manifest) -> Result<Vec<u8>, String> {
        if manifest.format != "tapecraft-archive-v1"
            || manifest.total_bytes != self.total
            || manifest.directories != self.directories
            || manifest.files.len() != self.files.len()
            || manifest.files.iter().zip(&self.files).any(|(m, f)| {
                m.path != f.path
                    || m.bytes != f.bytes
                    || m.sha256.len() != 64
                    || !m
                        .sha256
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
        {
            return Err(INVALID.into());
        }
        let bytes = serde_json::to_vec_pretty(manifest).map_err(|_| INVALID)?;
        if bytes.len() != self.manifest_bytes {
            return Err(INVALID.into());
        }
        Ok(bytes)
    }

    fn matches(&self, query: &str) -> bool {
        let plan = &self.plan;
        format!("{}L8", plan.volume_id).contains(query)
            || plan.volume_name.to_uppercase().contains(query)
            || plan.volume_uuid.to_ascii_uppercase().contains(query)
    }
}

/// Empty query lists tapes. A tape match lists its contents. Source paths are
/// display strings only. Directory rows have a path and no byte count.
pub fn search(root: &Path, query: &str, page: u32) -> Result<Value, String> {
    if page == 0 || query.len() > 4096 {
        return Err("Use a page starting at 1 and at most 4096 query bytes.".into());
    }
    let query = query.nfc().collect::<String>().to_uppercase();
    let offset = u64::from(page - 1) * PAGE;
    let mut counts = HashMap::<String, usize>::new();
    let mut preview = Vec::new();
    let mut matches = 0u64;
    let mut tape_count = 0u64;
    store::scan(root, |snapshot, manifest| {
        let plan = &snapshot.plan;
        *counts.entry(plan.volume_id.clone()).or_default() += 1;
        tape_count += 1;
        let mut emit = |path: Option<&str>, bytes: Option<u64>| {
            if (offset..offset + PAGE).contains(&matches) {
                preview.push(json!({
                    "volume_id": plan.volume_id, "volume_name": plan.volume_name,
                    "volume_uuid": plan.volume_uuid, "generation": 1, "timestamp": plan.timestamp,
                    "file_count": snapshot.files.len(), "total_bytes": snapshot.total,
                    "path": path, "bytes": bytes, "verified": manifest.is_some()
                }));
            }
            matches += 1;
        };
        let whole = snapshot.matches(&query);
        if query.is_empty()
            || (whole && snapshot.directories.is_empty() && snapshot.files.is_empty())
        {
            emit(None, None);
        } else {
            for path in &snapshot.directories {
                if whole || path.to_uppercase().contains(&query) {
                    emit(Some(path), None);
                }
            }
            for file in &snapshot.files {
                if whole || file.path.to_uppercase().contains(&query) {
                    emit(Some(&file.path), Some(file.bytes));
                }
            }
        }
        Ok(())
    })?;
    // A conflicting tape may be on another page or outside the query.
    for row in &mut preview {
        let id = row["volume_id"].as_str().ok_or(INVALID)?;
        row["conflict"] = Value::Bool(counts[id] > 1);
    }
    Ok(json!({
        "preview": preview, "match_count": matches, "tape_count": tape_count,
        "truncated": matches > offset + PAGE
    }))
}
