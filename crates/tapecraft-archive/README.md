# TapeCraft directory archive v1

This crate copies one directory into an ordinary folder that can be moved between filesystems. It also handles mounted folders and streams archive contents through record callbacks. Device access and LTFS layout belong to separate crates. There is no Veeam decoder.

## On-disk layout

The archive root contains `manifest.json` and `data/`. The `data/` directory holds the original file bytes at their relative paths, including empty directories. Reading a file requires only a file manager. The archive stores no source root, hostname, timestamp or user identity. File names and content remain visible.

For example, `data/z` containing the three bytes `abc` and an empty `data/photos/` directory produce this manifest.

```json
{
  "format": "tapecraft-archive-v1",
  "total_bytes": 3,
  "directories": ["photos"],
  "files": [
    {
      "path": "z",
      "bytes": 3,
      "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    }
  ]
}
```

- The index uses UTF-8 JSON with a 64 MiB limit. All fields are required. Additional fields are rejected. Lengths are unsigned 64-bit byte counts. The total is the sum of all file lengths.
- Both lists are sorted independently by ascending UTF-8 bytes of the full relative path. Every directory under `data/` appears once, including intermediate directories. `data/` itself is omitted. Each digest is the lowercase hexadecimal SHA-256 of exactly one file's contents.
- Paths use `/` between components with a depth limit of 128. Absolute paths, empty components, `.` and `..` are invalid. Names must be UTF-8 without control characters, Windows-reserved punctuation, device names, trailing spaces or trailing periods. Siblings must be distinct after Unicode lowercase conversion. File systems may impose further limits or normalize names differently. The reader requires an exact match.
- The entire `data/` tree must match the manifest. Extra files beside `manifest.json` and `data/` at the archive root are ignored. Symbolic links, Windows reparse points and special files in the tree are rejected. Hard-linked source files become independent copies. File ownership, mode bits, ACLs, timestamps, extended attributes and alternate data streams are outside this format.

## Operations and limits

`create` and `restore` require a new destination directory with an existing parent outside the input tree. They use exclusive creation and attempt to remove their own partial output on errors. Keep the input and destination trees stable during operations. Use trusted parent directories. The operations offer no protection against concurrent filesystem changes. A crash or I/O failure may leave partial output.

`create` hashes files while copying, writes the manifest last, then reopens the archive for `verify`. This checks bytes returned by the filesystem and may read cached data. For a physical media check, remount independently and run `verify` again. `inspect` checks the manifest, paths and lengths without reading payload bytes. `verify` also hashes all payloads. `restore` checks the digests while copying into the destination.

SHA-256 detects changes relative to the manifest. Anyone who can replace both the files and the manifest can produce a matching archive. Retain an independently trusted manifest if authenticity matters. The archive is unencrypted.

## Mounted folders

`index_volume` writes `catalog.json` in a new directory. It records `total_bytes`, `directories` and `files` with paths and sizes. It reads no file contents. A name can be listed even when the portable copy rules would reject it. Choose a separate disk for this snapshot. Only the mounting software manages the on-tape index.

`copy_files` copies a plain tree and compares SHA-256 after reopening the destination through the filesystem. It adds no manifest. Both operations accept ordinary folders, including volumes mounted by another application.

## Initial TapeCraft LTFS layout

The [macOS test workflow](../../docs/RECOVERY.md) places the same `manifest.json` and `data/` tree on one fresh LTO-8 RW test cartridge. **Formatting is irreversible.** The writer hashes sources before opening a write session and checks them again while streaming. Keep the source unchanged. An interrupted write can leave unusable media.

The [LTFS crate](../tapecraft-ltfs/src/layout.rs) describes a single generation with a Full Index in each partition. Payloads use 512 KiB blocks with a short final record as needed. The 10 TB decimal limit includes metadata before compression. The layout allows at most 50,000 entries including `data/` and `manifest.json`. The manifest and both XML indexes have a 64 MiB limit per file. Paths must use portable NFC names and fit in 60 components and 4,096 UTF-8 bytes including the `data/` prefix. Each component is limited to 255 bytes.

Direct restore requires the current producer profile. Keep the matching reader for older media. [Offline LTFS partition files](../../docs/LTFS-IMAGES.md) use a separate ordinary tree. The reader checks the initial layout, manifest, file hashes and trailing data-partition index. It restores the source tree to a new directory. An index preview alone does not verify payloads. See [automation](../../docs/AUTOMATION.md) for the separate exported XML preview and direct access restrictions.
