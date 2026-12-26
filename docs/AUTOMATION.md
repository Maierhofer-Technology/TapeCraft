# Desktop, CLI and MCP

One binary launches the native app without arguments. The app contains the JSON CLI and local stdio server. No service is opened at login and no PATH or client configuration is changed. Each invocation sees only its explicit arguments. A command in one process does not select a folder in another.

## Start with the installed Mac application

```sh
TC=/Applications/TapeCraft.app/Contents/MacOS/tapecraft
"$TC" --version
"$TC" commands
"$TC" run check_media '{"drive":6,"medium":"5"}'
"$TC" run simulate_round_trip
```

On Linux use the built `tapecraft` executable. On Windows use `tapecraft.exe`. The catalog, exact field types, required fields and tool annotations are emitted by `commands`. CLI requests take one JSON object. Successful results on stdout contain a summary, evidence type and details. Errors go to stderr with nonzero status.

| Tool and CLI command | Arguments | Effect and result |
| --- | --- | --- |
| discover_drives | none | Local OS inventory only. A model hint can be unknown. IDs may change on reconnect. |
| check_media | drive as integer 5–10, medium as string 5–10 or M8 | Theoretical read and write compatibility |
| simulate_round_trip | none | Generates four files in temporary storage, verifies the archive, restores and compares every byte, then removes the trial |
| create_archive | source, destination | Copies a source folder to a new unencrypted archive and verifies the filesystem readback |
| inspect_archive | archive | Reads metadata and checks tree and lengths, without a content digest check |
| verify_archive | archive | Compares every file with the SHA-256 digests in the manifest |
| restore_archive | archive, destination | Writes to a new folder and checks each file during transfer |

Use absolute folder paths. A destination must be new with a writable, existing parent outside the source. The preview lists up to 50 entries. The manifest on disk has the full list. The operation reads the entire file set even when the preview is truncated.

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
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"simulate_round_trip","arguments":{}}}
```

The two required roots govern operator-supplied paths. The synthetic trial uses a private, generated OS temporary directory. OS enumeration consults device metadata. Tool calls cannot change roots. Use stable directories, keep other writers out, and grant the smallest necessary access. These checks are application policy, with no OS isolation against malicious concurrent filesystem changes. Clients can see file names, hashes, device names, input paths and error text. Keep recovery data away from external agents and logs.
