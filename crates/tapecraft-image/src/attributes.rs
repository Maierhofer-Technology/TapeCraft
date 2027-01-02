//! Read-only projections of LTFS Annex C.1–4 for a selected checkpoint.
//! Never reflect a stored control as a command or infer device/MAM values.
use super::*;

fn position(p: Position) -> String {
    format!("{}:{}", p.partition, p.block)
}

pub fn volume(vol: &Volume, index: &Index) -> Value {
    let label = &vol.parts[0].label;
    let count = vol.increments.get(&index.generation).copied().unwrap_or(0);
    let mut values = json!({
        "ltfs.softwareProduct":"TapeCraft",
        "ltfs.softwareVendor":"Maierhofer Technology",
        "ltfs.softwareVersion":env!("CARGO_PKG_VERSION"),
        "ltfs.softwareFormatSpec":"2.5.0",
        "ltfs.driveEncryptionState":"unknown",
        "ltfs.driveEncryptionMethod":Value::Null,
        "ltfs.commitMessage":index.comment,
        "ltfs.indexVersion":index.version,
        "ltfs.indexType":if count==0 {"Full"}else{"Incr"},
        "ltfs.indexCreator":index.creator,
        "ltfs.indexGeneration":index.generation,
        "ltfs.indexLocation":position(index.location),
        "ltfs.indexPrevious":index.previous.map(position),
        "ltfs.indexPreviousIncremental":index.previous_incremental.map_or_else(||"z:0".to_string(),position),
        "ltfs.incrIndexCount":count,
        "ltfs.indexTime":index.update_time,
        "ltfs.labelVersion":label.version,
        "ltfs.labelCreator":label.creator,
        "ltfs.partitionMap":format!("I:{},D:{}",label.index_partition,label.data_partition),
        "ltfs.policyAllowUpdate":index.allow_policy_update,
        "ltfs.policyExists":index.policy.is_some(),
        "ltfs.policyMaxFileSize":index.policy.as_ref().map(|p|p.size),
        "ltfs.volumeBlocksize":label.block_size,
        "ltfs.volumeCompression":label.compression,
        "ltfs.volumeFormatTime":label.format_time,
        "ltfs.volumeName":index.volume_name,
        "ltfs.volumeSerial":vol.id,
        "ltfs.volumeUUID":index.uuid,
        "ltfs.volumeLockState":tapecraft_ltfs::coherency::protection::LockState::from_index(index).bits()
    });
    if let Some(root) = index.entries.iter().find(|e| e.path.is_empty()) {
        for a in &root.xattrs {
            if matches!(
                a.key.as_str(),
                "ltfs.mediaPool.name" | "ltfs.mediaPool.uuid"
            ) && a.value.len() <= 4096
            {
                values[&a.key] = json!(String::from_utf8_lossy(&a.value));
            }
        }
    }
    values
}

pub fn object(e: &Entry) -> Value {
    let first = e.extents.first().map(|e| e.start);
    json!({
        "ltfs.accessTime":e.access_time,
        "ltfs.backupTime":e.backup_time,
        "ltfs.changeTime":e.change_time,
        "ltfs.createTime":e.creation_time,
        "ltfs.modifyTime":e.modify_time,
        "ltfs.fileUID":e.uid,
        "ltfs.partition":first.map(|p|p.partition),
        "ltfs.startblock":first.map(|p|p.block),
        "ltfs.spannedFileOffset":e.xattrs.iter().find(|a|a.key=="ltfs.spannedFileOffset").and_then(|a|std::str::from_utf8(&a.value).ok()?.parse::<u64>().ok())
    })
}
