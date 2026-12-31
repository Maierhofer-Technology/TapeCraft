use super::*;

const UUID: &str = "c600a783-0516-4f2e-916b-057689bf99ef";
const NOW: &str = "2024-02-29T13:14:15.123456789Z";

fn index() -> Index {
    Index {
        version: VERSION.into(),
        creator: "Example Writer 7.3 (Linux)".into(),
        uuid: UUID.into(),
        generation: 2,
        update_time: NOW.into(),
        location: Position {
            partition: 'y',
            block: 100,
        },
        previous: Some(Position {
            partition: 'y',
            block: 10,
        }),
        highest_uid: 5,
        volume_name: "Données: 100% & photos".into(),
        entries: vec![
            Entry {
                directory: true,
                uid: 1,
                readonly: true,
                ..Entry::default()
            },
            Entry {
                directory: true,
                uid: 2,
                path: "docs".into(),
                ..Entry::default()
            },
            Entry {
                uid: 3,
                path: "docs/β:%3A<&>\r".into(),
                length: 32,
                open_for_write: true,
                extents: vec![
                    Extent {
                        start: Position {
                            partition: 'y',
                            block: 16,
                        },
                        byte_offset: 3,
                        byte_count: 4,
                        file_offset: 1,
                    },
                    Extent {
                        start: Position {
                            partition: 'x',
                            block: 4,
                        },
                        byte_offset: 0,
                        byte_count: 8,
                        file_offset: 24,
                    },
                ],
                xattrs: vec![
                    Xattr {
                        key: "test:x/%".into(),
                        binary: false,
                        value: b" &\r\n]]>".to_vec(),
                    },
                    Xattr {
                        key: "raw".into(),
                        binary: true,
                        value: (0..=255).collect(),
                    },
                ],
                ..Entry::default()
            },
            Entry {
                uid: 4,
                path: "docs/link".into(),
                length: 6,
                symlink: Some("../top".into()),
                ..Entry::default()
            },
            Entry {
                uid: 5,
                path: "top".into(),
                ..Entry::default()
            },
        ],
        comment: Some("revision 2 & 3".into()),
        policy: Some(Policy {
            size: 12,
            names: vec!["a:b?%".into(), "*.txt".into()],
        }),
        locked: true,
        permanently_locked: true,
        ..Index::default()
    }
}

#[test]
fn full_round_trip_includes_sparse_extents_name_encoding_policy_and_xattrs() {
    let source = index();
    let xml = write_index(&source).unwrap();
    let s = std::str::from_utf8(&xml).unwrap();
    assert!(s.contains("β%3A%253A"));
    assert!(s.contains("test%3Ax%2F%25"));
    let parsed = parse_index(&xml).unwrap();
    assert_eq!(parsed.entries[2].creation_time, NOW);
    assert_eq!(parsed.entries[2].xattrs, source.entries[2].xattrs);
    assert_eq!(parsed.entries[2].path, source.entries[2].path);
    assert_eq!(parsed.entries[2].extents, source.entries[2].extents);
    assert_eq!(parsed.entries[3].symlink, source.entries[3].symlink);
    assert_eq!(parsed.policy, source.policy);
    assert!(parsed.locked && parsed.permanently_locked);
    assert_eq!(parsed.allow_policy_update, Some(true));
    assert_eq!(write_index(&parsed).unwrap(), xml);
}

#[test]
fn existing_single_session_layout_is_an_ordinary_full_index() {
    let plan = crate::plan(
        UUID,
        NOW,
        &["data".into()],
        &[crate::Payload {
            path: "data/item".into(),
            bytes: 42,
        }],
        false,
        "ARC001",
        "Notes",
    )
    .unwrap();
    for (partition, label, xml) in [
        ('a', plan.label_a, plan.index_a),
        ('b', plan.label_b, plan.index_b),
    ] {
        let label = parse_label(&label).unwrap();
        assert_eq!(label.partition, partition);
        assert_eq!(parse_label(&write_label(&label).unwrap()).unwrap(), label);
        let parsed = parse_index(&xml).unwrap();
        assert_eq!(parsed.location.partition, partition);
        assert_eq!(parsed.volume_name, "Notes");
        let file = parsed
            .entries
            .iter()
            .find(|f| f.path == "data/item")
            .unwrap();
        assert_eq!(file.extents[0].byte_count, 42);
        assert_eq!(parse_index(&write_index(&parsed).unwrap()).unwrap(), parsed);
    }
}

const LABEL: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ltfslabel version="2.5.0">
    <creator>Example &amp; Company</creator>
    <custom opt="&quot;&amp;">before<inner/>after</custom>
    <volumeuuid>C600A783-0516-4F2E-916B-057689BF99EF</volumeuuid>
    <partitions><data>p</data><index>j</index></partitions>
    <location><partition>p</partition></location>
    <blocksize>4096</blocksize>
    <compression>1</compression>
    <formattime>2024-02-29T13:14:15.123456789Z</formattime>
</ltfslabel>"#;

#[test]
fn unordered_foreign_label_retains_extension_mixed_text() {
    let label = parse_label(LABEL.as_bytes()).unwrap();
    assert!(label.compression);
    assert_eq!(label.creator, "Example & Company");
    assert!(
        label.extensions[0]
            .xml()
            .contains("before<inner></inner>after")
    );
    assert_eq!(parse_label(&write_label(&label).unwrap()).unwrap(), label);
    for (was, now) in [
        ("utf-8", "ISO-8859-1"),
        ("2.5.0", "2.5.1"),
        ("4096", "4095"),
        ("<index>j", "<index>p"),
        ("<partition>p", "<partition>x"),
        ("2024-02-29", "2023-02-29"),
        ("123456789Z", "1234Z"),
        ("<compression>1", "<compression>yes"),
        ("<creator>", "<creator>a</creator><creator>"),
        ("<creator>", "<creator unknown='1'>"),
        ("<ltfslabel ", "<!DOCTYPE ltfslabel><ltfslabel "),
        (
            "<ltfslabel ",
            "<!DOCTYPE ltfslabel [<!ENTITY x 'test'>]><ltfslabel ",
        ),
        ("<custom ", "<custom xmlns='urn:unknown' "),
        ("</ltfslabel>", "</ltfslabel><another/>"),
    ] {
        assert!(
            parse_label(LABEL.replace(was, now).as_bytes()).is_err(),
            "{now}"
        );
    }
}

const DELTA: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ltfsincrementalindex version="2.5.0">
    <directory>
        <contents>
            <file><name percentencoded="1">Cost%3a%25</name><fileuid>3</fileuid>
                <length>0</length><readonly>0</readonly><openforwrite>false</openforwrite>
                <extendedattributes/><extentinfo/>
            </file>
            <file><name>old</name><deleted/></file>
            <directory><name>old folder</name><deleted/></directory>
            <directory><name>docs</name><contents>
                <file><fileuid>5</fileuid><name>report</name><readonly>1</readonly>
                    <vendor>custom</vendor>
                </file>
            </contents></directory>
        </contents>
        <name/>
    </directory>
    <location><startblock>10</startblock><partition>b</partition></location>
    <highestfileuid>5</highestfileuid>
    <previousgenerationlocation><partition>b</partition><startblock>5</startblock></previousgenerationlocation>
    <previousincrementallocation><partition>b</partition><startblock>7</startblock></previousincrementallocation>
    <creator>Another writer</creator>
    <volumeuuid>c600a783-0516-4f2e-916b-057689bf99ef</volumeuuid>
    <generationnumber>3</generationnumber>
    <updatetime>2024-02-29T13:14:15.123456789Z</updatetime>
</ltfsincrementalindex>"#;

#[test]
fn deltas_keep_presence_bits_and_clear_only_explicit_fields() {
    let delta = parse_index(DELTA.as_bytes()).unwrap();
    assert_eq!(parse_index(&write_index(&delta).unwrap()).unwrap(), delta);
    assert!(delta.entries[2].deleted && delta.entries[3].deleted);
    assert_eq!(delta.entries[1].path, "Cost:%");
    assert!(!delta.entries[1].is_complete());
    let mut existing = index().entries[2].clone();
    existing.path = "Cost:%".into();
    existing.readonly = true;
    existing.apply_delta(&delta.entries[1]).unwrap();
    assert!(!existing.readonly && !existing.open_for_write);
    assert_eq!(existing.length, 0);
    assert!(existing.extents.is_empty() && existing.xattrs.is_empty());

    let mut root = index().entries[0].clone();
    root.apply_delta(&delta.entries[0]).unwrap();
    assert!(root.readonly);
    let mut existing = index().entries[2].clone();
    existing.uid = 5;
    existing.path = "docs/report".into();
    existing.apply_delta(&delta.entries[5]).unwrap();
    assert!(existing.readonly && existing.open_for_write);
    assert_eq!(existing.xattrs.len(), 2);
    assert_eq!(existing.extensions.len(), 1);
    let baseline = existing.clone();
    let mut shorter = delta.entries[5].clone();
    shorter.delta.as_mut().unwrap().length = true;
    assert!(existing.apply_delta(&shorter).is_err());
    assert_eq!(existing, baseline);
}

#[test]
fn reject_ambiguous_and_unsafe_incremental_changes() {
    for (was, now) in [
        ("<name/>", "<name/><readonly>0</readonly>"),
        (
            "<creator>",
            "<allowpolicyupdate>1</allowpolicyupdate><creator>",
        ),
        ("<deleted/>", "<fileuid>4</fileuid><deleted/>"),
        ("<deleted/>", "<deleted>0</deleted>"),
        ("<fileuid>3", "<fileuid>5"),
        (
            "<name>old</name>",
            "<name percentencoded='1'>Cost%3A%25</name>",
        ),
        ("<startblock>7", "<startblock>10"),
        ("<startblock>7", "<startblock>4"),
        ("<highestfileuid>5", "<highestfileuid>4"),
        ("<fileuid>3</fileuid>", ""),
        ("<fileuid>3", "<fileuid>0"),
    ] {
        assert!(
            parse_index(DELTA.replace(was, now).as_bytes()).is_err(),
            "{now}"
        );
    }
    for bad in [
        "%2f", "a%2fb", "%2e.", "%00", "%80", "%", "%ZZ", "a:b", r"..\bad", "e\u{301}",
    ] {
        assert!(
            parse_index(DELTA.replace("Cost%3a%25", bad).as_bytes()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn reject_bad_tree_links_ranges_and_attribute_data() {
    let mut baseline = index();
    for path in [
        "/abs",
        "..",
        "docs/../up",
        "docs//x",
        "top/f",
        "docs/",
        "docs",
        r"\device",
    ] {
        baseline.entries[2].path = path.into();
        assert!(write_index(&baseline).is_err(), "{path}");
    }
    let mut bad = index();
    bad.entries[2].extents[1].file_offset = 4;
    assert!(write_index(&bad).is_err());
    bad.entries[2].extents[1].file_offset = u64::MAX;
    assert!(write_index(&bad).is_err());
    let mut bad = index();
    bad.entries[3].symlink = Some("../../".into());
    assert!(write_index(&bad).is_err());
    let mut bad = index();
    let attr = bad.entries[2].xattrs[0].clone();
    bad.entries[2].xattrs.push(attr);
    assert!(write_index(&bad).is_err());
    let xml = String::from_utf8(write_index(&index()).unwrap()).unwrap();
    for (was, now) in [
        ("<symlink>", "<extentinfo/><symlink>"),
        ("<openforwrite>", "<deleted/><openforwrite>"),
        ("<length>32</length>", ""),
        ("<readonly>true</readonly>", ""),
        ("<extent>", "<extent><extension/>"),
        ("<size>12</size>", ""),
        (
            "<generationnumber>2",
            "<generationnumber>18446744073709551616",
        ),
    ] {
        assert!(
            parse_index(xml.replace(was, now).as_bytes()).is_err(),
            "{now}"
        );
    }
}

#[test]
fn binary_values_require_valid_padding_and_alphabet() {
    assert_eq!(text::binary("AA \nE=\t").unwrap(), vec![0, 1]);
    for value in ["a", "AQ", "AB==", "!A==", "AA=A", "AAA==", "AA==AA=="] {
        assert!(text::binary(value).is_err(), "{value}");
    }
}

#[test]
fn bounded_metadata() {
    let deep = format!(
        "{}{}",
        "<custom>".repeat(MAX_DEPTH),
        "</custom>".repeat(MAX_DEPTH)
    );
    assert!(parse_label(LABEL.replace("<inner/>", &deep).as_bytes()).is_err());
    let mut index = index();
    index.comment = Some("x".repeat(65_537));
    assert!(write_index(&index).is_err());
    index.comment = None;
    index.entries[2].path = "ü".repeat(256);
    assert!(write_index(&index).is_err());
    assert!(parse_label(&vec![0; LABEL_LIMIT + 1]).is_err());
}

fn attr(key: &str, value: &str) -> Xattr {
    Xattr {
        key: key.into(),
        value: value.as_bytes().to_vec(),
        binary: false,
    }
}

#[test]
fn annex_permissions_audits_four_independent_encodings() {
    use annex::{Permission, permissions};

    let mut entry = Entry {
        xattrs: vec![
            attr("other", "ignored"),
            attr("ltfs.permissions.unix", "42;77;0750"),
            attr(
                "ltfs.permissions.posixacl",
                "42;77;--t;user::rwx;group::r-x;other::---",
            ),
            attr(
                "ltfs.permissions.nfsv4acl",
                "0:0:0x1002:user@host;0x1:1:0x0:GROUP@",
            ),
            attr(
                "ltfs.permissions.ntfsacl",
                "S-1-2;S-1-3;0x0:0x01:0x001212:S-1-4",
            ),
        ],
        ..Entry::default()
    };
    assert_eq!(
        permissions(&entry).unwrap(),
        vec![
            Permission::Unix {
                uid: 42,
                gid: 77,
                mode: 0o750
            },
            Permission::PosixAcl { entries: 3 },
            Permission::NfsV4Acl { entries: 2 },
            Permission::NtfsAcl { entries: 1 },
        ]
    );
    entry.xattrs.push(entry.xattrs[1].clone());
    assert!(permissions(&entry).is_err());
    for (suffix, bad) in [
        ("unix", "42;77;0890"),
        ("posixacl", "42;77;;user::wrr"),
        ("posixacl", "42;77;;user::rwx;user::rwx"),
        ("nfsv4acl", "0:0:0x100000000:user"),
        ("ntfsacl", "owner;group;0:0:0:"),
        ("other", "unknown"),
    ] {
        entry.xattrs = vec![attr(&format!("ltfs.permissions.{suffix}"), bad)];
        assert!(permissions(&entry).is_err(), "{bad}");
    }
}

fn segment(n: u64, destination: Option<&str>) -> Entry {
    let path = format!("docs/movie-LTFSseg{n}");
    let target = destination.map(|id| format!("/{id}/{path}"));
    Entry {
        uid: n + 2,
        directory: false,
        path,
        xattrs: if target.is_some() {
            vec![]
        } else {
            vec![attr("ltfs.spannedFileOffset", &((n - 1) * 100).to_string())]
        },
        length: target.as_ref().map_or(100, |t| t.len() as u64),
        symlink: target,
        ..Entry::default()
    }
}

#[test]
fn annex_spanning_checks_overlaps_links_and_colocated_segments() {
    let mut first = index();
    first.entries.truncate(2);
    let mut last = first.clone();
    last.uuid.replace_range(..1, "d");
    first
        .entries
        .extend([segment(1, None), segment(2, Some("VOL002"))]);
    last.entries.extend([
        segment(1, Some("VOL001")),
        segment(2, None),
        segment(3, None),
    ]);
    let check =
        |a: &Index, b: &Index| annex::spanning(&[("VOL002", b), ("VOL001", a)], "docs/movie");
    let ordered = check(&first, &last).unwrap();
    assert_eq!(ordered.len(), 3);
    assert_eq!(ordered[2].offset, 200);
    assert_eq!(ordered[0].volume_id, "VOL001");
    let mut wrong = last.clone();
    wrong.entries[3].xattrs[0].value = b"99".to_vec();
    assert!(check(&first, &wrong).is_err());
    let mut wrong = first.clone();
    wrong.entries[3] = segment(2, Some("VOL003"));
    assert!(check(&wrong, &last).is_err());
    wrong.entries.pop();
    assert!(check(&wrong, &last).is_err());
    assert!(check(&first, &first).is_err());
}

#[test]
fn complete_replacement_in_delta_clears_stale_extents_metadata_and_open_state() {
    let mut existing = index().entries[2].clone();
    let mut changes = index();
    changes.incremental = true;
    changes.policy = None;
    changes.entries.truncate(2);
    changes.entries.push(Entry {
        path: existing.path.clone(),
        uid: existing.uid,
        ..Entry::default()
    });
    let parsed = parse_index(&write_index(&changes).unwrap()).unwrap();
    let replacement = &parsed.entries[2];
    assert!(replacement.is_complete());
    existing.apply_delta(replacement).unwrap();
    assert!(existing.extents.is_empty() && existing.xattrs.is_empty());
    assert_eq!(existing.length, 0);
    assert!(!existing.open_for_write);
    let no_contents = DELTA.replace(
        "<name>old folder</name><deleted/>",
        "<name>old folder</name><fileuid>2</fileuid>",
    );
    assert!(parse_index(no_contents.as_bytes()).is_err());
}

#[test]
fn incremental_attribute_values_are_preserved_per_section_9_2_11() {
    // The printed B.2 XSD marks xattr as mixed instead of its value
    // element. Sections 7.3 and 9.2.10–11 require retaining the value.
    let mut changes = parse_index(DELTA.as_bytes()).unwrap();
    changes.entries[1].xattrs = vec![
        attr("example:key", "Text & symbols"),
        Xattr {
            key: "example:raw".into(),
            binary: true,
            value: vec![0, 0xfd, 0xff],
        },
    ];
    assert_eq!(
        parse_index(&write_index(&changes).unwrap()).unwrap(),
        changes
    );
}

#[test]
fn deeply_nested_directories_round_trip_within_the_supported_limit() {
    let mut tree = index();
    tree.entries.truncate(1);
    tree.highest_uid = 62;
    for depth in 1..=61 {
        tree.entries.push(Entry {
            uid: depth + 1,
            path: vec!["a"; depth as usize].join("/"),
            directory: true,
            ..Entry::default()
        });
    }
    assert!(write_index(&tree).is_err());
    tree.entries.pop();
    let bytes = write_index(&tree).unwrap();
    assert_eq!(parse_index(&bytes).unwrap().entries.len(), 61);
}
