use super::*;

const ID: &str = "cbd26a90-5e1b-43f3-aea3-f5c691d5d9de";
const TIME: &str = "2024-02-29T13:14:15.123456789Z";

fn file(path: &str, bytes: u64) -> Payload {
    Payload {
        path: path.into(),
        bytes,
    }
}

fn text(xml: &[u8]) -> &str {
    std::str::from_utf8(xml).unwrap()
}

#[test]
fn writer_uses_package_version_and_reader_preserves_legacy_bytes() {
    let current = format!(
        "<creator>Maierhofer TapeCraft {} - macOS - tapecraft</creator>",
        env!("CARGO_PKG_VERSION")
    );
    let published = "<creator>Maierhofer TapeCraft 0.1.2 - macOS - tapecraft</creator>";
    for compression in [false, true] {
        let p = plan(
            ID,
            TIME,
            &[],
            &[file("example", 1)],
            compression,
            "SYN001",
            "Legacy",
        )
        .unwrap();
        let rewrite = |xml: &[u8], creator: &str| {
            assert!(text(xml).contains(&current));
            text(xml).replacen(&current, creator, 1).into_bytes()
        };
        let a = rewrite(&p.label_a, published);
        let b = rewrite(&p.label_b, published);
        let index = rewrite(&p.index_a, published);
        let (legacy, _, _) = read_plan(&p.vol1, &a, &b, &index).unwrap();
        assert_eq!(legacy.label_a, a);
        assert_eq!(legacy.label_b, b);
        assert_eq!(legacy.index_a, index);
        assert_eq!(legacy.index_b, rewrite(&p.index_b, published));
        if current != published {
            assert!(read_plan(&p.vol1, &a, &p.label_b, &index).is_err());
            assert!(read_plan(&p.vol1, &a, &b, &p.index_a).is_err());
        }
        let unknown = "<creator>Maierhofer TapeCraft unknown - macOS - tapecraft</creator>";
        assert!(
            read_plan(
                &p.vol1,
                &rewrite(&p.label_a, unknown),
                &rewrite(&p.label_b, unknown),
                &rewrite(&p.index_a, unknown),
            )
            .is_err()
        );
    }
}

#[test]
fn empty_partitions_have_two_consecutive_marks_before_their_indexes() {
    let p = plan(ID, TIME, &[], &[], false, "SYN001", "SYN001").unwrap();
    assert_eq!(p.data_blocks, 0);
    assert_eq!(
        p.vol1,
        format!("VOL1SYN001L{:13}LTFS{:51}4", "", "").as_bytes()
    );
    assert_eq!(p.vol1.len(), 80);
    for (partition, bytes) in [('a', &p.index_a), ('b', &p.index_b)] {
        let xml = text(bytes);
        assert!(xml.contains(&format!(
            "<location><partition>{partition}</partition><startblock>5</startblock></location>"
        )));
        assert!(!xml.contains("<extent>"));
        assert!(xml.ends_with("</ltfsindex>"));
    }
    assert!(text(&p.index_a).contains(
        "<previousgenerationlocation><partition>b</partition><startblock>5</startblock>"
    ));
    assert!(!text(&p.index_b).contains("<previousgenerationlocation>"));
    let (recovered, dirs, files) = read_plan(&p.vol1, &p.label_a, &p.label_b, &p.index_a).unwrap();
    assert!(dirs.is_empty() && files.is_empty());
    assert_eq!(recovered, p);
}

#[test]
fn physical_file_order_survives_tree_order_and_short_final_records() {
    let dirs = ["data/empty".into(), "data".into()];
    let files = [
        file("manifest.json", 7),
        file("data/Ä & B's.bin", BLOCK as u64 + 1),
        file("empty", 0),
        file("data/z%21", BLOCK as u64),
    ];
    for compression in [false, true] {
        let p = plan(ID, TIME, &dirs, &files, compression, "SYN001", "SYN001").unwrap();
        assert_eq!(p.data_blocks, 4);
        assert_eq!(p.compression, compression);
        let a = text(&p.label_a);
        assert_eq!(a.replace("<partition>a", "<partition>b"), text(&p.label_b));
        assert!(a.contains(&format!("<compression>{compression}</compression>")));
        let xml = text(&p.index_a);
        assert!(xml.contains("<name>Ä &amp; B's.bin</name>"));
        assert!(xml.contains("<highestfileuid>7</highestfileuid>"));
        assert!(xml.contains(
            "<previousgenerationlocation><partition>b</partition><startblock>9</startblock>"
        ));
        assert!(
            text(&p.index_b)
                .contains("<location><partition>b</partition><startblock>9</startblock>")
        );
        assert_eq!(xml.matches("<extent>").count(), 3);
        for (start, bytes) in [(4, 7), (5, 524289), (7, 524288)] {
            assert!(xml.contains(&format!("<startblock>{start}</startblock>\n<byteoffset>0</byteoffset><bytecount>{bytes}</bytecount>")));
        }
        let preview = inspect(&p.index_a).unwrap();
        assert_eq!(
            (
                preview.directory_count,
                preview.file_count,
                preview.total_bytes
            ),
            (3, 4, 1048584)
        );
        let (recovered, got_dirs, got_files) =
            read_plan(&p.vol1, &p.label_a, &p.label_b, &p.index_a).unwrap();
        assert_eq!(got_dirs, ["data", "data/empty"]);
        assert_eq!(got_files, files);
        assert_eq!(recovered, p);
    }
}

#[test]
fn rejects_partial_or_changed_layouts_including_another_valid_label() {
    let p = plan(
        ID,
        TIME,
        &[],
        &[file("hello.txt", 3)],
        false,
        "SYN001",
        "SYN001",
    )
    .unwrap();
    let compressed = plan(ID, TIME, &[], &[], true, "SYN001", "SYN001").unwrap();
    assert!(read_plan(&p.vol1, &p.label_a, &compressed.label_b, &p.index_a).is_err());
    let mut vol1 = p.vol1.clone();
    vol1[10] = b' ';
    assert!(read_plan(&vol1, &p.label_a, &p.label_b, &p.index_a).is_err());
    for (from, to) in [
        ("<startblock>4", "<startblock>8"),
        ("<startblock>6", "<startblock>1"),
        ("<fileuid>2", "<fileuid>4"),
        ("<bytecount>3", "<bytecount>4"),
        ("hello.txt", "../unsafe"),
        ("unlocked", "locked"),
        ("</ltfsindex>", ""),
    ] {
        let edited = text(&p.index_a).replace(from, to);
        assert!(read_plan(&p.vol1, &p.label_a, &p.label_b, edited.as_bytes()).is_err());
    }
}

#[test]
fn rejects_unsafe_paths_collisions_invalid_values_and_overflow() {
    for name in [
        "",
        ".",
        "..",
        ".//",
        "dir/",
        "/abs",
        "C:x",
        "a\\b",
        "con.txt",
        "a. ",
        "e\u{301}",
        "a\0",
        "a\u{ffff}",
        "a<b",
        "missing/parent",
        &"ä".repeat(128),
    ] {
        assert!(plan(ID, TIME, &[], &[file(name, 0)], false, "SYN001", "SYN001").is_err());
    }
    assert!(
        plan(
            ID,
            TIME,
            &["Data".into()],
            &[file("data", 2)],
            false,
            "SYN001",
            "SYN001"
        )
        .is_err()
    );
    assert!(
        plan(
            ID,
            TIME,
            &[],
            &[file("x", u64::MAX), file("y", 1)],
            false,
            "SYN001",
            "SYN001"
        )
        .is_err()
    );
    assert!(
        plan(
            ID,
            &TIME.replace("2024", "2023"),
            &[],
            &[],
            false,
            "SYN001",
            "SYN001"
        )
        .is_err()
    );
    assert!(plan("bad id", TIME, &[], &[], false, "SYN001", "SYN001").is_err());
}

#[test]
fn multiblock_index_preserves_files_beyond_the_preview() {
    let files = (0..1000)
        .map(|i| file(&format!("{i}.txt"), 1))
        .collect::<Vec<_>>();
    let p = plan(ID, TIME, &[], &files, false, "SYN001", "SYN001").unwrap();
    assert!(p.index_a.len() > BLOCK && p.index_b.len() > BLOCK);
    assert!(inspect(&p.index_a).unwrap().truncated);
    let (recovered, _, got) = read_plan(&p.vol1, &p.label_a, &p.label_b, &p.index_a).unwrap();
    assert_eq!(got, files);
    assert_eq!(recovered, p);
}

#[test]
fn separates_ascii_id_from_utf8_display_name_and_volume_uuid() {
    let name = "Archiv Kräuter & Öle";
    let p = plan(ID, TIME, &[], &[file("hello", 1)], false, "A1234Z", name).unwrap();
    assert_eq!(&p.vol1[..11], b"VOL1A1234ZL");
    for xml in [&p.index_a, &p.index_b] {
        assert!(text(xml).contains("<name>Archiv Kräuter &amp; Öle</name>"));
        let index = inspect(xml).unwrap();
        assert_eq!(index.volume_name, name);
        assert_eq!(index.preview[0].path, "hello");
    }
    let (decoded, _, _) = read_plan(&p.vol1, &p.label_a, &p.label_b, &p.index_a).unwrap();
    assert_eq!(decoded.volume_uuid, ID);
    assert_eq!(decoded.timestamp, TIME);
    assert_eq!(decoded.volume_id, "A1234Z");
    assert_eq!(decoded.volume_name, name);
    assert_eq!(decoded, p);
    let mut vol = p.vol1.clone();
    vol[4..10].copy_from_slice(b"CLN123");
    assert!(read_plan(&vol, &p.label_a, &p.label_b, &p.index_a).is_err());
    vol[4] = 0xff;
    assert!(read_plan(&vol, &p.label_a, &p.label_b, &p.index_a).is_err());
    let altered = text(&p.index_a).replace("Kräuter", "Kr&#228;uter");
    assert!(read_plan(&p.vol1, &p.label_a, &p.label_b, altered.as_bytes()).is_err());
}

#[test]
fn validates_data_ids_and_portable_names_in_bytes_without_renaming() {
    for id in [
        "short", "A0000", "ABC123L8", "aBC123", "CLN123", "DG I01", "ABC_22", "Ä1234",
    ] {
        assert!(validate_volume(id, "Tape").is_err());
    }
    for name in [
        "",
        "  ",
        " volume",
        "volume\u{a0}",
        ".",
        "..",
        "aux",
        "bad/name",
        "X:\\",
        "e\u{301}",
        "test\n",
        "bad.",
        "folder\0",
        "&<test>",
        &"ä".repeat(33),
    ] {
        assert!(validate_volume("ABC123", name).is_err());
    }
    assert!(validate_volume("000001", &"ä".repeat(32)).is_ok());
    assert!(validate_volume("DG0001", "Diagnostic logs").is_ok());
    assert!(plan(ID, TIME, &[], &[], false, "CLN123", "Test").is_err());
}
