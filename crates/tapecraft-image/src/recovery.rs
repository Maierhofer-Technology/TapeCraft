//! Explicit salvage to a new pair. Both endpoints must already have been
//! confirmed by the chain reader. Never synthesize a missing label or index.
use super::*;

pub(super) fn recover(
    volume: &mut Volume,
    change: &Change,
    approval: Option<(&str, &Path)>,
) -> Result<Value> {
    if volume.consistent
        || change.source.is_some()
        || !change.item_path.is_empty()
        || !change.new_path.is_empty()
    {
        return Err("Recovery requires an interrupted pair and no source or item paths.".into());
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
        sizes[i] = p.after_index(stops[i])?;
        let mut f = regular(&volume.root.join(NAMES[i]))?;
        let len = f.metadata().map_err(error)?.len();
        removed += len.checked_sub(sizes[i]).ok_or("Truncated checkpoint.")?;
        fingerprints.push(digest(&mut f)?);
        prefixes.push(p.copy_bytes(sizes[i], &mut io::sink())?);
    }
    if removed == 0 {
        return Err("No recoverable LTFS tail.".into());
    }
    let checked = update::verify_history(volume)?;
    let request = json!([
        "ltfs-recover-1",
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
            return Err("Recovery plan changed. Review the current checkpoints.".into());
        }
        ensure_space(dest.parent().ok_or("Missing output parent.")?, required)?;
        let mut out = Output::begin(&volume.root, dest)?;
        for i in [1, 0] {
            let mut file = out.create_file(NAMES[i])?;
            if volume.parts[i].copy_bytes(sizes[i], &mut file)? != prefixes[i] {
                return Err("Recovery input changed.".into());
            }
            file.sync_all().map_err(error)?;
        }
        let copy = Volume::open(out.root())?;
        if !copy.consistent || copy.head() != volume.head() {
            return Err("Recovered pair failed LTFS validation.".into());
        }
        for (i, name) in NAMES.iter().enumerate() {
            if digest(&mut regular(&out.root().join(name))?)? != prefixes[i]
                || digest(&mut regular(&volume.root.join(name))?)? != fingerprints[i]
            {
                return Err("Recovery inputs or copy changed.".into());
            }
        }
        info = copy.describe(copy.head())?;
        info["readback_verified"] = json!(true);
        out.commit();
    } else {
        info["warning"] = json!(
            "Recovery copies only the last confirmed pair. Preserve the originals for inspection of all later records."
        );
    }
    info["change"] = json!("recover");
    info["excluded_bytes"] = json!(removed);
    info["plan_id"] = json!(id);
    info["required_bytes"] = json!(required);
    info["index_partition_bytes"] = json!(sizes[0]);
    info["data_partition_bytes"] = json!(sizes[1]);
    info["verified_historical_hashes"] = json!(checked);
    Ok(info)
}
