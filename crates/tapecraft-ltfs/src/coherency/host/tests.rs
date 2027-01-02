use super::*;
use crate::coherency::check_formatter;
use crate::standard::{Entry, Position, Xattr, parse_index, write_index};

const VOL: &str = "cd207991-fc9e-4e16-b864-e9ebe7087022";
const POOL: &str = "bf0aaf66-be12-4713-8bf5-9d8b21034c08";
const TIME: &str = "2026-01-02T03:04:05.000000000Z";

fn fields(values: &Fields) -> Vec<(u16, &[u8])> {
    values.iter().map(|(id, v)| (*id, v.as_slice())).collect()
}

fn label() -> Label {
    Label {
        uuid: VOL.into(),
        version: "2.5.0".into(),
        ..Label::default()
    }
}

fn index(attrs: &[(&str, &str)]) -> Index {
    Index {
        version: "2.5.0".into(),
        creator: "Example Writer 1.0".into(),
        uuid: VOL.into(),
        generation: 1,
        update_time: TIME.into(),
        location: Position {
            partition: 'b',
            block: 5,
        },
        highest_uid: 1,
        volume_name: "Week".into(),
        entries: vec![Entry {
            uid: 1,
            directory: true,
            xattrs: attrs
                .iter()
                .map(|(key, value)| Xattr {
                    key: format!("ltfs.mediaPool.{key}"),
                    value: value.as_bytes().to_vec(),
                    binary: false,
                })
                .collect(),
            ..Entry::default()
        }],
        ..Index::default()
    }
}

#[test]
fn host_table_checks_widths_and_mandatory_priority() {
    let mut values = encode_formatter(&label(), "ExampleVendor", "Writer", "1.0").unwrap();
    let expected: [(u16, &[u8]); 4] = [
        (0x0800, b"ExampleV"),
        (0x0801, b"LTFS Writer                     "),
        (0x0802, b"1.0     "),
        (0x080b, b"2.5.0           "),
    ];
    assert_eq!(fields(&values), expected);
    let check = |v: &[(u16, &[u8])]| check_formatter(0, v, "ExampleVendor", "1.0");
    assert_eq!(check(&fields(&values)), Ok(()));
    assert_eq!(Mirrors::decode(0, &expected), Ok(Mirrors::default()));
    let mut wrong = label();
    wrong.version = "2.5.1".into();
    assert!(encode_formatter(&wrong, "Example", "", "1").is_err());
    let mut previous = label();
    previous.version = "2.4.0".into();
    assert_eq!(
        application_format(&previous, None).unwrap(),
        (0x080b, b"2.4.0           ".to_vec())
    );
    let mut target = index(&[]);
    assert_eq!(
        application_format(&previous, Some(&target)).unwrap(),
        values[3]
    );
    target.version = "2.3.0".into();
    assert_eq!(application_format(&previous, Some(&target)), Err(INVALID));
    target.uuid = POOL.into();
    assert_eq!(application_format(&previous, Some(&target)), Err(CONFLICT));
    assert!(encode_formatter(&label(), "Example", "", "123456789").is_err());
    assert!(encode_formatter(&label(), "Example", &"X".repeat(28), "1").is_err());

    let current = index(&[("name", "Archive"), ("uuid", POOL)]);
    let mirrors = Mirrors {
        barcode: Some("LAB001L8"),
        ..Mirrors::from_index(&label(), &current).unwrap()
    };
    values.extend(mirrors.encode().unwrap());
    assert_eq!(values.len(), 10);
    // Mixed mandatory and optional values in arbitrary order.
    values.reverse();
    let all = fields(&values);
    assert_eq!(check(&all), Ok(()));
    assert_eq!(Mirrors::decode(0, &all), Ok(mirrors));
    assert_eq!(Mirrors::decode(1, &all), Err(INVALID));
    for i in 0..6 {
        let mut bad = all.clone();
        bad.push(all[i]);
        assert_eq!(Mirrors::decode(0, &bad), Err(INVALID));
        bad.pop();
        bad[i].1 = &all[i].1[1..];
        assert_eq!(Mirrors::decode(0, &bad), Err(INVALID));
    }
}

#[test]
fn host_text_defaults_to_ascii_and_truncates_at_graphemes() {
    let mut text = [0; 160];
    text[..4].copy_from_slice(b"Week");
    let plain = (0x0803, text.as_slice());
    for markers in [vec![plain], vec![plain, (0x0805, &[0])]] {
        assert_eq!(
            Mirrors::decode(0, &markers).unwrap().volume_name,
            Some("Week")
        );
    }
    text[..4].copy_from_slice("Mär".as_bytes());
    let utf = (0x0803, text.as_slice());
    assert_eq!(Mirrors::decode(0, &[utf]), Err(INVALID));
    assert_eq!(Mirrors::decode(0, &[utf, (0x0805, &[0x80])]), Err(INVALID));
    let marker = (0x0805, &[0x81][..]);
    assert_eq!(
        Mirrors::decode(0, &[utf, marker]).unwrap().volume_name,
        Some("Mär")
    );
    text[2] = 0;
    assert_eq!(Mirrors::decode(0, &[(0x0803, &text), marker]), Err(INVALID));
    assert_eq!(Mirrors::decode(0, &[(0x0803, &[b'x'; 160])]), Err(INVALID));

    for (n, tail, keep) in [
        (157, "é", "é"),
        (158, "é", ""),
        (155, "🇩🇪", ""),
        (159, "a", ""),
    ] {
        let start = "x".repeat(n);
        let full = format!("{start}{tail}");
        let mirrors = Mirrors {
            volume_name: Some(&full),
            ..Mirrors::default()
        };
        let encoded = mirrors.encode().unwrap();
        let mut expected = [0; 160];
        expected[..n].fill(b'x');
        expected[n..n + keep.len()].copy_from_slice(keep.as_bytes());
        assert_eq!(fields(&encoded), [marker, (0x0803, expected.as_slice())]);
        let read = Mirrors::decode(0, &fields(&encoded)).unwrap();
        let mut current = index(&[]);
        current.volume_name = full;
        assert_eq!(read.check_against(&label(), &current), Ok(()));
        current.volume_name = "Different".into();
        assert_eq!(read.check_against(&label(), &current), Err(CONFLICT));
    }
    assert!(
        Mirrors {
            volume_name: Some("a\0b"),
            ..Mirrors::default()
        }
        .encode()
        .is_err()
    );
}

#[test]
fn barcode_is_independent_of_volser() {
    let tape = crate::plan(VOL, TIME, &[], &[], false, "LAB001", "Week").unwrap();
    let mirrors = Mirrors {
        barcode: Some("LAB001L8"),
        ..Mirrors::default()
    };
    let values = mirrors.encode().unwrap();
    assert_eq!(
        values,
        [(0x0806, b"LAB001L8                        ".to_vec())]
    );
    assert_eq!(Mirrors::decode(0, &fields(&values)), Ok(mirrors));
    assert_eq!(&tape.vol1[..11], b"VOL1LAB001L");
    assert!(crate::validate_volume("LAB001L8", "Week").is_err());
    for invalid in ["X".repeat(33), "A\0B".into(), "Café".into()] {
        assert!(
            Mirrors {
                barcode: Some(&invalid),
                ..mirrors
            }
            .encode()
            .is_err()
        );
    }
    assert_eq!(Mirrors::decode(0, &[(0x0806, &[0; 32])]), Err(INVALID));
}

#[test]
fn host_uuids_match_their_own_sources() {
    let current = index(&[("uuid", POOL)]);
    let mirrors = Mirrors {
        medium_uuid: Some(VOL),
        pool: Pool::from_index(&current).unwrap(),
        ..Mirrors::default()
    };
    let encoded = mirrors.encode().unwrap();
    assert_eq!(
        fields(&encoded),
        [(0x0820, VOL.as_bytes()), (0x0821, POOL.as_bytes())]
    );
    let read = Mirrors::decode(0, &fields(&encoded)).unwrap();
    assert_eq!(read.check_against(&label(), &current), Ok(()));
    let mut bad = label();
    bad.uuid = POOL.into();
    assert_eq!(Mirrors::from_index(&bad, &current), Err(CONFLICT));
    assert_eq!(read.check_against(&bad, &current), Err(CONFLICT));
    assert_eq!(
        read.check_against(&label(), &index(&[("uuid", VOL)])),
        Err(CONFLICT)
    );
    let swapped = Mirrors {
        medium_uuid: Some(POOL),
        ..read
    };
    assert_eq!(swapped.check_against(&label(), &current), Err(CONFLICT));
    let mut wrong_index = current;
    wrong_index.uuid = POOL.into();
    assert_eq!(read.check_against(&label(), &wrong_index), Err(CONFLICT));
    for id in [0x0820, 0x0821] {
        assert!(Mirrors::decode(0, &[(id, format!("{VOL}\0").as_bytes())]).is_err());
        assert!(Mirrors::decode(0, &[(id, &[b'f'; 36])]).is_err());
    }
}

#[test]
fn pool_membership_uses_root_uuid_across_renames() {
    let first = index(&[("uuid", POOL)]);
    let second = index(&[("name", "North"), ("uuid", &POOL.to_uppercase())]);
    let third = index(&[("name", "North"), ("uuid", VOL)]);
    let name_only = index(&[("name", "North")]);
    let a = Pool::from_index(&first).unwrap();
    let b = Pool::from_index(&second).unwrap();
    assert_eq!(a.same_pool(b), Some(true));
    assert_eq!(b.same_pool(Pool::from_index(&third).unwrap()), Some(false));
    assert_eq!(b.same_pool(Pool::from_index(&name_only).unwrap()), None);
    for current in [first, second, third, name_only] {
        let written = write_index(&current).unwrap();
        let read = parse_index(&written).unwrap();
        assert_eq!(Pool::from_index(&read), Pool::from_index(&current));
    }
    let mut invalid = index(&[]);
    let mut child = index(&[("name", "North")]).entries.remove(0);
    child.path = "child".into();
    child.uid = 2;
    invalid.entries.push(child);
    assert_eq!(Pool::from_index(&invalid), Err(INVALID));
    assert_eq!(
        Pool::from_index(&index(&[("name", "x"), ("name", "x")])),
        Err(INVALID)
    );
    assert!(Pool::from_index(&index(&[("uuid", "not a UUID")])).is_err());
}

#[test]
fn pool_suffix_is_reserved_for_memory_only() {
    let mut bytes = [0; 160];
    bytes[..8].copy_from_slice(b"[rack 1]");
    let read = Mirrors::decode(0, &[(0x0808, &bytes)]).unwrap();
    assert_eq!(read.pool.name, None);
    assert_eq!(read.additional_info, Some("rack 1"));
    assert_eq!(
        read.encode().unwrap(),
        [(0x0805, vec![0x81]), (0x0808, bytes.to_vec())]
    );
    assert_eq!(
        Pool::from_index(&index(&[("additionalInfo", "rack 1")])),
        Err(INVALID)
    );
    for text in ["X[Y", "X]Y", "[X]Y", "X[Y][Z]", "[[]]", "X[Y] "] {
        let mut raw = [0; 160];
        raw[..text.len()].copy_from_slice(text.as_bytes());
        assert_eq!(Mirrors::decode(0, &[(0x0808, &raw)]), Err(INVALID));
        assert!(
            Mirrors {
                additional_info: Some(text),
                ..read
            }
            .encode()
            .is_err()
        );
        let pool = Pool {
            name: Some(text),
            uuid: None,
        };
        assert!(Mirrors { pool, ..read }.encode().is_err());
    }
    let info = "q".repeat(157);
    let boundary = Mirrors {
        additional_info: Some(&info),
        ..read
    }
    .encode()
    .unwrap();
    assert_eq!(&boundary[1].1[158..], b"]\0");
    assert!(
        Mirrors {
            additional_info: Some(&"q".repeat(158)),
            ..read
        }
        .encode()
        .is_err()
    );
}

#[test]
fn name_update_preserves_pool_identity_and_memory_suffix() {
    let before = index(&[("name", "Old"), ("uuid", POOL)]);
    let old = Mirrors {
        barcode: Some("LAB001L8"),
        additional_info: Some("rack 1"),
        ..Mirrors::from_index(&label(), &before).unwrap()
    };
    let new_name = format!("{}💿", "x".repeat(150));
    let mut after = index(&[("name", &new_name), ("uuid", POOL)]);
    after.volume_name = "März".into();
    let xml = write_index(&after).unwrap();
    assert!(!std::str::from_utf8(&xml).unwrap().contains("rack 1"));
    let after = parse_index(&xml).unwrap();
    let values = old.renamed(&label(), &before, &after).unwrap();
    let new = Mirrors::decode(0, &fields(&values)).unwrap();
    assert_eq!(new.pool.name, Some(&new_name[..150]));
    assert_eq!(new.additional_info, old.additional_info);
    assert_eq!(new.volume_name, Some("März"));
    assert_eq!(new.barcode, old.barcode);
    assert_eq!(new.medium_uuid, old.medium_uuid);
    assert_eq!(new.pool.uuid, old.pool.uuid);
    assert_eq!(new.check_against(&label(), &after), Ok(()));
    let restored = new.renamed(&label(), &after, &before).unwrap();
    assert_eq!(Mirrors::decode(0, &fields(&restored)), Ok(old));
    let mut stale = new;
    stale.pool.name = Some("Old");
    assert_eq!(stale.check_against(&label(), &after), Err(CONFLICT));
    assert_eq!(old.check_against(&label(), &after), Err(CONFLICT));
    let swapped = index(&[("uuid", VOL)]);
    assert_eq!(old.renamed(&label(), &before, &swapped), Err(CONFLICT));
    assert_eq!(old.renamed(&label(), &before, &index(&[])), Err(CONFLICT));
    let no_name = index(&[("uuid", POOL)]);
    let cleared = old.renamed(&label(), &before, &no_name).unwrap();
    let read = Mirrors::decode(0, &fields(&cleared)).unwrap();
    assert_eq!(read.pool.name, None);
    assert_eq!(read.additional_info, old.additional_info);
}

#[test]
fn sticker_changes_only_the_barcode_view_and_keeps_formatter_identity() {
    let current = index(&[]);
    let mut values = encode_formatter(&label(), "Company", "Writer", "1.2").unwrap();
    let new = barcode_change("ZX9876L8").unwrap();
    assert_eq!((new.partition, new.id), (0, 0x0806));
    assert_eq!(new.value, b"ZX9876L8                        ");
    values.push((new.id, new.value));
    let observed = fields(&values);
    let attrs = identity_attributes("LAB001", &current, 0, &observed).unwrap();
    assert_eq!(attrs.len(), 7);
    assert_eq!(attrs["ltfs.volumeSerial"], "LAB001");
    assert_eq!(attrs["ltfs.volumeUUID"], VOL);
    assert_eq!(attrs["ltfs.volumeName"], "Week");
    assert_eq!(attrs["ltfs.mamBarcode"], "ZX9876L8");
    assert_eq!(attrs["ltfs.mamApplicationVendor"], "Company");
    assert_eq!(attrs["ltfs.mamApplicationVersion"], "1.2");
    assert_eq!(attrs["ltfs.mamApplicationFormatVersion"], "2.5.0");
    let plain = identity_attributes("      ", &current, 0, &[]).unwrap();
    assert_eq!(plain.len(), 3);
    assert_eq!(plain["ltfs.volumeSerial"], "      ");
    assert_eq!(
        identity_attributes("LAB001", &current, 1, &observed),
        Err(INVALID)
    );
    for malformed in [b"too short".as_slice(), &[0; 32], &[0xff; 32]] {
        assert_eq!(
            identity_attributes("LAB001", &current, 0, &[(0x0806, malformed)]),
            Err(INVALID)
        );
    }
    values.push((0x0800, b"Another ".to_vec()));
    assert_eq!(
        identity_attributes("LAB001", &current, 0, &fields(&values)),
        Err(INVALID)
    );
    for bad in ["bad\n", "☃", &"X".repeat(33)] {
        assert!(barcode_change(bad).is_err());
    }
}
