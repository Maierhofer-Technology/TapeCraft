# TapeCraft offline tape catalog

Select an existing, private directory outside the backup source and restore destination. TapeCraft creates `tapecraft-catalog-v1/` inside it on the first save. Searches and volume ID checks work offline and leave an empty folder untouched. This crate has no device access.

## Identity and evidence

The catalog identifies each formatted LTFS volume by UUID and generation. It rejects unpublished 0.1.2 snapshots and supports TapeCraft 0.1.3's [initial generation](../tapecraft-archive/README.md) only. The six-character VOL1 ID (VOLSER) and the human-readable LTFS root name are separate search fields. The expected LTO-8 RW barcode is the ID followed by `L8`. A match on that string makes no claim about the physical sticker.

- `ensure_unused` rejects a VOLSER already present in this folder before a new write. This local check cannot reserve a number or find tapes outside the catalog.
- `save` preserves both observations if two UUIDs share a VOLSER. It warns about the conflict. Matching snapshots are idempotent. A different layout or manifest for the same UUID and generation fails.
- Pass a manifest to `save` only after a successful payload readback. A later index-only scan keeps that evidence. The `verified` flag records this prior observation. An offline search cannot verify current tape contents or prove that a cartridge was unloaded and reloaded.

## Files and integrity

Each `<lowercase-volume-uuid>-g1/` folder holds the original 80-byte `VOL1`, both `label-a.xml` and `label-b.xml`, and the Full Index from the index partition as `index.xml`. The file `metadata.sha256` checks these four files. A verified observation adds the [archive manifest](../tapecraft-archive/README.md) as `manifest.json` and a `verified.sha256` covering the manifest and `metadata.sha256`. Payloads stay on the tape. File names, volume metadata and any recorded hashes are visible in plaintext.

Operations reparse LTFS metadata and check the recorded hashes. A damaged entry fails the operation. Anyone able to replace files and checksums can forge an observation. Never authorize extraction from cached paths or use catalog data to select a writable cartridge automatically.

Use a trusted parent and keep the directory stable during scans and saves. Files are created exclusively, with best-effort rollback. A crash or competing writer can leave an incomplete snapshot. Preserve the affected folder separately and rebuild the catalog from the tape in a fresh directory. Symlinks, Windows reparse points, special files and Unix hard-linked records are rejected. Finder's `.DS_Store` is ignored.

## Search and limits

An empty query lists one row per tape. Otherwise a case-insensitive substring match on a tape field lists that tape's contents. A path match lists matching entries. Paths are source-relative, including empty directories. The archive's own `manifest.json` and `data/` wrapper are excluded. A whole-tape row has null path and byte count. Directories have a path and null byte count. Empty files have zero bytes.

Each page contains up to 50 rows, starting at page 1. Ordering is by lowercase UUID, then directories and files in their respective path order. `tape_count` covers the entire catalog, `match_count` covers all matching rows and `truncated` indicates another page. The `conflict` flag includes collisions outside the current query or page.

Each operation visits at most 4,096 snapshots and 256 MiB of stored metadata in total. Individual Full Index and manifest files are limited to 64 MiB apiece. Queries accept at most 4,096 UTF-8 bytes. The local scan processes one snapshot at a time and retains at most one result page.

## File manager references

`export` mirrors a selected volume UUID into a new directory outside the reserved catalog tree. Search by file name in Finder or another file manager. For example, `docs/Note.txt` appears as `docs/Note.txt.tapecraft`. Each directory, including the root and empty directories, has a `Restore this folder.tapecraft` selection. The directory count excludes the root. The reference count includes it.

TapeCraft writes each document to a temporary file in its destination directory and publishes it without replacing existing files. Catalog records still use `sync_all` before publication. For large reference exports the operating system schedules the writes to disk, avoiding one forced flush per `.tapecraft` file. A power loss can leave missing or damaged references. Export again from the local catalog into a fresh folder.

Hidden names, long names, reserved names and common macOS package directories receive a visible `TC~` prefix with a unique number. Aliases may shorten the name at a UTF-8 character boundary. The original source-relative path remains intact inside each document. Keep exports private. File names and tape identity are visible to anyone who can read the export and may appear in desktop search results.

`read_reference` accepts a regular `.tapecraft` file of at most 8 KiB. Its JSON object contains only `volume_id`, `volume_uuid`, `volume_name`, `generation`, `path` and `directory`. The root selection uses an empty path and `directory: true`. The document can move independently of the catalog. Opening it supplies no payload, password, destination, device or command. Treat it as an untrusted selection and compare it with a freshly read tape index before restoring.

Run `cargo test --locked --offline -p tapecraft-catalog` from the workspace with cached dependencies. Tests use synthetic layouts and temporary files.

To time a large export on macOS or Linux, run `TAPECRAFT_LARGE_EXPORT=1 cargo test --locked --offline --release -p tapecraft-catalog --test catalog bulk_export -- --nocapture`. The timer covers the catalog scan and publication of 29,000 file references plus the root reference. The test reopens the file references after timing.
