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
