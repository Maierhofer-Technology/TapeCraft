# TapeCraft

An offline Rust and egui desktop for preparing and checking portable archives on macOS, Windows and Linux. The desktop, JSON command line and local MCP server run the same operations.

**0.1.0 is a hardware-free preview.** Try **Run simulation** to archive, verify and restore generated files in a temporary directory. To use your own files, choose **Create archive**, an existing source folder and a new destination. Keep a separate backup. The files are stored in the clear.

![The synthetic recovery workspace](docs/workspace.png)

## What works

- Copy, inspect, verify and restore [directory archives](crates/tapecraft-archive/README.md) on local storage. Ordinary files live under `data/`. Each archive has a versioned JSON manifest with SHA-256 digests.
- Compare LTO-5 through LTO-10 and M8 generations. Discover candidates through the local operating system, without installing model-specific TapeCraft plugins.
- Use the same folder operations on a volume already mounted by an external LTFS implementation, subject to that filesystem's capabilities. Test first with expendable media. A successful filesystem read can come from cache.

No raw tape access, formatting, encryption, or Veeam recovery is implemented. No physical drive, cartridge, or SAS adapter has been validated. [Recovery and hardware test plan](docs/RECOVERY.md).

## Build and try

Use stable Rust 1.95 or newer, a native compiler and the platform SDK. Linux development packages are listed in [CI](.github/workflows/ci.yml).

```sh
cargo build --locked --release
cargo run --locked --release -- run simulate_round_trip
cargo run --locked --release
```

Open [automation](docs/AUTOMATION.md) for the CLI and MCP setup. See [the development guide](AGENTS.md), [engineering process](docs/FACTORY.md) and [roadmap](ROADMAP.md). Licensed under [Apache-2.0](LICENSE).
