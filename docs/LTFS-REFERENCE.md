# LTFS interchange without a drive

**Result for the 0.1.4 development build, 2027-01-02.** Use XML **2.4.0** for new offline pairs when both TapeCraft and the tested open LTFS software will write. Keep **2.5.0** for workflows where every writer supports it. A reader that opens a newer Full Index can still produce an invalid update. Updates in TapeCraft keep the labels and selected XML version. The choice applies to [Create LTFS and Create spanned file](LTFS-IMAGES.md) on desktop, CLI and MCP. Physical formatting is unchanged.

## Independent peer

[LinearTapeFileSystem/ltfs release v2.4.9.1-10524](https://github.com/LinearTapeFileSystem/ltfs/releases/tag/v2.4.9.1-10524), commit `ac2db528faad7109e03c6cee772f224fd99ea1f7` with its pinned dependencies. The executable identifies itself as **2.4.9.0 (Prelim)** with **LTFS format 2.4.0**. Record both identifiers. The [file backend](https://github.com/LinearTapeFileSystem/ltfs/wiki/The-file-backend) runs on Ubuntu 24.04 with FUSE. We used the macOS ARM64 CLI with an ARM64 Linux peer in Docker Desktop and a separate [Ubuntu x86-64 workflow](../.github/workflows/ltfs-reference.yml). Each deployment runs the same [black-box checks](../scripts/check-reference.py).

The test creates synthetic volumes only. The peer uses a directory for each virtual cartridge. Explicit configuration disables dummy I/O. The adapter copies the exact ordered records and filemarks between these directories and standard SIMH frames, keeps partition numbers 0 and 1, and checks equality after translation. It never rewrites VOL1, XML or payloads. The peer receives a fresh EOD marker per partition. No MAM records, cache or previous catalog are supplied when importing a TapeCraft pair. The test starts a new process and work directory for each mount, checks for a live mount, unmounts and waits for completion. An independent SHA-256 manifest covers each file including empty files. Directories, NFC names and path sets must also agree. Only the segment test permits links. It compares their literal targets with `readlink` and never opens a target.

## What passed

| Case | Expected and observed result |
| --- | --- |
| Reference → TapeCraft → reference | `mkltfs` creates generation 1. The reference writes generation 2 via FUSE. TapeCraft restores it and appends a weekly folder to a separate pair at generation 3. The peer reads the copy and adds a file at generation 4. TapeCraft restores all 14 paths and rechecks generations 2 and 3. |
| TapeCraft → reference → TapeCraft | The peer mounts the newly created pair with no catalog. It adds a file. TapeCraft restores both generations, appends the weekly folder at generation 3 and verifies 12 paths with the peer. |
| File layout and metadata | Empty directory, zero length, Unicode, escaped XML, two 512 KiB blocks plus three bytes, stable volume ID, name and UUID. The peer creates two three-byte extents at offsets 0 and 524300. The test checks the XML offsets independently, restores the zero-filled gap and reads the original user xattr via FUSE after TapeCraft updates the volume. |
| Weekly snapshots and rollback points | TapeCraft creates generation 1 and adds three weeks to new pairs. The first uses IP for the file data. The peer remounts every copy. A message-only commit creates generation 5. Sync copies both streams byte for byte. Lock and unlock create generations 6 and 7. On the generation 7 copy, `ltfsck -e file -n -g N` identifies each earlier generation 1–6, including the UTF-8 message at 5. All records must be unchanged. A separate permanent-lock copy also mounts read-only. This tests readability, not enforcement of a lock by another writer. |
| Mixed edits across 12 generations | From unlocked generation 7 the reference adds a file, then renames it, removes a weekly directory and creates a new subtree. TapeCraft restores that generation, moves the peer subtree, replaces a file and removes an older snapshot from the current view. Generation 12 mounts in the peer with all ten expected paths and matching SHA-256 values. |
| Production LTFS 2.5 append | The shared command creates three deltas with interval 2. The test checks the DP sequence Full, Incremental, Incremental, Full, Incremental, Full independently. The 2.4 peer reads all eleven paths from the closing Full. Replay of individual deltas is tested in TapeCraft. No independent 2.5 delta writer or recovery reader has been qualified. |
| Spanning | A file of 1,255,000 bytes spans three volumes sharing a pool UUID. The reference mounts each separately in reverse sequence. File hashes and one or two neighboring link targets match. TapeCraft reassembles the original bytes. This establishes per-volume interchange. The reference does not perform the reassembly test. |
| Corruption | Change one payload byte on a disposable copy while retaining framing. Restore must report a SHA-256 mismatch and leave no destination. |
| Block sizes and identity | Additional 16 KiB, 256 KiB and 1 MiB volumes retain a frozen policy. With 16 KiB records both tools write multi-record indexes. The peer remounts 85 paths. A separate default-format case preserves a blank six-byte ID, empty volume name and compression flag. No drive compression is measured. |
| Automation | The CLI and a fresh stdio MCP session must return identical browse results for the same pair. Browse and plan use a separate empty write root. Each weekly and incremental plan must agree over both transports. A fresh MCP process applies the CLI approval for appends and moves under a private temporary directory. No tape grants are issued. |
| Version boundary | The peer reads a 2.5.0 pair with a Full Index. Its update writes a 2.4.0 index under a 2.5.0 label. TapeCraft refuses this pair under §9.2.3. Never use this peer as a writer on a 2.5.0 label. |
| Incremental history and recovery | An additional 2.5.0 fixture contains a deletion in an Incremental Index. The peer reads the closed Full checkpoint at generation 3. A copy interrupted just after the incremental write is refused with LTFS17017E, LTFS11220E and LTFS11027E. Other mount failures fail the test. TapeCraft reports only generation 1 as confirmed. A reviewed recovery copies that prefix to a new pair. Both tools read it with the original directory still present. The interrupted pair stays byte-identical. |

The tests cover logical interchange against **one** peer. They do not establish physical positioning, durability, drive compression, MAM persistence, protected reload, performance, or certification. The virtual media settings convey no compatibility evidence about a drive model. This adapter is test infrastructure. TapeCraft users do not need Docker, FUSE or the peer to work with offline partition files. See [the ledger](LTFS-CONFORMANCE.md), [#15](https://github.com/Maierhofer-Technology/TapeCraft/issues/15) and [#19](https://github.com/Maierhofer-Technology/TapeCraft/issues/19).

## Reproduce

From the repository root with a local Docker Desktop Linux engine, Python 3.9 or newer and the Rust toolchain, run the following. Build the image again after changing the test driver. Only these three scripts enter the Docker build context.

```sh
cargo build --locked
tar -cf - scripts/reference-build.sh scripts/reference.Dockerfile scripts/check-reference.py |
  docker build -t tapecraft-ltfs-reference:local -f scripts/reference.Dockerfile -
python3 -u scripts/check-reference.py --docker
```

The build downloads the pinned peer and public dependencies. The test containers run without networking or host folders. FUSE needs access to `/dev/fuse` and the Linux mount capability `SYS_ADMIN` in the disposable container. Only the two generated partition streams pass over standard I/O. No privileged container or Docker socket mount is used. On a disposable native Linux runner follow the workflow, which uses the same scripts without Docker. Missing FUSE, wrong paths, unexpected formats or an unavailable peer are failures. Do not supply real media or run the program against a tape drive.
