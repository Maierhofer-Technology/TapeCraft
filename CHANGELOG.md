# TapeCraft 0.1.4 · Unreleased

- Add [seven shared offline LTFS commands](docs/LTFS-IMAGES.md) to desktop, CLI and MCP. Create a plain tree, browse generations, restore selections, split and assemble segmented files and plan verified changes in new directories.
- Support explicit IP placement, a bounded LTFS 2.5 incremental interval, comments, sync copies and advisory lock changes. Reject stale approvals and mixed media pools. All edits target new offline copies.
- Exercise 12 generations with alternating writers, verify historical points with `ltfsck` and compare split files and neighbor link text on three separate reference mounts.
- Check partition pairs, Full and Incremental indexes, extents, locks and all five Annex F.3 checksum types. Review and copy the last confirmed pair after an interrupted tail. Direct physical append remains unavailable.
- Verify [two-way LTFS interchange](docs/LTFS-REFERENCE.md) with the pinned open reference file backend. Choose XML 2.4.0 (default) or 2.5.0 when creating offline volumes. Reject an index below the label version.
- Inspect standalone label and index XML. Publish the [LTFS test matrix](docs/LTFS-CONFORMANCE.md), including limits and open hardware tests. No backward compatibility guarantee for direct tape profiles and their local catalogs.

# TapeCraft 0.1.3

This is the first public direct tape format. Direct access and the offline catalog reject the unpublished 0.1.2 layout. Keep earlier media write-protected.

- Export file and folder references from the offline catalog. Review Finder selections and restore a verified subset from the matching tape. This first implementation reads the entire generation.
- Place the close control inside each idle tab and outline editable text fields in gray. Clarify what a directory archive contains.

- Correct duplicate drive counts across macOS registry layers while preserving distinct drives of the same model.
- Add explicit **Check media** status on macOS and retain **Check generations** for manual comparisons on every platform.
- Add folder catalogs, plain file copies with SHA-256 readback and previews of exported LTFS Full Index XML to the shared desktop, CLI and MCP catalog.
- Add experimental direct indexing, writing and restoring of TapeCraft's initial LTFS layout on macOS. **Writing irreversibly reformats one new, known-blank LTO-8 RW test cartridge.** MCP requires a drive-specific startup grant. No append, encryption or Veeam support. Separate-session readback leaves the tape loaded. One write-protected reload passed with test data. Third-party interoperability remains unverified.
- Display the six-character VOLSER, volume name and complete UUID. Cache the original Full Index and optional verified manifest locally. Search offline across generations of formatted volumes with separate UUIDs. Warn about duplicate VOLSERs.
- Overlap streaming and SHA-256 for multi-block files. Report source, buffered and synchronized write rates, payload read rate and restore destination verification separately.

# TapeCraft 0.1.1

- **Set up adapter** checks PCI/PCIe SAS controllers, driver binding and the system tape inventory. A SCSI or RAID candidate remains unconfirmed without SAS evidence. External adapters can provide additional connection information.
- The desktop, CLI and MCP share `diagnose_adapters`, including next steps, offline instructions and support links. Installation and approval stay with the operator and operating system.
- Bound subprocess output and waiting time for system queries. No change to archives, media permissions or the updater. No raw tape operations.

# TapeCraft 0.1.0

First public software preview. TapeCraft brings a native Rust and egui desktop to macOS, Windows and Linux.

- Find connected drives through the operating system. Compare LTO-5 to LTO-10 cartridges and M8 with supported drive generations.
- Create, inspect, verify and restore portable directory archives with SHA-256 checksums. Use local storage or a separately mounted volume.
- Manage independent tabs from the Craft application bar. Open Settings for theme, interface scale, startup behavior and updates. Radiant Orchid is the accent.
- Use eight commands through one desktop, JSON CLI and MCP catalog. A local confirmation in the desktop is required to replace the application.

The Apple silicon ZIP contains TapeCraft.app, the CLI and MCP mode, documentation and third-party notices. It is ad hoc signed and has not been notarized. Windows and Linux builds are available from source. Automatic GitHub checks are off by default. In-place updates currently target installed Apple silicon apps only.

Keep another copy of important data. This version has no direct tape reader or writer, no format or erase command, no encryption and no Veeam recovery. No physical tape hardware has been validated.
