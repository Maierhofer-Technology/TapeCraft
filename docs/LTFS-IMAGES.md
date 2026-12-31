# Working with LTFS partition files

Use **Offline LTFS files** on the start page or in the File menu. These six commands work on local files without a tape drive. Keep the two matching partitions together in one folder as `index.tap` and `data.tap`. Each uses the [SIMH standard tape image format](https://simh.trailing-edge.com/docs/simh_magtape.pdf) to preserve record boundaries and filemarks. A standalone XML index or a raw byte stream lacks that pair. TapeCraft does not mount these files. The [reference test](LTFS-REFERENCE.md) demonstrates interchange via a record-preserving test adapter.

## Browse and recover

1. Choose **Browse LTFS** and select the folder containing both files. Leave **Generation** empty for the latest confirmed generation. Check the VOLSER, name and UUID before selecting an earlier generation or filtering paths.
2. Review warnings. An interrupted update can leave only earlier confirmed generations available. Preserve both original files. Browsing an index does not verify payloads.
3. Choose **Restore…** beside a file or folder, or **Restore entire generation…**. Check the selected generation, enter a new destination and click **Restore LTFS**. A selection keeps its last path component and any descendants. A whole generation keeps its relative paths. Links and unfinished files cannot be restored. Destination readback checks are separate from comparisons with checksums stored in the index.

## Create and update a copy

**Create LTFS** takes a plain source folder, a six-character volume ID such as `ARC001`, a readable name and a new output folder. TapeCraft assigns the UUID. Leave **LTFS XML version** at **2.4.0** for exchange with the tested reference writer. Select **2.5.0** only if every writer supports it. A 2.4.0 writer can mount a 2.5.0 tree and still produce a new index below the permitted label version. TapeCraft rejects this mismatch. Updating a copy preserves its label and current index version. Protect the output as unencrypted data.

**Plan LTFS update** previews a change to an existing pair. Use relative LTFS paths with `/` separators. Deletion leaves earlier generations and their data accessible.

| Change | Source | Item path | New path |
| --- | --- | --- | --- |
| `append` | Folder | New folder such as `2027-W01` | Empty |
| `add` | File | New file | Empty |
| `replace` | File | Existing file | Empty |
| `rename` | Empty | Existing file or folder | New relative path |
| `delete` | Empty | Existing file or folder | Empty |
| `recover` | Empty | Empty | Empty |

Check the paths, generation and space required for the copy. Choose **Review copy…**, select a new folder and click **Apply LTFS update**. The desktop supplies the reviewed `plan_id`. If inputs change, plan again. Keep the original pair and verify the restored data before relying on a new copy.

## Recover an interrupted pair

If **Browse LTFS** reports an inconsistent pair, choose **Review recovery options…** or select **Recover pair** in **Plan LTFS update**. Recovery requires an earlier confirmed index pair. Run the plan and review its warning, last confirmed generation, excluded bytes (`excluded_bytes`) and space needed (`required_bytes`). Apply only after reviewing the plan ID and choosing a separate destination. TapeCraft checks the retained prefix of each partition through the last confirmed index pair. The copy keeps that generation number. Both original files retain all trailing bytes for further investigation.

CLI and MCP use `change: "recover"` with empty strings for `source`, `item_path` and `new_path` in both plan and apply. The plan ID and destination are required only for apply.

The verification counts distinguish historical hashes checked during planning and application (`verified_historical_hashes`), newly written files checked after creation or application (`verified_new_files`) and stored index hashes checked during restore (`verified_index_hashes`). A zero hash count gives no independent evidence of the original contents.

## CLI and MCP

Use absolute local paths for `source`, `image` and `destination`. Every destination must be new with an existing parent outside the inputs. The following shell examples assume a build with the six commands listed by `tapecraft commands` and existing source folders under `/work`.

```sh
tapecraft run create_ltfs '{"source":"/work/first","volume_id":"ARC001","volume_name":"Weekly archive","destination":"/work/pair"}'
tapecraft run browse_ltfs '{"image":"/work/pair","generation":"","query":"","page":1}'
tapecraft run plan_ltfs '{"image":"/work/pair","change":"append","source":"/work/next","item_path":"2027-W01","new_path":""}'
```

Review the result before continuing. Replace `<reviewed-id>` with the exact 64-character lowercase hexadecimal `details.plan_id`. Repeat the planning arguments unchanged. Apply rechecks the plan and writes a new pair.

```sh
tapecraft run apply_ltfs '{"image":"/work/pair","change":"append","source":"/work/next","item_path":"2027-W01","new_path":"","plan_id":"<reviewed-id>","destination":"/work/updated"}'
tapecraft run restore_ltfs '{"image":"/work/updated","generation":"1","item_path":"","destination":"/work/recovered"}'
```

The only optional creation field is `xml_version` (default `"2.4.0"`, alternative `"2.5.0"`). Pass the other fields, including empty strings. Generation is a string. Page is a positive integer. Follow `details.truncated` to request another page.

### Restore a file spanning volumes

Choose **File → Offline LTFS files → Restore spanned file**. Select a parent folder containing only 2–32 distinct volume folders, each with its own `index.tap` and `data.tap`. All volumes must have a consistent latest generation. Enter the original relative path, such as `Projects/film.mov`, omitting the `-LTFSsegN` suffix. Choose a new destination and click **Restore spanned file**.

```sh
tapecraft run restore_spanned_ltfs '{"image":"/work/set","item_path":"Projects/film.mov","destination":"/work/assembled"}'
```

This example restores `/work/assembled/film.mov`. Review the segment and volume counts, warnings, checked index hashes and destination readback. A missing final segment can go undetected if its references are also missing. Compare the assembled length and SHA-256 with an independent record when available.

### Automation boundaries

[Stdio MCP](AUTOMATION.md#bounded-stdio-automation) uses the same names and arguments. Keep input folders and files inside the server's read root, and output folders inside its write root. To browse a new pair, its folder must also be readable under the read root. Use dedicated local roots and a trusted client. Results can expose file paths and identifiers. These commands require no physical tape grant.
## Evidence and limits

Open **LTFS attributes** in a browse result to compare reader identity, original label, selected index position and previous pointers. Expand a row to inspect file UID, times and first extent. Index permissions are descriptive. Neither ACLs nor links are installed on the host. A null value means unavailable or inapplicable. Hardware encryption, MAM and remaining cartridge capacity cannot be inferred from offline bytes.

The codec supports labels and Full Indexes in XML 2.2.0, 2.3.0, 2.4.0 and 2.5.0 with [documented limitations](LTFS-CONFORMANCE.md). Incremental Indexes require 2.5.0. The image layer accepts regular files only and limits a record to 16,777,215 bytes, a partition to 24 million objects and 128 MiB of index XML, a label to 1 MiB and an individual index to 64 MiB. A pair is limited to 4,096 indexes and 500,000 entries across materialized snapshots, including both copies. New source trees use portable names and at most 50,000 entries. The logical extraction and historical checksum verification limits are 10 TB per operation. Keep trusted input and output directories stable, use separate free space for the entire copy and do not run concurrent writers.

New files carry the standard `ltfs.hash.sha256sum` attribute. Restore and update check stored SHA-256, SHA-512, SHA-1, MD5 and CRC-32 values over the logical file, including zeros in holes. The updater counts distinct checksums and data mappings across the history. Checksum counts may exceed file counts. Missing checksums cannot prove previous integrity. These comparisons do not establish authenticity. The restore compares bytes read from the image to a fresh read of the output even without an index checksum. This cannot replace an independent record of the expected contents. The [matrix](LTFS-CONFORMANCE.md) lists unverified cases.
