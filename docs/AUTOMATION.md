# Desktop, CLI and MCP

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
| check_media | drive as integer 5–10, medium as string 5–10 or M8 | Theoretical read and write compatibility |
| create_archive | source, destination | Copies a source folder to a new unencrypted archive and verifies the filesystem readback |
| inspect_archive | archive | Reads metadata and checks tree and lengths, without a content digest check |
| verify_archive | archive | Compares every file with the SHA-256 digests in the manifest |
| restore_archive | archive, destination | Writes to a new folder and checks each file during transfer |
| check_update | none | Requests the latest stable release from GitHub using system `curl` |
| install_update | version as a string | Requires desktop confirmation for this version. CLI and MCP return an error before any download. |

Use absolute folder paths. A destination must be new with a writable, existing parent outside the input tree. Results preview up to 50 files. The manifest on disk has the full list. Verification reads the entire file set.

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

The two required roots govern operator-supplied paths. Tool calls cannot change roots or approve installation. Use stable directories, keep other writers out, and grant the smallest necessary access. These checks are application policy, with no OS isolation against malicious concurrent filesystem changes. Clients can see file names, hashes, device names, input paths and error text. Keep recovery data away from external agents and logs.
