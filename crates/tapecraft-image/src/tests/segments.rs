//! Synthetic peer-written checkpoints. TapeCraft reads the resulting history
//! and assembles files, without offering an editor for a multi-volume set.
use super::*;

const ITEM: &str = "docs/reel.raw";
const TAIL: &str = "docs/reel.raw-LTFSseg3";
const OFFSET: &str = "ltfs.spannedFileOffset";

fn text_attr(key: &str, value: &str) -> Xattr {
    Xattr {
        key: key.into(),
        value: value.as_bytes().to_vec(),
        binary: false,
    }
}

fn three_volumes(parent: &Path) -> PathBuf {
    let set = parent.join("set");
    fs::create_dir(&set).unwrap();
    // Both directory and VOLSER order run opposite to the file offsets.
    for (n, data) in [(1, b"ABCD"), (2, b"EFGH"), (3, b"IJKL")] {
        let src = parent.join(format!("src-{n}"));
        let name = format!("{ITEM}-LTFSseg{n}");
        let root = set.join(format!("volume-{}", 4 - n));
        fs::create_dir_all(src.join("docs")).unwrap();
        fs::write(src.join(&name), data).unwrap();
        create(&src, &format!("ARC00{}", 4 - n), "Media", &root).unwrap();
        let mut full = Volume::open(&root).unwrap().head().clone();
        full.generation += 1;
        let segment = full.entries.iter_mut().find(|e| e.path == name).unwrap();
        segment
            .xattrs
            .push(text_attr(OFFSET, &((n - 1) * 4).to_string()));
        for other in [n - 1, n + 1] {
            if !(1..=3).contains(&other) {
                continue;
            }
            let path = format!("{ITEM}-LTFSseg{other}");
            let target = format!("/ARC00{}/{path}", 4 - other);
            full.highest_uid += 1;
            full.entries.push(Entry {
                path,
                uid: full.highest_uid,
                length: target.len() as u64,
                symlink: Some(target),
                ..Entry::default()
            });
        }
        finish(&root, &mut full);
    }
    set
}

fn checkpoint_tail(root: &Path, bytes: &[u8], edit: impl FnOnce(&mut Entry)) {
    let mut full = Volume::open(root).unwrap().head().clone();
    full.generation += 1;
    let tail = full.entries.iter_mut().find(|e| e.path == TAIL).unwrap();
    edit(tail);
    tail.length = bytes.len() as u64;
    tail.xattrs
        .iter_mut()
        .find(|a| a.key == HASH)
        .unwrap()
        .value = format!("{:x}", Sha256::digest(bytes)).into_bytes();
    finish(root, &mut full);
}

#[test]
fn spanned_restore_tracks_tail_growth_and_truncation_across_three_volumes() {
    let dir = tempdir().unwrap();
    let set = three_volumes(dir.path());
    let tail = set.join("volume-1");
    let data = tail.join(NAMES[1]);
    let original = NAMES.map(|p| fs::read(tail.join(p)).unwrap());
    // Whole-file digests are independent Python hashlib vectors.
    let check = |name, bytes: &[u8], digest: &str| {
        let output = dir.path().join(name);
        let result = restore_spanned(&set, ITEM, &output).unwrap();
        assert_eq!(result["volume_count"], 3);
        assert_eq!(result["segment_count"], 3);
        assert_eq!(result["verified_index_hashes"], 3);
        assert_eq!(result["readback_verified"], true);
        assert_eq!(result["sha256"], digest);
        assert_eq!(fs::read(output.join("reel.raw")).unwrap(), bytes);
    };
    check(
        "initial",
        b"ABCDEFGHIJKL",
        "922429ccdb7045d11143e2e3982a11afc11b537bf259d88d2425fa8806e86e78",
    );

    // Preserve the first tail extent. The additional record follows both
    // earlier generations, so reading the two extents skips old indexes.
    let block = Partition::open(&data).unwrap().count();
    record(
        &mut OpenOptions::new().append(true).open(&data).unwrap(),
        b"MNOPQ",
    )
    .unwrap();
    checkpoint_tail(&tail, b"IJKLMNOPQ", |e| {
        e.extents.push(Extent {
            start: Position {
                partition: 'b',
                block,
            },
            file_offset: e.length,
            byte_count: 5,
            byte_offset: 0,
        });
    });
    check(
        "grown",
        b"ABCDEFGHIJKLMNOPQ",
        "81ef17f513f4959ba2a8243fa1412fa11b7d8f2c064da1f7ae98429188b6229c",
    );
    let grown = NAMES.map(|p| fs::read(tail.join(p)).unwrap());
    checkpoint_tail(&tail, b"IJ", |e| {
        e.extents.truncate(1);
        e.extents[0].byte_count = 2;
    });
    check(
        "trimmed",
        b"ABCDEFGHIJ",
        "261305762671a58cae5b74990bcfc236c2336fb04a0fbac626166d9491d2884c",
    );
    for (i, part) in NAMES.iter().enumerate() {
        assert!(grown[i].starts_with(&original[i]));
        assert!(fs::read(tail.join(part)).unwrap().starts_with(&grown[i]));
    }
    for (generation, content) in [(2, "IJKL"), (3, "IJKLMNOPQ"), (4, "IJ")] {
        let out = dir.path().join(format!("tail-{generation}"));
        restore(&tail, Some(generation), TAIL, &out).unwrap();
        assert_eq!(
            fs::read(out.join("reel.raw-LTFSseg3")).unwrap(),
            content.as_bytes()
        );
    }
}

#[test]
fn spanned_gap_and_corrupt_tail_leave_no_partial_output() {
    let dir = tempdir().unwrap();
    let set = three_volumes(dir.path());
    let tail = set.join("volume-1");
    let output = dir.path().join("never");
    let offset = |value| {
        checkpoint_tail(&tail, b"IJKL", |e| {
            *e.xattrs.iter_mut().find(|a| a.key == OFFSET).unwrap() = text_attr(OFFSET, value);
        });
    };
    offset("9");
    assert!(
        restore_spanned(&set, ITEM, &output)
            .unwrap_err()
            .contains("gap")
    );
    assert!(!output.exists());
    offset("8");
    let file = tail.join(NAMES[1]);
    let mut bytes = fs::read(&file).unwrap();
    let at = bytes.windows(4).position(|w| w == b"IJKL").unwrap();
    bytes[at] ^= 1;
    fs::write(file, bytes).unwrap();
    let error = restore_spanned(&set, ITEM, &output).unwrap_err();
    assert!(error.contains("SHA-256") && error.contains(TAIL), "{error}");
    assert!(!output.exists());
}

#[test]
fn four_permission_formats_survive_append_and_rename_as_passive_metadata() {
    let (dir, src, root) = fixture();
    let mut full = Volume::open(&root).unwrap().head().clone();
    full.generation += 1;
    let acl = vec![
        text_attr("ltfs.permissions.unix", "8001;9002;0000"),
        text_attr(
            "ltfs.permissions.posixacl",
            "8001;9002;---;user::---;group::---;other::---",
        ),
        text_attr(
            "ltfs.permissions.nfsv4acl",
            "0:0:0x1002:Editor@example.test;1:1:0x01:GROUP@",
        ),
        text_attr(
            "ltfs.permissions.ntfsacl",
            "S-1-5-18;S-1-5-32-544;0:0x01:0x120089:S-1-5-18;1:0:2:S-1-1-0",
        ),
    ];
    let folder = full.entries.iter_mut().find(|e| e.path == "empty").unwrap();
    let uid = folder.uid;
    folder.xattrs.clone_from(&acl);
    finish(&root, &mut full);
    let added = dir.path().join("added");
    advance(&root, &append(&src, "empty/week"), &added);
    let renamed = dir.path().join("renamed");
    advance(&added, &change("rename", "empty", "stored", None), &renamed);
    let original = NAMES.map(|p| fs::read(renamed.join(p)).unwrap());
    let volume = Volume::open(&renamed).unwrap();
    for (generation, path) in [(2, "empty"), (3, "empty"), (4, "stored")] {
        let folder = volume.states[&generation]
            .entries
            .iter()
            .find(|e| e.path == path)
            .unwrap();
        assert_eq!(folder.uid, uid);
        assert_eq!(folder.xattrs, acl);
        let listing = browse(&renamed, Some(generation), path, 1).unwrap();
        assert_eq!(listing["preview"][0]["path"], path);
        assert_eq!(
            listing["preview"][0]["permission_audit"],
            json!([
                {"Unix":{"uid":8001,"gid":9002,"mode":0}},
                {"PosixAcl":{"entries":3}}, {"NfsV4Acl":{"entries":2}}, {"NtfsAcl":{"entries":2}}
            ])
        );
    }
    let output = dir.path().join("restore");
    restore(&renamed, None, "stored", &output).unwrap();
    assert_eq!(
        fs::read(output.join("stored/week/first")).unwrap(),
        b"first payload"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode(output.join("stored")),
            mode(output.join("stored/week"))
        );
        assert_ne!(mode(output.join("stored")), 0);
    }
    assert_eq!(original, NAMES.map(|p| fs::read(renamed.join(p)).unwrap()));
}
