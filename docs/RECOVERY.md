# Recovery on macOS

**TapeCraft cannot restore a Veeam tape, even with the correct password.
Write-protect recovery originals before loading them. Never initialize or format unknown media.**

TapeCraft separates inventory, cartridge status and direct tape
access. **Refresh drives** reads the OS inventory. **Check media → Read cartridge**
requests status from the selected drive on macOS without positioning it.
Recheck after a media change. **Check generations** compares LTO-5 through
LTO-10 and M8 offline. Windows and Linux support inventory, generation
comparisons, exported index previews and folder operations.

## Recover from partition files

Keep the original `index.tap` and `data.tap` together and make an independent copy. Use [Browse LTFS](LTFS-IMAGES.md) on the copy to inspect the generation, UUID and warnings. An interrupted tail can leave an earlier pair available. Use **Recover pair** only after reviewing the excluded byte count and preserve the original tails. A missing confirmed pair, contradictory history or unreadable labels require separate investigation. Never treat an inspection failure as an empty volume. Check restored files against independent digests. Native access rights and platform metadata are not installed during restore.

## Reading a previously written TapeCraft tape

Use the matching published build for a previously written direct-layout tape. Direct readers and their catalog caches have no backward compatibility guarantee. A rejection is no indication of empty media. Leave old tapes write-protected. Use a separate catalog directory for this release.

For TapeCraft 0.1.3 initial volumes, close other tape software and load the write-protected cartridge. Choose **Index tape**, compare the six-character ID, name and UUID, then use **Read tape** with a new destination. No prior catalog is needed. If you have an exported selection document, use [Restore item](AUTOMATION.md#finder-and-file-manager-references) instead. A selection still requires a sequential full read. Verify against independent digests. Never use **Write tape** for recovery.

## Direct LTFS trial on macOS

**Write tape irreversibly reformats the cartridge.** Only use an authorized,
expendable, factory-new blank LTO-8 RW cartridge in an LTO-8 drive. If its
history is unclear, stop. A zero counter, full remaining capacity or missing
LTFS hint cannot prove blankness. Keep recovery originals away from this trial.

1. Check the [controller and drive](ADAPTERS.md) with the drive empty. Close
   other tape software and ensure no tape volume is mounted. Confirm the
   selected drive and physical cartridge before authorizing any write.
2. Match the six-character volume ID to the physical label. Assign a short descriptive volume name. Choose a separate trusted catalog folder for duplicate ID checks and offline search. Keep the original test files and independent SHA-256 digests on disk.
   The writer checks for a single partition and end of data at object zero
   before reformatting. It writes one unencrypted [archive tree](../crates/tapecraft-archive/README.md)
   with one Full Index per partition. Compression defaults to off in the
   desktop. Hardware compression is optional. No append or WORM writing.
3. A separate read session checks the data after writing. TapeCraft leaves
   the cartridge loaded. A failure can leave a partly formatted or written
   cartridge. Stop and review the result before attempting further work.
4. For independent verification, unload the cartridge after the session
   ends, engage write protection and reload. **Index tape** checks labels
   and previews the file list. **Read tape** restores to a new local folder.
   Compare the restored files with the independent digests. Both commands
   move the tape and require TapeCraft's initial layout.

A disposable uncompressed LTO-8 trial on macOS passed step 4, including a separate SHA-256 check. Interchange with independent LTFS readers remains unverified.
See the [protocol references](SOURCES.md) and [automation permissions](AUTOMATION.md).

## Separate test with an externally mounted volume

This LTO-6 example requires separate LTFS mounting software. It is independent
of the LTO-8 trial above. The hardware combination has not been validated.

1. Leave the drive empty. Connect a powered [ATTO ThunderLink SH 3128][atto]
   to a Thunderbolt port with a certified Thunderbolt cable. Its two external
   SAS ports use SFF-8644 and negotiate down to 6 Gb/s.
2. The [Tandberg Data 3534-LTO][kit] is an internal [LTO-6 half-height drive][drive].
   Use a powered, cooled SAS enclosure. [Check the connectors][ports] before
   choosing a cable. The bare drive uses SFF-8482. If the enclosure exposes
   SFF-8088, use SFF-8644 to SFF-8088. For an SFF-8644 enclosure, use SFF-8644
   at both ends. The adapter does not power the drive.
3. On Apple silicon, check the [ATTO360 Storage package][drivers] for the exact
   macOS release and approve the matching driver. [ATTO's archive][history]
   lists a DEXT for Tahoe 26 and KEXTs for macOS 13–15. In [System Information][check],
   verify the Thunderbolt adapter and then the SAS tape target. Compare the
   drive model with TapeCraft's inventory. Stop if the target is missing.
4. With a disposable LTO-5 or LTO-6 cartridge and a separate LTFS utility,
   mount a test volume. Create an archive of known files. Unmount cleanly,
   eject, engage the physical write-protect switch and reload. Remount, verify
   and restore into a new local directory. Compare SHA-256 digests with the
   originals. This tests the LTFS path only.

## Existing Veeam tapes

Keep the complete set together. Veeam writes
[Microsoft Tape Format][mtf]. LTFS cannot mount that format.

The documented fallback is [Veeam Backup & Replication Community Edition][ce]
with a [Windows or Linux tape server][server]. [Catalog the set][catalog] on
the replacement server. Supply the [media pool password][password] if prompted.
An encrypted backup inside the tape can require a second, independent password.
For [KMS-protected media][kms], arrange access to the matching keys in advance.
Restore files to a separate destination, or stage the machine backup chain
on disk for further recovery.

Veeam's [Extract Utility][extract] takes accessible machine backup files on
Windows or Linux. [Veeam Agent for Mac][agent] imports backups made by the
Mac agent. Neither documents direct recovery from a Veeam tape on macOS.
For a Mac-only emergency plan today, keep a separate, tested copy of critical
files in a format readable on the Mac.

## Independent recovery roadmap

1. Validate read-only [macOS SCSI access][scsi] with known records, filemarks,
   variable block sizes and end-of-data conditions.
2. Use independently created test sets to verify MTF catalog reconstruction,
   multi-cartridge files and extraction of unencrypted File to Tape content.
3. Validate Backup to Tape separately, including full and incremental chains.
   Test [hardware and software tape encryption][encryption] with authorized
   keys, both with and without encrypted backups. Record unsupported variants.

Claim Mac-only recovery for a configuration only after an offline restore on
a clean Mac reproduces the original file hashes without the source catalog,
a second host or a Veeam service.

[atto]: https://www.atto.com/wp-content/uploads/WebCollateral/tech-spec/TechSpecs-ATTOThunderLinkSH3128.pdf
[kit]: https://www.ltostorageworks.com/td-lto-6-hh.asp
[drive]: https://cdn.blueally.com/ltostorageworks/datasheets/ds-ltohh_us_half-height.pdf#page=2
[ports]: https://www.backupworks.com/overland-tandberg-LTO-RDX-interface-guide.aspx
[drivers]: https://www.atto.com/support/software-downloads/?product=thunderlink&tax%5Bwpdmcategory%5D=thunderlink-sh3128&tax%5Bwpdmtag%5D=macos
[history]: https://www.atto.com/support/software-downloads-archive/?product=thunderlink&tax%5Bwpdmcategory%5D=thunderlink-sh3128&tax%5Bwpdmtag%5D=macos
[check]: https://yoyotta.com/help/installATTO.html
[mtf]: https://helpcenter.veeam.com/docs/vbr/userguide/tape_supported_devices.html?ver=13
[ce]: https://helpcenter.veeam.com/docs/vbr/userguide/restore_from_tape.html?ver=13
[server]: https://helpcenter.veeam.com/docs/vbr/userguide/connecting_tape_devices.html?ver=13
[catalog]: https://helpcenter.veeam.com/docs/vbr/userguide/import_tapes_another_server.html
[password]: https://helpcenter.veeam.com/docs/vbr/userguide/tape_decrypt_password.html
[encryption]: https://helpcenter.veeam.com/docs/vbr/userguide/encryption_tape.html?ver=13
[kms]: https://helpcenter.veeam.com/docs/vbr/userguide/tape_decrypt_kms.html
[extract]: https://helpcenter.veeam.com/docs/vbr/userguide/extract_utility.html
[agent]: https://helpcenter.veeam.com/docs/agentformac/userguide/backup_job_import.html
[scsi]: https://developer.apple.com/documentation/iokit/scsitaskdeviceinterface?language=occ
