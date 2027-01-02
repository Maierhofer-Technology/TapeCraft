# TapeCraft

TapeCraft is a Rust and egui desktop app for checking tape drives, searching offline catalogs and restoring files with SHA-256 verification. The desktop, JSON CLI and local MCP server in this branch share [26 commands](docs/AUTOMATION.md).

**[Download v0.1.3](https://github.com/Maierhofer-Technology/TapeCraft/releases/tag/v0.1.3)** · [Release notes](CHANGELOG.md) · [Roadmap](ROADMAP.md) · [GitHub milestones](https://github.com/Maierhofer-Technology/TapeCraft/milestones)

**0.1.4 in development.** The [seven new offline LTFS commands](docs/LTFS-IMAGES.md) require a build from this branch. See the [conformance matrix](docs/LTFS-CONFORMANCE.md) for tested features and limitations. The latest published download remains 0.1.3.

The Apple silicon ZIP includes a locally signed Mac app, CLI, MCP server and documentation. The app is not notarized. Windows and Linux use [source builds](#build-and-try). Keep an independent backup and write-protect recovery originals.

| Capability | macOS | Windows and Linux |
| --- | --- | --- |
| Drive inventory, SAS setup, generation matrix | Yes | Yes |
| Directory archives, mounted folders, offline catalog and reference export | Yes | Yes |
| Cartridge status and direct tape access | Experimental LTO-8 data transfer | Unavailable |
| Offline LTFS partition files, history, updates, recovery and spanned files | Development build | Development build |
| Veeam recovery, WORM writing, physical append | Unavailable | Unavailable |

By default the desktop checks for tape drives at startup. An empty inventory starts a local controller check in the background. Open **Set up adapter** to check an internal PCIe card or an external adapter, review driver guidance or prepare a system before connecting hardware. [Adapter setup and offline instructions](docs/ADAPTERS.md). Archive operations remain available without a drive.

## Try a local restore

1. Choose **Create archive**, an existing source folder and a new destination outside it. TapeCraft copies the files and verifies the archive.
2. Use **Inspect archive** to review names and sizes, or **Verify archive** to read every file and compare SHA-256 digests.
3. Choose **Restore files** and a new output folder. Compare the restored files with your originals.

[Directory archives](crates/tapecraft-archive/README.md) store ordinary files in `data/` alongside `manifest.json`. **Files and names are unencrypted.** Keep a separate backup.

The archive panels work on folders on disk or mounted volumes. Select the folder containing both entries. **Write tape** creates this layout directly from a source folder. Skip **Create archive** when writing directly to tape.

## Work with LTFS files without a drive

**Create LTFS** records a directory tree in two partition files. **Browse LTFS** rebuilds the history from those files alone. **Restore LTFS** recovers a generation, file or subtree.

To add a weekly backup, choose **Plan LTFS update → Append folder**. Review the paths, partition, generation and space required. **Apply LTFS update** rechecks the plan and writes a new pair, keeping the original intact. Other options include file edits, a comment-only commit, a byte-for-byte sync copy, advisory XML locks and recovery of the last confirmed pair. Advisory locks provide no physical write protection or WORM guarantee.

**Create spanned file** splits a regular file across 2–32 offline volumes with a shared media pool UUID. **Restore spanned file** reassembles the file and reports its SHA-256. Keep a separate copy of the expected length and digest. All seven commands work on local files. Protect unencrypted outputs and keep space for originals and results.

New offline pairs default to XML **2.4.0** for [two-way exchange with the open LTFS reference software](docs/LTFS-REFERENCE.md). Optional Incremental Indexes during append require **2.5.0** and compatible writers. Each pair preserves LTFS records and filemarks using SIMH framing. It requires a record-aware reader. No native mount, cartridge capture or independent LTFS certification is included. [Examples and limits](docs/LTFS-IMAGES.md).

## Direct tape support

**Format boundary.** Direct tape operations and the separate local tape catalog still require the running build’s initial producer profile. There is no backward compatibility guarantee. Retain the matching released reader for previous media. Keep earlier media write-protected and separate from new test cartridges.

On macOS, Windows and Linux, open **Check media → Check generations** to compare LTO-5 through LTO-10 and M8 without querying a cartridge. On macOS, select a drive in **Check media** and click **Read cartridge** for a status snapshot and compatibility table. Repeat after changing media. Counters cannot prove a tape is blank.

All three platforms can use folders on an externally mounted LTFS volume. **Index volume** saves a file list to a new folder. Choose a separate disk. **Copy files** copies ordinary files and checks SHA-256 through the filesystem, which may return cached data. **Read LTFS index** previews a label, Full Index or Incremental Index in XML. These operations leave mounting and on-tape index management to the external software.

**Experimental direct access on macOS only. Write tape irreversibly reformats the cartridge.** Restrict testing to one new, known-blank, expendable LTO-8 RW cartridge in an LTO-8 drive. Keep the originals. **Index tape** and **Read tape** support only TapeCraft's initial LTFS layout. Physical append, WORM writing, encryption and Veeam recovery are unavailable. Immediate readback leaves the tape loaded. A small disposable LTO-8 trial passed a write-protected reload and independent SHA-256 comparison on one Mac. Physical interchange with another LTFS reader remains unverified. See the [test plan](docs/RECOVERY.md) before any physical trial.

## Identify and find tapes offline

Use **Index tape** to see the VOLSER, readable name, full LTFS UUID, generation and timestamp. Use **Write tape** to assign an ID and name to a new blank test volume. For a sticker such as `ARC001L8` enter `ARC001` as the ID. Use a short title such as `Photos 2026 01`. TapeCraft generates the UUID.

Choose the same existing local **Catalog** folder outside your backup source when indexing, writing or restoring. **Search catalog** lists tapes with an empty query or finds a file without loading any tape. Store the [catalog](crates/tapecraft-catalog/README.md) privately. Its paths are plaintext. A missing catalog can be rebuilt with **Index tape**. [Automation, identity, throughput and limits](docs/AUTOMATION.md).

**Export catalog** creates a searchable folder of small `.tapecraft` references. Use **Restore item → Open reference** to select a file or the **Restore this folder.tapecraft** document inside a folder. The Mac app also registers the extension with Finder. Native file manager testing is [ongoing](https://github.com/Maierhofer-Technology/TapeCraft/issues/8). Review the selection, choose a drive and a new destination, then start. The current reader checks the full generation even for one file. Keep the references private.

## Settings and updates

Open **Settings** with `Cmd+,` on macOS or `Ctrl+,` on Windows and Linux. **General** controls appearance, interface scale and startup behavior. GitHub update checks at startup are off by default.

**Updates** checks the [latest stable release](https://github.com/Maierhofer-Technology/TapeCraft/releases/latest) using the system `curl`. In-place updates require the installed Apple silicon app and local confirmation of the exact version. TapeCraft verifies the ZIP against GitHub's SHA-256 digest. The digest and download share a source. There is no independent release signature. Windows and Linux are available as source builds.

## Build and try

Use stable Rust 1.95 or newer, a native compiler and the platform SDK. Linux development packages are listed in [CI](.github/workflows/ci.yml).

```sh
cargo build --locked --release
cargo run --locked --release -- run diagnose_adapters
cargo run --locked --release -- run check_media '{"drive":6,"medium":"5"}'
cargo run --locked --release
```

Open [automation](docs/AUTOMATION.md) for the CLI and MCP setup. See [the development guide](AGENTS.md), [engineering process](docs/FACTORY.md) and [roadmap](ROADMAP.md). Licensed under [Apache-2.0](LICENSE).
