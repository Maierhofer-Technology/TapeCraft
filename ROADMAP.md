# Roadmap

The device policy covers LTO-5 and later with one integrated implementation per OS. No model downloads. Discovery and data compatibility are separate capabilities.

| Stage | Acceptance evidence |
| --- | --- |
| 0.1.0 · Software preview | The same commands work in egui, CLI and stdio MCP. Restore local files and detect corruption. Keep generated recovery fixtures in tests only. |
| 0.1.1 · Adapter setup | [Local PCI controller and driver checks](docs/ADAPTERS.md), per-OS guidance and an independent tape inventory across all three interfaces. |
| [0.1.3](https://github.com/Maierhofer-Technology/TapeCraft/milestone/1) | First public direct tape layout. The earlier 0.1.2 trial format is excluded. Deduplicate drive inventory on macOS, inspect cartridge status, export offline references and restore selections. Restrict direct LTFS writes to [new, blank LTO-8 RW test media on macOS](docs/RECOVERY.md). |
| Device coverage | Validate drive selection, write protection, filemarks, position and disconnect behavior. Add physical status and transport on Windows and Linux separately. Extend direct support beyond LTO-8 only with evidence. |
| Independent interchange | Read independently created LTFS volumes from a write-protected cartridge. Check TapeCraft media in an independent reader. Rebuild a local catalog from media. |
| Verified writes | Use expendable media, explicit operator authorization, clean termination, capacity handling and independent reload on another OS. Validate hardware encryption and key recovery separately. |
| Mac-only recovery | Restore an authorized test file on a clean, offline Mac with the reserve drive, tapes and necessary keys. No Windows server or original Veeam catalog may be required. Validate MTF, tape encryption, backup chains and guest filesystems separately. |

## Public milestones

**In development** · [0.1.4 full LTFS support and interoperability](https://github.com/Maierhofer-Technology/TapeCraft/milestone/7). Preserve earlier dated folders while adding a new generation without formatting. First [validate the index chain](https://github.com/Maierhofer-Technology/TapeCraft/issues/13), then [plan and append](https://github.com/Maierhofer-Technology/TapeCraft/issues/14) and [qualify on separate disposable media](https://github.com/Maierhofer-Technology/TapeCraft/issues/15). The [offline workflow](docs/LTFS-IMAGES.md) is available in source builds. The [conformance matrix](docs/LTFS-CONFORMANCE.md) tracks outstanding format work, including [independent readers](https://github.com/Maierhofer-Technology/TapeCraft/issues/19). The [open reference exchange](docs/LTFS-REFERENCE.md) covers synthetic volumes in both directions. Physical append remains disabled.

| Workstream | Next evidence |
| --- | --- |
| [Veeam backup readability](https://github.com/Maierhofer-Technology/TapeCraft/milestone/2) | Separate authorized File to Tape and Backup to Tape fixtures. Verify the restored bytes on an offline Mac. |
| [WORM media](https://github.com/Maierhofer-Technology/TapeCraft/milestone/3) | Check recognition and safe write refusal before considering append-only recording. |
| [Desktop usability](https://github.com/Maierhofer-Technology/TapeCraft/milestone/4) | Show transfer progress, explain drive contention and preserve keyboard access. |
| [Finder and Explorer integration](https://github.com/Maierhofer-Technology/TapeCraft/milestone/5) | Test document opening in native file managers and require review before restore. |
| [LTFS interoperability and drive coverage](https://github.com/Maierhofer-Technology/TapeCraft/milestone/6) | Test an independent reader, other operating systems and small-file performance. |

No dates or physical support are promised until the relevant test passes.
