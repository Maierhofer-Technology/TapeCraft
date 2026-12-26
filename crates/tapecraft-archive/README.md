# TapeCraft directory archive v1

This crate copies one directory into an ordinary folder that can be moved between filesystems. It also works with a volume that another program has already mounted, subject to that filesystem's capabilities. It has no tape driver, LTFS formatter or Veeam decoder.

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
