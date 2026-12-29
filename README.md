# TapeCraft

TapeCraft is a Rust and egui desktop app for creating, checking and restoring portable archives. It runs on macOS, Windows and Linux. The desktop, JSON CLI and local MCP server share one command catalog.

By default the desktop checks for tape drives at startup. An empty inventory starts a local controller check in the background. Open **Set up adapter** to check an internal PCIe card or an external adapter, review driver guidance or prepare a system before connecting hardware. [Adapter setup and offline instructions](docs/ADAPTERS.md). Archive operations remain available without a drive.

![TapeCraft 0.1 desktop workspace](docs/workspace.png)

## Try a local restore

1. Choose **Create archive**, an existing source folder and a new destination outside it. TapeCraft copies the files and verifies the archive.
2. Use **Inspect archive** to review names and sizes, or **Verify archive** to read every file and compare SHA-256 digests.
3. Choose **Restore files** and a new output folder. Compare the restored files with your originals.

[Directory archives](crates/tapecraft-archive/README.md) store ordinary files in `data/` alongside `manifest.json`. **Files and names are unencrypted.** Keep a separate backup.

## Tape support

Compare LTO-5 through LTO-10 and M8 generations. Folder operations can also use an externally mounted LTFS volume, subject to its filesystem capabilities. Test with expendable media first. A successful filesystem read can come from cache.

No raw tape access, formatting, encryption, or Veeam recovery is implemented. Controller detection cannot establish physical drive or media support. [Recovery and hardware test plan](docs/RECOVERY.md).

## Settings and updates

Open **Settings** with `Cmd+,` on macOS or `Ctrl+,` on Windows and Linux. **General** controls appearance, interface scale and startup behavior. GitHub update checks at startup are off by default.

![TapeCraft appearance and startup preferences](docs/settings.png)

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
