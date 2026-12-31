use super::*;
use records::record;
use std::fs::{self, OpenOptions};
use tempfile::{TempDir, tempdir};

fn fixture() -> (TempDir, PathBuf, PathBuf) {
    let dir = tempdir().unwrap();
    let src = dir.path().join("tree");
    fs::create_dir_all(src.join("empty")).unwrap();
    fs::write(src.join("first"), b"first payload").unwrap();
    let root = dir.path().join("original");
    create(&src, "ARC001", "Test", &root).unwrap();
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
