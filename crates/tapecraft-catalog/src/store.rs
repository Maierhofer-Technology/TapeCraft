//! The caller supplies an existing, stable local directory. Catalog paths are
//! derived solely from fixed names and a UUID checked by the LTFS parser.

use super::{INVALID, Snapshot};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tapecraft_archive::{Manifest, canonical_directory, checked_metadata};
use tapecraft_ltfs::{BLOCK, MAX_INDEX_BYTES, Plan};

pub(super) const FOLDER: &str = "tapecraft-catalog-v1";
const MAX_TAPES: usize = 4096;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const LIMIT: &str = "Catalog limit reached (4096 tapes or 256 MiB).";
const DAMAGED: &str = "Catalog metadata checksum mismatch.";
const METADATA: &str = "metadata.sha256";
const VERIFIED: &str = "verified.sha256";
const MANIFEST: &str = "manifest.json";

type Record<'a> = (&'static str, &'a [u8]);

pub(super) struct Catalog {
    path: PathBuf,
    tapes: usize,
    remaining: usize,
}

fn io_error(error: io::Error) -> String {
    format!("Catalog I/O error: {error}")
}

fn key(plan: &Plan) -> String {
    format!("{}-g1", plan.volume_uuid.to_ascii_lowercase())
}

fn records(plan: &Plan) -> [Record<'_>; 4] {
    [
        ("VOL1", &plan.vol1),
        ("label-a.xml", &plan.label_a),
        ("label-b.xml", &plan.label_b),
        ("index.xml", &plan.index_a),
    ]
}

fn checksums(records: &[Record<'_>]) -> Vec<u8> {
    let mut result = Vec::new();
    for (name, bytes) in records {
        writeln!(result, "{:x}  {name}", Sha256::digest(bytes)).unwrap();
    }
    result
}

fn directory(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_error(e)),
        Ok(_) if canonical_directory(path)? == path => Ok(true),
        Ok(_) => Err(INVALID.into()),
    }
}

pub(super) fn mkdir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(path)
            .map_err(io_error)
    }
    #[cfg(not(unix))]
    fs::create_dir(path).map_err(io_error)
}

fn names(path: &Path, max: usize) -> Result<Vec<String>, String> {
    let mut result = Vec::new();
    for entry in fs::read_dir(path).map_err(io_error)? {
        let name = entry
            .map_err(io_error)?
            .file_name()
            .into_string()
            .map_err(|_| INVALID)?;
        if name != ".DS_Store" {
            if result.len() >= max {
                return Err(LIMIT.into());
            }
            result.push(name);
        }
    }
    result.sort_unstable();
    Ok(result)
}

/// Reparse one tape at a time. Never trust a cached summary or a manifest path
/// for filesystem access. Fail the complete operation on a damaged snapshot.
pub(super) fn scan(
    root: &Path,
    mut visit: impl FnMut(&Snapshot, Option<&Manifest>) -> Result<(), String>,
) -> Result<Catalog, String> {
    let mut catalog = Catalog {
        path: canonical_directory(root)?.join(FOLDER),
        tapes: 0,
        remaining: MAX_BYTES,
    };
    if directory(&catalog.path)? {
        let keys = names(&catalog.path, MAX_TAPES)?;
        catalog.tapes = keys.len();
        for name in keys {
            if name.len() != 39
                || !name.ends_with("-g1")
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(INVALID.into());
            }
            let dir = catalog.path.join(&name);
            if !directory(&dir)? {
                return Err(INVALID.into());
            }
            let (snapshot, manifest) = catalog.load(&dir)?;
            if key(&snapshot.plan) != name {
                return Err(INVALID.into());
            }
            visit(&snapshot, manifest.as_ref())?;
        }
    }
    Ok(catalog)
}

impl Catalog {
    pub(super) fn check_capacity(&self, tapes: usize, bytes: usize) -> Result<(), String> {
        if self.tapes + tapes > MAX_TAPES || bytes > self.remaining {
            return Err(LIMIT.into());
        }
        Ok(())
    }

    fn read(&mut self, dir: &Path, name: &str, max: usize) -> Result<Vec<u8>, String> {
        let path = dir.join(name);
        let meta = checked_metadata(&path)?;
        if !meta.is_file() || meta.len() > max as u64 {
            return Err(INVALID.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(INVALID.into());
            }
        }
        self.remaining = self
            .remaining
            .checked_sub(meta.len() as usize)
            .ok_or(LIMIT)?;
        let mut bytes = vec![];
        File::open(path)
            .and_then(|f| f.take(meta.len() + 1).read_to_end(&mut bytes))
            .map_err(io_error)?;
        if bytes.len() as u64 != meta.len() {
            return Err(INVALID.into());
        }
        Ok(bytes)
    }

    fn load(&mut self, dir: &Path) -> Result<(Snapshot, Option<Manifest>), String> {
        let files = names(dir, 7)?;
        let mut expected = vec!["VOL1", "index.xml", "label-a.xml", "label-b.xml", METADATA];
        let verified = files.len() == 7;
        if verified {
            expected.extend([MANIFEST, VERIFIED]);
            expected.sort_unstable();
        }
        if files != expected {
            return Err(INVALID.into());
        }
        let snapshot = Snapshot::parse(
            &self.read(dir, "VOL1", 80)?,
            &self.read(dir, "label-a.xml", BLOCK)?,
            &self.read(dir, "label-b.xml", BLOCK)?,
            &self.read(dir, "index.xml", MAX_INDEX_BYTES)?,
        )?;
        let sums = self.read(dir, METADATA, 512)?;
        if sums != checksums(&records(&snapshot.plan)) {
            return Err(DAMAGED.into());
        }
        if !verified {
            return Ok((snapshot, None));
        }
        let bytes = self.read(dir, MANIFEST, snapshot.manifest_bytes)?;
        if self.read(dir, VERIFIED, 256)? != checksums(&[(METADATA, &sums), (MANIFEST, &bytes)]) {
            return Err(DAMAGED.into());
        }
        let manifest = snapshot.decode_manifest(&bytes)?;
        Ok((snapshot, Some(manifest)))
    }

    pub(super) fn append(
        &self,
        plan: &Plan,
        existing: bool,
        manifest: Option<&[u8]>,
    ) -> Result<(), String> {
        let meta = records(plan);
        let sums = checksums(&meta);
        let mut additions = Vec::new();
        if !existing {
            additions.extend(meta);
            additions.push((METADATA, &sums));
        }
        let verified;
        if let Some(bytes) = manifest {
            verified = checksums(&[(METADATA, &sums), (MANIFEST, bytes)]);
            additions.extend([(MANIFEST, bytes), (VERIFIED, &verified[..])]);
        }
        self.check_capacity(
            usize::from(!existing),
            additions.iter().map(|(_, b)| b.len()).sum(),
        )?;
        if !directory(&self.path)? {
            mkdir(&self.path)?;
        }
        let dir = self.path.join(key(plan));
        if !existing {
            mkdir(&dir)?;
        } else if !directory(&dir)? {
            return Err(INVALID.into());
        }
        // Publish each complete file without replacing anything. On failure,
        // roll back only this invocation's additions, never a prior snapshot.
        let mut created = Vec::new();
        for (name, bytes) in additions {
            let path = dir.join(name);
            if let Err(error) = write_new(&path, bytes, Document::Catalog) {
                for file in created {
                    let _ = fs::remove_file(file);
                }
                if !existing {
                    let _ = fs::remove_dir(&dir);
                }
                return Err(error);
            }
            created.push(path);
        }
        Ok(())
    }
}

pub(super) enum Document {
    Catalog,
    Reference,
}

pub(super) fn write_new(path: &Path, bytes: &[u8], kind: Document) -> Result<(), String> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(INVALID)?).map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    // Both publish complete files exclusively. Only the catalog records
    // require a storage flush. The references can be regenerated offline.
    if matches!(kind, Document::Catalog) {
        file.as_file().sync_all().map_err(io_error)?;
    }
    file.persist_noclobber(path)
        .map_err(|e| io_error(e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_upgrade_removes_only_new_files_and_preserves_a_conflicting_record() {
        let root = tempfile::tempdir().unwrap();
        let plan = tapecraft_ltfs::plan(
            "b04b8ef0-00e5-4db4-b802-9ae10c2f2082",
            "2026-01-01T00:00:00.000000000Z",
            &[],
            &[],
            false,
            "TC0001",
            "Test",
        )
        .unwrap();
        let catalog = scan(root.path(), |_, _| unreachable!()).unwrap();
        assert!(catalog.check_capacity(MAX_TAPES + 1, 0).is_err());
        assert!(catalog.check_capacity(1, MAX_BYTES + 1).is_err());
        let dir = catalog.path.join(key(&plan));
        fs::create_dir_all(&dir).unwrap();
        let collision = dir.join(VERIFIED);
        fs::write(&collision, b"preserve").unwrap();
        assert!(catalog.append(&plan, true, Some(b"new")).is_err());
        assert!(!dir.join(MANIFEST).exists());
        assert_eq!(fs::read(collision).unwrap(), b"preserve");
    }
}
