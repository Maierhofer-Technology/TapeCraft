//! Stream the payload part of a directory archive through caller-supplied
//! record callbacks. No device access. Keep the directory trees stable.

use super::*;
use std::sync::mpsc::sync_channel;
use std::thread;

pub const BLOCK: usize = 524_288;
pub const MAX_BYTES: u64 = 10_000_000_000_000;
const INVALID: &str = "Invalid tape archive manifest.";
// At most 8 MiB queued plus one active block at each end. Join before
// crossing a file boundary so a failed digest never consumes another file.
const QUEUE: usize = 16;

fn validate(manifest: &Manifest) -> Result<(), String> {
    let dirs = &manifest.directories;
    let files = &manifest.files;
    if manifest.format != FORMAT
        || manifest.total_bytes > MAX_BYTES
        || dirs.len().saturating_add(files.len()) > 50_000
        || !dirs.is_sorted()
        || !files.is_sorted_by(|a, b| a.path <= b.path)
    {
        return Err(INVALID.into());
    }
    check_json_size(manifest, 0, MAX_INDEX)?;
    let mut parents = HashSet::new();
    let mut names = HashSet::new();
    // Require each ancestor explicitly and in order. A file can never
    // authorize child paths. Check the final component of every entry once.
    for (i, path) in dirs.iter().chain(files.iter().map(|f| &f.path)).enumerate() {
        let (parent, leaf) = match path.rsplit_once('/') {
            Some((p, leaf)) if parents.contains(p) => (p, leaf),
            Some(_) => return Err(INVALID.into()),
            None => ("", path.as_str()),
        };
        if path.len() > 4096
            || path.split('/').count() > MAX_DEPTH
            || leaf.len() > 255
            || !portable_name(leaf)
            || !names.insert((parent, leaf.to_lowercase()))
        {
            return Err(INVALID.into());
        }
        if i < dirs.len() {
            parents.insert(path.as_str());
        }
    }
    let mut total = 0u64;
    for file in files {
        if file.sha256.len() != 64
            || !file
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(INVALID.into());
        }
        total = total.checked_add(file.bytes).ok_or(INVALID)?;
    }
    if total != manifest.total_bytes {
        return Err(INVALID.into());
    }
    Ok(())
}

/// Hash the complete, portable source before requesting a writable session.
pub fn snapshot(source: &Path) -> Result<Manifest, String> {
    let source = canonical_directory(source)?;
    let mut manifest = inventory(&source)?;
    if manifest.total_bytes > MAX_BYTES {
        return Err("The initial tape session supports at most 10 TB before compression.".into());
    }
    if manifest.files.len() + manifest.directories.len() > 50_000 {
        return Err("The tape source contains too many entries.".into());
    }
    preflight(&manifest, MAX_INDEX)?;
    let mut buffer = vec![0; BLOCK];
    for entry in &mut manifest.files {
        entry.sha256 = transfer(&source, entry, &mut io::sink(), &mut buffer)?;
    }
    validate(&manifest)?;
    Ok(manifest)
}

fn check_tree(source: &Path, manifest: &Manifest) -> Result<(), String> {
    let tree = inventory(source)?;
    if tree.directories != manifest.directories
        || tree.files.len() != manifest.files.len()
        || tree
            .files
            .iter()
            .zip(&manifest.files)
            .any(|(a, b)| a.path != b.path || a.bytes != b.bytes)
    {
        return Err("File tree changed since the tape snapshot.".into());
    }
    Ok(())
}

fn record_lengths(bytes: u64) -> impl Iterator<Item = usize> {
    (0..bytes)
        .step_by(BLOCK)
        .map(move |offset| (bytes - offset).min(BLOCK as u64) as usize)
}

// Scope the worker to just the multi-record file. The transport stays on
// the calling thread. Consuming rx by value unblocks a waiting sender if
// the callback fails. Never block on returning a spare buffer.
fn stream_out(
    bytes: u64,
    mut read: impl FnMut(&mut [u8]) -> Result<(), String> + Send,
    mut emit: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    thread::scope(|scope| {
        let (tx, rx) = sync_channel(QUEUE);
        let (recycle, spares) = sync_channel(QUEUE);
        let worker = thread::Builder::new()
            .spawn_scoped(scope, move || {
                for len in record_lengths(bytes) {
                    let mut buf = spares.try_recv().unwrap_or_else(|_| vec![0; BLOCK]);
                    read(&mut buf[..len])?;
                    if tx.send((buf, len)).is_err() {
                        break; // emit failed
                    }
                }
                Ok(())
            })
            .map_err(|e| format!("Cannot start source reader: {e}"))?;
        let sent = rx.into_iter().try_for_each(|(buf, len)| {
            emit(&buf[..len])?;
            let _ = recycle.try_send(buf);
            Ok(())
        });
        sent.and(worker.join().map_err(|_| "Source reader stopped.")?)
    })
}

/// Emit one record per complete chunk, then any short final chunk per file.
/// Stop on changed input. The caller must not finalize an interrupted session.
pub fn send(
    source: &Path,
    manifest: &Manifest,
    mut emit: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    validate(manifest)?;
    let source = canonical_directory(source)?;
    check_tree(&source, manifest)?;
    let mut buf = vec![0; BLOCK];
    for entry in &manifest.files {
        let path = source.join(&entry.path);
        if !checked_metadata(&path)?.is_file() {
            return Err("Expected a regular source file.".into());
        }
        let mut file = File::open(&path).map_err(|e| at(&path, e))?;
        let mut hash = Sha256::new();
        let mut read = |record: &mut [u8]| {
            file.read_exact(record).map_err(|e| at(&path, e))?;
            hash.update(record);
            Ok(())
        };
        if entry.bytes > BLOCK as u64 {
            stream_out(entry.bytes, read, &mut emit)?;
        } else if entry.bytes > 0 {
            let count = entry.bytes as usize;
            read(&mut buf[..count])?;
            emit(&buf[..count])?;
        }
        if file.read(&mut buf[..1]).map_err(|e| at(&path, e))? != 0
            || format!("{:x}", hash.finalize()) != entry.sha256
        {
            return Err(at(&entry.path, "Source changed since the tape snapshot."));
        }
    }
    Ok(())
}

/// Keep the rollback guard alive until the caller has checked the final
/// stream terminator and successfully closed its session.
#[must_use]
pub struct Pending(Option<Output>);

impl Pending {
    pub fn commit(mut self) {
        if let Some(out) = &mut self.0 {
            out.committed = true;
        }
    }
}

fn stream_in(
    bytes: u64,
    mut take: impl FnMut() -> Result<Vec<u8>, String>,
    mut consume: impl FnMut(&[u8]) -> Result<(), String> + Send,
) -> Result<(), String> {
    let mut next = |len| {
        let record = take()?;
        if record.len() != len {
            return Err("Unexpected tape payload record length.".to_string());
        }
        Ok(record)
    };
    if bytes <= BLOCK as u64 {
        if bytes > 0 {
            consume(&next(bytes as usize)?)?;
        }
        return Ok(());
    }
    thread::scope(|scope| {
        let (tx, rx) = sync_channel::<Box<[u8]>>(QUEUE);
        let worker = thread::Builder::new()
            .spawn_scoped(scope, move || {
                for record in rx {
                    consume(&record)?;
                }
                Ok(())
            })
            .map_err(|e| format!("Cannot start payload verifier: {e}"))?;
        for len in record_lengths(bytes) {
            if worker.is_finished() || tx.send(next(len)?.into_boxed_slice()).is_err() {
                break; // consume failed
            }
        }
        drop(tx);
        worker.join().map_err(|_| "Payload verifier stopped.")?
    })
}

/// Validate untrusted metadata before taking any records or creating files.
/// Every block must match its expected length. No record represents an empty file.
pub fn stage_receive(
    manifest: &Manifest,
    destination: Option<&Path>,
    take: impl FnMut() -> Result<Vec<u8>, String>,
) -> Result<Pending, String> {
    validate(manifest)?;
    stage_records(manifest, manifest, destination, take)
}

/// Restore one file or directory under its original relative path. The empty
/// directory path denotes the root. Read and verify every record in order,
/// including files outside the selection, without creating unrelated files.
pub fn stage_selection(
    manifest: &Manifest,
    destination: &Path,
    path: &str,
    directory: bool,
    take: impl FnMut() -> Result<Vec<u8>, String>,
) -> Result<(Manifest, Pending), String> {
    validate(manifest)?;
    let found = if directory {
        path.is_empty() || manifest.directories.iter().any(|d| d == path)
    } else {
        manifest.files.iter().any(|entry| entry.path == path)
    };
    if !found {
        return Err("Selection does not match the tape manifest.".into());
    }

    // Only paths from the validated manifest can be used for filesystem I/O.
    // Compare at component boundaries so selecting a/b cannot include a/bak.
    let root = Path::new(path);
    let selected = |p: &str| p == path || (directory && Path::new(p).starts_with(root));
    let directories = manifest
        .directories
        .iter()
        .filter(|dir| selected(dir) || root.starts_with(dir))
        .cloned()
        .collect();
    let files: Vec<_> = manifest
        .files
        .iter()
        .filter(|entry| selected(&entry.path))
        .cloned()
        .collect();
    let selection = Manifest {
        format: manifest.format.clone(),
        total_bytes: files.iter().map(|f| f.bytes).sum(),
        files,
        directories,
    };
    let pending = stage_records(manifest, &selection, Some(destination), take)?;
    Ok((selection, pending))
}

// The requested output is an ordered subset of the full, validated manifest.
fn stage_records(
    manifest: &Manifest,
    selection: &Manifest,
    destination: Option<&Path>,
    mut take: impl FnMut() -> Result<Vec<u8>, String>,
) -> Result<Pending, String> {
    let mut output = destination
        .map(|path| Output::create(None, path))
        .transpose()?;
    if let Some(out) = &mut output {
        for dir in &selection.directories {
            out.mkdir(dir)?;
        }
    }
    let mut wanted = selection.files.iter().peekable();
    for entry in &manifest.files {
        let restore = wanted.next_if(|item| item.path == entry.path).is_some();
        let mut file = output
            .as_mut()
            .filter(|_| restore)
            .map(|out| out.file(out.path.join(&entry.path)))
            .transpose()?;
        let mut hash = Sha256::new();
        stream_in(entry.bytes, &mut take, |bytes| {
            hash.update(bytes);
            if let Some(f) = &mut file {
                f.write_all(bytes).map_err(|e| at(&entry.path, e))?;
            }
            Ok(())
        })?;
        if format!("{:x}", hash.finalize()) != entry.sha256 {
            return Err(at(&entry.path, "Tape payload SHA-256 mismatch."));
        }
        if let Some(f) = file {
            f.sync_all().map_err(|e| at(&entry.path, e))?;
        }
    }
    if let Some(out) = &output {
        check_tree(&out.path, selection)?;
    }
    Ok(Pending(output))
}

/// Verify only, or restore into a new folder. Use stage_receive when the
/// enclosing transport has additional integrity checks after the payload.
pub fn receive(
    manifest: &Manifest,
    destination: Option<&Path>,
    take: impl FnMut() -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    stage_receive(manifest, destination, take)?.commit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_retains_parents_and_empty_entries_without_prefix_siblings() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir_all(source.join("a/b/empty")).unwrap();
        fs::create_dir_all(source.join("a/bak")).unwrap();
        fs::write(source.join("a/b/file"), b"one").unwrap();
        fs::write(source.join("a/b/zero"), []).unwrap();
        fs::write(source.join("a/bak/file"), b"two").unwrap();
        let manifest = snapshot(&source).unwrap();
        let out = temp.path().join("out");
        for (path, directory, dirs, names, bytes) in [
            ("a/b/file", false, vec!["a", "a/b"], vec!["a/b/file"], 3),
            ("a/b/zero", false, vec!["a", "a/b"], vec!["a/b/zero"], 0),
            ("a/b/empty", true, vec!["a", "a/b", "a/b/empty"], vec![], 0),
            (
                "a/b",
                true,
                vec!["a", "a/b", "a/b/empty"],
                vec!["a/b/file", "a/b/zero"],
                3,
            ),
            (
                "",
                true,
                vec!["a", "a/b", "a/b/empty", "a/bak"],
                vec!["a/b/file", "a/b/zero", "a/bak/file"],
                6,
            ),
        ] {
            let mut input = [b"one", b"two"].into_iter();
            let (selected, pending) = stage_selection(&manifest, &out, path, directory, || {
                Ok(input.next().unwrap().to_vec())
            })
            .unwrap();
            assert!(input.next().is_none());
            assert_eq!(snapshot(&out).unwrap(), selected);
            assert_eq!(selected.total_bytes, bytes);
            assert_eq!(selected.directories, dirs);
            assert_eq!(
                selected
                    .files
                    .iter()
                    .map(|f| f.path.as_str())
                    .collect::<Vec<_>>(),
                names
            );
            drop(pending);
            assert!(!out.exists());
        }
        for (path, directory) in [
            ("", false),
            ("a/B", true),
            ("a/../b", true),
            ("a/b", false),
            ("a/b/file", true),
        ] {
            assert!(stage_selection(&manifest, &out, path, directory, || panic!()).is_err());
            assert!(!out.exists());
        }
        // Even damage after the selection invalidates the entire restore.
        for records in [[b"BAD", b"two"], [b"one", b"BAD"]] {
            let mut input = records.into_iter();
            assert!(
                stage_selection(&manifest, &out, "a/b", true, || {
                    Ok(input.next().unwrap().to_vec())
                })
                .is_err()
            );
            assert!(!out.exists());
        }
    }

    #[test]
    fn multi_queue_transfer_preserves_order_tail_and_caller_thread() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        let count = QUEUE * 2;
        let mut file = File::create(source.join("large")).unwrap();
        for i in 0..count {
            file.write_all(&vec![i as u8; BLOCK]).unwrap();
        }
        file.write_all(b"tail").unwrap();
        drop(file);
        fs::write(source.join("next"), b"next").unwrap();
        let manifest = snapshot(&source).unwrap();
        let caller = thread::current().id();
        let mut i = 0;
        send(&source, &manifest, |record| {
            assert_eq!(thread::current().id(), caller);
            if i < count {
                assert_eq!(record.len(), BLOCK);
                assert!(record.iter().all(|&b| b == i as u8));
            } else {
                assert_eq!(record, if i == count { b"tail" } else { b"next" });
            }
            i += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(i, count + 2);

        let output = temp.path().join("out");
        let mut records = (0..count)
            .map(|n| vec![n as u8; BLOCK])
            .chain([b"tail".to_vec(), b"next".to_vec()]);
        receive(&manifest, Some(&output), || {
            assert_eq!(thread::current().id(), caller);
            Ok(records.next().unwrap())
        })
        .unwrap();
        assert_eq!(records.next(), None);
        assert_eq!(snapshot(&output).unwrap(), manifest);
    }

    #[test]
    fn midstream_transport_failures_stop_callbacks_and_rollback() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        File::create(source.join("large"))
            .unwrap()
            .set_len((BLOCK * QUEUE * 2) as u64)
            .unwrap();
        let manifest = snapshot(&source).unwrap();
        let output = temp.path().join("out");
        let mut writes = 0;
        let err = send(&source, &manifest, |_| {
            writes += 1;
            if writes == 3 {
                Err("write aborted".into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(err, "write aborted");
        assert_eq!(writes, 3);
        for (error, record) in [
            ("read aborted", Err("read aborted".to_string())),
            (
                "Unexpected tape payload record length.",
                Ok(vec![0; BLOCK - 1]),
            ),
        ] {
            let mut reads = 0;
            let err = receive(&manifest, Some(&output), || {
                reads += 1;
                if reads == 3 {
                    record.clone()
                } else {
                    Ok(vec![0; BLOCK])
                }
            })
            .unwrap_err();
            assert_eq!(err, error);
            assert_eq!(reads, 3);
            assert!(!output.exists());
        }
    }

    #[test]
    fn worker_failures_survive_channel_disconnect() {
        let bytes = (BLOCK * QUEUE * 2) as u64;
        let err = stream_out(bytes, |_| Err("SSD read failed".into()), |_| panic!()).unwrap_err();
        assert_eq!(err, "SSD read failed");
        let err = stream_in(bytes, || Ok(vec![0; BLOCK]), |_| Err("disk full".into())).unwrap_err();
        assert_eq!(err, "disk full");
    }

    #[test]
    fn streams_exact_records_and_restores_empty_files_and_directories() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir_all(source.join("a/empty")).unwrap();
        fs::write(source.join("a/first"), vec![7; BLOCK + 2]).unwrap();
        fs::write(source.join("empty"), []).unwrap();
        fs::write(source.join("last"), [1, 2, 3]).unwrap();
        let manifest = snapshot(&source).unwrap();
        let mut records = vec![];
        send(&source, &manifest, |record| {
            records.push(record.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(records, [vec![7; BLOCK], vec![7; 2], vec![1, 2, 3]]);
        let mut stream = records.clone().into_iter();
        receive(&manifest, None, || Ok(stream.next().unwrap())).unwrap();
        assert_eq!(stream.next(), None);
        let output = temp.path().join("output");
        let mut corrupt = records.clone().into_iter();
        let err = receive(&manifest, Some(&output), || {
            let mut record = corrupt.next().unwrap();
            record[0] ^= 1;
            Ok(record)
        })
        .unwrap_err();
        assert!(err.contains("SHA-256 mismatch"));
        assert_eq!(corrupt.next(), Some(vec![1, 2, 3]));
        assert!(!output.exists());
        let mut stream = records.into_iter();
        receive(&manifest, Some(&output), || Ok(stream.next().unwrap())).unwrap();
        assert_eq!(manifest, snapshot(&output).unwrap());
        assert!(receive(&manifest, Some(&output), || panic!("existing folder")).is_err());
        assert_eq!(manifest, snapshot(&output).unwrap());
        fs::write(source.join("last"), [3, 2, 1]).unwrap();
        assert!(send(&source, &manifest, |_| Ok(())).is_err());
        fs::write(source.join("unexpected"), b"new").unwrap();
        assert!(send(&source, &manifest, |_| panic!("changed tree")).is_err());
    }

    #[test]
    fn rejects_bad_manifests_before_creating_output_or_consuming_records() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir_all(source.join("dir")).unwrap();
        fs::write(source.join("x"), b"one").unwrap();
        let m = snapshot(&source).unwrap();
        let out = temp.path().join("out");
        let reject = |m: &Manifest| {
            assert!(receive(m, Some(&out), || panic!("bad manifest")).is_err());
            assert!(!out.exists());
        };
        for path in [
            "",
            "/absolute",
            "C:stream",
            "..",
            "dir/../x",
            "dir//x",
            "CON.txt",
            "a\\b",
            "dir",
            "DIR",
            "Dir/child",
            "absent/child",
            "dir/",
        ] {
            let mut bad = m.clone();
            bad.files[0].path = path.into();
            reject(&bad);
        }
        let mut bad = m.clone();
        bad.files.push(bad.files[0].clone());
        bad.total_bytes *= 2;
        reject(&bad);
        let mut bad = m.clone();
        bad.files[0].sha256 = "A".repeat(64);
        reject(&bad);
        let mut bad = m;
        bad.total_bytes += 1;
        reject(&bad);
        bad.files[0].bytes = bad.total_bytes;
        bad.format = "unknown".into();
        reject(&bad);
    }

    #[test]
    fn failed_record_hash_or_finalization_rolls_back_only_owned_files() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir_all(source.join("dir")).unwrap();
        fs::write(source.join("dir/x"), b"one").unwrap();
        let m = snapshot(&source).unwrap();
        let out = temp.path().join("out");
        for bad in [vec![], vec![0; 2], vec![0; 3], vec![0; 4]] {
            assert!(receive(&m, Some(&out), || Ok(bad.clone())).is_err());
            assert!(!out.exists());
        }
        let pending = stage_receive(&m, Some(&out), || Ok(b"one".to_vec())).unwrap();
        drop(pending);
        assert!(!out.exists());
        assert!(
            receive(&m, Some(&out), || {
                fs::write(out.join("other"), b"keep").unwrap();
                Err("read failed".into())
            })
            .is_err()
        );
        assert!(!out.join("dir").exists());
        assert_eq!(fs::read(out.join("other")).unwrap(), b"keep");
    }
}
