//! Independent byte slices and expected trees for SNIA LTFS §§6.2–3 and Annex H.
use super::*;

#[test]
fn shared_block_slices_survive_replacement_and_deletion() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    let data = root.join(NAMES[1]);
    let block = Partition::open(&data).unwrap().count();
    let mut packed = vec![b'#'; BLOCK];
    packed[3..7].copy_from_slice(b"left");
    packed[10..15].copy_from_slice(b"right");
    packed[BLOCK - 2..].copy_from_slice(b"ab");
    let tail = b"cde!adjacent guard";
    {
        let mut file = OpenOptions::new().append(true).open(&data).unwrap();
        record(&mut file, &packed).unwrap();
        record(&mut file, tail).unwrap();
    }
    // Five logical bytes span the end of one full record and the beginning
    // of the next. Two names and two offsets in a third file own that slice.
    let slice = |byte_offset, byte_count, file_offset| Extent {
        start: Position {
            partition: 'b',
            block,
        },
        byte_offset,
        byte_count,
        file_offset,
    };
    let across = slice(BLOCK as u64 - 2, 5, 0);
    for (name, expected, extents) in [
        ("left", "left", vec![slice(3, 4, 0)]),
        ("right", "right", vec![slice(10, 5, 0)]),
        ("owner", "abcde", vec![across.clone()]),
        ("alias", "abcde", vec![across.clone()]),
        (
            "twice",
            "abcdeabcde",
            vec![
                across.clone(),
                Extent {
                    file_offset: 5,
                    ..across
                },
            ],
        ),
    ] {
        full.highest_uid += 1;
        full.entries.push(Entry {
            path: name.into(),
            uid: full.highest_uid,
            length: expected.len() as u64,
            extents,
            xattrs: vec![checksum(HASH, &format!("{:x}", Sha256::digest(expected)))],
            ..Entry::default()
        });
    }
    full.generation = 2;
    finish(&root, &mut full);
    let replacement = src.join("replacement");
    fs::write(&replacement, b"new").unwrap();
    let replaced = dir.path().join("replaced");
    let removed = dir.path().join("removed");
    let read = |pair: &Path| NAMES.map(|part| fs::read(pair.join(part)).unwrap());
    let original = read(&root);
    advance(
        &root,
        &change("replace", "owner", "", Some(&replacement)),
        &replaced,
    );
    let mid = read(&replaced);
    advance(&replaced, &change("delete", "alias", "", None), &removed);

    let end = read(&removed);
    for i in [0, 1] {
        assert!(mid[i].starts_with(&original[i]));
        assert!(end[i].starts_with(&mid[i]));
    }
    assert!(read(&root) == original && read(&replaced) == mid);
    for generation in 2..=4 {
        let out = dir.path().join(format!("g{generation}"));
        restore(&removed, Some(generation), "", &out).unwrap();
        assert_eq!(fs::read(out.join("left")).unwrap(), b"left");
        assert_eq!(fs::read(out.join("right")).unwrap(), b"right");
        assert_eq!(fs::read(out.join("twice")).unwrap(), b"abcdeabcde");
        let owner = if generation == 2 { "abcde" } else { "new" };
        assert_eq!(fs::read(out.join("owner")).unwrap(), owner.as_bytes());
        if generation < 4 {
            assert_eq!(fs::read(out.join("alias")).unwrap(), b"abcde");
        } else {
            assert!(!out.join("alias").exists());
        }
    }

    // At the head, only "twice" still uses the shared tail.
    let path = removed.join(NAMES[1]);
    let mut bytes = fs::read(&path).unwrap();
    let at = bytes.windows(tail.len()).position(|w| w == tail).unwrap();
    bytes[at] ^= 1;
    fs::write(path, bytes).unwrap();
    let out = dir.path().join("damaged");
    assert!(restore(&removed, None, "twice", &out).is_err());
    assert!(!out.exists());
    assert!(plan(&removed, &append(&src, "next")).is_err());
    restore(&removed, None, "left", &out).unwrap();
    assert_eq!(fs::read(out.join("left")).unwrap(), b"left");
}

#[test]
fn chronological_deltas_match_an_independent_full_tree() {
    let (dir, _, direct) = fixture();
    let base = Volume::open(&direct).unwrap().head().clone();
    let first = base.entries.iter().find(|e| e.path == "first").unwrap();
    let history = |name: &str| {
        let copy = dir.path().join(name);
        fs::create_dir(&copy).unwrap();
        for part in NAMES {
            fs::copy(direct.join(part), copy.join(part)).unwrap();
        }
        copy
    };
    let forward = history("forward");
    let reversed = history("reversed");

    // Construct the expected generation directly from generation 1, without
    // replay, using the last seven bytes of the original "first payload".
    let mut full = base.clone();
    full.generation = 3;
    full.entries.retain(|e| e.path != "empty");
    let file = full.entries.iter_mut().find(|e| e.path == "first").unwrap();
    file.length = 7;
    file.extents[0].byte_offset = 6;
    file.extents[0].byte_count = 7;
    file.xattrs.clear();
    full.highest_uid += 1;
    full.entries.push(Entry {
        path: "added".into(),
        directory: true,
        uid: full.highest_uid,
        ..Entry::default()
    });
    finish(&direct, &mut full);

    // Keep valid, increasing generations and pointers in both histories.
    // Swap only the order of the content edits as a counterexample.
    for (root, edits) in [(&forward, [(0, 5), (6, 7)]), (&reversed, [(6, 7), (0, 5)])] {
        let mut delta = base.clone();
        delta.incremental = true;
        delta.allow_policy_update = None;
        for (byte_offset, byte_count) in edits {
            delta.generation += 1;
            let initial = delta.generation == 2;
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
                    uid: first.uid,
                    path: "first".into(),
                    length: byte_count,
                    extents: vec![Extent {
                        start: first.extents[0].start,
                        byte_offset,
                        byte_count,
                        file_offset: 0,
                    }],
                    // Explicitly clear the previous hash on the first edit.
                    // Omit the list on the second to retain the cleared state.
                    delta: Some(Delta {
                        length: true,
                        extents: true,
                        xattrs: initial,
                        ..Delta::default()
                    }),
                    ..Entry::default()
                },
            ];
            if initial {
                delta.entries.push(Entry {
                    path: "empty".into(),
                    directory: true,
                    deleted: true,
                    ..Entry::default()
                });
                // A create and delete in the same interval leaves no dentry (H.5).
                delta.entries.push(Entry {
                    path: "transient".into(),
                    deleted: true,
                    ..Entry::default()
                });
            } else {
                delta.highest_uid += 1;
                delta.entries.push(Entry {
                    path: "added".into(),
                    directory: true,
                    uid: delta.highest_uid,
                    ..Entry::default()
                });
            }
            add_index(root, 1, &mut delta);
            delta.previous_incremental = Some(delta.location);
        }
        // A later Full restores the original tree. It cannot serve as a
        // shortcut to the earlier checkpoint being tested.
        let mut last = base.clone();
        last.generation = 4;
        last.previous_incremental = delta.previous_incremental;
        finish(root, &mut last);
    }

    let mixed = Volume::open(&forward).unwrap();
    let only_full = Volume::open(&direct).unwrap();
    let replayed = &mixed.states[&3];
    let expected = only_full.head();
    // Entry order in the Full differs from the materialized tree.
    assert_ne!(replayed.entries, expected.entries);
    let canonical = |state: &Index| {
        let mut state = state.clone();
        state.location = Position::default();
        state.previous = None;
        state.previous_incremental = None;
        state.entries.sort_by(|a, b| a.path.cmp(&b.path));
        state
    };
    assert_eq!(canonical(replayed), canonical(expected));
    assert_ne!(
        canonical(&Volume::open(&reversed).unwrap().states[&3]),
        canonical(expected)
    );
    assert_eq!(mixed.increments[&3], 2);
    assert!(only_full.increments.is_empty());
    assert_eq!(
        browse(&forward, None, "", 1).unwrap()["ltfs"]["ltfs.incrIndexCount"],
        0
    );
    for (root, generation, content) in [
        (&direct, 3, "payload"),
        (&forward, 2, "first"),
        (&forward, 3, "payload"),
        (&reversed, 3, "first"),
        (&forward, 4, "first payload"),
    ] {
        let out = root.with_extension(format!("restore-{generation}"));
        restore(root, Some(generation), "", &out).unwrap();
        assert_eq!(fs::read(out.join("first")).unwrap(), content.as_bytes());
        assert_eq!(out.join("added").is_dir(), generation == 3);
        assert_eq!(out.join("empty").is_dir(), generation == 4);
        assert!(!out.join("transient").exists());
    }
}

// Test-only checkpoint schedule for §§9.2.13 and H.2. The normal application
// writes Full checkpoints. Only these synthetic files receive deltas.
fn checkpoints(root: &Path, interval: u64) {
    assert!(root.is_absolute() && root.is_dir() && !root.is_symlink());
    assert!(fs::read_dir(root).unwrap().next().is_none());
    assert!(interval <= 5);
    let work = tempdir().unwrap();
    let src = work.path().join("source");
    fs::create_dir_all(src.join("empty")).unwrap();
    fs::write(src.join("first"), b"first payload").unwrap();
    let closed = root.join("closed");
    create_version(&src, "SYN001", "Synthetic", &closed, "2.5.0").unwrap();
    let mut full = Volume::open(&closed).unwrap().head().clone();
    let mut delta = full.clone();
    delta.incremental = true;
    delta.allow_policy_update = None;
    delta.entries = vec![Entry {
        directory: true,
        delta: Some(Delta {
            contents: true,
            ..Delta::default()
        }),
        ..Entry::default()
    }];
    for step in 1..=interval {
        delta.generation += 1;
        // Only the first delta changes the tree. Further checkpoints are
        // minimal navigation-only indexes, so replay must retain the change.
        if step == 1 {
            delta.entries.push(Entry {
                path: "empty".into(),
                directory: true,
                deleted: true,
                ..Entry::default()
            });
        }
        add_index(&closed, 1, &mut delta);
        delta.previous_incremental = Some(delta.location);
        delta.entries.truncate(1);
    }
    let interrupted = root.join("interrupted");
    if interval > 0 {
        // Freeze both partitions after the last DP delta, before writing
        // either final Full. Never overwrite an existing output.
        fs::create_dir(&interrupted).unwrap();
        for part in NAMES {
            let mut input = File::open(closed.join(part)).unwrap();
            let mut output = File::create_new(interrupted.join(part)).unwrap();
            io::copy(&mut input, &mut output).unwrap();
        }
        let info = browse(&interrupted, None, "", 1).unwrap();
        assert_eq!(info["consistent"], false);
        assert_eq!(info["generations"], json!([1]));
        assert_eq!(info["generation"], 1);
        assert!(browse(&interrupted, Some(2), "", 1).is_err());
        assert!(plan(&interrupted, &append(&src, "next")).is_err());
        let out = work.path().join("before");
        restore(&interrupted, None, "", &out).unwrap();
        assert_eq!(fs::read(out.join("first")).unwrap(), b"first payload");
        assert!(out.join("empty").is_dir());
    }

    full.generation = interval + 2;
    full.previous_incremental = delta.previous_incremental;
    full.entries.retain(|e| e.path != "empty");
    finish(&closed, &mut full);
    let info = browse(&closed, None, "", 1).unwrap();
    assert_eq!(info["consistent"], true);
    assert_eq!(info["generation"], interval + 2);
    assert_eq!(info["ltfs"]["ltfs.incrIndexCount"], 0);
    assert_eq!(info["ltfs"]["ltfs.indexType"], "Full");
    for step in 1..=interval {
        let checkpoint = browse(&closed, Some(step + 1), "", 1).unwrap();
        assert_eq!(checkpoint["ltfs"]["ltfs.incrIndexCount"], step);
        assert_eq!(checkpoint["ltfs"]["ltfs.indexType"], "Incr");
        assert_eq!(checkpoint["directory_count"], 0);
    }
    let out = work.path().join("after");
    restore(&closed, None, "", &out).unwrap();
    assert_eq!(fs::read(out.join("first")).unwrap(), b"first payload");
    assert!(!out.join("empty").exists());
}

#[test]
fn full_checkpoints_bound_incremental_replay() {
    for interval in [0, 1, 5] {
        let root = tempdir().unwrap();
        checkpoints(root.path(), interval);
    }
}

#[test]
#[ignore = "exports two disposable SIMH pairs for scripts/check-reference.py"]
fn reference_checkpoints() {
    let root = std::env::var_os("TAPECRAFT_FIXTURE_ROOT").expect("missing empty fixture directory");
    checkpoints(Path::new(&root), 1);
}
