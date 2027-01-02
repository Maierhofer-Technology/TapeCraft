//! Portable TapeCraft directory archives. See README.md for the v1 format.
//! All operations require stable trees without concurrent writers.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File, Metadata};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

pub mod tape;
mod volume;
pub use volume::{Catalog, copy_files, index_volume};

const FORMAT: &str = "tapecraft-archive-v1";
const INDEX: &str = "manifest.json";
const DATA: &str = "data";
const MAX_INDEX: u64 = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub total_bytes: u64,
    pub directories: Vec<String>,
    pub files: Vec<Entry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

fn preflight(manifest: &Manifest, limit: u64) -> Result<(), String> {
    let future_digests = (manifest.files.len() as u64).saturating_mul(64);
    check_json_size(manifest, future_digests, limit)
}

fn check_json_size(value: &impl Serialize, extra: u64, limit: u64) -> Result<(), String> {
    struct Size(u64);
    impl Write for Size {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len() as u64);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut size = Size(extra);
    serde_json::to_writer_pretty(&mut size, value).map_err(|e| e.to_string())?;
    if size.0 > limit {
        return Err("Index too large. Split the source into smaller folders.".into());
    }
    Ok(())
}

/// Copy a directory into a new archive and read it back to verify every file.
pub fn create(source: &Path, destination: &Path) -> Result<Manifest, String> {
    let source = canonical_directory(source)?;
    let mut manifest = inventory(&source)?;
    // Refuse an unreadable index before writing any payload. A digest grows
    // from an empty string in the inventory to 64 unescaped ASCII bytes.
    preflight(&manifest, MAX_INDEX)?;
    let mut output = Output::new(&source, destination)?;
    output.mkdir(DATA)?;
    output.copy_tree(&source, Path::new(DATA), &mut manifest)?;

    // Write the manifest last. An interrupted copy has no usable index.
    let index = output.path.join(INDEX);
    let mut file = BufWriter::new(output.file(index.clone())?);
    serde_json::to_writer_pretty(&mut file, &manifest).map_err(|e| at(&index, e))?;
    file.flush()
        .and_then(|_| file.get_ref().sync_all())
        .map_err(|e| at(&index, e))?;
    drop(file);
    if verify(&output.path)? != manifest {
        return Err("The manifest changed during verification".into());
    }
    output.committed = true;
    Ok(manifest)
}

/// Check the format, exact file tree, lengths and digest syntax without reading file contents.
pub fn inspect(archive: &Path) -> Result<Manifest, String> {
    let archive = canonical_directory(archive)?;
    let index = archive.join(INDEX);
    let metadata = checked_metadata(&index)?;
    if !metadata.is_file() || metadata.len() > MAX_INDEX {
        return Err("Expected a regular manifest.json of at most 64 MiB".into());
    }
    let mut bytes = Vec::new();
    File::open(&index)
        .and_then(|file| file.take(MAX_INDEX + 1).read_to_end(&mut bytes))
        .map_err(|e| at(&index, e))?;
    if bytes.len() as u64 > MAX_INDEX {
        return Err("The manifest exceeds 64 MiB".into());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|e| at(&index, e))?;
    if manifest.format != FORMAT {
        return Err("Unsupported archive format".into());
    }

    // Never open a path from the JSON until it matches the independently
    // enumerated, validated tree byte for byte, including order and case.
    let actual = inventory(&archive.join(DATA))?;
    if actual.total_bytes != manifest.total_bytes
        || actual.directories != manifest.directories
        || actual.files.len() != manifest.files.len()
    {
        return Err("File count, directory list or total size differs from the manifest".into());
    }
    for (found, declared) in actual.files.iter().zip(&manifest.files) {
        if found.path != declared.path || found.bytes != declared.bytes {
            return Err(format!("Path or size mismatch at {}", found.path));
        }
        if declared.sha256.len() != 64
            || !declared
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(format!("Invalid SHA-256 digest for {}", found.path));
        }
    }
    Ok(manifest)
}

/// Read all archived bytes and compare SHA-256 digests with the manifest.
pub fn verify(archive: &Path) -> Result<Manifest, String> {
    read_archive(archive, None)
}

/// Copy the archive into a new directory, verifying each file as it is read.
pub fn restore(archive: &Path, destination: &Path) -> Result<Manifest, String> {
    read_archive(archive, Some(destination))
}

fn read_archive(archive: &Path, destination: Option<&Path>) -> Result<Manifest, String> {
    let archive = canonical_directory(archive)?;
    let manifest = inspect(&archive)?;
    let mut output = destination
        .map(|path| Output::new(&archive, path))
        .transpose()?;
    if let Some(out) = &mut output {
        for dir in &manifest.directories {
            out.mkdir(dir)?;
        }
    }
    let data = archive.join(DATA);
    let mut buffer = vec![0; 1024 * 1024];
    for entry in &manifest.files {
        let digest = if let Some(out) = &mut output {
            let mut file = out.file(out.path.join(&entry.path))?;
            let digest = transfer(&data, entry, &mut file, &mut buffer)?;
            file.sync_all().map_err(|e| at(&entry.path, e))?;
            digest
        } else {
            transfer(&data, entry, &mut io::sink(), &mut buffer)?
        };
        if digest != entry.sha256 {
            return Err(format!("SHA-256 mismatch for {}", entry.path));
        }
    }
    if let Some(out) = &mut output {
        out.committed = true;
    }
    Ok(manifest)
}

fn transfer(
    base: &Path,
    entry: &Entry,
    sink: &mut impl Write,
    buffer: &mut [u8],
) -> Result<String, String> {
    let path = base.join(&entry.path);
    if !checked_metadata(&path)?.is_file() {
        return Err(format!("Expected a regular file at {}", entry.path));
    }
    let mut input = File::open(&path).map_err(|e| at(&path, e))?;
    let mut remaining = entry.bytes;
    let mut hash = Sha256::new();
    loop {
        let count = match input.read(buffer) {
            Ok(0) if remaining == 0 => break,
            Ok(n) if n > 0 && n as u64 <= remaining => n,
            Ok(_) => return Err(format!("Size changed while reading {}", entry.path)),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(at(&entry.path, e)),
        };
        remaining -= count as u64;
        sink.write_all(&buffer[..count])
            .map_err(|e| at(&entry.path, e))?;
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn at(path: impl AsRef<Path>, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.as_ref().display())
}

pub fn checked_metadata(path: &Path) -> Result<Metadata, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| at(path, e))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(at(path, "Reparse points are unsupported"));
        }
    }
    if metadata.is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
        return Err(at(path, "Links and special files are unsupported"));
    }
    Ok(metadata)
}

/// Resolve an existing directory, rejecting links and reparse points at its leaf.
pub fn canonical_directory(path: &Path) -> Result<PathBuf, String> {
    let path = path.components().as_path();
    if !checked_metadata(path)?.is_dir() {
        return Err(at(path, "Expected a directory"));
    }
    path.canonicalize().map_err(|e| at(path, e))
}

fn inventory(base: &Path) -> Result<Manifest, String> {
    inventory_tree(base, true)
}

fn inventory_tree(base: &Path, portable: bool) -> Result<Manifest, String> {
    let base = canonical_directory(base)?;
    let mut pending = vec![String::new()];
    let mut manifest = Manifest {
        format: FORMAT.into(),
        files: Vec::new(),
        directories: Vec::new(),
        total_bytes: 0,
    };
    // Bound a directory walk before serializing an index. Every path needs at
    // least its UTF-8 bytes and delimiters in the final representation.
    let mut budget = MAX_INDEX;
    while let Some(parent) = pending.pop() {
        let dir = base.join(&parent);
        let mut names = HashSet::new();
        for child in fs::read_dir(&dir).map_err(|e| at(&dir, e))? {
            let child = child.map_err(|e| at(&dir, e))?;
            let name = child
                .file_name()
                .into_string()
                .map_err(|_| at(&dir, "Non-UTF-8 name"))?;
            if portable && (!portable_name(&name) || !names.insert(name.to_lowercase())) {
                return Err(at(child.path(), "Non-portable name or case collision"));
            }
            if name.contains(char::is_control) {
                return Err("Control characters in file names are unsupported".into());
            }
            let path = if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            if path.split('/').count() > MAX_DEPTH {
                return Err(at(child.path(), "Exceeded the 128-component path limit"));
            }
            let metadata = checked_metadata(&child.path())?;
            let cost = if metadata.is_dir() { 7 } else { 40 };
            budget = budget
                .checked_sub(path.len() as u64 + cost)
                .ok_or("Inventory exceeds 64 MiB. Choose a smaller source folder.")?;
            if metadata.is_dir() {
                pending.push(path.clone());
                manifest.directories.push(path);
            } else {
                let bytes = metadata.len();
                manifest.total_bytes = manifest
                    .total_bytes
                    .checked_add(bytes)
                    .ok_or("Archive is too large")?;
                manifest.files.push(Entry {
                    path,
                    bytes,
                    sha256: String::new(),
                });
            }
        }
    }
    manifest.directories.sort_unstable();
    manifest.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(manifest)
}

fn portable_name(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !matches!(
        stem.strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

/// Join an untrusted final component without allowing a drive prefix or separator.
pub fn new_child(parent: &Path, leaf: &std::ffi::OsStr) -> Result<PathBuf, String> {
    if !leaf.to_str().is_some_and(portable_name)
        || !matches!(
            Path::new(leaf).components().collect::<Vec<_>>().as_slice(),
            [std::path::Component::Normal(_)]
        )
    {
        return Err("Choose a portable folder name".into());
    }
    let child = parent.join(leaf);
    if child.parent() != Some(parent) {
        return Err("Invalid output parent".into());
    }
    Ok(child)
}

// Use exclusive creation throughout. On failure remove only entries we made,
// preserving any pre-existing or unexpected files in the destination.
pub struct Output {
    path: PathBuf,
    directories: Vec<PathBuf>,
    files: Vec<PathBuf>,
    committed: bool,
}

impl Output {
    /// Own a new directory until commit. Use only in a stable local parent.
    pub fn begin(source: &Path, destination: &Path) -> Result<Self, String> {
        Self::new(&canonical_directory(source)?, destination)
    }

    /// Create a new, rollback-owned directory for a regular file input.
    pub fn begin_file(source: &Path, destination: &Path) -> Result<Self, String> {
        if !checked_metadata(source)?.is_file() {
            return Err("Expected a regular source file.".into());
        }
        Self::create(None, destination)
    }

    pub fn root(&self) -> &Path {
        &self.path
    }

    pub fn commit(mut self) {
        self.committed = true;
    }

    /// Resolve portable components and reject links in every existing parent.
    fn relative(&self, name: &str) -> Result<PathBuf, String> {
        let mut path = self.path.clone();
        for component in name.split('/') {
            if !checked_metadata(&path)?.is_dir() {
                return Err("Missing output parent".into());
            }
            path = new_child(&path, component.as_ref())?;
        }
        Ok(path)
    }

    pub fn create_directory(&mut self, name: &str) -> Result<PathBuf, String> {
        let path = self.relative(name)?;
        self.mkdir(path)
    }

    pub fn create_file(&mut self, name: &str) -> Result<File, String> {
        let path = self.relative(name)?;
        self.file(path)
    }

    fn new(source: &Path, destination: &Path) -> Result<Self, String> {
        Self::create(Some(source), destination)
    }

    fn create(source: Option<&Path>, destination: &Path) -> Result<Self, String> {
        let name = destination
            .file_name()
            .ok_or("Choose a new directory name")?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent = parent.canonicalize().map_err(|e| at(parent, e))?;
        if source.is_some_and(|path| parent.starts_with(path)) {
            return Err("Destination must be outside the source directory".into());
        }
        let path = new_child(&parent, name)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .map_err(|e| at(&path, e))?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&path).map_err(|e| at(&path, e))?;
        Ok(Self {
            path,
            directories: Vec::new(),
            files: Vec::new(),
            committed: false,
        })
    }

    fn mkdir(&mut self, relative: impl AsRef<Path>) -> Result<PathBuf, String> {
        let path = self.path.join(relative);
        fs::create_dir(&path).map_err(|e| at(&path, e))?;
        self.directories.push(path.clone());
        Ok(path)
    }

    fn file(&mut self, path: PathBuf) -> Result<File, String> {
        let file = File::create_new(&path).map_err(|e| at(&path, e))?;
        self.files.push(path);
        Ok(file)
    }

    fn copy_tree(
        &mut self,
        source: &Path,
        prefix: &Path,
        manifest: &mut Manifest,
    ) -> Result<(), String> {
        for dir in &manifest.directories {
            self.mkdir(prefix.join(dir))?;
        }
        let data = self.path.join(prefix);
        let mut buffer = vec![0; 1024 * 1024];
        for entry in &mut manifest.files {
            let mut file = self.file(data.join(&entry.path))?;
            entry.sha256 = transfer(source, entry, &mut file, &mut buffer)?;
            file.sync_all().map_err(|e| at(&entry.path, e))?;
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if !self.committed {
            for path in &self.files {
                let _ = fs::remove_file(path);
            }
            for path in self.directories.iter().rev() {
                let _ = fs::remove_dir(path);
            }
            let _ = fs::remove_dir(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estimate_counts_escaped_names_and_future_digests() {
        let mut m = Manifest {
            format: FORMAT.into(),
            total_bytes: 0,
            directories: vec![],
            files: vec![Entry {
                path: "a b é".into(),
                bytes: 0,
                sha256: "f".repeat(64),
            }],
        };
        let exact = serde_json::to_vec_pretty(&m).unwrap().len() as u64;
        m.files[0].sha256.clear();
        assert!(preflight(&m, exact).is_ok());
        assert!(preflight(&m, exact - 1).is_err());
    }
    #[test]
    fn destination_leaf_must_stay_a_single_normal_component() {
        let parent = std::env::temp_dir();
        for leaf in ["C:other", "..", ".", "a/b", r"a\b", "NUL", "payload:stream"] {
            assert!(new_child(&parent, leaf.as_ref()).is_err());
        }
        assert_eq!(
            new_child(&parent, "restored".as_ref()).unwrap(),
            parent.join("restored")
        );
    }
}
