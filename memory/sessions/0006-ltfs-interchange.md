# 0.1.4 · Offline LTFS interoperability

2026-12-31 · [PR #20](https://github.com/Maierhofer-Technology/TapeCraft/pull/20) · [Prior handoff](0005-catalog-references.md)

The [175-case ledger](../../docs/LTFS-CONFORMANCE.md) came first. Its evidence keys distinguish partial synthetic results from planned tests. The maintainer removed the requirement for backward compatibility. Keep the 0.1.3 release available to users of that direct format. Never enable an older profile through a new creator exception.

The [six new shared commands](../../docs/LTFS-IMAGES.md) operate on pairs of regular files. Full and Incremental metadata, MAM checks and optional profiles live in `tapecraft-ltfs`. Record framing, plan IDs, history, extraction and copy-on-write updates live in `tapecraft-image`. No drive is opened by either library. Use a fresh temporary directory for each test. Keep all captured partitions out of Git. A new copy retains deleted bytes.

## Tested offline

- On Apple silicon, formatting checks, Clippy with warnings denied, the conformance checker and 170 tests passed with four OS inventory tests filtered and the separate installed-package test ignored. Use PR checks for the native CI results. Initial CI exposed a clipped archive action in a 700-pixel workspace. The shared catalog was reordered and an offline regression test covers the same view.
- Three weekly appends kept the UUID and old record prefixes. Two deltas moved and shortened a file. A separate handcrafted pair exercised nondefault partition letters, a short block, holes and offsets. Additional tests cover damaged copies, stale approvals, explicit recovery of two prefixes and a segmented restore through CLI and MCP. The egui tests exercise the normal update and recovery workers, spanned-file form and error handling.
- Six XML samples passed local schema comparisons. The additional incremental xattr counterexample and assumptions are in [provenance](../../docs/SOURCES.md). No independent LTFS program has yet read or produced this test pair.

## Next steps

Review the remaining gaps in the ledger. Add independent black-box vectors including alternate layouts and repeatable schema validation using operator-provided schemas. Test optional hash algorithms, permission representations and multi-volume creation separately. The offline workflow has no physical capacity, lock or transport authority. A real append still requires a distinct opt-in, live identity and position recheck, exclusive ownership, MAM and durable checkpoint handling, failure injection and a separately authorized expendable volume. Do not repurpose the existing destructive blank-tape command. No release, installed update or physical trial is part of this handoff.
