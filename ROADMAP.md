# Roadmap

The device policy covers LTO-5 and later with one integrated implementation per OS. No model downloads. Discovery and data compatibility are separate capabilities.

| Stage | Acceptance evidence |
| --- | --- |
| 0.1.0 · Software preview | The same commands work in egui, CLI and stdio MCP. Restore local files and detect corruption. Keep generated recovery fixtures in tests only. |
| 0.1.1 · Adapter setup | [Local PCI controller and driver checks](docs/ADAPTERS.md), per-OS guidance and an independent tape inventory across all three interfaces. |
| Read-only devices | Verify OS enumeration, stable selection, SCSI capabilities, write protection, filemarks, position and disconnect behavior. Start with an [empty SAS tape drive](docs/RECOVERY.md). |
| Independent interchange | Read independently created LTFS volumes from a write-protected cartridge. Rebuild a local catalog from media. Establish safe boundaries before enabling any physical writes. |
| Verified writes | Use expendable media, explicit operator authorization, clean termination, capacity handling and independent reload on another OS. Validate hardware encryption and key recovery separately. |
| Mac-only recovery | Restore an authorized test file on a clean, offline Mac with the reserve drive, tapes and necessary keys. No Windows server or original Veeam catalog may be required. Validate MTF, tape encryption, backup chains and guest filesystems separately. |

No dates or physical support are promised until the relevant test passes.
