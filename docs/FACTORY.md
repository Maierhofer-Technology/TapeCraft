# TapeCraft software factory

This is the working agreement for AI-led development. A new session should be able to reproduce the last result from the repository alone. The operator sets priorities, grants authority over equipment and publication, and decides which evidence is sufficient to claim hardware support. An agent can plan, implement, test, review and package a change within that scope.

## Inputs and ownership

[GitHub issues](https://github.com/Maierhofer-Technology/TapeCraft/issues) are the backlog. Assign the relevant [milestone](https://github.com/Maierhofer-Technology/TapeCraft/milestones) and link the implementing PR to each issue. Close a version milestone only after verifying the published assets. [BOARD.md](../memory/BOARD.md) points to at most three active outcomes. [ROADMAP.md](../ROADMAP.md) describes the sequence of capabilities. Add an immutable handoff to `memory/sessions/` per significant change. Keep durable tradeoffs in numbered [decisions](decisions/0001-workspace.md). When a new decision supersedes one, link both.

The workspace has eleven crates. Ten form the application and one contains test fixtures.

| Component | Owner of behavior | It must not do |
| --- | --- | --- |
| tapecraft | Process mode, CLI JSON, exit status, startup authority | Interpret tape data |
| tapecraft-core | Command IDs, fields, access checks, tape session sequencing, evidence and dispatch | Draw widgets or listen on a socket |
| tapecraft-ui | Native egui shell, preferences, file selection, workers and local update confirmation | Open devices or implement archive policy |
| tapecraft-mcp | Bounded JSON-RPC messages, lifecycle and tool responses | Accept root changes from tool calls |
| tapecraft-archive | Directory archives, folder catalogs, plain copies, payload records, SHA-256 and rollback | Open a tape device or infer physical verification from a filesystem read |
| tapecraft-catalog | Validated index snapshots, verified manifest evidence, offline search and conflict reporting | Trust cached paths for extraction, choose a cartridge or issue device commands |
| tapecraft-ltfs | Labels, Full and Incremental XML, metadata constraints, coherency checks and initial direct layout | Access devices or authorize filesystem writes |
| tapecraft-image | Offline record framing, LTFS history, placement, checkpoints, bound plans, verified copies, recovery and spanned sets | Open a device, edit an input pair or infer a writable cartridge |
| tapecraft-scsi | OS inventory, generation rules and macOS helpers for cartridge status and tape transport | Turn a model string into permission for I/O or expose raw commands to clients |
| tapecraft-update | Stable release lookup, digest verification, macOS staging and replacement | Accept an arbitrary URL or installation path |
| tapecraft-simulator | Test-only fixture for a temporary directory archive and byte comparison | Ship as a command or access hardware or operator data |

Separate crates for transport encryption and recovery are warranted when each has an implemented contract and its own fixtures. A fresh clone must not need private submodules. Keep the workspace lockfile, shared package metadata and strict lints. Extract a crate into a second repository only when a second consumer needs an independent release cycle.

## One change through the factory

1. **Triage.** Search issues, open PRs and recent commits for overlap. State the outcome, observable acceptance criteria, risk to data, named source documents, test platform and exclusions. Mark a single owner and list files for each parallel task.
2. **Specify.** For licensed formats and third-party products, use the [clean-room procedure](SOURCES.md). Write down the invariant and an independent minimal example. Define failure states before implementing the happy path. Mark missing evidence explicitly.
3. **Implement.** Give the implementer only the approved facts and fixtures. Keep format and transport logic out of widgets. Use a typed action, one catalog entry and one executor. Run a small change through the real desktop, CLI and MCP adapters in the same commit series.
4. **Exercise.** Follow [the checks](../CONTRIBUTING.md). Prefer one regression that fails for a plausible change over a coverage target. Include truncated, oversized and malicious inputs at parser boundaries. Confirm on-disk effects in a temporary directory. Never relax a test to obtain a pass.
5. **Review independently.** A second agent starts with the requirements and diff, checks evidence and attempts to disprove claims. Look for stale state, mutable sources, accidental overwrites, misleading success, unbounded allocations, OS-specific paths and privacy leaks. Reproduce each finding. Record dispositions and rerun affected checks.
6. **Integrate.** Open a focused PR. Use the template to disclose operating systems, commands, skipped checks and remaining unknowns. Keep unrelated dependency moves separate. Validate the final commit through native CI. CI has read-only repository access. Untrusted PRs receive no publication credentials.
7. **Deliver.** Follow [release and rollback](RELEASE.md). Verify the installed binary and its MCP handshake independently from the build. Retain the package digest and release URL. Make the next action reproducible without the chat transcript.

## Command parity

The desktop, JSON CLI and MCP use the [same 26 operations](AUTOMATION.md). Dispatch validates exact parameter names and types. The desktop starts with OS drive discovery enabled and online checks disabled. Headless invocations act on explicit arguments. Finder documents open the desktop review screen only. Keep the document handler free of device operations.

The [seven offline LTFS commands](LTFS-IMAGES.md) use the same core schema and defaults. Keep plan and apply options identical. Test that changing the source, comment, placement or incremental interval invalidates a reviewed plan. Check the original bytes after both success and failure. Exercise [egui workers](../crates/tapecraft-ui/src/tests/ltfs_files.rs) and [CLI/MCP processes](../crates/tapecraft/tests/parity.rs) against temporary files. Record [independent reference exchange](LTFS-REFERENCE.md) separately from the local readback and hardware evidence.

The SCSI crate owns platform probes. The core owns status, instructions and approved support destinations. The desktop can open a support site only after a click. A generic PCI controller must be diagnosable without the vendor utility or Thunderbolt. An optional controller query requires an authenticated tool, bounded read-only arguments and a fixture proving the fallback on partial evidence.

Keep drive discovery, cartridge queries and tape movement separate. Never start a cartridge query or tape session from discovery. Require an explicit drive selection and command. Direct writes require confirmation and, for MCP, a matching drive grant at server startup. Exercise denials with synthetic arguments and keep physical trials out of CI.

The update commands share the executor. Only the desktop can authorize `install_update`, after local confirmation of the exact version. Exercise both headless transports offline by checking rejection of extra `check_update` arguments and installation without approval. Use local release fixtures to test version, asset identity, digest and rollback.

A new command requires a stable identifier, effect classification, field types, GUI controls, a representative CLI/MCP round trip and an error case. The exhaustive action match in the parity test forces a fixture for each new action. Compare outcomes, resulting bytes and failure behavior. Keep the MCP root checks even if a future bridge shares a running application. Treat a change in persisted bytes or schema as an interoperability decision.

## Evidence and risk

Distinguish OS inventory, generation compatibility, cartridge status, folder catalogs, filesystem checks, exported XML, on-tape indexes, tape readback and release information. Synthetic trials run only in tests. A physical claim needs a dated test of the exact host OS, controller, transport, firmware, drive, medium, format, block size, operation and failure paths. Publish only a sanitized summary. Store no live backups, machine IDs, keys or serials. The writer opens a separate read session after writing. A verified physical write requires independent readback after unloading and reloading the medium. Never test a writer on a recovery original.

The updater uses system `curl` and the fixed GitHub latest-release endpoint. GitHub supplies both the ZIP and its SHA-256 digest. The package has no independent release signature. In-place replacement is limited to the installed Apple silicon app. Windows and Linux ship as source.

## Practices adopted and adapted

These are independently maintained project rules. The links describe the public references studied for this release.

- [storytold/craft-contrib](https://github.com/storytold/craft-contrib) and [RFC 0072](https://github.com/storytold/craft-contrib/blob/main/rfcs/0072-shared-agents-md.md) lead to a short agent entry point, linked standards and explicit local decisions. We keep one local rule set and do not auto-import external changes.
- [App agents](https://github.com/storytold/craft-contrib/blob/main/standards/app-agents.md) and [Craft Anything tool IDs](https://github.com/storytold/craft-anything/blob/main/docs/tool-ids.md) inform the registered-action rule, mandatory automation roots and stable identifiers. Here the exact same identifier works on all three interfaces.
- [Testing](https://github.com/storytold/craft-contrib/blob/main/standards/testing.md), [clean room](https://github.com/storytold/craft-contrib/blob/main/standards/clean-room.md) and [releases](https://github.com/storytold/craft-contrib/blob/main/standards/releases.md) inform the invariant tests, independent fixtures and release review. Independent automated review has a different evidentiary value from an operator's hardware test.
- [craft-libs](https://github.com/storytold/craft-libs) informs the Rust workspace layout. The initial shell needs only egui and a file picker. Avoid a large Git dependency for unused components. Pin any future shared Git crates to a reviewed revision and review upgrades separately.
- [SilverCraft](https://github.com/Maierhofer-Technology/SilverCraft/blob/main/AGENTS.md) and its [desktop design](https://github.com/Maierhofer-Technology/SilverCraft/blob/main/DESIGN.md) inform local workflows, hardware evidence and the charcoal application bar. TapeCraft ships generic LTO discovery in the application. No per-model plugin is required.
