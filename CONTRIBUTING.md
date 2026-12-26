# Contributing

Start with [AGENTS.md](AGENTS.md). Open one issue for one outcome, include a synthetic reproduction, and check for existing work before claiming it. Keep implementation, unrelated refactoring and dependency changes separate. Use topic branches such as `feature/media-report`. Include the issue link in the PR and describe what you observed.

Run from the workspace root with stable Rust, rustfmt and Clippy.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo run --locked -- run simulate_round_trip
```

For release changes also run `cargo test --locked --workspace --release` and package on the target OS. Run both debug and release tests. Some UI invariants are debug assertions. For UI work, check the affected native screen at normal and minimum size, keyboard focus, scaling and long paths. A developer build can render the synthetic home screen using the egui test feature.

```sh
cargo build --locked --workspace --features tapecraft-ui/preview
EFRAME_SCREENSHOT_TO=target/workspace.png target/debug/tapecraft
```

Review the staged diff and all images before publication. Use generated fixtures. Never submit content from real tapes, equipment serial numbers, labels, credentials or user paths. Keep private bench work outside the repository. Disclose an AI-assisted change and which verifications the contributor actually performed.
