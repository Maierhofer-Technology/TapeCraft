//! Sync a consistent pair or salvage the last confirmed state to a fresh pair. Both endpoints must already have been
//! confirmed by the chain reader. Never synthesize a missing label or index.
use super::*;

pub(super) fn copy_pair(
    volume: &mut Volume,
    change: &Change,
    approval: Option<(&str, &Path)>,
) -> Result<Value> {
    let sync = change.kind == "sync";
    if volume.consistent != sync
        || change.source.is_some()
        || !change.item_path.is_empty()
        || !change.new_path.is_empty()
    {
        return Err("Sync requires a consistent pair and recovery requires an interrupted pair. Neither takes a source or item path.".into());
    }
    let head = volume.head();
    let stops = [
        head.location,
        head.previous.ok_or("Missing data checkpoint.")?,
    ];
    let mut info = volume.describe(head)?;
    let mut sizes = [0u64; 2];
    let mut removed = 0;
    let mut fingerprints = Vec::new();
    let mut prefixes = Vec::new();
    for (i, p) in volume.parts.iter_mut().enumerate() {
        let mut f = regular(&volume.root.join(NAMES[i]))?;
        let len = f.metadata().map_err(error)?.len();
        sizes[i] = if sync { len } else { p.after_index(stops[i])? };
        removed += len.checked_sub(sizes[i]).ok_or("Truncated checkpoint.")?;
        fingerprints.push(digest(&mut f)?);
        prefixes.push(p.copy_bytes(sizes[i], &mut io::sink())?);
    }
    if !sync && removed == 0 {
        return Err("No recoverable LTFS tail.".into());
    }
    let checked = update::verify_history(volume)?;
    let request = json!([
        "ltfs-copy-1",
        change.kind,
        env!("CARGO_PKG_VERSION"),
        volume.root,
        stops,
        sizes,
        fingerprints,
        prefixes
    ]);
    let id = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&request).map_err(error)?)
    );
    let required = sizes[0] + sizes[1];
    if let Some((approved, dest)) = approval {
        if approved != id {
            return Err("Copy plan changed. Review the current checkpoints.".into());
        }
        ensure_space(dest.parent().ok_or("Missing output parent.")?, required)?;
        let mut out = Output::begin(&volume.root, dest)?;
        for i in [1, 0] {
            let mut file = out.create_file(NAMES[i])?;
            if volume.parts[i].copy_bytes(sizes[i], &mut file)? != prefixes[i] {
                return Err("Copy input changed.".into());
            }
            file.sync_all().map_err(error)?;
        }
        let copy = Volume::open(out.root())?;
        if !copy.consistent || copy.head() != volume.head() {
            return Err("Output pair failed LTFS validation.".into());
        }
        for (i, name) in NAMES.iter().enumerate() {
            if digest(&mut regular(&out.root().join(name))?)? != prefixes[i]
                || digest(&mut regular(&volume.root.join(name))?)? != fingerprints[i]
            {
                return Err("Inputs or copy changed.".into());
            }
        }
        info = copy.describe(copy.head())?;
        info["readback_verified"] = json!(true);
        out.commit();
    } else if !sync {
        info["warning"] = json!(
            "Recovery copies only the last confirmed pair. Preserve the originals for inspection of all later records."
        );
    }
    if sync {
        info["previous_generation"] = info["generation"].clone();
        info["added_bytes"] = json!(0);
        info["comment"] = json!(volume.head().comment.as_deref().unwrap_or_default());
        info["incremental_interval"] = json!(0);
        info["incremental_count"] = json!(0);
        info["placement"] = json!("data");
    }
    info["change"] = json!(change.kind);
    info["excluded_bytes"] = json!(removed);
    info["plan_id"] = json!(id);
    info["required_bytes"] = json!(required);
    info["index_partition_bytes"] = json!(sizes[0]);
    info["data_partition_bytes"] = json!(sizes[1]);
    info["verified_historical_hashes"] = json!(checked);
    Ok(info)
}
