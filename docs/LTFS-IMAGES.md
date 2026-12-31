# Working with LTFS partition files

Use **Offline LTFS files** on the start page or in the File menu. These five commands work on local files without a tape drive. Keep the two matching partitions together in one folder as `index.tap` and `data.tap`. Each uses the [SIMH standard tape image format](https://simh.trailing-edge.com/docs/simh_magtape.pdf) to preserve record boundaries and filemarks. A standalone XML index or a raw byte stream lacks that pair. TapeCraft does not mount these files. Compatibility with a particular third-party tool requires an independent test.

## Browse and recover

1. Choose **Browse LTFS** and select the folder containing both files. Leave **Generation** empty for the latest confirmed generation. Check the VOLSER, name and UUID before selecting an earlier generation or filtering paths.
2. Review warnings. An interrupted update can leave only earlier confirmed generations available. Preserve both original files. Browsing an index does not verify payloads.
3. Choose **Restore…** beside a file or folder, or **Restore entire generation…**. Check the selected generation, enter a new destination and click **Restore LTFS**. A selection keeps its last path component and any descendants. A whole generation keeps its relative paths. Links and unfinished files cannot be restored. Destination readback checks are separate from comparisons with SHA-256 values stored in the index.

## Create and update a copy

**Create LTFS** takes a plain source folder, a six-character volume ID such as `ARC001`, a readable name and a new output folder. TapeCraft assigns the UUID. Protect the output as unencrypted data.

**Plan LTFS update** previews a new generation of an existing pair. Use relative LTFS paths with `/` separators. Deletion leaves earlier generations and their data accessible.

| Change | Source | Item path | New path |
| --- | --- | --- | --- |
| `append` | Folder | New folder such as `2027-W01` | Empty |
| `add` | File | New file | Empty |
| `replace` | File | Existing file | Empty |
| `rename` | Empty | Existing file or folder | New relative path |
| `delete` | Empty | Existing file or folder | Empty |

Check the paths, generation and space required for the copy. Choose **Review copy…**, select a new folder and click **Apply LTFS update**. The desktop supplies the reviewed `plan_id`. If inputs change, plan again. Keep the original pair and verify the restored data before relying on a new copy.

## CLI and MCP

Use absolute local paths for `source`, `image` and `destination`. Every destination must be new with an existing parent outside the inputs. The following shell examples assume a build with the five commands listed by `tapecraft commands` and existing source folders under `/work`.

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

Pass every field, including empty strings. Generation is a string. Page is a positive integer. Follow `details.truncated` to request another page.

[Stdio MCP](AUTOMATION.md#bounded-stdio-automation) uses the same names and arguments. Keep input folders and files inside the server's read root, and output folders inside its write root. To browse a new pair, its folder must also be readable under the read root. Use dedicated local roots and a trusted client. Results can expose file paths and identifiers. These commands require no physical tape grant.
