# 0005 · Release 0.1.3

The [next milestone](https://github.com/Maierhofer-Technology/TapeCraft/milestone/7) starts with an offline multi-generation reader. Never route appends through the initial formatter. See the [board](../BOARD.md) for the acceptance sequence.

The [release milestone](https://github.com/Maierhofer-Technology/TapeCraft/milestone/1) includes the [initial generation trials](0004-first-volume.md). Version 0.1.2 was a local build. Its initial layout and snapshots are explicitly out of scope. The direct reader rejects earlier and mixed producer identifiers before taking payloads. The release writes its own version on new test volumes.

The [19 commands](../../docs/AUTOMATION.md) include offline reference export and direct selection restore. Tests compare generated references across CLI and MCP and reject altered or out-of-scope selections. A Mac trial with the earlier development build exercised an exported root selection through the installed app's stdio server. No 0.1.3 physical write is claimed. Treat same-load readback separately from the earlier small write-protected reload. No independent LTFS implementation or Windows or Linux physical transport has been validated.

Native UI checks exercised tab switching, closing a background tab and text field boundaries. Test both launch states of the Finder handler separately from explicit reference review. Track file manager checks, throughput and third-party media in the [roadmap](../../ROADMAP.md). Maintain one owner per issue and keep physical evidence private.
