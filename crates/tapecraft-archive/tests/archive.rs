use std::fs;
use std::path::PathBuf;
use tapecraft_archive::{Manifest, create, inspect, restore, verify};
use tempfile::{TempDir, tempdir};

struct Fixture {
    _temp: TempDir,
    source: PathBuf,
    archive: PathBuf,
    output: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        let source = temp.path().join("private-source-folder");
        let archive = temp.path().join("archive");
        let output = temp.path().join("output");
        fs::create_dir_all(source.join("a/empty")).unwrap();
        fs::write(source.join("a/zero"), []).unwrap();
        fs::write(source.join("z"), b"abc").unwrap();
        Self {
            _temp: temp,
            source,
            archive,
            output,
        }
    }

    fn create(&self) -> Manifest {
        create(&self.source, &self.archive).unwrap()
    }

    fn replace_manifest(&self, manifest: &Manifest) {
        fs::write(
            self.archive.join("manifest.json"),
            serde_json::to_vec(manifest).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn round_trip_is_relative_and_reproducible() {
    let f = Fixture::new();
    let m = f.create();
    assert_eq!(m.format, "tapecraft-archive-v1");
    assert_eq!(m.directories, ["a", "a/empty"]);
    assert_eq!(m.files[0].path, "a/zero");
    assert_eq!(m.files[1].path, "z");
    assert_eq!(
        m.files[1].sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(m.total_bytes, 3);
    let json = fs::read_to_string(f.archive.join("manifest.json")).unwrap();
    assert!(!json.contains("private-source-folder"));
    let moved = f.archive.with_file_name("relocated");
    fs::rename(&f.archive, &moved).unwrap();
    assert_eq!(inspect(&moved).unwrap(), m);
    assert_eq!(verify(&moved).unwrap(), m);
    assert_eq!(restore(&moved, &f.output).unwrap(), m);
    assert!(f.output.join("a/empty").is_dir());
    assert_eq!(fs::read(f.output.join("a/zero")).unwrap(), Vec::<u8>::new());
    assert_eq!(fs::read(f.output.join("z")).unwrap(), b"abc");
    assert_eq!(create(&f.output, &f.archive).unwrap(), m);
}

#[test]
fn multiple_chunks_and_manifest_named_payload_are_preserved() {
    let f = Fixture::new();
    let payload: Vec<u8> = (0..=255).cycle().take(2_100_019).collect();
    fs::write(f.source.join("manifest.json"), &payload).unwrap();
    assert_eq!(f.create().total_bytes, payload.len() as u64 + 3);
    restore(&f.archive, &f.output).unwrap();
    assert_eq!(fs::read(f.output.join("manifest.json")).unwrap(), payload);
}

#[test]
fn empty_source_is_valid() {
    let f = Fixture::new();
    let manifest = create(&f.source.join("a/empty"), &f.archive).unwrap();
    assert_eq!(manifest.total_bytes, 0);
    assert!(manifest.files.is_empty() && manifest.directories.is_empty());
    assert_eq!(restore(&f.archive, &f.output).unwrap(), manifest);
    assert_eq!(fs::read_dir(f.output).unwrap().count(), 0);
}

#[test]
fn refuses_existing_and_nested_destinations_without_modifying_them() {
    let f = Fixture::new();
    assert!(create(&f.source, &f.source.join("a/nested")).is_err());
    assert!(!f.source.join("a/nested").exists());
    let m = f.create();
    assert!(create(&f.source, &f.archive).is_err());
    assert!(restore(&f.archive, &f.archive.join("nested")).is_err());
    assert!(restore(&f.archive, &f.source).is_err());
    assert_eq!(fs::read(f.source.join("z")).unwrap(), b"abc");
    assert_eq!(verify(&f.archive).unwrap(), m);
    fs::write(&f.output, b"preserve").unwrap();
    assert!(restore(&f.archive, &f.output).is_err());
    assert_eq!(fs::read(&f.output).unwrap(), b"preserve");
}

#[test]
fn same_length_corruption_requires_hashing_and_rolls_back_restore() {
    let f = Fixture::new();
    let m = f.create();
    fs::write(f.archive.join("data/z"), b"bad").unwrap();
    assert_eq!(inspect(&f.archive).unwrap(), m);
    assert!(verify(&f.archive).unwrap_err().contains("SHA-256"));
    assert!(
        restore(&f.archive, &f.output)
            .unwrap_err()
            .contains("SHA-256")
    );
    assert!(!f.output.exists());
}

#[test]
fn rejects_changed_tree_or_size() {
    let f = Fixture::new();
    f.create();
    let extra = f.archive.join("data/undeclared");
    fs::write(&extra, []).unwrap();
    assert!(inspect(&f.archive).is_err());
    fs::remove_file(extra).unwrap();
    fs::write(f.archive.join("data/z"), b"ab").unwrap();
    assert!(inspect(&f.archive).is_err());
    fs::remove_file(f.archive.join("data/z")).unwrap();
    assert!(inspect(&f.archive).is_err());
}

#[test]
fn rejects_untrusted_manifest_paths_before_creating_output() {
    let f = Fixture::new();
    let m = f.create();
    for path in [
        "../escape",
        "/absolute",
        "a/../../escape",
        r"..\escape",
        r"C:\escape",
        r"\\server\share\escape",
        r"\\?\UNC\server\share\escape",
        r"\\.\TAPE0",
        "//server/share/escape",
        "a//z",
        "z:stream",
        "a/zero",
    ] {
        let mut bad = m.clone();
        bad.files[1].path = path.to_string();
        f.replace_manifest(&bad);
        assert!(restore(&f.archive, &f.output).is_err(), "{path}");
        assert!(!f.output.exists());
        assert!(!f.output.with_file_name("escape").exists());
    }
    let mut bad = m.clone();
    bad.directories[1] = "../escape".into();
    f.replace_manifest(&bad);
    assert!(restore(&f.archive, &f.output).is_err());
    assert!(!f.output.exists());
}

#[test]
fn rejects_invalid_index_fields_and_broken_json() {
    let f = Fixture::new();
    let m = f.create();
    for mutate in [
        (|bad: &mut Manifest| bad.format = "v999".into()) as fn(&mut Manifest),
        |bad| bad.total_bytes = u64::MAX,
        |bad| bad.files[1].sha256 = "x".repeat(64),
        |bad| bad.files.reverse(),
    ] {
        let mut bad = m.clone();
        mutate(&mut bad);
        f.replace_manifest(&bad);
        assert!(inspect(&f.archive).is_err());
    }
    fs::write(f.archive.join("manifest.json"), "{").unwrap();
    assert!(verify(&f.archive).is_err());
}

#[cfg(unix)]
#[test]
fn rejects_nonportable_names_and_special_files() {
    use std::path::Path;
    let f = Fixture::new();
    for name in ["aux.txt", "a:b", "name.", r"dir\file", "COM1"] {
        let bad = f.source.join(name);
        fs::write(&bad, []).unwrap();
        assert!(create(&f.source, &f.archive).is_err(), "{name}");
        fs::remove_file(bad).unwrap();
    }
    // A character device lets this test run even where sockets are forbidden.
    let error = create(Path::new("/dev/null"), &f.archive).unwrap_err();
    assert!(error.contains("special files"));
    assert!(!f.archive.exists());
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_in_source_archive_and_destination_aliases() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let alias = f.source.with_file_name("alias");
    symlink(&f.source, &alias).unwrap();
    assert!(create(&alias, &f.archive).is_err());
    assert!(create(&alias.join("."), &f.archive).is_err());
    assert!(create(&f.source, &alias.join("nested")).is_err());
    symlink("z", f.source.join("link")).unwrap();
    assert!(create(&f.source, &f.archive).is_err());
    fs::remove_file(f.source.join("link")).unwrap();
    f.create();
    for child in ["manifest.json", "data/z", "data/a", "data"] {
        let target = f.archive.join(child);
        let external = f.archive.with_file_name("external");
        fs::rename(&target, &external).unwrap();
        symlink(&external, &target).unwrap();
        assert!(restore(&f.archive, &f.output).is_err(), "{child}");
        assert!(!f.output.exists());
        fs::remove_file(&target).unwrap();
        fs::rename(&external, &target).unwrap();
    }
}
