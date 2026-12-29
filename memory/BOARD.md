# Current work

Baseline 0.1.1 · Local folder recovery, portable archives, controller setup and one command catalog. See [latest handoff](sessions/0003-adapter-setup.md).

1. Compare the read-only inventory with an empty SAS LTO-8 drive. Check a PCIe HBA separately on Windows and Linux.
2. Prove a write, unload, reload and independent restore on a disposable externally mounted LTFS cartridge. Compare hashes.
3. Prepare the public behavior specification and synthetic record fixtures for a read-only Mac recovery transport.

An adapter check does not validate drive or cartridge access. [Acceptance criteria](../docs/RECOVERY.md).
