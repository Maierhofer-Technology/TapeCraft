# Contributing

Start with [AGENTS.md](AGENTS.md). Open one issue for one outcome, include a synthetic reproduction, and check for existing work before claiming it. Keep implementation, unrelated refactoring and dependency changes separate. Use topic branches such as `feature/media-report`. Include the issue link in the PR and describe what you observed.

Run from the workspace root with stable Rust, rustfmt and Clippy.

```sh
python3 scripts/check-conformance.py
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo run --locked -- run check_media '{"drive":6,"medium":"5"}'
```

For LTFS changes, also run the [open reference exchange](docs/LTFS-REFERENCE.md#reproduce) or check the separate Linux workflow. The test uses only generated partition files and the file backend.

The workspace tests include synthetic archive, LTFS and cartridge fixtures. Cover all [catalog operations](docs/AUTOMATION.md) in offline CLI/MCP checks. Use rejected requests for physical operations. Test denial of tape writes without a matching server grant and installation without desktop approval. Keep release tests offline with local fixtures. For release changes also run `cargo test --locked --workspace --release` and package on the target OS.

Routine tests must never move or write a tape. Review the [protocol sources](docs/SOURCES.md) and [hardware test boundaries](docs/RECOVERY.md) before any separately authorized trial. Distinguish same-load readback from recovery after an independent reload.

For UI work, check the affected screen at normal and minimum size, keyboard focus, scaling and long paths. Check **Settings** with `Cmd+,` on macOS or `Ctrl+,` elsewhere. Drive discovery runs at startup by default. Review device details before sharing a screenshot. A developer build can capture the desktop with the egui test feature.

```sh
cargo build --locked --workspace --features tapecraft-ui/preview
EFRAME_SCREENSHOT_TO=target/workspace.png target/debug/tapecraft
```

Review the staged diff and all images before publication. Use generated fixtures. Never submit content from real tapes, equipment serial numbers, labels, credentials or user paths. Keep private bench work outside the repository. Disclose an AI-assisted change and which verifications the contributor actually performed.

For the settings dialog use `TAPECRAFT_PREVIEW_SETTINGS=general TAPECRAFT_CAPTURE=target/settings.png target/debug/tapecraft` with that preview build. Use `updates` for the release pane, `home` for the light start page and `setup` or `setup-dark` for the adapter check. Disable automatic update checks and disconnect equipment before creating public screenshots. Review the rendered content for identifiers.
