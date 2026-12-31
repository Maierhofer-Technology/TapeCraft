//! File operations on ordinary directories, including already mounted volumes.
//! Only the mounting software owns the on-media index.
use super::*;

#[derive(Debug, Serialize)]
pub struct Catalog {
    pub total_bytes: u64,
    pub directories: Vec<String>,
    pub files: Vec<FileInfo>,
}

#[derive(Debug, Serialize)]
pub struct FileInfo {
    pub path: String,
    pub bytes: u64,
}

/// Save a separate, portable metadata snapshot without opening any source payload.
pub fn index_volume(source: &Path, destination: &Path) -> Result<Catalog, String> {
    let source = canonical_directory(source)?;
    // A name stored as JSON is never used to construct a destination path.
    let tree = inventory_tree(&source, false)?;
    let catalog = Catalog {
        total_bytes: tree.total_bytes,
        directories: tree.directories,
        files: tree
            .files
            .into_iter()
            .map(|f| FileInfo {
                path: f.path,
                bytes: f.bytes,
            })
            .collect(),
    };
    check_json_size(&catalog, 0, MAX_INDEX)?;
    let mut output = Output::new(&source, destination)?;
    let path = output.path.join("catalog.json");
    let mut file = BufWriter::new(output.file(path.clone())?);
    serde_json::to_writer_pretty(&mut file, &catalog).map_err(|e| at(&path, e))?;
    file.flush()
        .and_then(|_| file.get_ref().sync_all())
        .map_err(|e| at(&path, e))?;
    drop(file);
    output.committed = true;
    Ok(catalog)
}

/// Copy a plain tree in either direction. Keep the transfer hashes only in memory.
pub fn copy_files(source: &Path, destination: &Path) -> Result<Manifest, String> {
    let source = canonical_directory(source)?;
    let mut expected = inventory(&source)?;
    preflight(&expected, MAX_INDEX)?;
    let mut output = Output::new(&source, destination)?;
    output.copy_tree(&source, Path::new(""), &mut expected)?;
    verify_copy(&output.path, &expected)?;
    output.committed = true;
    Ok(expected)
}

fn verify_copy(destination: &Path, expected: &Manifest) -> Result<(), String> {
    let mut actual = inventory(destination)?;
    let mut buffer = vec![0; 1024 * 1024];
    for entry in &mut actual.files {
        entry.sha256 = transfer(destination, entry, &mut io::sink(), &mut buffer)?;
    }
    if &actual != expected {
        return Err("File tree or SHA-256 mismatch during filesystem readback".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn catalog_keeps_foreign_names_without_relaxing_copy_rules() {
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("input");
        fs::create_dir(&input).unwrap();
        fs::write(input.join("NUL.txt"), b"foreign").unwrap();
        let catalog = index_volume(&input, &temp.path().join("index")).unwrap();
        assert_eq!(catalog.files[0].path, "NUL.txt");
        assert!(copy_files(&input, &temp.path().join("copy")).is_err());
    }

    #[test]
    fn plain_round_trip_and_offline_catalog_do_not_require_an_archive() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let input = root.join("input");
        fs::create_dir_all(input.join("empty")).unwrap();
        fs::write(input.join("ä.bin"), [0, 1, 255]).unwrap();
        fs::write(input.join("manifest.json"), b"foreign").unwrap();
        let plain = root.join("plain");
        let copied = copy_files(&input, &plain).unwrap();
        assert_eq!(fs::read_dir(&plain).unwrap().count(), 3);
        assert_eq!(fs::read(plain.join("manifest.json")).unwrap(), b"foreign");
        let index = root.join("index");
        let catalog = index_volume(&plain, &index).unwrap();
        assert_eq!(catalog.total_bytes, 10);
        assert_eq!(catalog.directories, ["empty"]);
        let json = fs::read_to_string(index.join("catalog.json")).unwrap();
        assert!(!json.contains("sha256") && !json.contains("foreign"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json).unwrap()["files"][1]["path"],
            "ä.bin"
        );
        let restore = root.join("restore");
        assert_eq!(copy_files(&plain, &restore).unwrap(), copied);
        assert!(restore.join("empty").is_dir());
        assert_eq!(fs::read(restore.join("ä.bin")).unwrap(), [0, 1, 255]);
        fs::write(plain.join("ä.bin"), [0, 2, 255]).unwrap();
        assert!(verify_copy(&plain, &copied).is_err());
        assert!(copy_files(&input, &plain).is_err());
        assert!(index_volume(&input, &index).is_err());
        assert!(index_volume(&input, &input.join("sub")).is_err());
        assert!(copy_files(&input, &input.join("sub")).is_err());
        assert!(!input.join("sub").exists());
    }
}
