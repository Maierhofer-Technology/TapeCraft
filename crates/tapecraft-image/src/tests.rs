use super::*;
use records::record;
use std::fs::{self, OpenOptions};
use tempfile::{TempDir, tempdir};

mod checkpoints;
mod equivalence;
mod segments;

fn fixture() -> (TempDir, PathBuf, PathBuf) {
    let dir = tempdir().unwrap();
    let src = dir.path().join("tree");
    fs::create_dir_all(src.join("empty")).unwrap();
    fs::write(src.join("first"), b"first payload").unwrap();
    let root = dir.path().join("original");
    create_version(&src, "ARC001", "Test", &root, "2.5.0").unwrap();
    (dir, src, root)
}

fn append<'a>(src: &'a Path, folder: &'a str) -> Change<'a> {
    Change {
        kind: "append",
        source: Some(src),
        item_path: folder,
        new_path: "",
    }
}

fn advance(root: &Path, change: &Change, dest: &Path) -> Value {
    let preview = plan(root, change).unwrap();
    let info = apply(root, change, preview["plan_id"].as_str().unwrap(), dest).unwrap();
    let size = NAMES
        .iter()
        .map(|name| fs::metadata(dest.join(name)).unwrap().len())
        .sum::<u64>();
    assert_eq!(size, preview["required_bytes"]);
    assert_eq!(info["generation"], preview["generation"]);
    assert_eq!(info["file_count"], preview["file_count"]);
    info
}

#[test]
fn three_weekly_appends_preserve_every_prefix_uid_and_digest() {
    let (dir, src, mut last) = fixture();
    let before = Volume::open(&last).unwrap();
    let identity = before.head().uuid.clone();
    let original = before.head().entries.clone();
    drop(before);
    for week in 1..=3 {
        let path = format!("2027/W{week:02}");
        let bytes = vec![week; BLOCK + 3];
        fs::write(src.join("first"), &bytes).unwrap();
        fs::write(src.join("Öl & 茶.txt"), []).unwrap();
        let copy = dir.path().join(format!("v{week}"));
        let info = advance(&last, &append(&src, &path), &copy);
        assert_eq!(info["volume_uuid"], identity);
        assert_eq!(info["generation"], week + 1);
        for name in NAMES {
            assert!(
                fs::read(copy.join(name))
                    .unwrap()
                    .starts_with(&fs::read(last.join(name)).unwrap())
            );
        }
        let current = Volume::open(&copy).unwrap();
        assert_eq!(current.states[&1].entries, original);
        assert_eq!(
            current.head().entries.iter().find(|e| e.path == "first"),
            original.iter().find(|e| e.path == "first")
        );
        assert!(plan(&copy, &append(&src, &path)).is_err());
        last = copy;
    }
    assert_eq!(browse(&last, None, "W02/", 1).unwrap()["match_count"], 3);
    for week in 1..=3 {
        let output = dir.path().join(format!("read{week}"));
        restore(
            &last,
            Some(week as u64 + 1),
            &format!("2027/W{week:02}"),
            &output,
        )
        .unwrap();
        let folder = output.join(format!("W{week:02}"));
        assert_eq!(
            fs::read(folder.join("first")).unwrap(),
            vec![week; BLOCK + 3]
        );
        assert!(folder.join("empty").is_dir());
        assert_eq!(fs::metadata(folder.join("Öl & 茶.txt")).unwrap().len(), 0);
    }
    assert!(restore(&last, Some(1), "2027", &dir.path().join("missing")).is_err());
}

#[test]
fn interruption_at_each_boundary_never_promotes_a_partial_write() {
    let (dir, src, base) = fixture();
    let updated = dir.path().join("complete");
    let change = append(&src, "next");
    advance(&base, &change, &updated);
    let read = |path: &Path| NAMES.map(|name| fs::read(path.join(name)).unwrap());
    let old = read(&base);
    let new = read(&updated);
    let broken = dir.path().join("broken");
    fs::create_dir(&broken).unwrap();
    for i in [1, 0] {
        let mut cuts = vec![old[i].len() + 1, new[i].len() - 1];
        let mut cursor = old[i].len();
        while cursor < new[i].len() {
            let length = u32::from_le_bytes(new[i][cursor..cursor + 4].try_into().unwrap());
            cursor += records::frame_size(length as u64) as usize;
            if cursor < new[i].len() || i == 1 {
                cuts.push(cursor);
            }
        }
        for end in cuts {
            fs::write(
                broken.join(NAMES[1 - i]),
                if i == 1 { &old[0] } else { &new[1] },
            )
            .unwrap();
            fs::write(broken.join(NAMES[i]), &new[i][..end]).unwrap();
            let before = read(&broken);
            let report = browse(&broken, None, "", 1).unwrap();
            assert_eq!(report["generation"], 1);
            assert_eq!(report["consistent"], false);
            assert!(report["warning"].as_str().unwrap().contains("Incomplete"));
            assert!(browse(&broken, Some(2), "", 1).is_err());
            assert!(plan(&broken, &change).is_err());
            assert_eq!(before, read(&broken));
        }
    }
}

fn add_index(root: &Path, i: usize, x: &mut Index) {
    let path = root.join(NAMES[i]);
    let p = Partition::open(&path).unwrap();
    x.location = Position {
        partition: p.label.partition,
        block: p.count() + 1,
    };
    let mut out = OpenOptions::new().append(true).open(path).unwrap();
    record(&mut out, &[]).unwrap();
    for block in write_index(x).unwrap().chunks(BLOCK) {
        record(&mut out, block).unwrap();
    }
    record(&mut out, &[]).unwrap();
}

fn finish(root: &Path, x: &mut Index) {
    add_index(root, 1, x);
    x.previous = Some(x.location);
    x.previous_incremental = None;
    add_index(root, 0, x);
}

fn change<'a>(
    kind: &'a str,
    item_path: &'a str,
    new_path: &'a str,
    source: Option<&'a Path>,
) -> Change<'a> {
    Change {
        kind,
        source,
        item_path,
        new_path,
    }
}

#[test]
fn readonly_directory_and_file_guards_preserve_access_to_children() {
    for protected in ["snapshot", "snapshot/first"] {
        let (dir, src, base) = fixture();
        let root = dir.path().join("before");
        advance(&base, &append(&src, "snapshot"), &root);
        let file = src.join("first");
        fs::write(&file, b"replacement").unwrap();
        let mut blocked = vec![
            change("delete", "snapshot/first", "", None),
            change("rename", "snapshot/first", "moved", None),
            change("delete", "snapshot", "", None),
            change("rename", "snapshot", "moved", None),
        ];
        if protected == "snapshot" {
            blocked.extend([
                change("add", "snapshot/new", "", Some(&file)),
                change("rename", "first", "snapshot/new", None),
                append(&src, "snapshot/new/week"),
            ]);
        } else {
            blocked.push(change("replace", "snapshot/first", "", Some(&file)));
        }
        // Establish that each operation is valid on the otherwise identical tree.
        for edit in &blocked {
            plan(&root, edit).unwrap();
        }
        let mut full = Volume::open(&root).unwrap().head().clone();
        full.generation += 1;
        full.entries
            .iter_mut()
            .find(|e| e.path == protected)
            .unwrap()
            .readonly = true;
        finish(&root, &mut full);
        let original = NAMES.map(|p| fs::read(root.join(p)).unwrap());
        if protected == "snapshot" {
            let replaced = dir.path().join("replaced");
            let edit = change("replace", "snapshot/first", "", Some(&file));
            advance(&root, &edit, &replaced);
            let parent_entry = |volume: &Index| {
                volume
                    .entries
                    .iter()
                    .find(|e| e.path == protected)
                    .unwrap()
                    .clone()
            };
            let replaced = Volume::open(&replaced).unwrap();
            assert_eq!(parent_entry(replaced.head()), parent_entry(&full));
        }
        for edit in &blocked {
            assert!(
                plan(&root, edit).is_err(),
                "{protected}, {} {}",
                edit.kind,
                edit.item_path
            );
        }
        let updated = dir.path().join("updated");
        advance(&root, &append(&src, "independent"), &updated);
        assert_eq!(original, NAMES.map(|p| fs::read(root.join(p)).unwrap()));
        let output = dir.path().join("restore");
        restore(&updated, None, "snapshot/first", &output).unwrap();
        assert_eq!(fs::read(output.join("first")).unwrap(), b"first payload");
        let latest = Volume::open(&updated).unwrap();
        assert!(
            latest
                .head()
                .entries
                .iter()
                .any(|e| e.path == protected && e.readonly)
        );
    }
}

#[test]
fn readonly_on_symlink_does_not_block_metadata_moves_or_authorize_traversal() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    full.generation += 1;
    full.highest_uid += 1;
    full.entries.push(Entry {
        path: "link".into(),
        uid: full.highest_uid,
        symlink: Some("first".into()),
        length: 5,
        readonly: true,
        ..Entry::default()
    });
    finish(&root, &mut full);
    let replacement = src.join("first");
    assert!(plan(&root, &change("replace", "link", "", Some(&replacement))).is_err());
    assert!(plan(&root, &append(&src, "link/child")).is_err());
    let moved = dir.path().join("moved");
    advance(&root, &change("rename", "link", "alias", None), &moved);
    assert_eq!(
        browse(&moved, None, "alias", 1).unwrap()["preview"][0]["link"],
        "first"
    );
    let out = dir.path().join("out");
    assert!(restore(&moved, None, "alias", &out).is_err());
    assert!(!out.exists());
    let removed = dir.path().join("removed");
    advance(&moved, &change("delete", "alias", "", None), &removed);
    assert_eq!(
        browse(&removed, None, "alias", 1).unwrap()["match_count"],
        0
    );
    restore(&removed, None, "first", &out).unwrap();
    assert_eq!(fs::read(out.join("first")).unwrap(), b"first payload");
}

#[test]
fn nested_directory_attributes_survive_child_creation_and_rename() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    full.generation += 1;
    let attrs = vec![
        Xattr {
            key: "user.title".into(),
            value: "Grün & Blau".as_bytes().to_vec(),
            binary: false,
        },
        Xattr {
            key: "user.raw".into(),
            value: vec![0, 0xff, 3],
            binary: true,
        },
    ];
    let folder = full.entries.iter_mut().find(|e| e.path == "empty").unwrap();
    folder.xattrs.clone_from(&attrs);
    let uid = folder.uid;
    finish(&root, &mut full);
    let xml = String::from_utf8(write_index(&full).unwrap()).unwrap();
    // The first contents tag belongs to the root, whose attribute list is absent.
    let empty = xml.replacen("<contents>", "<extendedattributes/><contents>", 1);
    assert_ne!(xml, empty);
    assert!(parse_index(empty.as_bytes()).is_ok());
    let duplicate = empty.replacen("<contents>", "<extendedattributes/><contents>", 1);
    assert!(parse_index(duplicate.as_bytes()).is_err());
    let added = dir.path().join("added");
    advance(&root, &append(&src, "empty/week"), &added);
    let moved = dir.path().join("moved");
    advance(&added, &change("rename", "empty", "archive", None), &moved);
    let volume = Volume::open(&moved).unwrap();
    for (generation, path) in [(2, "empty"), (3, "empty"), (4, "archive")] {
        let folder = volume.states[&generation]
            .entries
            .iter()
            .find(|e| e.path == path)
            .unwrap();
        assert!(folder.directory);
        assert_eq!(folder.uid, uid);
        assert_eq!(folder.xattrs, attrs);
    }
}

#[test]
fn append_retains_frozen_criteria_or_absence_and_refuses_an_illegal_change() {
    for size in [None, Some(0), Some(13)] {
        let (dir, src, root) = fixture();
        let mut full = Volume::open(&root).unwrap().head().clone();
        full.generation += 1;
        full.allow_policy_update = Some(false);
        full.policy = size.map(|size| Policy {
            size,
            names: vec!["first".into(), "*.txt".into()],
        });
        finish(&root, &mut full);
        // The intermediate generation carries no policy of its own.
        let mut delta = Index {
            generation: full.generation + 1,
            incremental: true,
            allow_policy_update: None,
            policy: None,
            entries: vec![Entry {
                directory: true,
                delta: Some(Delta {
                    contents: true,
                    ..Delta::default()
                }),
                ..Entry::default()
            }],
            ..full.clone()
        };
        add_index(&root, 1, &mut delta);
        full.previous_incremental = Some(delta.location);
        full.generation = delta.generation + 1;
        finish(&root, &mut full);
        let updated = dir.path().join("updated");
        advance(&root, &append(&src, "weekly"), &updated);
        let history = Volume::open(&updated).unwrap();
        let replayed = &history.states[&delta.generation];
        assert_eq!(replayed.allow_policy_update, Some(false));
        assert_eq!(replayed.policy, full.policy);
        let values = browse(&updated, None, "weekly/first", 1).unwrap();
        assert_eq!(values["ltfs"]["ltfs.policyAllowUpdate"], false);
        assert_eq!(values["ltfs"]["ltfs.policyExists"], size.is_some());
        assert_eq!(values["ltfs"]["ltfs.policyMaxFileSize"], json!(size));
        assert_eq!(values["preview"][0]["ltfs"]["ltfs.partition"], "b");
        let mut changed = history.head().clone();
        drop(history);
        assert_eq!(changed.policy, full.policy);
        assert_eq!(changed.allow_policy_update, Some(false));
        changed.generation += 1;
        // Keep the flag frozen but alter a pattern, or introduce a new policy.
        changed
            .policy
            .get_or_insert_with(Policy::default)
            .names
            .push("*".into());
        finish(&updated, &mut changed);
        assert!(browse(&updated, None, "", 1).is_err());
        assert!(plan(&updated, &append(&src, "next")).is_err());
    }
}

#[test]
fn index_partition_payload_between_checkpoints_survives_tighter_policy_and_append() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    let path = root.join(NAMES[0]);
    let block = Partition::open(&path).unwrap().count();
    let payload = b"IP payload";
    record(
        &mut OpenOptions::new().append(true).open(&path).unwrap(),
        b"<IP payload>",
    )
    .unwrap();
    let first = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
    first.length = payload.len() as u64;
    first.extents = vec![Extent {
        start: Position {
            partition: 'a',
            block,
        },
        byte_offset: 1,
        byte_count: first.length,
        file_offset: 0,
    }];
    first
        .xattrs
        .iter_mut()
        .find(|a| a.key == HASH)
        .unwrap()
        .value = format!("{:x}", Sha256::digest(payload)).into_bytes();
    full.generation += 1;
    finish(&root, &mut full);
    full.generation += 1;
    full.allow_policy_update = Some(false);
    full.policy = Some(Policy {
        size: 0,
        names: vec!["*".into()],
    });
    finish(&root, &mut full);
    let prefix = fs::read(&path).unwrap();
    let updated = dir.path().join("updated");
    advance(&root, &append(&src, "next"), &updated);
    let ip = updated.join(NAMES[0]);
    let mut bytes = fs::read(&ip).unwrap();
    assert!(bytes.starts_with(&prefix));
    for generation in 1..=4 {
        let out = dir.path().join(format!("restore-{generation}"));
        restore(&updated, Some(generation), "first", &out).unwrap();
        let expected: &[u8] = if generation == 1 {
            b"first payload"
        } else {
            payload
        };
        assert_eq!(fs::read(out.join("first")).unwrap(), expected);
    }
    let position = bytes
        .windows(payload.len())
        .position(|w| w == payload)
        .unwrap();
    bytes[position] ^= 1;
    fs::write(ip, bytes).unwrap();
    assert!(plan(&updated, &append(&src, "later")).is_err());
    let corrupt = dir.path().join("corrupt");
    assert!(restore(&updated, None, "first", &corrupt).is_err());
    assert!(!corrupt.exists());
}

#[test]
fn incremental_deletion_and_file_change_with_nonconsecutive_full_checkpoint() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    let mut delta = full.clone();
    delta.generation = 3;
    delta.incremental = true;
    delta.allow_policy_update = None;
    delta.entries = vec![
        Entry {
            directory: true,
            delta: Some(Delta {
                contents: true,
                ..Delta::default()
            }),
            ..Entry::default()
        },
        Entry {
            directory: true,
            path: "empty".into(),
            deleted: true,
            ..Entry::default()
        },
        Entry {
            uid: full.entries.iter().find(|e| e.path == "first").unwrap().uid,
            path: "first".into(),
            readonly: true,
            delta: Some(Delta {
                readonly: true,
                ..Delta::default()
            }),
            ..Entry::default()
        },
    ];
    add_index(&root, 1, &mut delta);
    assert_eq!(browse(&root, None, "", 1).unwrap()["consistent"], false);
    full.entries.retain(|e| e.path != "empty");
    full.entries
        .iter_mut()
        .find(|e| e.path == "first")
        .unwrap()
        .readonly = true;
    full.previous_incremental = Some(delta.location);
    full.generation = 8;
    finish(&root, &mut full);
    let listing = browse(&root, Some(3), "", 1).unwrap();
    assert_eq!(listing["generations"], json!([1, 3, 8]));
    assert_eq!(listing["preview"][0]["readonly"], true);
    assert_eq!(listing["file_count"], 1);
    assert_eq!(listing["directory_count"], 0);
    let restored = dir.path().join("restored");
    restore(&root, Some(3), "first", &restored).unwrap();
    assert_eq!(fs::read(restored.join("first")).unwrap(), b"first payload");
    let copy = dir.path().join("next");
    assert_eq!(
        advance(&root, &append(&src, "week"), &copy)["generation"],
        9
    );
}

#[test]
fn rejects_broken_chains_changing_lock_state_and_illegal_policy_edits() {
    for case in 0..5 {
        let (_dir, src, root) = fixture();
        let mut full = Volume::open(&root).unwrap().head().clone();
        full.generation = 2;
        match case {
            0 => full.previous = None,
            1 => full.locked = true,
            2 => {
                full.locked = true;
                full.permanently_locked = true;
            }
            3 => full.allow_policy_update = Some(false),
            _ => {
                full.entries
                    .iter_mut()
                    .find(|e| e.path == "first")
                    .unwrap()
                    .extents[0]
                    .start
                    .block = 6
            }
        }
        finish(&root, &mut full);
        if matches!(case, 1..=3) {
            assert!(browse(&root, None, "", 1).is_ok());
            if case != 3 {
                assert!(plan(&root, &append(&src, "week")).is_err());
            }
            full.generation = 3;
            full.volume_name = "Unexpected".into();
            full.locked = full.permanently_locked;
            full.allow_policy_update = Some(true);
            finish(&root, &mut full);
        }
        assert!(browse(&root, None, "", 1).is_err(), "case {case}");
    }
}

#[test]
fn stale_or_corrupt_history_and_unsafe_destinations_are_rejected() {
    let (dir, src, root) = fixture();
    let change = append(&src, "weekly");
    let preview = plan(&root, &change).unwrap();
    let id = preview["plan_id"].as_str().unwrap();
    let dest = dir.path().join("no-output");
    assert!(apply(&root, &append(&src, "other"), id, &dest).is_err());
    assert!(apply(&root, &change, id, &root.join("inside")).is_err());
    assert!(apply(&root, &change, id, &src.join("inside")).is_err());
    assert!(apply(&root, &change, id, &src).is_err());
    for path in [
        "../bad", "/outside", "D:/root", "\\\\host", "x/./y", "a//b", "aux", "first", "EMPTY", "",
    ] {
        assert!(plan(&root, &append(&src, path)).is_err(), "{path}");
    }
    let file = root.join(NAMES[1]);
    let mut damaged = fs::read(&file).unwrap();
    let offset = damaged
        .windows(13)
        .position(|w| w == b"first payload")
        .unwrap();
    damaged[offset] ^= 1;
    fs::write(file, damaged).unwrap();
    assert!(plan(&root, &change).is_err());
    assert!(apply(&root, &change, id, &dest).is_err());
    assert!(restore(&root, None, "", &dest).is_err());
    assert!(!dest.exists());
}

#[test]
fn bounds_and_odd_record_vectors() {
    let mut bytes = Vec::new();
    record(&mut bytes, b"abc").unwrap();
    record(&mut bytes, &[]).unwrap();
    assert_eq!(bytes, b"\x03\0\0\0abc\0\x03\0\0\0\0\0\0\0");
    let (dir, _, root) = fixture();
    assert!(ensure_space(dir.path(), u64::MAX).is_err());
    assert!(browse(&root, None, "", 0).is_err());
    assert!(browse(&root, None, &"x".repeat(4097), 1).is_err());
    assert!(browse(&root, Some(0), "", 1).is_err());
    let report = browse(&root, None, "", u32::MAX).unwrap();
    assert_eq!(report["preview"], json!([]));
}

#[test]
fn attributes_distinguish_label_index_and_object_and_remain_passive() {
    let (_dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    full.generation = 3;
    full.creator = "Independent example".into();
    full.comment = Some("Checkpoint".into());
    full.allow_policy_update = Some(false);
    full.policy = Some(Policy {
        size: 0,
        names: vec!["*".into()],
    });
    let root_dir = full.entries.iter_mut().find(|e| e.path.is_empty()).unwrap();
    root_dir.xattrs = vec![
        Xattr {
            key: "ltfs.mediaPool.name".into(),
            value: b"Lab".to_vec(),
            binary: false,
        },
        Xattr {
            key: "ltfs.mediaPool.uuid".into(),
            value: b"acabf0a3-4ee3-40c4-8fab-ef7194716ce1".to_vec(),
            binary: false,
        },
        Xattr {
            key: "ltfs.driveCaptureDump".into(),
            value: b"true".to_vec(),
            binary: false,
        },
    ];
    let entry = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
    entry.backup_time = "2021-01-02T03:04:05.000000000Z".into();
    entry.access_time = "2022-01-02T03:04:05.000000000Z".into();
    entry.readonly = true;
    finish(&root, &mut full);
    let response = browse(&root, None, "first", 1).unwrap();
    let v = &response["ltfs"];
    assert_eq!(v["ltfs.indexCreator"], "Independent example");
    assert_ne!(v["ltfs.indexCreator"], v["ltfs.labelCreator"]);
    assert_eq!(v["ltfs.driveEncryptionState"], "unknown");
    assert_eq!(v["ltfs.partitionMap"], "I:a,D:b");
    assert_eq!(v["ltfs.indexType"], "Full");
    assert_eq!(v["ltfs.indexPreviousIncremental"], "z:0");
    assert_eq!(v["ltfs.indexGeneration"], 3);
    assert_eq!(v["ltfs.policyMaxFileSize"], 0);
    assert_eq!(v["ltfs.mediaPool.name"], "Lab");
    assert!(v.get("ltfs.driveCaptureDump").is_none());
    let file = &response["preview"][0]["ltfs"];
    assert_eq!(file["ltfs.partition"], "b");
    assert_eq!(file["ltfs.startblock"], 4);
    assert_ne!(file["ltfs.backupTime"], file["ltfs.accessTime"]);
    assert!(
        plan(
            &root,
            &Change {
                kind: "delete",
                source: None,
                item_path: "first",
                new_path: ""
            }
        )
        .is_err()
    );
    let updated = _dir.path().join("updated");
    advance(&root, &append(&src, "week"), &updated);
    let updated = browse(&updated, None, "", 1).unwrap();
    assert_eq!(updated["ltfs"]["ltfs.policyMaxFileSize"], 0);
    assert_eq!(
        updated["ltfs"]["ltfs.mediaPool.uuid"],
        v["ltfs.mediaPool.uuid"]
    );
}

#[test]
fn two_deltas_move_a_file_then_trim_it_without_changing_shared_records() {
    let (dir, _, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    let mut delta = full.clone();
    delta.generation = 2;
    delta.incremental = true;
    delta.allow_policy_update = None;
    let mut moved = full
        .entries
        .iter()
        .find(|e| e.path == "first")
        .unwrap()
        .clone();
    moved.path = "renamed".into();
    let nav = Entry {
        directory: true,
        delta: Some(Delta {
            contents: true,
            ..Delta::default()
        }),
        ..Entry::default()
    };
    delta.entries = vec![
        nav.clone(),
        Entry {
            path: "first".into(),
            deleted: true,
            ..Entry::default()
        },
        moved.clone(),
    ];
    add_index(&root, 1, &mut delta);
    delta.previous_incremental = Some(delta.location);
    delta.generation = 3;
    moved.length = 5;
    moved.extents[0].byte_count = 5;
    moved.xattrs.clear();
    delta.entries = vec![nav, moved.clone()];
    add_index(&root, 1, &mut delta);
    full.generation = 4;
    full.previous_incremental = Some(delta.location);
    full.entries.retain(|e| e.path != "first");
    full.entries.push(moved.clone());
    let mut owner = moved;
    owner.uid = full.highest_uid + 1;
    full.highest_uid += 1;
    owner.path = "shared".into();
    full.entries.push(owner);
    finish(&root, &mut full);
    let third = browse(&root, Some(3), "", 1).unwrap();
    assert_eq!(third["ltfs"]["ltfs.indexType"], "Incr");
    assert_eq!(third["ltfs"]["ltfs.incrIndexCount"], 2);
    assert_eq!(
        browse(&root, None, "", 1).unwrap()["ltfs"]["ltfs.incrIndexCount"],
        0
    );
    for (n, item, bytes) in [
        (1, "first", "first payload"),
        (2, "renamed", "first payload"),
        (3, "renamed", "first"),
        (4, "shared", "first"),
    ] {
        let out = dir.path().join(format!("v{n}"));
        restore(&root, Some(n), item, &out).unwrap();
        assert_eq!(fs::read(out.join(item)).unwrap(), bytes.as_bytes());
    }
}

fn checksum(key: &str, value: &str) -> Xattr {
    Xattr {
        key: key.into(),
        value: value.as_bytes().to_vec(),
        binary: false,
    }
}

#[test]
fn sparse_sha512_and_crc32_cover_logical_zeros_and_survive_append() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    let first = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
    let start = first.extents[0].start;
    first.extents = vec![
        Extent {
            start,
            byte_offset: 0,
            byte_count: 5,
            file_offset: 8201,
        },
        Extent {
            start,
            byte_offset: 6,
            byte_count: 7,
            file_offset: 8210,
        },
    ];
    first.length = 8222;
    let mut expected = vec![0; 8222];
    expected[8201..8206].copy_from_slice(b"first");
    expected[8210..8217].copy_from_slice(b"payload");
    // Independent Python hashlib and binascii vectors for the logical file.
    first.xattrs = vec![
        checksum(
            "ltfs.hash.sha512sum",
            concat!(
                "e79609ef7890471435f0b2aff6e0575aaedd89ef5d61ffdf070b984f2daa5326",
                "f90a39dac0000056f1842f1765a2dab10920a9934e44cb1d226a5707e4b005fa"
            ),
        ),
        checksum("ltfs.hash.crc32sum", "E2BC9CFE"),
    ];
    full.generation += 1;
    finish(&root, &mut full);
    let updated = dir.path().join("updated");
    let info = advance(&root, &append(&src, "next"), &updated);
    assert_eq!(info["verified_historical_hashes"], 3);
    let restored = dir.path().join("restored");
    let result = restore(&updated, None, "first", &restored).unwrap();
    assert_eq!(result["verified_index_hashes"], 2);
    assert_eq!(fs::read(restored.join("first")).unwrap(), expected);
    let replaced = dir.path().join("replaced");
    let replacement = src.join("first");
    let edit = change("replace", "first", "", Some(&replacement));
    let info = advance(&updated, &edit, &replaced);
    // The historical original and "next/first" have distinct record mappings.
    assert_eq!(info["verified_historical_hashes"], 4);
    let current = Volume::open(&replaced).unwrap();
    let file = current
        .head()
        .entries
        .iter()
        .find(|e| e.path == "first")
        .unwrap();
    assert_eq!(file.xattrs.len(), 1);
    assert_eq!(file.xattrs[0].key, "ltfs.hash.sha256sum");
}

#[test]
fn crc32_adccp_check_vector_and_empty_file_are_verified() {
    let (dir, src, _) = fixture();
    fs::write(src.join("first"), b"123456789").unwrap();
    fs::write(src.join("zero"), []).unwrap();
    let root = dir.path().join("checks");
    create(&src, "CRC001", "CRC", &root).unwrap();
    let mut full = Volume::open(&root).unwrap().head().clone();
    full.generation += 1;
    for file in full.entries.iter_mut().filter(|e| !e.directory) {
        let value = if file.path == "first" {
            "CBF43926"
        } else {
            "00000000"
        };
        file.xattrs = vec![checksum("ltfs.hash.crc32sum", value)];
    }
    finish(&root, &mut full);
    let dest = dir.path().join("restore-crc");
    let result = restore(&root, None, "", &dest).unwrap();
    assert_eq!(result["verified_index_hashes"], 2);
    assert_eq!(fs::read(dest.join("first")).unwrap(), b"123456789");
    assert_eq!(fs::metadata(dest.join("zero")).unwrap().len(), 0);
}

#[test]
fn any_conflicting_checksum_blocks_restore_and_later_history_copy() {
    for algorithm in [
        "ltfs.hash.crc32sum",
        "ltfs.hash.sha512sum",
        "ltfs.hash.sha256sum",
        "ltfs.hash.sha1sum",
        "ltfs.hash.md5sum",
    ] {
        let (dir, src, root) = fixture();
        let mut full = Volume::open(&root).unwrap().head().clone();
        full.generation += 1;
        let first = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
        first
            .xattrs
            .push(checksum("ltfs.hash.crc32sum", "24d085d5"));
        first.xattrs.push(checksum(
            "ltfs.hash.sha1sum",
            "54d3be004e51ec9aa58d8ac1fb4f10ec2e95c8ce",
        ));
        first.xattrs.push(checksum(
            "ltfs.hash.md5sum",
            "C027F85A8C79A1C936C3FD3119B1E0DA",
        ));
        first.xattrs.push(checksum(
            "ltfs.hash.sha512sum",
            concat!(
                "42FC20DD61E16C427DE274D0BB08A12DCD22BC587D3653C109D16A2ED5B975A0",
                "4314FDC4059ED6AFEE3E6EA147225277DA9F5C19F22DF31BA2BCB5328F2F7F81"
            ),
        ));
        finish(&root, &mut full);
        let ok = restore(&root, None, "first", &dir.path().join("good")).unwrap();
        assert_eq!(ok["verified_index_hashes"], 5);
        let edit = append(&src, "next");
        assert_eq!(plan(&root, &edit).unwrap()["verified_historical_hashes"], 5);
        let first = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
        let bad = first
            .xattrs
            .iter_mut()
            .find(|a| a.key == algorithm)
            .unwrap();
        bad.value.fill(b'0');
        full.generation += 1;
        finish(&root, &mut full);
        let dest = dir.path().join("bad");
        assert!(restore(&root, None, "first", &dest).is_err(), "{algorithm}");
        assert!(!dest.exists());
        // A later deletion must not conceal a changed value on the same extents.
        full.entries.retain(|e| e.path != "first");
        full.highest_uid = full.entries.iter().map(|e| e.uid).max().unwrap();
        full.generation += 1;
        finish(&root, &mut full);
        assert_eq!(browse(&root, None, "", 1).unwrap()["file_count"], 0);
        assert!(plan(&root, &edit).is_err(), "{algorithm}");
    }
}

#[test]
fn malformed_hashes_and_nonfiles_are_rejected() {
    let (_dir, _, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    let file = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
    file.xattrs = vec![
        checksum("ltfs.hash.md5sum", &"0".repeat(32)),
        checksum("ltfs.hash.sha1sum", &"0".repeat(40)),
    ];
    check_hashes(file).unwrap();
    assert_eq!(verified_hashes(file).count(), 2);
    for bad in [
        checksum("ltfs.hash.crc32sum", "1234567"),
        checksum("ltfs.hash.md5sum", &"0".repeat(33)),
        checksum("ltfs.hash.sha1sum", &"0".repeat(39)),
        checksum("ltfs.hash.crc32sum", "1234567g"),
        checksum("ltfs.hash.sha512sum", &"0".repeat(127)),
        checksum("ltfs.hash.sha512sum", &"z".repeat(128)),
        Xattr {
            binary: true,
            ..checksum("ltfs.hash.sha512sum", &"0".repeat(128))
        },
        checksum("ltfs.hash.unassigned", "12345678"),
    ] {
        file.xattrs = vec![bad];
        assert!(check_hashes(file).is_err());
    }
    let valid = checksum("ltfs.hash.crc32sum", "24d085d5");
    for item in [
        Entry {
            directory: true,
            ..Entry::default()
        },
        Entry {
            symlink: Some("first".into()),
            length: 5,
            ..Entry::default()
        },
    ] {
        assert!(
            check_hashes(&Entry {
                xattrs: vec![valid.clone()],
                ..item
            })
            .is_err()
        );
    }
    file.xattrs = vec![valid.clone(), valid];
    assert!(write_index(&full).is_err());
}

#[test]
fn deletion_recomputes_highest_uid_and_exhaustion_uses_free_ids() {
    let (dir, src, base) = fixture();
    let mut last = base;
    for (name, max) in [("first", 2), ("empty", 1)] {
        let copy = dir.path().join(name);
        advance(&last, &change("delete", name, "", None), &copy);
        assert_eq!(Volume::open(&copy).unwrap().head().highest_uid, max);
        last = copy;
    }
    let old = dir.path().join("old");
    restore(&last, Some(1), "", &old).unwrap();
    assert_eq!(fs::read(old.join("first")).unwrap(), b"first payload");
    let mut full = Volume::open(&last).unwrap().head().clone();
    full.generation += 1;
    full.highest_uid = 0;
    full.entries.push(Entry {
        path: "kept".into(),
        uid: 3,
        directory: true,
        ..Entry::default()
    });
    finish(&last, &mut full);
    let updated = dir.path().join("updated");
    advance(&last, &append(&src, "new"), &updated);
    let vol = Volume::open(&updated).unwrap();
    assert_eq!(vol.head().highest_uid, 0);
    let mut uids: Vec<_> = vol.head().entries.iter().map(|e| e.uid).collect();
    uids.sort();
    assert_eq!(uids, [1, 2, 3, 4, 5]);
}

#[test]
fn format_floor_applies_to_both_partition_chains_and_updates_keep_the_edition() {
    let (dir, src, latest) = fixture();
    let mut lower = Volume::open(&latest).unwrap().head().clone();
    lower.version = "2.4.0".into();
    lower.generation += 1;
    finish(&latest, &mut lower);
    assert!(
        browse(&latest, None, "", 1)
            .unwrap_err()
            .contains("below label")
    );
    assert!(plan(&latest, &append(&src, "later")).is_err());
    let root = dir.path().join("exchange");
    create(&src, "SYN001", "Exchange", &root).unwrap();
    let mut newer = Volume::open(&root).unwrap().head().clone();
    assert_eq!(newer.version, "2.4.0");
    newer.version = "2.5.0".into();
    newer.generation += 1;
    finish(&root, &mut newer);
    let updated = dir.path().join("updated");
    advance(&root, &append(&src, "later"), &updated);
    let vol = Volume::open(&updated).unwrap();
    assert_eq!(vol.head().version, "2.5.0");
    assert_eq!(vol.parts[0].label.version, "2.4.0");
    assert_eq!(vol.parts[1].label.version, "2.4.0");
}

#[test]
fn nested_moves_keep_identity_and_refresh_only_checkpoint_and_membership_fields() {
    let (dir, src, base) = fixture();
    let mut full = Volume::open(&base).unwrap().head().clone();
    full.generation += 1;
    full.allow_policy_update = Some(true);
    full.policy = Some(Policy {
        size: 17,
        names: vec!["F?RST".into()],
    });
    finish(&base, &mut full);
    let nested = dir.path().join("nested");
    advance(&base, &append(&src, "a/b/c"), &nested);
    let before = browse(&nested, None, "", 1).unwrap();
    let renamed = dir.path().join("moved");
    advance(&nested, &change("rename", "a", "other", None), &renamed);
    let after = browse(&renamed, None, "", 1).unwrap();
    let from = &before["ltfs"];
    let to = &after["ltfs"];
    for field in [
        "ltfs.labelVersion",
        "ltfs.labelCreator",
        "ltfs.volumeUUID",
        "ltfs.volumeSerial",
        "ltfs.volumeFormatTime",
        "ltfs.partitionMap",
        "ltfs.volumeBlocksize",
        "ltfs.volumeCompression",
        "ltfs.policyMaxFileSize",
    ] {
        assert!(!from[field].is_null());
        assert_eq!(from[field], to[field]);
    }
    assert_eq!(to["ltfs.indexGeneration"], 4);
    assert_eq!(to["ltfs.indexVersion"], "2.5.0");
    assert_eq!(to["ltfs.indexType"], "Full");
    assert_eq!(to["ltfs.indexPreviousIncremental"], "z:0");
    assert_eq!(to["ltfs.incrIndexCount"], 0);
    for field in ["ltfs.indexLocation", "ltfs.indexPrevious"] {
        assert_ne!(from[field], to[field]);
    }
    for (old, new) in [
        ("a", "other"),
        ("a/b/c", "other/b/c"),
        ("a/b/c/first", "other/b/c/first"),
        ("a/b/c/empty", "other/b/c/empty"),
    ] {
        let find = |listing: &Value, path: &str| {
            listing["preview"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["path"] == path)
                .unwrap()["ltfs"]
                .clone()
        };
        assert_eq!(find(&before, old), find(&after, new));
    }
    let old = dir.path().join("historic");
    restore(&renamed, Some(3), "a", &old).unwrap();
    assert_eq!(fs::read(old.join("a/b/c/first")).unwrap(), b"first payload");
    let new = dir.path().join("current");
    restore(&renamed, None, "other", &new).unwrap();
    assert!(new.join("other/b/c/empty").is_dir());
    assert_eq!(
        fs::read(new.join("other/b/c/first")).unwrap(),
        b"first payload"
    );
    let head = Volume::open(&renamed).unwrap();
    assert_eq!(head.head().policy, full.policy);
    assert!(
        head.head()
            .policy
            .as_ref()
            .unwrap()
            .matches_file("first", 13)
            .unwrap()
    );
    assert!(
        head.head()
            .entries
            .iter()
            .flat_map(|e| &e.extents)
            .all(|x| x.start.partition == 'b')
    );
}

#[test]
fn mutable_policy_can_be_replaced_removed_or_frozen_at_full_checkpoints() {
    let (_dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    for (allow, size) in [
        (true, Some(40)),
        (true, Some(7)),
        (true, None),
        (false, Some(99)),
    ] {
        full.generation += 1;
        full.allow_policy_update = Some(allow);
        full.policy = size.map(|size| Policy {
            size,
            names: vec!["?É*".into()],
        });
        finish(&root, &mut full);
        let volume = Volume::open(&root).unwrap();
        assert_eq!(volume.head().policy, full.policy);
        if let Some(policy) = &volume.head().policy {
            assert!(policy.matches_file("aé", 1).unwrap());
            assert!(!policy.matches_file("aé", policy.size).unwrap());
        }
        let info = browse(&root, None, "", 1).unwrap();
        assert_eq!(info["ltfs"]["ltfs.policyAllowUpdate"], allow);
        assert_eq!(info["ltfs"]["ltfs.policyMaxFileSize"], json!(size));
    }
    full.generation += 1;
    full.policy = None;
    finish(&root, &mut full);
    assert!(plan(&root, &append(&src, "later")).is_err());
}
