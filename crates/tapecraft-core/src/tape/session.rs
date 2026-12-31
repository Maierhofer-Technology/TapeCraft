//! One initial LTFS generation. The parent authorizes the command and selects
//! a drive. Only the transport owns device state and physical partition changes.
use super::*;
use archive::tape::{self as payload, Pending};
use scsi::transport::Session;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tapecraft_ltfs::{self as ltfs, BLOCK, MAX_INDEX_BYTES, Payload, Plan};

const INVALID: &str = "Expected a complete initial TapeCraft LTFS generation.";
const MISMATCH: &str = "Tape manifest or index differs from the expected layout.";
const _: () = assert!(BLOCK == payload::BLOCK);

use tapecraft_catalog::{Reference as ItemReference, Snapshot as Generation};

fn checked_size(plan: &Plan, payload_bytes: u64) -> Result<(), String> {
    let extra = 2 * plan.vol1.len()
        + plan.label_a.len()
        + plan.label_b.len()
        + plan.index_a.len()
        + plan.index_b.len();
    if payload_bytes > payload::MAX_BYTES - extra as u64 {
        return Err("The initial tape session supports at most 10 TB before compression.".into());
    }
    Ok(())
}

fn generated(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| "Cannot prepare LTFS volume metadata.")?;
    if !output.status.success() || output.stdout.len() > 128 {
        return Err("Cannot generate LTFS volume metadata.".into());
    }
    Ok(std::str::from_utf8(&output.stdout)
        .map_err(|_| INVALID)?
        .trim()
        .to_owned())
}

fn prepare(
    manifest: &archive::Manifest,
    compression: bool,
    uuid: &str,
    time: &str,
    volume_id: &str,
    volume_name: &str,
) -> Result<(Plan, Vec<u8>), String> {
    let json = serde_json::to_vec_pretty(manifest).map_err(|_| "Cannot encode tape manifest.")?;
    if json.len() > MAX_INDEX_BYTES {
        return Err("Tape manifest exceeds 64 MiB.".into());
    }
    let mut dirs = vec!["data".to_owned()];
    dirs.extend(manifest.directories.iter().map(|d| format!("data/{d}")));
    let mut files = vec![Payload {
        path: "manifest.json".into(),
        bytes: json.len() as u64,
    }];
    files.extend(manifest.files.iter().map(|f| Payload {
        path: format!("data/{}", f.path),
        bytes: f.bytes,
    }));
    let plan = ltfs::plan(
        uuid,
        time,
        &dirs,
        &files,
        compression,
        volume_id,
        volume_name,
    )?;
    checked_size(
        &plan,
        manifest
            .total_bytes
            .checked_add(json.len() as u64)
            .ok_or(INVALID)?,
    )?;
    Ok((plan, json))
}

fn write_generation(
    source: &Path,
    manifest: &archive::Manifest,
    plan: &Plan,
    json: &[u8],
    mut put: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(Duration, Duration), String> {
    // b: label construct, file extents, full index construct.
    for block in [&plan.vol1[..], &[], &plan.label_b, &[]] {
        put(block)?;
    }
    for block in json.chunks(BLOCK) {
        put(block)?;
    }
    let started = Instant::now();
    payload::send(source, manifest, &mut put)?;
    let queued = started.elapsed();
    put(&[])?;
    let elapsed = started.elapsed();
    for block in plan.index_b.chunks(BLOCK) {
        put(block)?;
    }
    put(&[])?;
    // a: the final label mark and the leading index mark are distinct.
    for block in [&plan.vol1[..], &[], &plan.label_a, &[], &[]] {
        put(block)?;
    }
    for block in plan.index_a.chunks(BLOCK) {
        put(block)?;
    }
    put(&[])?;
    Ok((elapsed, queued))
}

type Next<'a> = dyn FnMut() -> Result<Vec<u8>, String> + 'a;

fn expect(next: &mut Next<'_>, expected: &[u8]) -> Result<(), String> {
    if next()? != expected {
        return Err(MISMATCH.into());
    }
    Ok(())
}

// The first index has no trusted length. Require full non-final records
// and stop at its closing file mark before requesting any data partition bytes.
fn read_index(next: &mut Next<'_>) -> Result<Generation, String> {
    let vol1 = next()?;
    if vol1.len() != 80 || !vol1.starts_with(b"VOL1") || vol1[10] != b'L' {
        return Err(INVALID.into());
    }
    expect(next, &[])?;
    let label_a = next()?;
    expect(next, &[])?;
    expect(next, &[])?;
    let mut xml = Vec::new();
    loop {
        let block = next()?;
        if block.is_empty() {
            break;
        }
        if !xml.len().is_multiple_of(BLOCK)
            || block.len() > BLOCK
            || xml.len() + block.len() > MAX_INDEX_BYTES
        {
            return Err("Unexpected LTFS index record length.".into());
        }
        xml.extend_from_slice(&block);
    }
    expect(next, &vol1)?;
    expect(next, &[])?;
    let label_b = next()?;
    expect(next, &[])?;
    let generation = Generation::parse(&vol1, &label_a, &label_b, &xml)?;
    checked_size(
        &generation.plan,
        generation
            .total
            .checked_add(generation.manifest_bytes as u64)
            .ok_or(INVALID)?,
    )?;
    Ok(generation)
}

// A local reference names a selection only. Both the identity and the path
// must match the just-read LTFS index before taking any payload records.
fn check_reference(index: &Generation, item: &ItemReference) -> Result<(), String> {
    if item.volume_id != index.plan.volume_id
        || item.volume_uuid != index.plan.volume_uuid
        || item.volume_name != index.plan.volume_name
        || item.generation != 1
    {
        return Err("The loaded tape does not match the reference volume and generation.".into());
    }
    let found = if item.directory {
        item.path.is_empty() || index.directories.contains(&item.path)
    } else {
        index.files.iter().any(|file| file.path == item.path)
    };
    if !found {
        return Err("The reference path or item type differs from the tape index.".into());
    }
    Ok(())
}

fn read_files(
    next: &mut Next<'_>,
    generation: &Generation,
    destination: Option<&Path>,
    original: Option<&archive::Manifest>,
    selection: Option<&ItemReference>,
) -> Result<(archive::Manifest, Pending, Duration), String> {
    if let Some(item) = selection {
        check_reference(generation, item)?;
    }
    let mut bytes = Vec::with_capacity(generation.manifest_bytes);
    while bytes.len() < generation.manifest_bytes {
        let block = next()?;
        if block.len() != (generation.manifest_bytes - bytes.len()).min(BLOCK) {
            return Err(INVALID.into());
        }
        bytes.extend_from_slice(&block);
    }
    let manifest = generation.decode_manifest(&bytes)?;
    if original.is_some_and(|expected| expected != &manifest) {
        return Err(MISMATCH.into());
    }
    let started = Instant::now();
    let (manifest, output) = if let Some(item) = selection {
        payload::stage_selection(
            &manifest,
            destination.ok_or("Choose a new folder.")?,
            &item.path,
            item.directory,
            &mut *next,
        )?
    } else {
        let output = payload::stage_receive(&manifest, destination, &mut *next)?;
        (manifest, output)
    };
    let elapsed = started.elapsed();
    expect(next, &[])?;
    for block in generation.plan.index_b.chunks(BLOCK) {
        expect(next, block)?;
    }
    expect(next, &[])?;
    Ok((manifest, output, elapsed))
}

fn rate(bytes: u64, elapsed: Duration) -> Value {
    let seconds = elapsed.as_secs_f64();
    let speed = (seconds > 0.0).then(|| bytes as f64 / seconds / 1_000_000.0);
    json!({"bytes":bytes,"seconds":seconds,"mb_per_s":speed})
}

fn metadata(plan: &Plan, catalog: Option<&Path>, manifest: Option<&archive::Manifest>) -> Value {
    let status = match catalog {
        None => "No local catalog selected".to_owned(),
        Some(root) => match tapecraft_catalog::save(root, plan, manifest) {
            Ok(text) => text,
            Err(error) => {
                format!("Catalog not saved. {error} Retry Index tape without rewriting the tape.")
            }
        },
    };
    json!({"volume_id":plan.volume_id,"volume_name":plan.volume_name,"volume_uuid":plan.volume_uuid,
        "generation":1,"timestamp":plan.timestamp,"catalog_status":status,"physical_io":true,
        "compression":if plan.compression {"hardware"} else {"off"}})
}

fn write_failure(error: String) -> String {
    format!(
        "Write stopped. The cartridge may have changed or be incomplete. Do not retry automatically. {error}"
    )
}

// Keep the rollback guard until the destination itself has been re-opened
// and hashed. The selected manifest contains only the files written locally.
fn commit_output(
    output: Pending,
    destination: Option<&Path>,
    manifest: &archive::Manifest,
    performance: &mut Value,
) -> Result<(), String> {
    if let Some(path) = destination {
        let verify = Instant::now();
        if payload::snapshot(path)? != *manifest {
            return Err("Restored file hashes differ from the tape manifest.".into());
        }
        performance["destination"] = rate(manifest.total_bytes, verify.elapsed());
    }
    output.commit();
    Ok(())
}

fn transfer_report(
    action: Action,
    plan: &Plan,
    manifest: archive::Manifest,
    selection: Option<&ItemReference>,
    catalog: Option<&Path>,
    performance: Value,
) -> Outcome {
    let (info, summary, evidence) = if let Some(item) = selection {
        // A subset must never be published as a full catalog manifest.
        let mut info = metadata(plan, None, None);
        info["path"] = json!(item.path);
        info["directory"] = json!(item.directory);
        info["directory_count"] = json!(manifest.directories.len());
        info["payload_read"] = json!(true);
        (
            info,
            "Selection restored · SHA-256 verified",
            "tape_selection",
        )
    } else {
        let summary = if action == WriteTape {
            "Written and read back · SHA-256 verified"
        } else {
            "Restored · SHA-256 verified"
        };
        (
            metadata(plan, catalog, Some(&manifest)),
            summary,
            "tape_readback",
        )
    };
    let mut outcome = files(manifest, summary, evidence);
    for (key, value) in info.as_object().unwrap() {
        outcome.details[key] = value.clone();
    }
    outcome.details["performance"] = performance;
    outcome
}

pub(super) fn run(
    action: Action,
    drive: &scsi::Drive,
    input: Arguments,
    access: &Access,
    selection: Option<ItemReference>,
) -> Result<Outcome, String> {
    if (action == RestoreItem) != selection.is_some() {
        return Err("Restore item requires a validated reference.".into());
    }
    let mut original = None;
    let mut destination = None;
    let catalog = input
        .catalog
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| access.catalog(s))
        .transpose()?;
    let started = Instant::now();
    let mut performance = json!({"block_bytes":BLOCK});
    match action {
        WriteTape => {
            let source = access.input(input.source.as_deref().ok_or("Select a source folder.")?)?;
            let compression = input.compression.as_deref() == Some("hardware");
            let id = input.volume_id.as_deref().ok_or("Missing volume ID.")?;
            let name = input.volume_name.as_deref().ok_or("Missing volume name.")?;
            if let Some(root) = &catalog {
                if root.starts_with(&source) {
                    return Err("Keep the catalog outside the tape source.".into());
                }
                tapecraft_catalog::ensure_unused(root, id)?;
            }
            let hashing = Instant::now();
            let manifest = payload::snapshot(&source)?;
            performance["source"] = rate(manifest.total_bytes, hashing.elapsed());
            let uuid = generated("/usr/bin/uuidgen", &[])?.to_ascii_lowercase();
            let time = generated("/bin/date", &["-u", "+%Y-%m-%dT%H:%M:%S.000000000Z"])?;
            let (plan, json) = prepare(&manifest, compression, &uuid, &time, id, name)?;
            // Opening a writer can format the cartridge. Finish preflight first.
            let mut session = Session::open(drive, Some(compression))?;
            let (elapsed, queued) =
                write_generation(&source, &manifest, &plan, &json, |bytes| session.put(bytes))
                    .map_err(write_failure)?;
            performance["write"] = rate(manifest.total_bytes, elapsed);
            performance["write_buffered"] = rate(manifest.total_bytes, queued);
            session.finish().map_err(write_failure)?;
            original = Some((manifest, plan));
        }
        ReadTape | RestoreItem => {
            let path =
                access.destination(input.destination.as_deref().ok_or("Choose a new folder.")?)?;
            if !matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            {
                return Err("Choose a new, unused destination folder.".into());
            }
            destination = Some(path);
        }
        IndexTape => (),
        _ => return Err("Unsupported tape operation.".into()),
    }
    // A write always gets a separate read session. Fail closed even when the
    // helper reports an error only on closing the final session.
    let readback = || -> Result<Outcome, String> {
        let mut session = Session::open(drive, None)?;
        let generation = read_index(&mut || session.next_record())?;
        if action == IndexTape {
            session.finish()?;
            let preview: Vec<_> = generation
                .files
                .iter()
                .take(50)
                .map(|p| json!({"path":p.path,"bytes":p.bytes}))
                .collect();
            let mut info = metadata(&generation.plan, catalog.as_deref(), None);
            info["file_count"] = json!(generation.files.len());
            info["directory_count"] = json!(generation.directories.len());
            info["total_bytes"] = json!(generation.total);
            info["preview"] = json!(preview);
            info["truncated"] = json!(generation.files.len() > 50);
            info["payload_read"] = json!(false);
            return Ok(report(
                format!(
                    "LTFS · {} files · {} bytes · checksums not tested",
                    generation.files.len(),
                    generation.total
                ),
                "tape_index",
                info,
            ));
        }
        if original
            .as_ref()
            .is_some_and(|(_, plan)| plan != &generation.plan)
        {
            return Err(MISMATCH.into());
        }
        let (manifest, output, elapsed) = read_files(
            &mut || session.next_record(),
            &generation,
            destination.as_deref(),
            original.as_ref().map(|(m, _)| m),
            selection.as_ref(),
        )?;
        session.finish()?;
        commit_output(output, destination.as_deref(), &manifest, &mut performance)?;
        performance["read"] = rate(generation.total, elapsed);
        performance["total_seconds"] = json!(started.elapsed().as_secs_f64());
        Ok(transfer_report(
            action,
            &generation.plan,
            manifest,
            selection.as_ref(),
            catalog.as_deref(),
            performance,
        ))
    };
    readback().map_err(|error| if action==WriteTape {
        format!("Tape written. Readback failed. Do not rewrite. Retain the source and verify the tape separately. {error}")
    } else {error})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const ID: &str = "98557ca8-5e1b-46fa-a009-534e02e012d4";
    const TIME: &str = "2026-03-01T10:30:01.000000000Z";

    fn record(source: &Path) -> (archive::Manifest, Plan, Vec<Vec<u8>>) {
        fs::create_dir_all(source.join("empty")).unwrap();
        fs::write(source.join("hello"), b"example").unwrap();
        let m = payload::snapshot(source).unwrap();
        let (p, json) = prepare(&m, true, ID, TIME, "ARC001", "Test & Ä").unwrap();
        let mut blocks = vec![];
        write_generation(source, &m, &p, &json, |block| {
            blocks.push(block.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(
            blocks,
            [
                p.vol1.clone(),
                vec![],
                p.label_b.clone(),
                vec![],
                json,
                b"example".to_vec(),
                vec![],
                p.index_b.clone(),
                vec![],
                p.vol1.clone(),
                vec![],
                p.label_a.clone(),
                vec![],
                vec![],
                p.index_a.clone(),
                vec![]
            ]
        );
        // The helper reads the index partition first.
        blocks.rotate_left(9);
        (m, p, blocks)
    }

    #[test]
    fn legacy_012_stream_and_catalog_keep_the_original_creator() {
        let root = tempfile::tempdir().unwrap();
        let (manifest, current, mut blocks) = record(&root.path().join("source"));
        let creator = format!(
            "<creator>Maierhofer TapeCraft {} ",
            env!("CARGO_PKG_VERSION")
        );
        let mut rewritten = 0;
        for block in &mut blocks {
            if block.starts_with(b"<?xml") {
                let xml = std::str::from_utf8(block).unwrap();
                assert!(xml.contains(&creator));
                *block = xml
                    .replacen(&creator, "<creator>Maierhofer TapeCraft 0.1.2 ", 1)
                    .into_bytes();
                rewritten += 1;
            }
        }
        assert_eq!(rewritten, 4);
        let mut stream = blocks.into_iter();
        let mut next = || stream.next().ok_or_else(|| "unexpected end".to_owned());
        let generation = read_index(&mut next).unwrap();
        let (read, pending, _) =
            read_files(&mut next, &generation, None, Some(&manifest), None).unwrap();
        pending.commit();
        assert_eq!(manifest, read);
        assert!(stream.next().is_none());
        if env!("CARGO_PKG_VERSION") != "0.1.2" {
            assert_ne!(generation.plan, current);
        }
        tapecraft_catalog::save(root.path(), &generation.plan, Some(&read)).unwrap();
        let result = tapecraft_catalog::search(root.path(), "hello", 1).unwrap();
        assert_eq!(result["match_count"], 1);
        assert_eq!(result["preview"][0]["verified"], true);
        assert_eq!(result["preview"][0]["volume_uuid"], ID);
    }

    #[test]
    fn selection_requires_exact_identity_type_and_path_before_reading_payload() {
        let root = tempfile::tempdir().unwrap();
        let (manifest, plan, blocks) = record(&root.path().join("source"));
        let out = root.path().join("output");
        let mut stream = blocks.into_iter();
        let index = read_index(&mut || Ok(stream.next().unwrap())).unwrap();
        let item = || ItemReference {
            volume_id: plan.volume_id.clone(),
            volume_name: plan.volume_name.clone(),
            volume_uuid: plan.volume_uuid.clone(),
            generation: 1,
            path: "hello".into(),
            directory: false,
        };
        for bad in [
            ItemReference {
                volume_id: "ARC002".into(),
                ..item()
            },
            ItemReference {
                volume_name: "Other".into(),
                ..item()
            },
            ItemReference {
                volume_uuid: "98557ca8-5e1b-46fa-a009-534e02e012d5".into(),
                ..item()
            },
            ItemReference {
                generation: 2,
                ..item()
            },
            ItemReference {
                path: "Hello".into(),
                ..item()
            },
            ItemReference {
                directory: true,
                ..item()
            },
        ] {
            assert!(
                read_files(
                    &mut || panic!("wrong selection"),
                    &index,
                    Some(&out),
                    None,
                    Some(&bad)
                )
                .is_err()
            );
            assert!(!out.exists());
        }
        let mut damaged: Vec<_> = stream.clone().collect();
        let last_index = damaged.len() - 2;
        damaged[last_index][0] ^= 1;
        let mut damaged = damaged.into_iter();
        assert!(
            read_files(
                &mut || Ok(damaged.next().unwrap()),
                &index,
                Some(&out),
                None,
                Some(&item())
            )
            .is_err()
        );
        assert!(!out.exists());
        let mut replay = stream.clone();
        let (subset, pending, _) = read_files(
            &mut || Ok(replay.next().unwrap()),
            &index,
            Some(&out),
            None,
            Some(&item()),
        )
        .unwrap();
        fs::write(out.join("hello"), b"changed").unwrap();
        let mut performance = json!({});
        assert!(commit_output(pending, Some(&out), &subset, &mut performance).is_err());
        assert!(!out.exists());
        let (subset, pending, _) = read_files(
            &mut || Ok(stream.next().unwrap()),
            &index,
            Some(&out),
            None,
            Some(&item()),
        )
        .unwrap();
        assert_eq!(stream.next(), None);
        assert_eq!(subset.files, manifest.files);
        assert!(subset.directories.is_empty());
        commit_output(pending, Some(&out), &subset, &mut performance).unwrap();
        assert_eq!(fs::read(out.join("hello")).unwrap(), b"example");
        let result = transfer_report(RestoreItem, &plan, subset, Some(&item()), None, performance);
        assert_eq!(result.evidence, "tape_selection");
        let details = result.details;
        assert_eq!(details["path"], "hello");
        assert_eq!(details["directory"], false);
        assert_eq!(details["volume_id"], "ARC001");
        assert_eq!(details["volume_name"], "Test & Ä");
        assert_eq!(details["volume_uuid"], ID);
        assert_eq!(details["generation"], 1);
        assert_eq!(details["performance"]["destination"]["bytes"], 7);
        assert_eq!(details["preview"], json!(manifest.files));
    }

    #[test]
    fn index_stops_before_payload_and_readback_consumes_all_records() {
        let root = tempfile::tempdir().unwrap();
        let (m, p, blocks) = record(&root.path().join("source"));
        let mut stream = blocks.into_iter();
        let index = read_index(&mut || Ok(stream.next().unwrap())).unwrap();
        assert_eq!(stream.len(), 5);
        assert_eq!(index.plan, p);
        let (parsed, pending, _) = read_files(
            &mut || Ok(stream.next().unwrap()),
            &index,
            None,
            Some(&m),
            None,
        )
        .unwrap();
        pending.commit();
        assert_eq!(parsed, m);
        assert_eq!(stream.next(), None);
    }

    #[test]
    fn bad_mark_manifest_payload_or_second_index_aborts_without_leaving_a_restore() {
        let root = tempfile::tempdir().unwrap();
        let (_m, _p, blocks) = record(&root.path().join("source"));
        let out = root.path().join("output");
        for damaged in 0..blocks.len() {
            let mut input = blocks.clone();
            let block = &mut input[damaged];
            if block.is_empty() {
                block.push(1);
            } else {
                block[0] ^= 1;
            }
            let mut stream = input.into_iter();
            let mut next = || stream.next().ok_or_else(|| "unexpected end".to_owned());
            let result = read_index(&mut next)
                .and_then(|index| read_files(&mut next, &index, Some(&out), None, None));
            assert!(result.is_err(), "accepted altered record {damaged}");
            assert!(!out.exists());
        }
        let mut stream = blocks.into_iter();
        let mut next = || Ok(stream.next().unwrap());
        let index = read_index(&mut next).unwrap();
        let (m, pending, _) = read_files(&mut next, &index, Some(&out), None, None).unwrap();
        pending.commit();
        assert_eq!(payload::snapshot(&out).unwrap(), m);
    }
}
