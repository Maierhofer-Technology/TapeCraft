//! Independent fixtures for Annex F.1.6. Create ordinary files on each
//! volume, then add a synthetic Full checkpoint. No segment writer involved.
use super::*;
use records::record;
use std::fs::{self, OpenOptions};

const ITEM: &str = "scene/audio";
const BYTES: [&[u8]; 4] = [b"a", b"bcdef", b"ghi", b"jk"];

fn append_indexes(root: &Path, mut index: Index) {
    index.generation += 1;
    for name in [NAMES[1], NAMES[0]] {
        let path = root.join(name);
        let partition = Partition::open(&path).unwrap();
        index.location = Position {
            partition: partition.label.partition,
            block: partition.count() + 1,
        };
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        record(&mut file, &[]).unwrap();
        record(&mut file, &write_index(&index).unwrap()).unwrap();
        record(&mut file, &[]).unwrap();
        index.previous = Some(index.location);
    }
}

fn examples(parent: &Path, locations: [&str; 4], all_links: bool) -> PathBuf {
    let set = parent.join("set");
    fs::create_dir(&set).unwrap();
    let path = |i| format!("{ITEM}-LTFSseg{}", i + 1);
    for id in locations {
        let volume = set.join(id);
        if volume.exists() {
            continue;
        }
        let source = parent.join(id);
        fs::create_dir_all(source.join("scene")).unwrap();
        for (i, &home) in locations.iter().enumerate() {
            if home == id {
                fs::write(source.join(path(i)), BYTES[i]).unwrap();
            }
        }
        crate::create(&source, id, "Audio", &volume).unwrap();
        let mut index = Volume::open(&volume).unwrap().head().clone();
        for (i, &home) in locations.iter().enumerate() {
            let path = path(i);
            if home == id {
                let file = index.entries.iter_mut().find(|e| e.path == path).unwrap();
                file.xattrs.push(Xattr {
                    key: "ltfs.spannedFileOffset".into(),
                    value: [b"0", b"1", b"6", b"9"][i].to_vec(),
                    binary: false,
                });
            } else if all_links
                || locations
                    .iter()
                    .enumerate()
                    .any(|(j, &other)| id == other && j.abs_diff(i) == 1)
            {
                let target = format!("/{home}/{path}");
                index.highest_uid += 1;
                index.entries.push(Entry {
                    path,
                    uid: index.highest_uid,
                    length: target.len() as u64,
                    symlink: Some(target),
                    ..Entry::default()
                });
            }
        }
        append_indexes(&volume, index);
    }
    set
}

#[test]
fn spanned_examples_accept_minimum_all_links_and_reclaimed_segment_topologies() {
    // Deliberately use nonsequential ID order. In the last set segment 2
    // moved to the volume holding 3, replacing its link and retiring B.
    let [a, b, c, d] = ["ARC302", "ARC104", "ARC013", "ARC919"];
    for (homes, full, links, count) in [
        ([a, b, c, d], false, 6, 4),
        ([a, b, c, d], true, 12, 4),
        ([a, c, c, d], true, 8, 3),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let set = examples(dir.path(), homes, full);
        let actual = fs::read_dir(&set)
            .unwrap()
            .map(|v| {
                let volume = Volume::open(&v.unwrap().path()).unwrap();
                volume
                    .head()
                    .entries
                    .iter()
                    .filter(|e| e.symlink.is_some())
                    .count()
            })
            .sum::<usize>();
        assert_eq!(actual, links);
        let out = dir.path().join("restored");
        let info = restore_spanned(&set, ITEM, &out).unwrap();
        assert_eq!(info["segment_count"], 4);
        assert_eq!(info["volume_count"], count);
        assert_eq!(info["verified_index_hashes"], 4);
        assert_eq!(info["media_pool_uuid"], Value::Null);
        assert_eq!(fs::read(out.join("audio")).unwrap(), b"abcdefghijk");
    }
}

#[test]
fn spanned_reclamation_rejects_stale_nonadjacent_reference() {
    let dir = tempfile::tempdir().unwrap();
    let set = examples(dir.path(), ["ARC400", "ARC239", "ARC239", "ARC540"], true);
    let last = set.join("ARC540");
    let mut index = Volume::open(&last).unwrap().head().clone();
    let link = index
        .entries
        .iter_mut()
        .find(|e| e.path == "scene/audio-LTFSseg2")
        .unwrap();
    link.symlink = Some("/ARC130/scene/audio-LTFSseg2".into());
    append_indexes(&last, index);
    let out = dir.path().join("restored");
    let error = restore_spanned(&set, ITEM, &out).unwrap_err();
    assert!(error.contains("reference"), "{error}");
    assert!(!out.exists());
}

#[test]
fn spanned_refuses_mixed_or_partial_pool_uuids_in_either_order() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("input");
    let mut identities = Vec::new();
    for (name, data) in [("one", "ABCDEFGH"), ("two", "abcdefgh")] {
        fs::write(&source, data).unwrap();
        let out = dir.path().join(name);
        let info = create_spanned(&source, ITEM, "ARC100", "Same", "2.4.0", 4, &out).unwrap();
        identities.push(info["media_pool_uuid"].clone());
    }
    assert_ne!(identities[0], identities[1]);
    // The local segment hashes are valid even if the second volume comes
    // from a different set with identical VOLSERs, offsets, names and sizes.
    for (id, other) in [("ARC100", "ARC101"), ("ARC101", "ARC100")] {
        let set = dir.path().join(id);
        fs::create_dir(&set).unwrap();
        for (root, vol) in [("one", id), ("two", other)] {
            let folder = set.join(vol);
            fs::create_dir(&folder).unwrap();
            for name in NAMES {
                fs::copy(
                    dir.path().join(root).join(vol).join(name),
                    folder.join(name),
                )
                .unwrap();
            }
        }
        let dest = dir.path().join("out");
        let refused = || {
            let err = restore_spanned(&set, ITEM, &dest).unwrap_err();
            assert!(err.contains("pool UUID"), "{err}");
            assert!(!dest.exists());
        };
        refused();
        let edited = set.join(other);
        let mut index = Volume::open(&edited).unwrap().head().clone();
        index
            .entries
            .iter_mut()
            .find(|e| e.path.is_empty())
            .unwrap()
            .xattrs
            .clear();
        append_indexes(&edited, index);
        refused();
    }
}

#[test]
fn spanned_pool_uuid_is_case_insensitive_and_authoritative_over_pool_name() {
    let dir = tempfile::tempdir().unwrap();
    let set = examples(dir.path(), ["ARC400", "ARC239", "ARC239", "ARC540"], true);
    let pool = "bfb80652-00ed-4043-94e3-206d13d7fe20";
    for id in ["ARC400", "ARC239", "ARC540"] {
        let volume = set.join(id);
        let mut index = Volume::open(&volume).unwrap().head().clone();
        index
            .entries
            .iter_mut()
            .find(|e| e.path.is_empty())
            .unwrap()
            .xattrs = vec![
            Xattr {
                key: "ltfs.mediaPool.name".into(),
                value: id.as_bytes().to_vec(),
                binary: false,
            },
            Xattr {
                key: "ltfs.mediaPool.uuid".into(),
                value: if id == "ARC400" {
                    pool.to_ascii_uppercase().into_bytes()
                } else {
                    pool.as_bytes().to_vec()
                },
                binary: false,
            },
        ];
        append_indexes(&volume, index);
    }
    let out = dir.path().join("restored");
    let report = restore_spanned(&set, ITEM, &out).unwrap();
    assert_eq!(report["media_pool_uuid"], pool);
    assert_eq!(fs::read(out.join("audio")).unwrap(), b"abcdefghijk");
}
