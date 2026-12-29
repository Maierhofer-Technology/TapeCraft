# 0003 · Generic SAS setup for 0.2.0

[Issue 1](https://github.com/Maierhofer-Technology/TapeCraft/issues/1) adds one read-only action across desktop, CLI and MCP. Review the [status contract](../../docs/ADAPTERS.md) and [automation examples](../../docs/AUTOMATION.md). The four boundaries are the PCI or external connection, the controller, its driver and the independent tape inventory.

Synthetic cases include a direct PCIe HBA, generic RAID, an unrelated driver child, duplicate PCI IDs, pending approval, missing metadata, an interrupted scan and incomplete cable information. The independent review found a risk of assigning another driver's child or one negative profiler row to the wrong device. Require controller evidence and unambiguous matching. Parity checks include unknown arguments, identical serialized results and setup navigation during background checks.

Local checks covered a Mac with a connected adapter and a Windows system without SAS. A native OS test does not prove a physical tape path. Repeat native CI on the PR head. Use the package test in [release instructions](../../docs/RELEASE.md) for the actual Mac ZIP. Keep system captures private. The next physical trial is discovery with an empty drive, followed by separate checks on internal PCIe HBAs. No raw tape or media support has been established.
