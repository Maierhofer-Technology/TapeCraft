use super::*;
use std::fs;
use tempfile::tempdir;

const ITEM: &str = "München & Wien/2026/film.mov";

#[test]
fn spanned_create_writes_exact_offsets_links_hashes_and_independent_volume_pairs() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("input");
    // Odd records, odd segment boundaries and a short final segment.
    let bytes = (0..2 * (BLOCK + 1) + 7)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<_>>();
    fs::write(&source, &bytes).unwrap();
    for version in XML_VERSIONS {
        let dest = dir.path().join(version);
        let info = create_spanned(
            &source,
            ITEM,
            "ARC098",
            "Films",
            version,
            BLOCK as u64 + 1,
            &dest,
        )
        .unwrap();
        assert_eq!(info["segment_count"], 3);
        assert_eq!(info["volume_count"], 3);
        assert_eq!(info["written_bytes"], bytes.len());
        assert_eq!(info["verified_index_hashes"], 3);
        assert_eq!(info["readback_verified"], true);
        assert_eq!(info["physical_io"], false);
        assert_eq!(info["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        for (i, section) in bytes.chunks(BLOCK + 1).enumerate() {
            let id = format!("ARC{:03}", 98 + i);
            let root = dest.join(&id);
            let path = format!("{ITEM}-LTFSseg{}", i + 1);
            let offset = i * (BLOCK + 1);
            let volume = Volume::open(&root).unwrap();
            let index = volume.head();
            assert!(volume.consistent);
            assert_eq!(id, volume.id);
            assert_eq!(index.version, version);
            assert_eq!(index.volume_name, "Films");
            assert_eq!(index.generation, 1);
            assert_eq!(index.previous.unwrap().block, if i == 2 { 6 } else { 7 });
            let expected = json!({
                "volume_id": id, "path":path, "offset":offset, "length":section.len(),
                "sha256":format!("{:x}", Sha256::digest(section)), "uuid":index.uuid
            });
            assert_eq!(info["segments"][i], expected);
            let mut links = vec![];
            for e in &index.entries {
                if e.path == path {
                    let attr = e
                        .xattrs
                        .iter()
                        .find(|a| a.key == "ltfs.spannedFileOffset")
                        .unwrap();
                    assert_eq!(attr.value, offset.to_string().as_bytes());
                    assert!(e.symlink.is_none());
                    assert_eq!(e.extents.len(), 1);
                    assert_eq!(e.extents[0].file_offset, 0);
                    assert_eq!(e.extents[0].byte_count, section.len() as u64);
                } else if e.path.is_empty() {
                    assert_eq!(e.xattrs.len(), 1);
                    assert_eq!(e.xattrs[0].key, "ltfs.mediaPool.uuid");
                    assert_eq!(
                        e.xattrs[0].value,
                        info["media_pool_uuid"].as_str().unwrap().as_bytes()
                    );
                    assert_ne!(info["media_pool_uuid"], index.uuid);
                } else {
                    assert!(e.xattrs.is_empty());
                    if let Some(target) = &e.symlink {
                        assert!(target.ends_with(&format!("/{}", e.path)));
                        links.push(target.clone());
                    } else {
                        assert!(e.directory);
                    }
                }
            }
            let expected = (0..3_usize)
                .filter(|n| n.abs_diff(i) == 1)
                .map(|n| format!("/ARC{:03}/{ITEM}-LTFSseg{}", 98 + n, n + 1))
                .collect::<Vec<_>>();
            assert_eq!(links, expected);
            let out = dir.path().join(format!("{version}-part-{i}"));
            restore(&root, None, &path, &out).unwrap();
            assert_eq!(
                fs::read(out.join(format!("film.mov-LTFSseg{}", i + 1))).unwrap(),
                section
            );
            assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        }
        let output = dir.path().join(format!("{version}-restored"));
        let read = restore_spanned(&dest, ITEM, &output).unwrap();
        assert_eq!(read["sha256"], info["sha256"]);
        assert_eq!(read["media_pool_uuid"], info["media_pool_uuid"]);
        assert_eq!(fs::read(output.join("film.mov")).unwrap(), bytes);
    }
}

#[test]
fn spanned_tail_changes_publish_new_sets_and_keep_every_original_readable() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("input");
    let values = ["ABCDEFGH", "ABCDEFGHIJKL", "ABCDE", "ABCDE-xyz"];
    for (n, original) in values.iter().enumerate() {
        let dest = dir.path().join(format!("set-{n}"));
        fs::write(&source, original).unwrap();
        let info = create_spanned(&source, "a", "123400", "Set", "2.4.0", 2, &dest).unwrap();
        assert_eq!(info["volume_count"], original.len().div_ceil(2));
        assert!(create_spanned(&source, "a", "123400", "Set", "2.4.0", 2, &dest).is_err());
    }
    for (n, original) in values.iter().enumerate() {
        let source = dir.path().join(format!("set-{n}"));
        let dest = dir.path().join(format!("out-{n}"));
        restore_spanned(&source, "a", &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join("a")).unwrap(), *original);
    }
}

#[test]
fn spanned_create_rejects_bad_names_sizes_overflow_and_existing_outputs() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("input");
    let dest = dir.path().join("dest");
    fs::write(&source, [0; 33]).unwrap();
    let attempt = |item: &str, id: &str, version: &str, size| {
        assert!(create_spanned(&source, item, id, "Films", version, size, &dest).is_err());
        assert!(!dest.exists());
    };
    for bad in [
        "",
        "/host",
        "a/../b",
        "foo-LTFSseg1",
        "foo-LTFSseg00",
        "NUL",
        &"a".repeat(248),
    ] {
        attempt(bad, "SET001", "2.4.0", 16);
    }
    for bad in ["SET", "SETABC", "CLN001", "SET998", "SÉT00"] {
        attempt(ITEM, bad, "2.4.0", 16);
    }
    attempt(ITEM, "SET001", "2.5.1", 16);
    for size in [0, 1, 33, u64::MAX] {
        attempt(ITEM, "SET001", "2.4.0", size);
    }
    assert!(segments("f", "SET001", archive::tape::MAX_BYTES + 1, 1).is_err());
    assert_eq!(
        segments("f", "SET968", 32, 1).unwrap()[31].volume_id,
        "SET999"
    );
    assert!(create_spanned(dir.path(), ITEM, "SET001", "Films", "2.4.0", 16, &dest).is_err());
    #[cfg(unix)]
    {
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        assert!(create_spanned(&link, ITEM, "SET001", "Films", "2.4.0", 16, &dest).is_err());
        assert!(!dest.exists());
    }
    fs::write(&dest, b"preserve").unwrap();
    assert!(create_spanned(&source, ITEM, "SET001", "Films", "2.4.0", 16, &dest).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"preserve");
}

#[test]
fn spanned_source_changes_rollback_every_new_pair() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("input");
    let dest = dir.path().join("dest");
    fs::write(&source, b"ABCDEFGHI").unwrap();
    let layout = segments(ITEM, "ARC001", 9, 3).unwrap();
    let mut buffer = vec![0; BLOCK];
    let (pieces, _, needed) = prepare(
        &mut regular(&source).unwrap(),
        &mut buffer,
        &layout,
        "Films",
        "2.4.0",
        &uuid().unwrap(),
    )
    .unwrap();
    for mut changed in [b"ABCDEFGH".as_slice(), b"ABCDefGHI", b"ABCDEFGHIJ"] {
        let length = changed.len();
        let mut out = Output::begin_file(&source, &dest).unwrap();
        let result = write_verified(&mut out, &mut changed, &mut buffer, ITEM, &layout, &pieces);
        let err = result.unwrap_err();
        assert!(dest.join("ARC001/index.tap").is_file());
        if length == 9 {
            assert!(err.contains("SHA-256") && err.contains("LTFSseg2"), "{err}");
            let count = layout
                .iter()
                .flat_map(|part| {
                    NAMES.map(|p| {
                        fs::metadata(dest.join(&part.volume_id).join(p))
                            .unwrap()
                            .len()
                    })
                })
                .sum::<u64>();
            assert_eq!(count, needed);
        }
        drop(out);
        assert!(!dest.exists());
    }
    assert_eq!(fs::read(source).unwrap(), b"ABCDEFGHI");
}
