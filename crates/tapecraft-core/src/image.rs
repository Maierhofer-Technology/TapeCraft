//! Resolve every file capability before entering the device-free backend.
use super::{Access, Action, Arguments, Outcome, report};
use std::path::Path;
use tapecraft_image as image;

pub(super) fn run(action: Action, input: Arguments, access: &Access) -> Result<Outcome, String> {
    let generation = match input.generation.as_deref().unwrap_or_default() {
        "" => None,
        s if !s.starts_with('0') && s.bytes().all(|c| c.is_ascii_digit()) => {
            Some(s.parse::<u64>().map_err(|_| "Invalid generation number.")?)
        }
        _ => return Err("Use a positive generation number or leave it empty for latest.".into()),
    };
    let root = || access.input(input.image.as_deref().unwrap_or_default());
    let dest = || access.destination(input.destination.as_deref().unwrap_or_default());
    let source = input.source.as_deref().unwrap_or_default();
    let source_file = || {
        let file = Path::new(source);
        let dir = file
            .parent()
            .and_then(Path::to_str)
            .ok_or("Missing source folder.")?;
        tapecraft_archive::new_child(
            &access.input(dir)?,
            file.file_name().ok_or("Missing file name.")?,
        )
    };
    let version = || {
        input
            .xml_version
            .as_deref()
            .ok_or("Choose an LTFS XML version.")
    };
    let item = input.item_path.as_deref().unwrap_or_default();
    let (label, evidence, details) = match action {
        Action::BrowseLtfs => (
            "LTFS image",
            "ltfs_image",
            image::browse(
                &root()?,
                generation,
                input.query.as_deref().unwrap_or_default(),
                input.page.ok_or("Choose a page.")?,
            )?,
        ),
        Action::RestoreLtfs => (
            "Restored and checked",
            "ltfs_restore",
            image::restore(&root()?, generation, item, &dest()?)?,
        ),
        Action::RestoreSpannedLtfs => (
            "Reassembled and checked",
            "ltfs_spanned_restore",
            image::restore_spanned(&root()?, item, &dest()?)?,
        ),
        Action::CreateLtfs => (
            "Created and checked",
            "ltfs_create",
            image::create_version(
                &access.input(source)?,
                input.volume_id.as_deref().unwrap_or_default(),
                input.volume_name.as_deref().unwrap_or_default(),
                &dest()?,
                version()?,
            )?,
        ),
        Action::CreateSpannedLtfs => (
            "Split and checked",
            "ltfs_spanned_create",
            image::create_spanned(
                &source_file()?,
                item,
                input.volume_id.as_deref().unwrap_or_default(),
                input.volume_name.as_deref().unwrap_or_default(),
                version()?,
                input.segment_bytes.ok_or("Choose the segment size.")?,
                &dest()?,
            )?,
        ),
        Action::PlanLtfs | Action::ApplyLtfs => {
            let kind = input.change.as_deref().unwrap_or_default();
            let path = match kind {
                "append" => Some(access.input(source)?),
                "add" | "replace" => Some(source_file()?),
                "rename" | "delete" | "commit" | "sync" | "recover" | "lock" | "unlock"
                | "permlock"
                    if source.is_empty() =>
                {
                    None
                }
                _ => return Err("Unknown change or unexpected source.".into()),
            };
            let change = image::Change {
                kind,
                source: path.as_deref(),
                item_path: item,
                new_path: input.new_path.as_deref().unwrap_or_default(),
            };
            let options = image::Options {
                comment: input.comment.as_deref().ok_or("Missing comment.")?,
                placement: input.placement.as_deref().ok_or("Missing placement.")?,
                incremental_interval: input
                    .incremental_interval
                    .ok_or("Missing incremental interval.")?,
            };
            if action == Action::PlanLtfs {
                (
                    "Review LTFS update",
                    "ltfs_plan",
                    image::plan_with(&root()?, &change, &options)?,
                )
            } else {
                (
                    "Updated and checked copy",
                    "ltfs_apply",
                    image::apply_with(
                        &root()?,
                        &change,
                        &options,
                        input.plan_id.as_deref().unwrap_or_default(),
                        &dest()?,
                    )?,
                )
            }
        }
        _ => return Err("Expected an LTFS image command.".into()),
    };
    if matches!(
        action,
        Action::CreateSpannedLtfs | Action::RestoreSpannedLtfs
    ) {
        let bytes = if action == Action::CreateSpannedLtfs {
            "written_bytes"
        } else {
            "restored_bytes"
        };
        return Ok(report(
            format!(
                "{label} · {} segments · {} bytes",
                details["segment_count"], details[bytes]
            ),
            evidence,
            details,
        ));
    }
    let files = details["restored_files"]
        .as_u64()
        .unwrap_or_else(|| details["file_count"].as_u64().unwrap_or_default());
    let bytes = details["restored_bytes"]
        .as_u64()
        .unwrap_or_else(|| details["total_bytes"].as_u64().unwrap_or_default());
    let count = |n| if n == 1 { "" } else { "s" };
    Ok(report(
        format!(
            "{label} · generation {} · {files} file{} · {bytes} byte{}",
            details["generation"],
            count(files),
            count(bytes)
        ),
        evidence,
        details,
    ))
}

/// A standalone document never proves partition consistency. A directory-only
/// export without a preface remains useful as an explicitly unvalidated list.
pub(super) fn inspect(xml: &[u8]) -> Result<Outcome, String> {
    use serde_json::json;
    use tapecraft_ltfs::standard::{parse_index, parse_label};
    let text = std::str::from_utf8(xml).map_err(|_| "LTFS XML requires UTF-8.")?;
    if text.contains("<ltfslabel")
        && !text.contains("<ltfsindex")
        && !text.contains("<ltfsincrementalindex")
    {
        let l = parse_label(xml)?;
        return Ok(report(
            format!("LTFS {} · label · partition {}", l.version, l.partition),
            "ltfs_label_xml",
            json!({
                "version":l.version,"volume_uuid":l.uuid,"creator":l.creator,"timestamp":l.format_time,
                "partition":l.partition,"index_partition":l.index_partition,"data_partition":l.data_partition,
                "block_bytes":l.block_size,"compression":l.compression,"physical_io":false
            }),
        ));
    }
    let index = match parse_index(xml) {
        Ok(i) => i,
        Err(e) if text.contains("<ltfsincrementalindex") => {
            return Err(format!("Incremental LTFS index: {e}"));
        }
        Err(e)
            if text.contains("<volumeuuid")
                || text.contains("<creator")
                || text.contains("<location") =>
        {
            return Err(e);
        }
        Err(_) => {
            let tree = tapecraft_ltfs::inspect(xml)?;
            let mut info = json!(tree);
            info["warning"] = json!(
                "Tree preview only. Missing LTFS preface. No structural or payload verification."
            );
            info["physical_io"] = json!(false);
            return Ok(report(
                format!(
                    "LTFS tree preview · generation {} · {} files",
                    tree.generation, tree.file_count
                ),
                "ltfs_index_xml",
                info,
            ));
        }
    };
    let mut preview = Vec::new();
    let mut files = 0usize;
    let mut dirs = 0usize;
    let mut bytes = 0u64;
    let mut changes = 0usize;
    for e in &index.entries {
        if e.directory {
            dirs += 1;
        } else {
            files += 1;
            bytes = bytes
                .checked_add(e.length)
                .ok_or("LTFS file length overflow.")?;
        }
        if !e.path.is_empty() && (index.incremental || !e.directory) {
            changes += 1;
            if preview.len() < 50 {
                let length = (!e.directory && !e.deleted && e.delta.is_none_or(|d| d.length))
                    .then_some(e.length);
                preview.push(json!({"path":e.path,"bytes":length,"uid":e.uid,"directory":e.directory,"deleted":e.deleted,"link":e.symlink}));
            }
        }
    }
    let mut info = json!({"version":index.version,"volume_name":index.volume_name,"volume_uuid":index.uuid,"generation":index.generation,
        "incremental":index.incremental,"physical_io":false,"timestamp":index.update_time,"creator":index.creator,
        "partition":index.location.partition,"location":index.location,"previous":index.previous,
        "previous_incremental":index.previous_incremental,"locked":index.locked,
        "lock_state":if index.permanently_locked { "permlocked" } else if index.locked { "locked" } else { "unlocked" },
        "comment":index.comment,
        "preview":preview,"truncated":changes>50});
    let summary = if index.incremental {
        info["change_entries"] = json!(changes);
        info["warning"] =
            json!("Changes only. Load both partition files to reconstruct this generation.");
        format!(
            "LTFS {} · Incremental Index · generation {} · {changes} entries",
            index.version, index.generation
        )
    } else {
        info["total_bytes"] = json!(bytes);
        info["file_count"] = json!(files);
        info["directory_count"] = json!(dirs);
        format!(
            "LTFS {} · generation {} · {files} files · {bytes} bytes",
            index.version, index.generation
        )
    };
    Ok(report(summary, "ltfs_index_xml", info))
}
