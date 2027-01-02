# Desktop, CLI and MCP

This catalog describes all 26 commands in the **TapeCraft 0.1.4 development build**. Use `--version` and `commands` to check the installed build. The seven offline LTFS image commands require a build from this branch.

One binary provides the desktop, JSON CLI and local stdio server. Launch it without arguments to open the desktop. Drive discovery runs at startup by default. Use **Settings** (`Cmd+,` on macOS, `Ctrl+,` elsewhere) to change startup behavior. CLI and MCP run independently of the desktop and use explicit arguments.

## Start with the installed Mac application

```sh
TC=/Applications/TapeCraft.app/Contents/MacOS/tapecraft
"$TC" --version
"$TC" commands
"$TC" run discover_drives
"$TC" run diagnose_adapters
"$TC" run check_media '{"drive":6,"medium":"5"}'
```

On Linux use the built `tapecraft` executable. On Windows use `tapecraft.exe`. The catalog, exact field types, required fields and tool annotations are emitted by `commands`. CLI requests take one JSON object. Successful results on stdout contain a summary, evidence type and details. Errors go to stderr with nonzero status.

| Tool and CLI command | Arguments | Effect and result |
| --- | --- | --- |
| discover_drives | none | Local OS inventory only. A model hint can be unknown. IDs may change on reconnect. |
| diagnose_adapters | none | Local adapter status, driver evidence, separate tape inventory and [setup guidance](ADAPTERS.md). No installation, authorization or browser action. |
| read_cartridge | drive_id | **Check media** requests status on macOS and returns the drive's generation table. Windows and Linux report status unavailable. |
| check_media | drive as integer 5–10, medium as string 5–10 or M8 | **Check generations** compares two generations offline. |
| index_tape | drive_id, optional catalog | Moves tape to inspect the initial TapeCraft index and labels. No payload verification. |
| search_catalog | catalog, query, page | List tapes or find files in the local catalog without hardware. |
| export_catalog | catalog, volume_uuid, destination | Export offline references for one volume to a new folder. |
| restore_item | drive_id, reference, destination | Check a reference against the loaded tape and restore a file or directory recursively. Requires direct tape access on macOS. |
| write_tape | drive_id, source, volume_id, volume_name, compression, confirmation, optional catalog | **Destructive.** Reformats a fresh LTO-8 RW test cartridge and writes a single generation. See restrictions below. |
| read_tape | drive_id, destination, optional catalog | Moves tape and restores the initial TapeCraft generation to a new folder with SHA-256 checks. |
| index_volume | source, destination | Lists folders, file paths and sizes in `catalog.json` without reading file contents. |
| inspect_ltfs_index | index_file | Previews an exported LTFS label or index without extraction. |
| create_ltfs | source, volume_id, volume_name, destination, optional xml_version | Create and verify a local LTFS partition pair from ordinary files. |
| create_spanned_ltfs | source, item_path, volume_id, volume_name, segment_bytes, destination, optional xml_version | Split one regular file into a new set of 2–32 verified offline volumes. |
| browse_ltfs | image, generation, query, page | Reconstruct an offline generation and inspect attributes, 50 items at a time. |
| restore_ltfs | image, generation, item_path, destination | Restore one file, subtree or entire generation into a new folder. |
| restore_spanned_ltfs | image, item_path, destination | Assemble one segmented file from a parent folder of volume pairs. |
| plan_ltfs | image, change, source, item_path, new_path, optional comment, placement, incremental_interval | Preview a file change, commit, sync, advisory lock change or recovery. |
| apply_ltfs | image, change, source, item_path, new_path, plan_id, destination, optional comment, placement, incremental_interval | Recheck a plan including all options and write a separate verified copy. |
| copy_files | source, destination | Copies ordinary files, reopens the copy and compares SHA-256. No manifest is added. |
| create_archive | source, destination | Copies a source folder to a new unencrypted archive and verifies the filesystem readback |
| inspect_archive | archive | Reads metadata and checks tree and lengths, without a content digest check |
| verify_archive | archive | Compares every file with the SHA-256 digests in the manifest |
| restore_archive | archive, destination | Writes to a new folder and checks each file during transfer |
| check_update | none | Requests the latest stable release from GitHub using system `curl` |
| install_update | version as a string | Requires desktop confirmation for this version. CLI and MCP return an error before any download. |

Use absolute host paths and relative LTFS paths with `/` separators. A destination must be new with a writable, existing parent outside the input tree. File previews show at most 50 entries. Check `details.truncated` before assuming completeness.

## Offline LTFS record files

See the [workflow and CLI examples](LTFS-IMAGES.md). All seven image tools return `physical_io=false`. An image is a directory containing `index.tap` and `data.tap`. Spanned file commands use a parent folder of such pairs. Access checks on both roots apply independently of any device grants.

For `create_ltfs` and `create_spanned_ltfs`, supply `xml_version` as `"2.4.0"` (default for [reference exchange](LTFS-REFERENCE.md)) or `"2.5.0"`. Updates retain the current edition. For spanned creation supply a positive integer `segment_bytes`, a first VOLSER ending in three decimal digits and the logical `item_path` without a `-LTFSsegN` suffix. Each volume gets a distinct UUID. Check the returned `media_pool_uuid`, `segment_count`, `written_bytes` and whole-file `sha256`. Use the same logical path when restoring. A foreign set with no pool metadata returns a null pool UUID. Mixed membership fails.

For browsing or restoring a single pair, pass `generation` as a positive decimal string or an empty string for the latest confirmed state. Browse with an empty query for all paths and a positive integer page. Inspect `consistent`, `warning`, `lock_state` and `generations`. The read-only `ltfs` attributes describe the selected checkpoint and individual entries. An absent value means unknown or inapplicable. Stored attributes never trigger actions.

Both `plan_ltfs` and `apply_ltfs` require `image`, `change`, `source`, `item_path` and `new_path`. Pass empty strings for unused paths. The [change table](LTFS-IMAGES.md#create-and-update-a-copy) lists the required paths. The following three options share identical defaults on both commands.

| Option | Default | Accepted values |
| --- | --- | --- |
| `comment` | `""` | NFC string up to 65,536 UTF-8 bytes with LF line breaks. Required and nonblank for `commit`. Optional on `append`, `add`, `replace`, `rename` and `delete`. |
| `placement` | `"data"` | `"index"` places all new contents in the index partition for `append`, `add` or `replace` if permitted by the volume policy. |
| `incremental_interval` | `0` | Integer 1–32 enables up to this many consecutive Incremental Indexes between Full Indexes on XML 2.5.0 `append`. Zero writes Full Indexes only. |

Use the defaults for `lock`, `unlock`, `permlock`, `sync` and `recover`. Locks change advisory XML in the new copy. A permanent lock cannot be cleared there. These commands do not configure WORM or cartridge protection. Sync verifies a byte-for-byte copy of a consistent pair. Recovery copies only the confirmed prefixes and reports `excluded_bytes`. Both retain the confirmed generation.

Review `previous_generation`, projected `generation`, `incremental_count`, options and `required_bytes` where present. Only `apply_ltfs` adds `plan_id` and `destination`. Repeat the planning arguments unchanged and use the exact 64-character lowercase hexadecimal `details.plan_id`. It binds the inputs and options and grants no device access. Check `verified_index_hashes` separately from local readback. The count covers each stored CRC-32, MD5, SHA-1, SHA-256 and SHA-512 value verified, including on segmented files.

## Checking a cartridge

Use the exact current `details.drives[].id` from `discover_drives` as `drive_id`. Recheck after reconnecting. An ID selects a drive and can remain the same when someone changes the cartridge.

On macOS open **Check media**, select the drive and click **Read cartridge**. The `read_cartridge` query requests status without reading payloads or issuing positioning commands. Repeat it after a media change. **Check generations** remains available on all platforms without a device.

The `cartridge_status` result includes `details.drive`, `media` and `matrix`.

- `media.state` can be `ready`, `no_medium`, `not_ready`, `busy`, `cleaning` or `unavailable`. `kind` can be `data`, `worm`, `cleaning` or `unknown`. Generation 136 denotes M8. Missing measurements are null.
- `remaining_mib` and `maximum_mib` refer to partition zero. `written_mb` counts lifetime compressed MiB. Treat `loads`, `write_protected`, `partitions`, `ltfs_hint` and `sense` as observations. **Zero counters or a missing LTFS hint cannot prove blankness.**
- Each `matrix` row has `medium`, `read`, `write` and `worm`. The last field describes WORM read compatibility. Null covers unknown or inapplicable values, including the cleaning row. The table describes generations independently of the loaded cartridge.

## Direct LTFS test on macOS

**Formatting destroys existing data.** Use only an identified LTO-8 drive and one new, independently known-blank, expendable LTO-8 RW cartridge. Keep all originals. See [physical test precautions](RECOVERY.md). Windows and Linux have no direct tape transport in this release.

The desktop starts with compression off. CLI and MCP must supply `compression` as `off` or `hardware` and `confirmation` exactly as `WRITE BLANK LTO-8`. The CLI runs locally without a second prompt. MCP also requires the startup grant below. No physical append, WORM writing, encryption or software compression is available.

`index_tape` returns `tape_index` metadata. `read_tape` and the separate read session after `write_tape` check payload hashes and return `tape_readback`. Direct access, selective restore and catalog search require the current build’s [initial TapeCraft layout](../crates/tapecraft-archive/README.md). Nothing ejects the tape automatically. Same-load verification cannot establish recovery after reload.

## Tape identity and local search

Match the six-character `volume_id` (VOLSER) to the physical label, for example `ARC001` from `ARC001L8`. Use A–Z and 0–9. The CLN prefix is reserved. The suffix L8 denotes LTO-8 data media. No barcode reader is assumed. The independent `volume_name` is the root directory name. TapeCraft limits this to portable NFC names of 1–64 UTF-8 bytes with no surrounding whitespace. These are writer restrictions. No label information is sent over the network.

Index, write and restore results include `volume_id`, `volume_name`, the full `volume_uuid`, `timestamp`, `generation`, `compression` and `catalog_status`. Obtaining these identifiers requires reading the on-tape labels and index. Cartridge status alone cannot supply them reliably.

Pass the same existing absolute `catalog` directory to all three operations. Omit it or use an empty string to skip caching. MCP requires both read and write authority here. The catalog must stay separate from the source. Keep a single writer. A duplicate VOLSER in the selected catalog blocks a new write. Catalog storage errors after successful I/O appear in `catalog_status`. Recover by indexing again. Never repeat a write to repair the catalog.

```sh
"$TC" run search_catalog '{"catalog":"/absolute/library","query":"","page":1}'
"$TC" run search_catalog '{"catalog":"/absolute/library","query":"photos","page":1}'
```

Search needs read access only. Results include `tape_count`, `match_count`, `preview`, `page` and `truncated`. Each row includes identity, a VOLSER collision flag (`conflict`) and whether a previous successful readback was recorded (`verified`). A saved index alone proves no payload hashes. See [catalog files and limits](../crates/tapecraft-catalog/README.md).

## Finder and file manager references

Select **Export catalog** and use the exact UUID from the search result. Choose a new private folder outside the managed catalog. The export contains one small JSON document per file and a `Restore this folder.tapecraft` selection in each directory. It contains no file data. File names can appear in desktop search. See [reference naming and validation](../crates/tapecraft-catalog/README.md#file-manager-references).

Double-click a single reference in Finder with the Mac app installed, or choose **Restore item → Open reference**. Review the volume and relative path, choose a drive and a new destination, then start the restore explicitly. Opening the document alone never starts a tape operation. The desktop rejects changes to a reviewed selection. The CLI and MCP use the selection at invocation time. MCP requires read access to the document and write access to the new destination.

```sh
"$TC" run export_catalog '{"catalog":"/absolute/library","volume_uuid":"11111111-2222-4333-8444-555555555555","destination":"/absolute/browse"}'
"$TC" --open-reference "/absolute/browse/photos/Restore this folder.tapecraft"
"$TC" run restore_item '{"drive_id":"CURRENT_ID","reference":"/absolute/browse/photos/Restore this folder.tapecraft","destination":"/absolute/recovered"}'
```

The restore checks tape identity, generation, path and selection type against the actual index. It keeps relative paths including ancestor directories. The current reader streams and verifies the entire generation even for one selected file. Corruption elsewhere in the generation fails the operation. Only the selection is saved. The root document selects the entire source tree.

## Transfer measurements

`details.performance` reports decimal MB/s, seconds and bytes for payload stages. `source` measures the source snapshot. `write_buffered` ends at acceptance of the last data block. `write` includes the following synchronous filemark. These are overlapping measurements. `read` includes payload SHA-256 and, during restore, local output and file sync. `destination` reopens and hashes restored files before committing the new folder. `total_seconds` includes tape positioning and metadata I/O through verification, excluding local catalog saving. Use large incompressible files with compression off. A short transfer may fit in the drive cache. None of these measurements guarantee sustained rates on other media.

## Mounted folders and XML on all platforms

Mount LTFS externally. Choose a separate disk for the `index_volume` destination. TapeCraft cannot identify tape mounts. `filesystem_catalog` describes a folder snapshot and `filesystem_copy` checks bytes returned by the filesystem, possibly from cache.

For `inspect_ltfs_index`, supply an absolute `index_file` path to a regular UTF-8 LTFS XML file. Labels and Full Indexes accept XML 2.2.0 through 2.5.0. Incremental Indexes require 2.5.0. Labels are limited to 1 MiB and indexes to 64 MiB. `ltfs_label_xml` describes one label. `ltfs_index_xml` reports the index comment, advisory lock state and a Full Index including the root or changed entries from an Incremental Index. A tree-only export may show a limited preview with a warning. A single XML document cannot establish partition coherence, validate the entire history or verify payloads.

## Diagnosing a controller

The desktop runs this same request from **Set up adapter** and after an empty or failed drive search. Send it after MCP initialization.

```json
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"diagnose_adapters","arguments":{}}}
```

Read `structuredContent` exactly like the CLI JSON. The evidence label is `adapter_inventory`. Inspect `details.status`, `instruction`, `adapters[]` and `guide`. Each adapter includes its own binding, source, status, next step and optional model, speed and version information. `drive_count` and `drives` apply to the entire host. A null count and corresponding `adapter_error` or `drive_error` indicate an unavailable check. Zero means the check returned no matching entries. Each list shows up to 64 entries. Check `truncated` before assuming completeness. Device metadata may be private. No tape commands are sent. Optional signed controller diagnostics are described in the [guide](ADAPTERS.md).

## Local archive workflow

Replace `/absolute/lab` with an existing folder containing an `input` directory. Leave `archive` and `restored` free for TapeCraft to create.

```sh
"$TC" run create_archive '{"source":"/absolute/lab/input","destination":"/absolute/lab/archive"}'
"$TC" run verify_archive '{"archive":"/absolute/lab/archive"}'
"$TC" run restore_archive '{"archive":"/absolute/lab/archive","destination":"/absolute/lab/restored"}'
```

## Updates

Startup checks are off by default. An explicit `check_update` contacts the fixed [GitHub endpoint](https://api.github.com/repos/Maierhofer-Technology/TapeCraft/releases/latest) over HTTPS. The `release` result includes `current`, `version`, `available`, `supported`, `summary` and `url` in `details`. Check both `available` and `supported` before offering installation.

To install, open **Settings → Updates** in the Apple silicon app launched from `/Applications` or `~/Applications`. Confirm the exact version locally. The updater rechecks the published version and verifies the expected ZIP against GitHub's SHA-256 digest. There is no independent release signature. The installer validates the app bundle, exchanges it with the installed copy and attempts rollback if the launch command fails. Windows and Linux use source builds.

## Bounded stdio automation

Create a dedicated directory for test input and output. For example, on macOS run the following in a terminal.

```sh
WORK=$(mktemp -d)
echo "$WORK"
"$TC" mcp --automation-read-root "$WORK" --automation-write-root "$WORK"
```

An example client entry follows. Replace both example directories with real, trusted directories before starting. To let the server verify its own output the read root must cover the corresponding archive folder.

```toml
[mcp_servers.tapecraft]
command = "/Applications/TapeCraft.app/Contents/MacOS/tapecraft"
args = ["mcp", "--automation-read-root", "/absolute/lab", "--automation-write-root", "/absolute/lab"]
```

Send one UTF-8 JSON-RPC message per line, up to 1 MiB. Negotiate the protocol first. Requests run one at a time. This server supports tools without resources, notifications about changes or a network transport.

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"operator","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"check_media","arguments":{"drive":6,"medium":"5"}}}
```

**MCP denies direct tape writes by default.** Only the operator starting the server can append `--allow-blank-tape DRIVE_ID` after both roots. This grants access to the named drive for the server's lifetime. Each write still requires the confirmation field. Stop the server before changing cartridges. The flag does not restrict tape reads or positioning, and filesystem writes to mounted volumes still follow the write root.

The two required roots govern operator-supplied paths. Tool calls cannot change roots, grant tape writes or approve installation. Use stable directories, keep other writers out, and grant the smallest necessary access. These checks are application policy, with no OS isolation against malicious concurrent filesystem changes. Clients can see file names, hashes, device names, input paths and error text. Keep recovery data away from external agents and logs.
