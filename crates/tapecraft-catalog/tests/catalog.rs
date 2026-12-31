use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use tapecraft_archive::{Manifest, tape};
use tapecraft_catalog::{ensure_unused, save, search};
use tapecraft_ltfs::{Payload, Plan, plan};
use tempfile::tempdir;

const ID: &str = "TC0001";
const UUID: &str = "a62063e4-82a2-4c25-a5fa-7fc8192a022c";
const OTHER: &str = "17607d77-336e-448c-9b30-5b76d4402db7";
const TIME: &str = "2026-06-11T08:12:34.123456789Z";
const FOLDER: &str = "tapecraft-catalog-v1";

fn entry(root: &Path) -> PathBuf {
    root.join(FOLDER).join(format!("{UUID}-g1"))
}

fn example() -> Manifest {
    let source = tempdir().unwrap();
    fs::create_dir_all(source.path().join("docs/empty")).unwrap();
    fs::write(source.path().join("docs/Note.txt"), b"private content").unwrap();
    fs::write(source.path().join("zero"), b"").unwrap();
    tape::snapshot(source.path()).unwrap()
}

fn layout(uuid: &str, name: &str, m: &Manifest) -> Plan {
    let mut dirs = vec!["data".to_owned()];
    dirs.extend(m.directories.iter().map(|d| format!("data/{d}")));
    let mut files = vec![Payload {
        path: "manifest.json".into(),
        bytes: serde_json::to_vec_pretty(m).unwrap().len() as u64,
    }];
    files.extend(m.files.iter().map(|f| Payload {
        path: format!("data/{}", f.path),
        bytes: f.bytes,
    }));
    plan(uuid, TIME, &dirs, &files, true, ID, name).unwrap()
}

#[test]
fn empty_search_and_preflight_never_create_a_catalog() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    fs::write(root.join("unrelated"), b"keep").unwrap();
    assert_eq!(
        search(root, "", 1).unwrap(),
        json!({
            "preview": [], "truncated": false, "match_count": 0, "tape_count": 0
        })
    );
    ensure_unused(root, ID).unwrap();
    assert!(ensure_unused(root, "bad").is_err());
    assert!(search(root, "", 0).is_err());
    assert!(search(root, &"x".repeat(4097), 1).is_err());
    assert!(!root.join(FOLDER).exists());
    assert!(search(&root.join("missing"), "", 1).is_err());
}

#[test]
fn source_relative_search_finds_unicode_labels_and_empty_directories() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let m = example();
    let p = layout(UUID, "Bücher", &m);
    save(root, &p, None).unwrap();
    let dir = entry(root);
    assert_eq!(fs::read(dir.join("VOL1")).unwrap(), p.vol1);
    assert_eq!(fs::read(dir.join("label-a.xml")).unwrap(), p.label_a);
    assert_eq!(fs::read(dir.join("label-b.xml")).unwrap(), p.label_b);
    assert_eq!(fs::read(dir.join("index.xml")).unwrap(), p.index_a);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 5);
    assert_eq!(
        search(root, "", 1).unwrap(),
        json!({
            "preview": [{"volume_id": ID, "volume_name":"Bücher", "volume_uuid":UUID, "timestamp": TIME,
            "generation":1, "file_count":2, "total_bytes":15, "path":null,"bytes":null,
            "verified":false, "conflict":false}], "truncated": false, "match_count":1, "tape_count":1
        })
    );
    for query in ["tc0001", "tC0001l8", UUID, "BU\u{308}CH", "büCHER"] {
        let listing = search(root, query, 1).unwrap();
        assert_eq!(listing["match_count"], 4);
        assert_eq!(listing["preview"][1]["path"], "docs/empty");
        assert!(listing["preview"][1]["bytes"].is_null());
        assert_eq!(listing["preview"][3]["bytes"], 0);
    }
    let file = search(root, "NOTE.TXT", 1).unwrap();
    assert_eq!(file["match_count"], 1);
    assert_eq!(file["preview"][0]["path"], "docs/Note.txt");
    assert_eq!(file["preview"][0]["bytes"], 15);
    for query in ["manifest.json", "data/docs", "private content"] {
        assert_eq!(search(root, query, 1).unwrap()["match_count"], 0);
    }
}

#[test]
fn evidence_can_be_added_once_and_never_downgraded_or_replaced() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let m = example();
    let p = layout(UUID, "Test", &m);
    save(root, &p, None).unwrap();
    save(root, &p, Some(&m)).unwrap();
    save(root, &p, Some(&m)).unwrap();
    save(root, &p, None).unwrap();
    let mut changed = m.clone();
    changed.files[0].sha256 = "a".repeat(64);
    assert!(save(root, &p, Some(&changed)).is_err());
    assert!(save(root, &layout(UUID, "Other", &m), None).is_err());
    let dir = entry(root);
    let bytes = fs::read(dir.join("manifest.json")).unwrap();
    assert_eq!(bytes, serde_json::to_vec_pretty(&m).unwrap());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 7);
    for item in fs::read_dir(&dir).unwrap() {
        let bytes = fs::read(item.unwrap().path()).unwrap();
        assert!(!bytes.windows(15).any(|s| s == b"private content"));
    }
    assert_eq!(search(root, "", 1).unwrap()["preview"][0]["verified"], true);
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&changed).unwrap(),
    )
    .unwrap();
    assert!(search(root, "", 1).is_err());
    assert!(save(root, &p, Some(&m)).is_err());
}

#[test]
fn duplicate_ids_block_preflight_and_flag_both_observations_even_on_filtered_results() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let m = example();
    save(root, &layout(UUID, "First", &m), Some(&m)).unwrap();
    assert!(ensure_unused(root, ID).is_err());
    ensure_unused(root, "TC0002").unwrap();
    let status = save(root, &layout(OTHER, "Second", &m), None).unwrap();
    assert!(status.contains("conflict"));
    let all = search(root, "", 1).unwrap();
    assert_eq!(all["tape_count"], 2);
    assert_eq!(all["preview"][0]["conflict"], true);
    assert_eq!(all["preview"][1]["conflict"], true);
    let filtered = search(root, "second", 1).unwrap();
    assert_eq!(filtered["preview"][0]["conflict"], true);
    assert_eq!(filtered["preview"][0]["verified"], false);
}

#[test]
fn pages_are_stable_counts_are_global_and_empty_sources_have_a_row() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let source = tempdir().unwrap();
    let empty = tape::snapshot(source.path()).unwrap();
    save(root, &layout(UUID, "Empty", &empty), Some(&empty)).unwrap();
    assert_eq!(search(root, "empty", 1).unwrap()["match_count"], 1);
    for i in 0..51 {
        fs::write(source.path().join(format!("file{i:02}")), [1]).unwrap();
    }
    let m = tape::snapshot(source.path()).unwrap();
    save(root, &layout(OTHER, "Data", &m), Some(&m)).unwrap();
    let first = search(root, "FILE", 1).unwrap();
    assert_eq!(first["match_count"], 51);
    assert_eq!(first["truncated"], true);
    assert_eq!(first["preview"].as_array().unwrap().len(), 50);
    let last = search(root, "file", 2).unwrap();
    assert_eq!(last["preview"][0]["path"], "file50");
    assert_eq!(last["truncated"], false);
    assert_eq!(last["match_count"], 51);
    assert_eq!(last["tape_count"], 2);
    assert_eq!(search(root, "", u32::MAX).unwrap()["preview"], json!([]));
}

#[test]
fn refuses_inconsistent_manifests_untrusted_plans_and_wrong_layouts() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let mut m = example();
    let mut p = layout(UUID, "Example", &m);
    m.files[0].path = "docs/Nope.txt".into();
    assert!(save(root, &p, Some(&m)).is_err());
    p.volume_uuid = "../escape".into();
    assert!(save(root, &p, None).is_err());
    let p = plan(UUID, TIME, &[], &[], false, ID, "Bad").unwrap();
    assert!(save(root, &p, None).is_err());
    assert!(!root.join(FOLDER).exists());
}

#[test]
fn refuses_missing_damaged_extra_or_oversized_records() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let p = layout(UUID, "Example", &example());
    save(root, &p, None).unwrap();
    let dir = entry(root);
    let vol = dir.join("VOL1");
    let mut damaged = p.vol1.clone();
    damaged[9] = b'9';
    fs::write(&vol, damaged).unwrap();
    assert!(search(root, "", 1).is_err());
    assert!(ensure_unused(root, "TC0002").is_err());
    fs::remove_file(&vol).unwrap();
    assert!(save(root, &p, None).is_err());
    fs::write(&vol, &p.vol1).unwrap();
    fs::write(dir.join("extra"), []).unwrap();
    assert!(search(root, "", 1).is_err());
    fs::remove_file(dir.join("extra")).unwrap();
    fs::File::create(dir.join("index.xml"))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    assert!(search(root, "", 1).is_err());
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_at_every_catalog_level_and_hard_linked_records() {
    use std::os::unix::fs::symlink;
    let folder = tempdir().unwrap();
    let root = folder.path();
    let outside = tempdir().unwrap();
    let p = layout(UUID, "Example", &example());
    symlink(outside.path(), root.join(FOLDER)).unwrap();
    assert!(save(root, &p, None).is_err());
    assert!(search(root, "", 1).is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    fs::remove_file(root.join(FOLDER)).unwrap();
    save(root, &p, None).unwrap();
    let dir = entry(root);
    let saved = root.join("saved");
    fs::rename(&dir, &saved).unwrap();
    symlink(&saved, &dir).unwrap();
    assert!(search(root, "", 1).is_err());
    fs::remove_file(&dir).unwrap();
    fs::rename(&saved, &dir).unwrap();
    let vol = dir.join("VOL1");
    fs::rename(&vol, &saved).unwrap();
    symlink(&saved, &vol).unwrap();
    assert!(search(root, "", 1).is_err());
    fs::remove_file(&vol).unwrap();
    fs::hard_link(&saved, &vol).unwrap();
    assert!(search(root, "", 1).is_err());
}

mod references {
    use super::*;
    use tapecraft_catalog::{Reference, export, read_reference};

    const RESTORE: &str = "Restore this folder.tapecraft";

    fn item(path: &str, directory: bool) -> Reference {
        Reference {
            volume_id: ID.into(),
            volume_uuid: UUID.into(),
            volume_name: "Bücher".into(),
            generation: 1,
            path: path.into(),
            directory,
        }
    }

    #[test]
    fn mirrors_nested_files_empty_directories_and_root_without_a_payload_or_host_paths() {
        let catalog = tempdir().unwrap();
        let folder = tempdir().unwrap();
        let out = folder.path().join("Export");
        let m = example();
        save(catalog.path(), &layout(UUID, "Bücher", &m), Some(&m)).unwrap();
        assert_eq!(
            export(catalog.path(), &UUID.to_uppercase(), &out).unwrap(),
            json!({"file_count": 2, "directory_count": 2, "reference_count": 5})
        );
        assert!(export(catalog.path(), UUID, &out).is_err());
        drop(catalog);
        for name in ["", "docs", "docs/empty"] {
            let path = out.join(name).join(RESTORE);
            assert_eq!(read_reference(&path).unwrap(), item(name, true));
        }
        for name in ["docs/Note.txt", "zero"] {
            let link = out.join(format!("{name}.tapecraft"));
            assert!(!out.join(name).exists());
            assert_eq!(read_reference(&link).unwrap(), item(name, false));
            assert_eq!(
                fs::read(&link).unwrap(),
                serde_json::to_vec_pretty(&item(name, false)).unwrap()
            );
        }
        let moved = folder.path().join("renamed.TAPECRAFT");
        fs::rename(out.join("docs/Note.txt.tapecraft"), &moved).unwrap();
        assert_eq!(
            read_reference(&moved).unwrap(),
            item("docs/Note.txt", false)
        );
        assert!(!out.join("manifest.json.tapecraft").exists());
    }

    #[test]
    fn bulk_export_publishes_only_complete_references() {
        let count = if std::env::var_os("TAPECRAFT_LARGE_EXPORT").is_some() {
            29_000
        } else {
            64
        };
        let root = tempdir().unwrap();
        let out = root.path().join("Export");
        let manifest = Manifest {
            format: "tapecraft-archive-v1".into(),
            total_bytes: 0,
            directories: vec![],
            files: (0..count)
                .map(|i| tapecraft_archive::Entry {
                    path: format!("item-{i:05}.txt"),
                    bytes: 0,
                    sha256: "0".repeat(64),
                })
                .collect(),
        };
        save(root.path(), &layout(UUID, "Bücher", &manifest), None).unwrap();
        let started = std::time::Instant::now();
        let stats = export(root.path(), UUID, &out).unwrap();
        eprintln!(
            "{count} files plus root exported in {:?}",
            started.elapsed()
        );
        assert_eq!(stats["reference_count"], count + 1);
        assert_eq!(fs::read_dir(&out).unwrap().count(), count + 1);
        for file in manifest.files {
            let link = out.join(format!("{}.tapecraft", file.path));
            assert_eq!(read_reference(&link).unwrap(), item(&file.path, false));
        }
    }

    #[test]
    fn names_stay_visible_unique_and_within_a_portable_component() {
        let folder = tempdir().unwrap();
        let root = folder.path();
        let mut m = example();
        m.directories = vec![
            ".secret".into(),
            "Report.tapecraft".into(),
            "Test.app".into(),
        ];
        let mut names = vec![
            ".hidden".to_owned(),
            ".secret/child".into(),
            "Report".into(),
            "Restore this folder".into(),
            "TC~1 .hidden".into(),
            format!("{}a", "📕".repeat(63)),
            format!("{}b", "📕".repeat(63)),
        ];
        names.sort();
        m.files = names
            .iter()
            .map(|name| tapecraft_archive::Entry {
                path: name.clone(),
                bytes: 0,
                sha256: "e".repeat(64),
            })
            .collect();
        m.total_bytes = 0;
        save(root, &layout(UUID, "Bücher", &m), None).unwrap();
        let dest = root.join("Export");
        let stats = export(root, UUID, &dest).unwrap();
        assert_eq!(stats["reference_count"], 11);
        let mut seen = Vec::new();
        let mut stack = vec![dest];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                assert!(!name.starts_with('.') && name.len() <= 255);
                if entry.file_type().unwrap().is_dir() {
                    assert!(!name.ends_with(".tapecraft") && !name.ends_with(".app"));
                    stack.push(entry.path());
                } else {
                    seen.push(read_reference(&entry.path()).unwrap().path);
                }
            }
        }
        names.extend(m.directories);
        names.push(String::new());
        names.sort();
        seen.sort();
        assert_eq!(seen, names);
    }

    #[test]
    fn rejects_missing_or_unsafe_selections_and_preserves_destinations() {
        let folder = tempdir().unwrap();
        let root = folder.path();
        let out = root.join("Export");
        save(root, &layout(UUID, "Bücher", &example()), None).unwrap();
        for bad in ["../path", OTHER, "00000000-0000-0000-0000-000000000000"] {
            assert!(export(root, bad, &out).is_err());
            assert!(!out.exists());
        }
        assert!(export(root, UUID, &entry(root).join("nested")).is_err());
        assert!(export(root, UUID, &root.join("missing/new")).is_err());
        fs::create_dir(&out).unwrap();
        fs::write(out.join("owned"), b"keep").unwrap();
        assert!(export(root, UUID, &out).is_err());
        assert_eq!(fs::read(out.join("owned")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    }

    #[test]
    fn malformed_untrusted_or_oversized_references_cannot_be_used() {
        let folder = tempdir().unwrap();
        let link = folder.path().join("Open.tapecraft");
        let invalid = |v: &serde_json::Value| {
            fs::write(&link, serde_json::to_vec(v).unwrap()).unwrap();
            assert!(read_reference(&link).is_err(), "accepted {v}");
        };
        for path in [
            "",
            "/absolute",
            "a//b",
            "a/../b",
            ".",
            "a/.",
            "a/",
            "aux.txt",
            "C:stream",
            "CON",
            "a\\b",
            "x\u{202e}txt",
            "a\u{308}",
            "folder/\0",
            &"x".repeat(256),
            &"x/".repeat(60),
        ] {
            invalid(&json!(item(path, false)));
        }
        for (key, value) in [
            ("destination", json!("other")),
            ("command", json!("start")),
            ("volume_id", json!("CLN123")),
            ("volume_name", json!("../a")),
            ("volume_uuid", json!("00000000-0000-0000-0000-000000000000")),
            ("generation", json!(2)),
            ("directory", json!("false")),
        ] {
            let mut v = json!(item("a", false));
            v[key] = value;
            invalid(&v);
        }
        invalid(&json!([ID, UUID, "Bücher", 1, "doc", false]));
        for bytes in [vec![0xff], b"{}".to_vec(), vec![b' '; 8193]] {
            fs::write(&link, bytes).unwrap();
            assert!(read_reference(&link).is_err());
        }
        fs::remove_file(&link).unwrap();
        fs::create_dir(&link).unwrap();
        assert!(read_reference(&link).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn no_links_can_redirect_file_reads_or_directory_exports() {
        use std::os::unix::fs::symlink;
        let folder = tempdir().unwrap();
        let root = folder.path();
        save(root, &layout(UUID, "Bücher", &example()), None).unwrap();
        let outside = tempdir().unwrap();
        let target = outside.path().join("nested");
        fs::create_dir(&target).unwrap();
        let file = target.join("doc.tapecraft");
        fs::write(&file, serde_json::to_vec(&item("a", false)).unwrap()).unwrap();
        symlink(outside.path(), root.join("alias")).unwrap();
        symlink(&file, root.join("doc.tapecraft")).unwrap();
        assert!(read_reference(&root.join("doc.tapecraft")).is_err());
        assert!(read_reference(&root.join("alias/nested/doc.tapecraft")).is_err());
        assert!(export(root, UUID, &root.join("alias/nested/Export")).is_err());
        assert!(!target.join("Export").exists());
        assert_eq!(read_reference(&file).unwrap(), item("a", false));
    }

    #[test]
    fn abort_removes_only_the_new_export_tree() {
        let folder = tempdir().unwrap();
        let root = folder.path();
        let out = root.join("Export");
        let mut m = example();
        m.files[1].path = "z\u{202e}txt".into();
        save(root, &layout(UUID, "Bücher", &m), None).unwrap();
        assert!(export(root, UUID, &out).is_err());
        assert!(!out.exists());
        assert!(entry(root).join("index.xml").exists());
    }
}
