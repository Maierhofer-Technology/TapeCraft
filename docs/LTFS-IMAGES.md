# Working with LTFS partition files

Use **File → Offline LTFS files** in the 0.1.4 development build. These seven commands work on local files without a tape drive. Keep the two matching partitions together in one folder as `index.tap` and `data.tap`. Each uses the [SIMH standard tape image format](https://simh.trailing-edge.com/docs/simh_magtape.pdf) to preserve record boundaries and filemarks. A standalone XML index or a raw byte stream lacks that pair. TapeCraft does not mount these files. The [reference test](LTFS-REFERENCE.md) demonstrates interchange via a record-preserving test adapter.

## Browse and recover

1. Choose **Browse LTFS** and select the folder containing both files. Leave **Generation** empty for the latest confirmed generation. Check the VOLSER, name and UUID before selecting an earlier generation or filtering paths.
2. Review warnings. An interrupted update can leave only earlier confirmed generations available. Preserve both original files. Browsing an index does not verify payloads.
3. Choose **Restore…** beside a file or folder, or **Restore entire generation…**. Check the selected generation, enter a new destination and click **Restore LTFS**. A selection keeps its last path component and any descendants. A whole generation keeps its relative paths. Links and unfinished files cannot be restored. Destination readback checks are separate from comparisons with checksums stored in the index.

## Create and update a copy

**Create LTFS** takes a plain source folder, a six-character volume ID such as `ARC001`, a readable name and a new output folder. TapeCraft assigns the UUID. Leave **LTFS XML version** at **2.4.0** for exchange with the tested reference writer. Select **2.5.0** only if every writer supports it. A 2.4.0 writer can mount a 2.5.0 tree and still produce a new index below the permitted label version. TapeCraft rejects this mismatch. Updating a copy preserves its label and current index version. Protect the output as unencrypted data.

**Plan LTFS update** previews a change to an existing pair. Use relative LTFS paths with `/` separators. For weekly backups select **Append folder**, choose the snapshot folder and enter a new path such as `2027-W01`. Append can create missing parent folders. For a single-file addition or rename the parent must already exist. Deletion leaves earlier generations and their data accessible.

| Change | Source | Item path | New path |
| --- | --- | --- | --- |
| `append` | Folder | New folder such as `2027-W01` | Empty |
| `add` | File | New file | Empty |
| `replace` | File | Existing file | Empty |
| `rename` | Empty | Existing file or folder | New relative path |
| `delete` | Empty | Existing file or folder | Empty |
| `commit` | Empty | Empty | Empty |
| `sync` | Empty | Empty | Empty |
| `lock`, `unlock` or `permlock` | Empty | Empty | Empty |
| `recover` | Empty | Empty | Empty |

Check the paths, options, generation and space required for the copy. Choose **Review copy…**, select a new folder and click **Apply LTFS update**. The desktop supplies the reviewed `plan_id`. If inputs or options change, plan again. Keep the original pair and verify the restored data before relying on a new copy. No update writes to a physical cartridge.

### Choose where new files and indexes go

- **New file contents** defaults to **Data partition** (`placement="data"`). Choose **Index partition** (`"index"`) to put all new contents there for `append`, `add` or `replace`. An absent placement policy permits either choice. With a policy, every nonempty new file must be smaller than its size threshold and match an allowed filename pattern for index placement. A single mismatch rejects that plan. TapeCraft honors both frozen and mutable policies and leaves the policy unchanged.
- **Incremental Indexes between Full Indexes** defaults to zero. A nonzero `incremental_interval` from 1 to 32 requires `append` and XML 2.5.0. TapeCraft groups an append into at most 32 batches, normally one new file per batch for small snapshots. Each batch produces an Incremental Index. The interval caps consecutive Incremental Indexes. A Full Index follows each complete interval and the append always closes with Full Indexes on both partitions. The final Full Index serves both purposes when the last batch fills the interval.
- Review `incremental_count` and `generation` before applying. For example, a two-file append with interval 1 starting at generation 1 writes Incremental Indexes at 2 and 4 and Full Indexes at 3 and 5. The final generation is 5. The intermediate generations can represent partial snapshots. Keep the default zero for simple weekly checkpoints and for XML 2.4.0 exchange.

### Comments, sync and advisory locks

**Index comment** (`comment`) defaults to an empty string. You can label a file change or choose **Commit** to record a nonblank comment in a new generation with the same file tree. Use NFC text up to 65,536 UTF-8 bytes with LF line breaks. The comment appears in `ltfs.commitMessage` when browsing the new checkpoint.

**Sync copy** (`sync`) requires a consistent pair. TapeCraft copies both files byte for byte, flushes them, verifies the copy and keeps the same indexes and generation. This is a local copy operation. It does not expose a mounted virtual extended attribute or flush a tape drive.

**Lock copy** (`lock`) records an advisory LTFS lock in a new generation. **Unlock copy** (`unlock`) produces an unlocked copy of a reversibly locked pair. **Lock permanently** (`permlock`) makes the advisory lock irreversible on the new copy. Review `lock_state` for `unlocked`, `locked` or `permlocked`. LTFS lock changes require XML 2.3.0 or later. These XML flags provide no WORM guarantee, operating-system access control or physical write protection. Keep the original pair.

Sync, recovery and lock changes require the default comment, placement and interval. Each uses its own plan.

## Recover an interrupted pair

If **Browse LTFS** reports an inconsistent pair, choose **Review recovery options…** or select **Recover pair** in **Plan LTFS update**. Recovery requires an earlier confirmed index pair. Run the plan and review its warning, last confirmed generation, excluded bytes (`excluded_bytes`) and space needed (`required_bytes`). Apply only after reviewing the plan ID and choosing a separate destination. TapeCraft checks the retained prefix of each partition through the last confirmed index pair. The copy keeps that generation number. Both original files retain all trailing bytes for further investigation.

CLI and MCP use `change: "recover"` with empty strings for `source`, `item_path` and `new_path` in both plan and apply. The plan ID and destination are required only for apply.

The verification counts distinguish historical hashes checked during planning and application (`verified_historical_hashes`), newly written files checked after creation or application (`verified_new_files`) and stored index hashes checked during restore (`verified_index_hashes`). A zero hash count gives no independent evidence of the original contents.

## CLI and MCP

Use absolute local paths for `source`, `image` and `destination`. Every destination must be new with an existing parent outside the inputs. The following shell examples assume a build with the seven image commands listed by `tapecraft commands` and existing folders `/work/first` and `/work/next` containing ordinary files. Substitute your own paths.

### Append a weekly folder and restore both versions

```sh
tapecraft run create_ltfs '{"source":"/work/first","volume_id":"ARC001","volume_name":"Weekly archive","destination":"/work/pair"}'
tapecraft run browse_ltfs '{"image":"/work/pair","generation":"","query":"","page":1}'
tapecraft run plan_ltfs '{"image":"/work/pair","change":"append","source":"/work/next","item_path":"2027-W01","new_path":""}'
```

Review the result before continuing. Replace `<reviewed-id>` with the exact 64-character lowercase hexadecimal `details.plan_id`. Repeat the planning arguments unchanged. Apply rechecks the plan and writes a new pair.

```sh
tapecraft run apply_ltfs '{"image":"/work/pair","change":"append","source":"/work/next","item_path":"2027-W01","new_path":"","plan_id":"<reviewed-id>","destination":"/work/updated"}'
tapecraft run restore_ltfs '{"image":"/work/updated","generation":"1","item_path":"","destination":"/work/recovered"}'
tapecraft run restore_ltfs '{"image":"/work/updated","generation":"","item_path":"2027-W01","destination":"/work/latest"}'
```

The first restore extracts generation 1. The second extracts the new folder as `/work/latest/2027-W01`. Generation is a string. Page is a positive integer. Follow `details.truncated` to request another page.

### Review an incremental append with explicit index placement

Use an independent 2.5.0 pair for this example. The three optional fields on `plan_ltfs` and `apply_ltfs` are `comment`, `placement` and `incremental_interval`. Supply the paths even when empty. Review the plan before substituting its ID in the apply command.

```sh
tapecraft run create_ltfs '{"source":"/work/first","volume_id":"INC001","volume_name":"Checkpoints","xml_version":"2.5.0","destination":"/work/initial25"}'
tapecraft run plan_ltfs '{"image":"/work/initial25","change":"append","source":"/work/next","item_path":"2027-W01","new_path":"","comment":"Week 1","placement":"index","incremental_interval":1}'
tapecraft run apply_ltfs '{"image":"/work/initial25","change":"append","source":"/work/next","item_path":"2027-W01","new_path":"","comment":"Week 1","placement":"index","incremental_interval":1,"plan_id":"<reviewed-id>","destination":"/work/updated25"}'
tapecraft run browse_ltfs '{"image":"/work/updated25","generation":"","query":"2027-W01","page":1}'
```

### Plan a comment, sync or lock

The following plans are independent. Each previews a separate copy of `/work/updated`. To apply one, repeat that plan's arguments with `apply_ltfs`, its reviewed `plan_id` and a new `destination`.

```sh
tapecraft run plan_ltfs '{"image":"/work/updated","change":"commit","source":"","item_path":"","new_path":"","comment":"Week 1 checked"}'
tapecraft run plan_ltfs '{"image":"/work/updated","change":"sync","source":"","item_path":"","new_path":""}'
tapecraft run plan_ltfs '{"image":"/work/updated","change":"permlock","source":"","item_path":"","new_path":""}'
tapecraft run plan_ltfs '{"image":"/work/updated","change":"lock","source":"","item_path":"","new_path":""}'
```

Use the last plan's ID to create a reversibly locked copy. Only that new pair is used for the unlock preview.

```sh
tapecraft run apply_ltfs '{"image":"/work/updated","change":"lock","source":"","item_path":"","new_path":"","plan_id":"<reviewed-id>","destination":"/work/locked"}'
tapecraft run plan_ltfs '{"image":"/work/locked","change":"unlock","source":"","item_path":"","new_path":""}'
```

### Create a file spanning volumes

Choose **File → Offline LTFS files → Create spanned file**. Supply a single regular file up to 10 TB, its logical LTFS path, the first VOLSER, a volume name and a positive integer `segment_bytes`. The only optional field for either creation command is `xml_version` (`"2.4.0"` by default, or `"2.5.0"`). Enter the original name without a `-LTFSsegN` suffix.

Divide the file size by `segment_bytes` and round up. The result must be 2–32 segments. TapeCraft writes one segment per volume. The first six-character VOLSER must end in three decimal digits. The number increments up to 999 without wrapping. For example, a 5 MiB file and 2 MiB segments produce three folders, `FIL001`, `FIL002` and `FIL003`.

```sh
tapecraft run create_spanned_ltfs '{"source":"/work/film.mov","item_path":"Projects/film.mov","volume_id":"FIL001","volume_name":"Film","segment_bytes":2097152,"destination":"/work/set"}'
```

The volumes share a new `media_pool_uuid`. Each has its own VOLSER and volume UUID. Save the original length and SHA-256 separately and compare with `written_bytes` and `sha256`. Inspect `segments` for each volume's ID, UUID, path, byte offset, length and segment SHA-256. To change the file, split the updated source into a fresh set.

### Restore a file spanning volumes

Choose **Restore from this set…** after creation or **File → Offline LTFS files → Restore spanned file**. Select a parent folder containing only 2–32 distinct volume folders, each with its own `index.tap` and `data.tap`. Each volume must have a consistent latest generation and contain a segment of the selected file. All volumes must share one media pool UUID or all omit it. The latter case returns `media_pool_uuid=null`. Enter the original relative path, such as `Projects/film.mov`, omitting the `-LTFSsegN` suffix. Choose a new destination and click **Restore spanned file**.

```sh
tapecraft run restore_spanned_ltfs '{"image":"/work/set","item_path":"Projects/film.mov","destination":"/work/assembled"}'
```

This example restores `/work/assembled/film.mov`. Review the pool UUID, segment and volume counts, warnings, checked index hashes and destination readback. A missing final segment can go undetected if its references are also missing. Compare `restored_bytes` and `sha256` with an independent record when available.

### Automation boundaries

[Stdio MCP](AUTOMATION.md#bounded-stdio-automation) uses the same names and arguments. Keep input folders and files inside the server's read root, and output folders inside its write root. To browse a new pair, its folder must also be readable under the read root. Use dedicated local roots and a trusted client. Results can expose file paths and identifiers. These commands require no physical tape grant.

## Evidence and limits

Open **LTFS attributes** in a browse result to compare reader identity, original label, selected index position and previous pointers. Expand a row to inspect file UID, times and first extent. Index permissions are descriptive. Neither ACLs nor links are installed on the host. A null value means unavailable or inapplicable. Hardware encryption, MAM and remaining cartridge capacity cannot be inferred from offline bytes.

The codec supports labels and Full Indexes in XML 2.2.0, 2.3.0, 2.4.0 and 2.5.0 with [documented limitations](LTFS-CONFORMANCE.md). Incremental Indexes require 2.5.0. The following bounds apply to local partition files.

| Scope | Limit |
| --- | --- |
| Record and partition | 16,777,215 bytes per record. Up to 24 million objects and 128 MiB of index XML per partition. |
| XML documents | 1 MiB per label and 64 MiB per index. Up to 100,000 entries per index. |
| Pair history | 4,096 indexes, 500,000 entries and 256 MiB of metadata across materialized snapshots, including both copies. |
| New input | Portable NFC paths of up to 60 components and 4,096 UTF-8 bytes. Allow room for segment suffixes and references. Up to 50,000 entries and 10 TB per source tree. |
| Spanned restore | Up to 1,024 segments across 2–32 volumes and a 64 MiB budget for selected index metadata and paths. |
| Logical extraction and historical checksum verification | 10 TB per operation. |

Keep trusted input and output directories stable, use separate free space for the entire copy and do not run concurrent writers.

New files carry the standard `ltfs.hash.sha256sum` attribute. Restore and update check stored SHA-256, SHA-512, SHA-1, MD5 and CRC-32 values over the logical file, including zeros in holes. The updater counts distinct checksums and data mappings across the history. Checksum counts may exceed file counts. Missing checksums cannot prove previous integrity. These comparisons do not establish authenticity. The restore compares bytes read from the image to a fresh read of the output even without an index checksum. This cannot replace an independent record of the expected contents. The [matrix](LTFS-CONFORMANCE.md) lists unverified cases.
