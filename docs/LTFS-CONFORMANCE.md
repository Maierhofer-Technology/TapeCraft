# LTFS conformance and test plan

**Baseline [TapeCraft 0.1.3](https://github.com/Maierhofer-Technology/TapeCraft/releases/tag/v0.1.3).** This is a coverage ledger for [#16]. Full compatibility is unproven. The release handles one producer-specific initial generation. Its direct reader reconstructs canonical bytes and expects the TapeCraft archive tree. The standalone XML preview reports selected metadata only. Neither operation checks general LTFS conformance. The [release handoff](../memory/sessions/0005-catalog-references.md) separates earlier lab work from release evidence. The 0.1.3 tag is a historical reference. The maintainer removed the backward compatibility requirement. No version-specific compatibility branches are planned.

## Edition and interpretation

On 2026-12-31 the [SNIA standards register](https://www.snia.org/tech_activities/standards/curr_standards/ltfs) listed [LTFS Format Specification 2.5.1][spec] and [ISO/IEC 20919:2021](https://www.iso.org/standard/80598.html). No separate erratum was found on the public listing or in a search of SNIA publications. The revision history on pp. 7–9 includes clarifications. Recheck both before changing the target. The format and both XML version fields here are **2.5.0** (§§2.1, 8.1.2 and 9.2.3). The product version is independent. The §2.1 comparison table appears to mix major and minor variables in its second condition. Keep a same-major regression case and seek clarification before widening compatibility.

Use the [source policy](SOURCES.md) and [physical trial rules](RECOVERY.md). §3 points to dependencies including XML, Unicode and tape standards. §4 defines terms used below. In particular IP means index partition, DP means data partition, and a block address counts file marks. Consistency requires more than two readable labels. A current index must be Full and the last IP index must refer to the final DP Full Index on a complete pair. An interrupted writer may leave recoverable changes without meeting those conditions.

## How to read and update this ledger

- A key combines a clause with a stable fixture name. Read and write describe **target behavior**. The two example columns define a positive case and a counterexample to exercise, including valid inputs that the current subset refuses. They are test plans unless linked evidence covers them. Use the key for fixture IDs. A linked test may cover only one part of a row.
- **Rule** uses M for mandatory, C for mandatory when its preconditions apply, O for optional with binding representation rules if used, R for recommendations, I for illustrations and guidance, and T for a TapeCraft acceptance test. Where directions differ, the two behavior columns take precedence. An optional feature can still be a milestone goal.
- **R/W** records current read and write coverage separately. P means a limited implementation with a linked synthetic test. S means source inspection only. G means a gap with work allocated, U means an unverified external trial, and a dash means no operation in that direction. There is no implicit pass for a planned case. Evidence names point to the inventory below. A dash in Evidence means no result.
- **OS** gives the test target. All means device-free macOS, Windows and Linux. Mac means the macOS transport. Lab means physical qualification on each intended OS with results separated by platform. An OS target does not certify a run. Native Windows and Linux tape support remains open in [#10].
- Keep issue links, named tests and the independent clause inventory in [the checker](../scripts/check-conformance.py) in sync. Run `python3 scripts/check-conformance.py` and `cargo test --locked --workspace` separately. The checker verifies structure and evidence references. A test name alone cannot establish compliance.

## [Version policy and layout](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=17)

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2.1.version | M | Parse numeric major, minor and revision, including historical 1.0 | Emit 2.5.0 for both XML roots | 2.10.0 after 2.9.9 | Compare as strings | All | G/P | [producer] | [#17] |
| 2.2.compat | R | Exercise all earlier published pairs and compatible newer minor revisions | Target the published structures | Older label, newer supported index | Reject solely for creator difference | All | G/P | [pair] | [#17] |
| 2.2.consistent | M | Establish both ends and final cross-reference (§4.1.4) | Hand off a consistent volume | Two complete tails and matching pointer | Newer orphan DP tail | All | P/P | [stream] [damage] | [#13] |
| 5.pair | M | Identify exactly one IP and one DP, same UUID | Assign distinct logical roles | Two related labels | Duplicated IP role | All | P/P | [pair] [alter] | [#17] |
| 5.1.mapping | M | Resolve letters from labels at observed partitions (§4.1.22) | Bind each label to actual context | IP z in physical 1 | Assume IP is always 0 | All | P/P | [order] | [#17] |
| 5.2.objects | M | Distinguish marks, labels, index records and payload | Count every logical object | Mark advances address | Count only data records | All | P/P | [stream] [damage] | [#17] |
| 5.2.1.label | M | Check both four-object prefixes at block zero | Write VOL1 and XML separated and terminated by marks | Locations differ only | Missing second mark | All | P/P | [stream] [alter] | [#17] |
| 5.2.2.data | M | Check record lengths per data extent | Allow a short record only at its end | Full block and 7-byte tail | Short middle block | All | P/P | [order] [records] | [#17] |
| 5.2.3.index | M | Find at least one aligned XML record between marks | Start at byte zero, shorten only final record | Two-record Full | Leading padding byte | All | P/P | [large] [damage] | [#17] |
| 5.3.tail | M | Classify arbitrary interleaving and require a final index for completeness | Close even an empty partition | Label then consecutive marks | Tail ends in payload | All | P/P | [pair] [damage] | [#13] |
| 5.3.mixed | M | Recognize IP payloads and intervening indexes on either side | Preserve existing data through layout changes | Small IP file between Full indexes | Drop file during IP refresh | All | G/G | - | [#17] |
| 5.4.chain | M | Walk the final chain within object and memory budgets | Link each generation to its history | Three weekly Full snapshots | Loop or missing predecessor | All | G/G | - | [#13] |
| 5.4.1.number | M | Start at 1, allow jumps, reject decreases within a partition | Advance on change and finish with maximal Full | 1 then 4 then 9 | 4 then 3 | All | P/P | [pair] | [#13] |
| 5.4.1.equal | M | Compare equal generations except access times and self/back pointers | Reuse a number only for equivalent state | Alternate location, same tree | Same number with changed file | All | P/P | [order] [damage] | [#13] |
| 5.4.2.self | M | Match UUID and first XML block to observed position | Encode exact position including marks | Matching position on DP | Treat index-like data with wrong self as index | All | P/P | [order] [alter] | [#13] |
| 5.4.3.data | M | Resolve preceding DP Full and omit first predecessor | Never point to self or higher generation | First DP index without link | Forward pointer | All | P/P | [pair] | [#13] |
| 5.4.3.index | M | Allow IP link to DP Full of same generation or last earlier eligible Full | Finish with link to actual last DP Full | Older intermediate IP pointer | Final IP skips latest Full | All | P/P | [pair] [alter] | [#13] |
| 5.4.3.delta | C | Follow the newest DP delta since preceding Full as well | Maintain both chains per §9.2.4 | Full, two deltas, Full | Missing link to second delta | All | G/G | - | [#13] |

## [Extents and scalar formats](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=29)

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 6.mapping | M | Separate file positions from medium addresses | Map sequential data records to file bytes | File across two blocks | Use block number as byte offset | All | P/P | [order] | [#17] |
| 6.1.fields | M | Validate partition, block, starting byte, positive count and file offset | Omit extent list for a zero-byte file | Offset one below actual short length | Offset equal to record length | All | P/P | [order] [alter] | [#17] |
| 6.1.bounds | M | Check sums, EOF, logical overlaps and data-extent boundaries | Split disjoint ranges safely | Adjacent ranges at EOF | Cross mark, overlap or integer wrap | All | P/P | [alter] [unsafe] | [#17] |
| 6.1.order | M | Use explicit offsets from 2.0 onward | Prefer logical order | Out-of-order physical ranges | Concatenate in XML order | All | G/G | - | [#17] |
| 6.1.legacy | C | Derive cumulative offsets for 1.0 | Retain original list order on a 1.0 update | Two implicit ranges | Swap legacy records | All | G/G | - | [#17] |
| 6.2.1.full | I | Read full boundary blocks | Generate whole-block extent | Exactly two blocks | Consume following record | All | P/P | [order] | [#17] |
| 6.2.2.short | I | Read an exact partial tail | Emit final short block unpadded | Block plus one byte | Insert last-block padding | All | P/P | [records] | [#17] |
| 6.2.3.middle | I | Slice first and last records | Encode both partial boundaries | Five bytes across adjacent blocks | Expose unrelated prefix | All | G/G | - | [#17] |
| 6.3.1.simple | I | Rebuild one file from distinct extents | Separate noncontiguous regions | Two ranges on different blocks | Omit second extent | All | G/G | - | [#17] |
| 6.3.2.blocks | I | Resolve shared blocks independently | Pack disjoint byte ranges | Two files in one block | Leak neighboring bytes | All | G/G | - | [#17] |
| 6.3.3.holes | M | Supply zeros for gaps, including files without extents | Represent holes without phantom records | Leading and trailing holes | Truncate at final extent | All | G/G | - | [#17] |
| 6.3.4.shared | I | Allow physical reuse within or across files | Keep referenced bytes live | Two owners of identical range | Overwrite a shared record | All | G/G | - | [#14] |
| 7.1.boolean | M | Accept true, false and numeric equivalents | Use canonical boolean spelling | 1 and 0 | yes or uppercase TRUE | All | P/P | [order] | [#17] |
| 7.2.creator | M | Allow different producers with product, platform and binary | Identify actual writer in at most 1024 code points | Independent producer | 1025 code points | All | P/P | [producer] | [#17] |
| 7.3.value | C | Decode text or RFC 4648 base64 ignoring XML whitespace | Use text where possible, binary otherwise | Wrapped binary and empty text | Malformed padding | All | G/G | - | [#17] |
| 7.4.name | M | Handle case-preserving NFC names and keys up to 255 code points | Encode as UTF-8, report platform restrictions separately | 255 multibyte characters | 256 code points | All | P/P | [order] [unsafe] | [#17] |
| 7.4.escape | M | When flagged, decode triplets once, accepting lowercase hex | Encode slash, colon and literal percent with flag enabled | Colon, slash and percent round trip | Malformed triplet or traversal on extraction | All | G/G | - | [#17] |
| 7.4.literal | M | Preserve literal percent without a true flag | Avoid unnecessary flag on plain names | Literal %21 | Unconditional unescape | All | P/P | [order] | [#17] |
| 7.4.host | R | Distinguish valid metadata from local path hazards | Avoid Table 13 portability hazards | Inspect unusual character safely | Silent collision on local filesystem | All | P/P | [unsafe] [names] | [#17] |
| 7.5.pattern | C | Match caseless canonical patterns on grapheme clusters | Apply star to zero or more, question mark to one | One combining cluster | Match one UTF-8 byte instead | All | G/G | - | [#17] |
| 7.6.string | M | Validate NFC UTF-8 and XML characters | Escape XML text | Ampersand and accented name | NUL or invalid UTF-8 | All | P/P | [identity] [unsafe] | [#17] |
| 7.7.time | M | Check real UTC dates and nine fractional digits | Use fixed-width fields and Z | Leap day in 2024 | Leap day in 2023 | All | P/P | [identity] [unsafe] | [#17] |
| 7.8.uuid | M | Compare 8-4-4-4-12 hex groups case-insensitively | Generate a unique volume identity | Mixed-case UUID pair | Missing group | All | P/P | [identity] [unsafe] | [#17] |

## [Labels and index trees](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=39)

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 8.1.prefix | M | Compare complete label constructs except location | No trailing data after either label | Different partition letters | Nonmatching compression | All | P/P | [order] [alter] | [#17] |
| 8.1.1.vol | M | Check 80 ASCII bytes, six-byte identifier and Table 16 constants | Set accessibility L, LTFS field, spaces, optional owner and final 4 | Valid owner and VOLSER | Misplaced L or non-ASCII serial | All | P/P | [pair] [identity] | [#17] |
| 8.1.2.xml | M | Expect a single UTF-8 NFC XML 1.0 label with declaration | Record creator, format time, UUID and version | Independent legal XML formatting | Second XML document | All | P/P | [producer] [identity] | [#17] |
| 8.1.2.roles | M | Check local letter, distinct lowercase IP and DP and actual membership | Emit matching role map in both labels | Letters x and y | Duplicate physical binding | All | P/P | [order] [alter] | [#17] |
| 8.1.2.blocks | M | Respect declared size from 4096 bytes upward subject to safe resource limits | Use 524288 as recommended default | 4096 and 524288 | 4095 or oversized allocation | All | P/P | [order] | [#17] |
| 8.1.2.compression | M | Read transparently with valid boolean | Enforce the declared drive compression state | Enabled and disabled | Mode drift after format | Mac | P/S | [order] [compression] | [#18] |
| 8.1.3.immutable | M | Remember both originals | Set labels only at format | Append preserves label bytes | Rewrite label for a rename | All | G/G | - | [#14] |
| 8.1.3.future | R | Handle unknown root children safely | Never add private XML tags | Harmless extra child | Unknown tag overrides UUID | All | G/G | - | [#17] |
| 9.1.frame | M | Check both bounding marks, no trailing bytes | Finish each index as its own construct | Multiblock index | Missing final mark | All | P/P | [stream] [damage] | [#13] |
| 9.2.type | M | Distinguish Full from Incremental roots, require Full on IP | Close DP with Full on clean unmount | Intermediate DP delta | Incremental on IP | All | P/P | [stream] [malformed] | [#13] |
| 9.2.xml | M | Require declared XML 1.0, UTF-8 NFC and a single root directory | Emit preface and root tree | Escaped Unicode | DTD, wrong encoding or repeated root | All | P/P | [identity] [malformed] | [#17] |
| 9.2.1.full | I | Read Full preface example structure | Generate independent fixture with policy | Policy present | Missing root | All | G/G | - | [#17] |
| 9.2.2.incremental | I | Read incremental preface | Construct delta with both locators when required | Second delta | Policy in delta | All | G/G | - | [#13] |
| 9.2.3.header | M | Check version, creator, matching UUID, generation, update time and location | Populate every header field | Valid generation one | Foreign UUID or wrong position | All | P/P | [identity] [alter] | [#13] |
| 9.2.3.version | M | Interpret label as index version floor | Allow published upgrades without downgrade | Earlier label and later index | Index below label or prior index version | All | G/G | - | [#17] |
| 9.2.3.uid | M | Check maximum assigned UID and special exhaustion sentinel 0 | Allocate unique IDs, search for free values on exhaustion | Root 1, high-water 7 | Reused ID or wrap to zero | All | P/P | [order] [alter] | [#17] |
| 9.2.3.policy | M | Require allowpolicyupdate only on Full | Emit boolean on every Full | Full with no placement policy | Absent flag or flag on delta | All | P/P | [pair] | [#17] |
| 9.2.4.comment | O | Read at most one comment up to 64 KiB | Allow replacement or removal per generation | 65536 UTF-8 bytes | Extra byte or duplicate field | All | G/G | - | [#17] |
| 9.2.4.full | C | Require previousgenerationlocation when a Full predecessor exists and on deltas | Omit for absent predecessor | DP Full before delta | Pointer to wrong partition | All | P/P | [pair] [alter] | [#13] |
| 9.2.4.delta | C | Resolve previousincrementallocation to newest delta since latest Full | Omit if no intervening delta | Second delta references first | Carry stale link past Full | All | G/G | - | [#13] |
| 9.2.4.options | O | Parse placement and advisory lock independently | Keep policy out of deltas, omit implicit unlocked if desired | No lock means unlocked | Unknown lock silently treated as unlocked | All | G/G | - | [#18] |
| 9.2.5.tree | I | Read Full example body | Generate nested tree in canonical subset | Directory with child | No contents container | All | P/P | [order] [invalid] | [#17] |
| 9.2.6.root | M | Root UID 1 and root name as volume name | Separate human name from serial | Different name and serial | Second root or wrong UID | All | P/P | [identity] | [#17] |
| 9.2.6.folder | M | Check unique UID, name, contents and child types | Include empty directories and all five timestamps | Empty nested folder | Missing contents | All | P/P | [order] [invalid] | [#17] |
| 9.2.6.times | M | Distinguish creation, metadata, children, access and backup times | Default never-backed-up time to creation | Child change without access update | Use change time for every field | All | P/P | [order] | [#17] |
| 9.2.6.readonly | M | Interpret readonly as a directory modification constraint | Guard add, remove and xattr change | Read child under readonly parent | Insert into readonly directory | All | G/G | - | [#17] |
| 9.2.7.dirattrs | O | Allow one extendedattributes container per directory | Retain nested attributes on update | Empty container | Two containers | All | G/G | - | [#17] |
| 9.2.8.file | M | Require unique UID ≥2, name, byte length, five times and readonly | Use 64-bit IDs, no object may share root ID | Zero-byte ordinary file | Duplicate file UID | All | P/P | [order] [alter] | [#17] |
| 9.2.8.times | M | Distinguish file content and status times | Carry source metadata, use creation time for absent backup | Distinct access and modification times | Erase unchanged time during append | All | P/P | [order] | [#17] |
| 9.2.8.readonly | M | Respect file protection, ignoring it for symlinks | Deny prohibited modification | Read protected file | Overwrite protected file | All | G/G | - | [#17] |
| 9.2.9.extent | C | Distinguish absent list, explicit list and symlink | Use one extentinfo at most | File with a short last record | Both extentinfo and symlink | All | P/P | [order] [alter] | [#17] |
| 9.2.9.open | C | Warn about incomplete open files, absence gives no assurance | For 2.4+ mark every file open at index time | Marked checkpoint | Omitted true flag for open file | All | G/G | - | [#17] |
| 9.2.9.link | O | Represent absolute or relative slash paths as data, never auto-follow | Emit target length and no extents | Contained relative link | External target executed or malformed length | All | G/G | - | [#17] |
| 9.2.9.fileattrs | O | Allow one attribute container for a file | Preserve attributes across replacement decisions | Two distinct keys | Repeated container | All | G/G | - | [#17] |
| 9.2.10.attrs | C | Require unique keys and one value per key, text default | Encode typed pairs using §7.3 | Empty value, omitted type | Duplicate key after decoding | All | G/G | - | [#17] |
| 9.2.10.reserved | M | Recognize reserved ltfs prefix without regard to case | Use only defined namespaces and meanings | Documented vendor key | Invent mixed-case private LTFS key | All | G/G | - | [#17] |

## [Index changes and policy](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=51)

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 9.2.11.new | C | Apply complete object requirements to newly inserted entries | If producing deltas include all required metadata | New file and new empty directory | Missing length on new file | All | G/G | - | [#13] |
| 9.2.11.modify | C | Merge by name and UID, retaining omitted unchanged values | Include both identifiers and all changes | Single changed timestamp | Omit UID or applied change | All | G/G | - | [#13] |
| 9.2.11.lists | C | Replace complete changed extent and attribute lists | Serialize whole replacement lists | Replace two attributes with one | Merge removed keys back in | All | G/G | - | [#13] |
| 9.2.11.delete | C | Process name plus deleted only, including implicit descendant removal | Record each deletion unless ancestor removed | Delete subtree | Tombstone with UID or in a Full | All | G/G | - | [#13] |
| 9.2.11.move | C | Apply old-name removal and insertion preserving object identity | Include entire moved subtree | Rename parent with grandchild | Drop a descendant | All | G/G | - | [#14] |
| 9.2.12.example | I | Replay a synthetic delta body | Build independent changed directory fixture | Add and remove siblings | Unresolved parent | All | G/G | - | [#13] |
| 9.2.13.process | M | For 2.5+ recognize and process deltas even with Full-only writer | Delta production optional, always end cleanly with Full | Rebuild state at intermediate delta | Use delta alone as complete tree | All | G/P | [stream] | [#13] |
| 9.2.13.interval | R | Bound replay effort | Offer configurable number of deltas between Full checkpoints | Interval 0 and 5 | Unbounded replay | All | G/G | - | [#14] |
| 9.2.13.future | C | Handle unknown index, directory and file children safely | Preserve existing unknown children across generations, invent none | Opaque benign nested extension | Drop it or execute content | All | G/G | - | [#17] |
| 9.2.14.criteria | O | Parse one policy with one criteria set, one nonnegative size and optional patterns | Serialize only in Full | Multiple names | Empty policy or repeated size | All | G/G | - | [#17] |
| 9.2.15.active | C | Identify effective flag and policy from latest Full | Consult prior value before any change | Delta after frozen policy | Read an obsolete flag | All | G/G | - | [#14] |
| 9.2.16.mutable | C | Recognize unlocked policy | Retain, replace, remove or freeze in next Full | Set then unset permission | Alter via incremental metadata | All | G/G | - | [#14] |
| 9.2.17.fixed | C | Respect unset permission even with absent policy | Keep flag unset and preserve exact criteria or absence | Repeat frozen policy | Enable changes or add policy | All | G/G | - | [#14] |
| 9.2.18.placement | C | Do not invalidate older placements using current rules | DP always available, absent policy permits IP too | Existing IP file exceeds new limit | Retroactive rejection | All | G/G | - | [#17] |
| 9.2.18.match | C | Evaluate strictly smaller size and any matching pattern for new IP placement | Honor frozen policy or leave volume unchanged, mutable policy permits override | Matching size limit minus one | Equal size, zero limit or no matching pattern under freeze | All | G/G | - | [#14] |
| 9.2.19.lock | M | From 2.3 honor advisory protection, recommend read-only mount | Locked permits lock changes only, permanent denies ordinary updates | Lock, unlock and permanent transitions | Clear permanent by ordinary edit | All | G/G | - | [#18] |

## [Auxiliary memory and protection](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=57)

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 10.scope | C | Allow inspection without relying on auxiliary memory | Populate mandatory fields where supported, prioritize them over optional data | Unreadable memory, intact indexes | Declare tape empty from missing MAM | All | G/G | - | [#18] |
| 10.1.change | C | Track single medium-wide VCR including mount, format, overwrite and post-query changes | Use device value after actual data flush | VCR advances on first write following VCR read | Mix values from separate loads | All | G/G | - | [#18] |
| 10.1.sentinel | C | Treat all-zero as unknown or unused and all-ones as overflow | Skip shortcut when value invalid | Valid non-repeating VCR | Authorize formatting from zero | All | G/G | - | [#18] |
| 10.2.record | O | Check VCR length and bytes, 8-byte generation and nonzero block, 2-byte client length | One VCI per participating partition, big-endian fields | Two unequal locations | Zero block, overflow or truncated client | All | G/G | - | [#18] |
| 10.3.client | C | Check 43-byte ACSI prefix and UUID in context | Write LTFS plus NUL, UUID plus NUL, version byte 1 | Current header with matched identity | Legacy, mismatched or truncated prefix trusted | All | G/G | - | [#18] |
| 10.3.refresh | R | Compare each cached generation and address with the relevant index | Flush index, sample VCR before more writes, refresh all complete sides | IP complete, DP still open | Advertise unfinished DP as complete | All | G/G | - | [#18] |
| 10.3.select | C | Use latest generation shortcut only with all VCRs fresh, otherwise examine both ends | Invalidate stale observations after any change | Both current with different generations | Only one current or swapped cartridge | All | G/G | - | [#18] |
| 10.4.host | C | Use physical partition 0 regardless of IP role, tolerate absent fields | At format set mandatory Table 19 entries before optional ones | IP on physical 1, host fields on 0 | Route host fields to physical 1 | Mac | G/S | [transport] | [#18] |
| 10.4.1.vendor | C | Check 0800h as 8 ASCII bytes | Use creator vendor, leftmost eight or space pad | Long vendor truncated | Wrong length | Mac | G/S | [transport] | [#18] |
| 10.4.2.application | C | Treat 0801h only as identification hint | 32 ASCII bytes, LTFS followed by space, optional product, pad | Identifiable prefix | Mount from prefix alone | Mac | S/S | [transport] | [#18] |
| 10.4.3.release | C | Check 0802h against formatter version | 8 ASCII bytes, left align and space pad | Short release string | Confuse product and schema | Mac | G/S | [transport] | [#18] |
| 10.4.4.charset | O | Read 0805h byte, absent means ASCII | Prefer 81h for UTF-8 | Declared UTF-8 name | Assume UTF-8 with no marker | All | G/G | - | [#18] |
| 10.4.5.text | O | Compare 0803h with root name allowing character-safe truncation | Left align in 160 bytes, NUL terminate, sync when name VEA changes | Name near multibyte boundary | Split character or stale rename | All | G/G | - | [#18] |
| 10.4.6.barcode | O | Keep 0806h distinct from VOLSER | Match physical barcode if present in 32 padded ASCII bytes | Eight-character sticker | Overwrite VOL1 during edit | All | G/G | - | [#18] |
| 10.4.7.pool | O | Interpret 0808h with F.4 | Use 160-byte text representation | Pool name and extra info | Drop existing suffix | All | G/G | - | [#18] |
| 10.4.8.format | C | Distinguish 080Bh and migration history from product version | 16 padded ASCII bytes matching label at format, track migration | 2.5.0 plus spaces | Write specification revision as XML version | Mac | G/S | [transport] | [#18] |
| 10.4.9.medium | O | Compare 0820h with label and index volume UUID | 36 UUID bytes without terminator | Matching UUID | Trailing NUL or unrelated UUID | All | G/G | - | [#18] |
| 10.4.10.poolid | O | Compare 0821h with pool UUID when present | Write 36 UUID bytes per F.4 | Pool and volume have different identities | Substitute medium identifier | All | G/G | - | [#18] |
| 10.4.11.example | I | Read synthetic mixture of optional and mandatory entries | Verify lengths, padding and omissions | Mandatory entries alone | Silently shift fields after short text | All | G/G | - | [#18] |
| 10.5.initial | C | Check 1623h on IP, distinguish absent from active protection | Initialize one unlocked byte on format | New medium with unlocked value | Nonzero lock before destructive operation | Mac | S/S | [transport] [lock] | [#18] |
| 10.5.authority | M | Prefer index lock if memory absent or stale, except permanent write error | Respect states 0, 1, 3 and synchronize permitted changes | Locked index and absent MAM | Override lock using stale memory | All | G/G | - | [#18] |
| 10.5.error | C | Handle deprecated 2 and partition errors 4 or 5, require recovery or highest-generation read-only access | No ordinary writes, reset only after proven recovery | DP error with alternate IP Full | Trust compromised index and resume writing | All | G/G | - | [#18] |

## [Normative Annexes A, B and C](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=64)

Individual reserved attributes are optional. If implemented, their names and semantics are binding. Explicitly invoking a virtual control is a separate action from parsing an untrusted index.

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A.label | M | Check versioned label schema separately from semantic pair checks | Validate emitted labels independently | Legal reordered all-group | Missing role, duplicate child or invalid minimum | All | G/G | - | [#17] |
| B.1.full | M | Validate Full schema, cardinality, name attributes, integer constraints and choice of data or link | Check outputs against applicable published schema | Independent Full tree | Zero bytecount, both alternatives or tombstone | All | G/G | - | [#17] |
| B.2.incremental | M | Validate delta schema plus state-dependent completeness | Optional writer validates each emitted delta | Changed file with omitted unchanged values | Missing required Full backlink or illegal policy | All | G/G | - | [#13] |
| C.namespace | C | Distinguish ordinary attributes, virtual controls, registered vendor, permissions, hash and pool families | Scope vendor data to vendor.X.Y, avoid reserved collisions | Synthetic vendor field | Treat a stored key as an executable control | All | G/G | - | [#17] |
| C.1.software | O | Report running product, vendor, version and supported specification | Keep these independent of historical formatter data | Different reader version | Substitute formatter identity | All | G/- | - | [#17] |
| C.2.encryption | O | Expose method and true, false or unknown state | Avoid persisting live drive state as file metadata | Unavailable method | Map unknown to off | All | G/- | - | [#17] |
| C.2.dump | O | Never execute a control during passive parsing | If supported, explicit write requests a diagnostic dump | Mock controlled invocation | Dump triggered by index contents | All | G/G | - | [#17] |
| C.3.object | O | Project five object times and UID | Keep projection consistent with index | Directory timestamps | Confuse access and backup | All | G/G | - | [#17] |
| C.3.location | O | Report first extent partition and start, segment offset per F.1 | Keep locations consistent with rewritten extents | Two ranges and a segment | Use last physical extent | All | G/G | - | [#17] |
| C.4.commit | O | Read latest index comment | Explicit commit writes recoverable index with message even if unchanged | Message-only change | Skip unchanged commit | All | G/G | - | [#14] |
| C.4.sync | O | Explicit sync read triggers flush when supported | Write has same effect, unchanged state may avoid new index | Changed and unchanged flushes | Claim clean unmount from sync alone | All | G/G | - | [#14] |
| C.4.index | O | Project index version, creator, type, generation and time | Refresh after commit | Changed writer in latest delta | Report immutable label instead | All | G/G | - | [#13] |
| C.4.pointers | O | Expose current location, prior Full and incremental pointer plus count | Reset delta count and use z:0 sentinel with no delta | Full after two deltas | Treat sentinel as seek address | All | G/G | - | [#13] |
| C.4.label | O | Project label creator and version, roles, size, compression and format time | Keep format-time fields stable | Swapped physical roles | Conflate label and latest index times | All | G/G | - | [#17] |
| C.4.policy | O | Expose update flag, policy presence and maximum size | Derive from effective Full | Absent versus zero limit | Report both as same policy | All | G/G | - | [#17] |
| C.4.identity | O | Read name, serial, UUID, barcode and formatter vendor, product version and format version | Update MAM on barcode change, keep serial fixed | Replace sticker only | Modify VOL1 or UUID | All | G/G | - | [#18] |
| C.4.protection | O | Combine advisory, physical, permanent, persistent and partition error flags | Honor immutable bits, mutually exclusive locks and device capabilities | Error implies locked, reserved bits clear | Clear write error by attribute edit | All | G/G | - | [#18] |
| C.5.capacity | O | Distinguish total and available MiB for each partition | Keep live values separate from stored file attributes | Four distinct capacity values | Treat IP available as DP total | All | G/- | - | [#17] |
| C.5.usage | O | Report beginning and middle passes, loads, datasets read and written | Retain unavailable sentinel where specified | Unavailable versus zero usage | Assume unknown means unused | All | G/- | - | [#17] |
| C.5.bytes | O | Report rounded-up compressed read and write counts including marks | Respect field units and unavailable state | Fractional unit with marks | Substitute uncompressed payload | All | G/- | - | [#17] |
| C.5.health | O | Preserve efficiency scale, encryption status and 64-bit alert flags | Keep distinct unknown representations | Efficiency zero and missing counter | Truncate top alert bit | All | G/- | - | [#17] |
| C.5.errors | O | Distinguish permanent, recovered and prior-load permanent errors in each direction | Keep unavailable distinct from zero | Different read and write histories | Reuse prior-load value as lifetime | All | G/- | - | [#17] |

## [Normative Annex F · Optional interoperability profiles](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=84)

Annex F is normative. Selecting a profile is optional. Apply its conditional rules and distinguish recommendations from requirements within that profile.

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| F.1.span | O | Reconstruct a multi-volume file without host-specific paths | Split with consistent metadata | Three volumes in reverse arrival order | Missing middle volume reported complete | All | G/G | - | [#17] |
| F.1.1.naming | C | Recognize exact -LTFSsegN suffix with other spanning evidence | Number from 1 by increasing offset | Parts 1, 2 and 3 | Start at zero or duplicate number | All | G/G | - | [#17] |
| F.1.2.path | C | Require corresponding paths across cartridges | Keep parent directory unchanged | Same path on two volumes | Different parent | All | G/G | - | [#17] |
| F.1.3.neighbors | C | Resolve adjacent-volume symbolic references as metadata only | Include previous and next where applicable, others optional | Middle segment with both neighbors | Wrong volume or cycle | All | G/G | - | [#17] |
| F.1.4.offset | C | Validate decimal spannedFileOffset and continuity | Record on each segment only | Starts 0, 40 and 90 | Gap, overlap or ordinary file with offset | All | G/G | - | [#17] |
| F.1.5.operations | R | Interpret segment attributes at their recording time | Exercise tail append and truncation, rename and random overwrite optional | Truncate then append | Corrupt earlier segments | All | G/G | - | [#14] |
| F.1.6.examples | I | Cover three example topologies with original paths | Generate independent segment graphs | End segments and interior links | Misordered neighbor set | All | G/G | - | [#17] |
| F.2.permissions | O | Separate retaining native metadata from enforcing it | One entry per permission type, independent opt-in policies | Two platform ACL types | Duplicate type or automatic privilege grant | All | G/G | - | [#17] |
| F.2.1.unix | C | Parse decimal user and group with octal mode | Retain Unix fields without mapping unrelated identities | Mode 0640 | Non-octal digit | All | G/G | - | [#17] |
| F.2.2.posix | C | Parse POSIX ACL entries, optional defaults and flags | Round-trip named users, groups, masks and other | Default group and mask | Invalid permission triple | All | G/G | - | [#17] |
| F.2.3.nfs | C | Read NFSv4 type, flags, mask and mixed-case principal | Preserve ACE order and unsigned hex fields | Ordered allow and deny | 32-bit overflow | All | G/G | - | [#17] |
| F.2.4.ntfs | C | Parse NTFS owner and group SIDs and typed ACEs | Preserve SID strings and masks | Two ordered ACEs | Missing group or invalid mask | All | G/G | - | [#17] |
| F.3.scope | O | Treat hash checking as an optional service | Keep standardized xattrs distinct from archive manifest digests | No stored hash | Assume independent digests from manifest alone | All | G/G | - | [#17] |
| F.3.1.types | C | Recognize crc32sum, md5sum, sha1sum, sha256sum and sha512sum | One per type on ordinary files only | Two distinct hash types | Duplicate algorithm, directory or link hash | All | G/G | - | [#17] |
| F.3.2.hex | C | Validate UTF-8 hex length per algorithm | Emit 8, 32, 40, 64 or 128 digits respectively | 64-digit SHA-256 | Nonhex or odd length | All | G/G | - | [#17] |
| F.4.identity | O | Group by pool UUID over mutable names | Preserve identity across rename | Renamed pool | Merge distinct UUIDs sharing a name | All | G/G | - | [#17] |
| F.4.1.root | O | Read optional mediaPool.name and mediaPool.uuid on root | Retain either or both consistently | Root with UUID only | Use child attribute as membership | All | G/G | - | [#17] |
| F.4.1.1.mirror | C | Compare memory name and UUID against root | Sync name and preserve additional information on rename | Multibyte truncation and stable UUID | Silently replace pool identity | All | G/G | - | [#18] |
| F.4.1.1.extra | C | Read bracketed terminal extra data before NUL | Use additionalInfo in MAM only, reserve brackets, trim name at character boundary | Extra data without name | Embedded brackets or extra data in index | All | G/G | - | [#18] |

## [Informative annexes and project acceptance tests](https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf#page=78)

| Key | Rule | Read target | Write target | Positive fixture | Counterexample | OS | R/W | Evidence | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| D.volume | I | Inspect independently generated simple complete volume | Generate minimal pair | Two complete partitions | One unclosed side | All | P/P | [pair] [damage] | [#16] |
| E.full | I | Explore richer example combinations | Generate independent tree with sparse, link and attribute cases | Mixed object types | Conflate zero length and sparse | All | G/G | - | [#17] |
| G.charset | I | Compare historical and current character tables | Use prescribed representation per version | Encoded colon and literal percent | Double decoding | All | G/G | - | [#17] |
| H.1.purpose | I | Distinguish intermediate changes and complete snapshots | Bound checkpoint cost | Small change after Full | Assume delta is whole volume | All | G/G | - | [#13] |
| H.2.legacy | I | Evaluate older reader behavior after interruption | Leave a clean Full for exchange | Clean close after deltas | Discard newer recoverable changes | All | G/G | - | [#13] |
| H.3.walk | I | Traverse both pointer families | Construct valid intertwined chain | Full to delta to Full | Loop across types | All | G/G | - | [#13] |
| H.4.ancestors | I | Navigate via unchanged parent shells | Carry enough ancestor context | Deeply nested edit | Detached change | All | G/G | - | [#13] |
| H.5.replay | I | Replay in chronological order from a complete base | Compare result against independently built Full | Repeated edits to same file | Reverse order changes final bytes | All | G/G | - | [#13] |
| H.6.misc | I | Exercise equivalent state after mixed changes | Document alternate legal representations | Equivalent replay outcomes | Mistake XML order for state | All | G/G | - | [#13] |
| I.sources | I | Track bibliography independently from normative references | Keep protocol inputs in provenance register | Edition explicitly recorded | Use implementation source as specification | All | -/- | - | [#16] |
| 2.2.baseline | T | Record scope of previous release | Separate current direct profile from generic LTFS | Read current direct profile | Accept mixed trial identifiers in baseline profile | All | P/P | [producer] [legacy] | [#16] |
| 2.2.actions | T | Compare command schemas and refusal results | Route UI, CLI and MCP through one authorization model | Same offline command on all surfaces | Hidden direct write or parameter drift | All | P/P | [parity] | [#16] |
| 2.2.ordinary | T | Read without TapeCraft wrapper, local catalog or creator match | Create a directly browsable ordinary tree | Independent empty folder and Unicode file | Require private manifest | All | G/G | - | [#17] |
| 5.4.append | T | Check original UUID, generation and retained extents | Separate append approval, no route to initial format | Three dated folders | UUID substitution or path collision | All | G/G | - | [#14] |
| 9.2.edits | T | Restore current and earlier trees separately | Create, append, rename, replace and logically delete | Recover old bytes after rename | Claim physical erasure after deletion | All | G/G | - | [#17] |
| 10.interrupt | T | Find last provably consistent state at every update boundary | Offer separately authorized recovery, no automatic repair | Failure after data flush | Blank retry or repair on read | All | G/G | - | [#18] |
| 2.2.physical | T | Confirm Windows and Linux paths independently | Keep each transport disabled pending qualification | Read-only reload per OS | Treat adapter discovery as tape proof | Lab | U/U | - | [#10] |
| 2.2.weekly | T | Independently verify first and last weeks after protected reload | Separate authorized disposable media and separate loads | Three writes, fresh catalog | Compare only cached bytes | Lab | U/U | - | [#15] |
| 2.2.exchange | T | Import another writer’s tape and verify external digests | Independent reader mounts TapeCraft tree after reload | Reverse roles and alternate writers | Report same-load self-read as interchange | Lab | U/U | - | [#19] |

## Evidence inventory

These links identify test functions and implementation sites in the workspace. P indicates relevant coverage of the baseline subset only. For example, an empty index checks the initial numbering convention but exercises no later generations. A successful round trip of canonical XML cannot demonstrate XSD validation. The transport sites are code review pointers without physical test credit. Run the linked tests again on the candidate build and record actual platform results in the handoff.

- [producer] `writer_uses_package_version_and_rejects_pre_release_layouts`
- [pair] `empty_partitions_have_two_consecutive_marks_before_their_indexes`
- [order] `physical_file_order_survives_tree_order_and_short_final_records`
- [large] `multiblock_index_preserves_files_beyond_the_preview`
- [identity] `separates_ascii_id_from_utf8_display_name_and_volume_uuid`
- [names] `validates_data_ids_and_portable_names_in_bytes_without_renaming`
- [alter] `rejects_partial_or_changed_layouts_including_another_valid_label`
- [unsafe] `rejects_unsafe_paths_collisions_invalid_values_and_overflow`
- [invalid] `rejects_incomplete_ambiguous_or_unsupported_entries`
- [malformed] `rejects_malformed_documents_and_limits_even_ignored_metadata`
- [stream] `index_stops_before_payload_and_readback_consumes_all_records`
- [damage] `bad_mark_manifest_payload_or_second_index_aborts_without_leaving_a_restore`
- [legacy] `pre_release_stream_is_rejected_before_taking_payloads`
- [records] `streams_exact_records_and_restores_empty_files_and_directories`
- [parity] `desktop_registry_cli_and_mcp_agree_on_every_operation`
- [transport] `mam_metadata`
- [compression] `set_compression`
- [lock] `unlocked`

## Qualification record to attach before advancing coverage

For each fixture key record the revision, operating system, tool versions, direction, expected result, actual result and a sanitized test link. For physical runs add controller, drive and media classes, write protection, load history and independent file digests. Keep device identifiers and raw artifacts private. Track an unsupported peer feature separately from a failed TapeCraft case. Use independent implementations only as black boxes under [#19]. The table does not grant authorization for any device operation.

[spec]: https://www.snia.org/sites/default/files/technical-work/ltfs/release/SNIA-LTFS-Format-2-5-1-Standard.pdf
[#10]: https://github.com/Maierhofer-Technology/TapeCraft/issues/10
[#13]: https://github.com/Maierhofer-Technology/TapeCraft/issues/13
[#14]: https://github.com/Maierhofer-Technology/TapeCraft/issues/14
[#15]: https://github.com/Maierhofer-Technology/TapeCraft/issues/15
[#16]: https://github.com/Maierhofer-Technology/TapeCraft/issues/16
[#17]: https://github.com/Maierhofer-Technology/TapeCraft/issues/17
[#18]: https://github.com/Maierhofer-Technology/TapeCraft/issues/18
[#19]: https://github.com/Maierhofer-Technology/TapeCraft/issues/19
[producer]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[pair]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[order]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[large]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[identity]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[names]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[alter]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[unsafe]: ../crates/tapecraft-ltfs/src/layout_tests.rs
[invalid]: ../crates/tapecraft-ltfs/src/lib.rs
[malformed]: ../crates/tapecraft-ltfs/src/lib.rs
[stream]: ../crates/tapecraft-core/src/tape/session.rs
[damage]: ../crates/tapecraft-core/src/tape/session.rs
[legacy]: ../crates/tapecraft-core/src/tape/session.rs
[records]: ../crates/tapecraft-archive/src/tape.rs
[parity]: ../crates/tapecraft/tests/parity.rs
[transport]: ../crates/tapecraft-scsi/native/transport.c
[compression]: ../crates/tapecraft-scsi/native/transport.c
[lock]: ../crates/tapecraft-scsi/native/transport.c
