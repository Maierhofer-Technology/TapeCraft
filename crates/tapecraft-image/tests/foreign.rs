//! An independent synthetic example, not a capture or third-party certification.
//! SNIA LTFS 2.5.1 §§5–9 and F.3. No TapeCraft encoding helpers are used.

use std::{fs, path::Path};
use tapecraft_image::{browse, restore};
use tempfile::tempdir;

const UUID: &str = "cd0528ec-5f88-487e-a16b-d478d9f48881";
const NAME: &str = "50% & more.bin";
const CONTENT: &[u8] = b"\0\0ABCD\0\0\0XYZ\0\0";
const CREATOR: &str = "Example Laboratory 8.6 - UNIX - specimen";
const DATE: &str = "2024-06-07T08:09:10.123456789Z";

// Standard SIMH framing. Zero denotes a single mark. The odd-record pad is
// outside the announced data length and must never leak into a restored file.
fn frame(tape: &mut Vec<u8>, bytes: &[u8]) {
    let count = u32::try_from(bytes.len()).unwrap().to_le_bytes();
    tape.extend(count);
    if !bytes.is_empty() {
        tape.extend(bytes);
        if bytes.len() % 2 == 1 {
            tape.push(0);
        }
        tape.extend(count);
    }
}

fn label(part: char) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ltfslabel version="2.5.0">
  <blocksize>4096</blocksize>
  <compression>0</compression>
  <location><partition>{part}</partition></location>
  <creator>{CREATOR}</creator>
  <volumeuuid>{UUID}</volumeuuid>
  <formattime>{DATE}</formattime>
  <partitions><data>m</data><index>k</index></partitions>
</ltfslabel>"#
    )
}

fn full(part: char) -> String {
    // The DP index begins at m:7. The IP has one data record at k:4,
    // a file mark at k:5 and its index at k:6. No placement policy.
    let (block, previous) = match part {
        'k' => (
            6,
            "<previousgenerationlocation><partition>m</partition><startblock>7</startblock></previousgenerationlocation>",
        ),
        'm' => (7, ""),
        _ => unreachable!(),
    };
    let times = format!(
        r#"<creationtime>{DATE}</creationtime><changetime>{DATE}</changetime>
        <modifytime>{DATE}</modifytime><accesstime>{DATE}</accesstime>
        <backuptime>{DATE}</backuptime>"#
    );
    // Extents intentionally appear in reverse file-offset order. Digest
    // computed separately with shasum -a 256 on the literal CONTENT above.
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ltfsindex version="2.5.0">
  <creator>{CREATOR}</creator><volumeuuid>{UUID}</volumeuuid>
  <generationnumber>1</generationnumber><updatetime>{DATE}</updatetime>
  <location><partition>{part}</partition><startblock>{block}</startblock></location>
  {previous}
  <allowpolicyupdate>0</allowpolicyupdate><highestfileuid>42</highestfileuid>
  <directory>
    <fileuid>1</fileuid><name>Test &amp; Archive</name>
    {times}<readonly>false</readonly>
    <contents>
      <file>
        <fileuid>42</fileuid>
        <name percentencoded="1">50%25 &amp; more.bin</name>
        <length>14</length>
        {times}<readonly>1</readonly>
        <extendedattributes><xattr>
          <key>ltfs.hash.sha256sum</key>
          <value>bfbb9c146bfdd7f59db567623a8c9b5f7ffba5dc826c0f5e18167432337eb48e</value>
        </xattr></extendedattributes>
        <extentinfo>
          <extent><partition>k</partition><startblock>4</startblock>
            <byteoffset>2</byteoffset><bytecount>3</bytecount><fileoffset>9</fileoffset></extent>
          <extent><partition>m</partition><startblock>4</startblock>
            <byteoffset>4094</byteoffset><bytecount>4</bytecount><fileoffset>2</fileoffset></extent>
        </extentinfo>
      </file>
    </contents>
  </directory>
</ltfsindex>"#
    )
}

fn partition(part: char, xml: &str) -> Vec<u8> {
    let mut tape = Vec::new();
    let vol1 = format!(
        "VOL1LAB123L             LTFS         {:<14}{:28}4",
        "OPEN STUDY", ""
    );
    assert_eq!(vol1.len(), 80);
    frame(&mut tape, vol1.as_bytes());
    frame(&mut tape, &[]);
    frame(&mut tape, label(part).as_bytes());
    frame(&mut tape, &[]);
    if part == 'm' {
        let mut first = [0xaa; 4096];
        first[4094..].copy_from_slice(b"AB");
        frame(&mut tape, &first);
        frame(&mut tape, b"CD!");
    } else {
        frame(&mut tape, b"__XYZ__");
    }
    assert!(xml.len() <= 4096);
    frame(&mut tape, &[]);
    frame(&mut tape, xml.as_bytes());
    frame(&mut tape, &[]);
    tape.extend([0xff; 4]);
    tape
}

fn pair(root: &Path, ip: &[u8], dp: &[u8]) {
    fs::create_dir(root).unwrap();
    fs::write(root.join("index.tap"), ip).unwrap();
    fs::write(root.join("data.tap"), dp).unwrap();
}

#[test]
fn restores_sparse_ranges_across_both_partitions_and_a_short_record() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("source");
    let out = temp.path().join("restored");
    pair(
        &root,
        &partition('k', &full('k')),
        &partition('m', &full('m')),
    );
    let info = browse(&root, None, "", 1).unwrap();
    assert_eq!(info["consistent"], true);
    assert_eq!(info["volume_id"], "LAB123");
    assert_eq!(info["volume_name"], "Test & Archive");
    assert_eq!(info["creator"], CREATOR);
    assert_eq!(info["index_partition"], "k");
    assert_eq!(info["data_partition"], "m");
    assert_eq!(info["block_bytes"], 4096);
    assert_eq!(info["preview"][0]["path"], NAME);
    assert_eq!(info["preview"][0]["extents"], 2);
    let restored = restore(&root, Some(1), NAME, &out).unwrap();
    assert_eq!(restored["verified_index_hashes"], 1);
    assert_eq!(restored["restored_bytes"], CONTENT.len());
    assert_eq!(fs::read(out.join(NAME)).unwrap(), CONTENT);
    assert_eq!(fs::read_dir(out).unwrap().count(), 1);
}

#[test]
fn refuses_invalid_ranges_in_both_copies_before_creating_output() {
    for (from, to) in [
        ("<byteoffset>2", "<byteoffset>7"), // past the index-partition short record
        ("<bytecount>4", "<bytecount>6"),   // beyond the three-byte final DP record
        ("<fileoffset>9", "<fileoffset>5"), // logical overlap
        ("<fileoffset>9", "<fileoffset>12"), // past EOF
        ("<startblock>4", "<startblock>5"), // file mark on IP
        (
            "<partition>k</partition><startblock>4",
            "<partition>x</partition><startblock>4",
        ),
    ] {
        let temp = tempdir().unwrap();
        let root = temp.path().join("source");
        let out = temp.path().join("restored");
        let changed = |part| {
            let xml = full(part);
            assert!(xml.contains(from));
            partition(part, &xml.replace(from, to))
        };
        pair(&root, &changed('k'), &changed('m'));
        assert!(browse(&root, None, "", 1).is_err(), "{to}");
        assert!(restore(&root, None, "", &out).is_err(), "{to}");
        assert!(!out.exists());
    }
}

#[test]
fn rejects_broken_framing_pointers_and_unrelated_index_copies() {
    let dp = partition('m', &full('m'));
    let mut broken = partition('k', &full('k'));
    broken[84] ^= 1; // VOL1 trailing length
    for ip in [
        broken,
        partition('k', &full('k').replace("<startblock>6", "<startblock>9")),
        partition('k', &full('k').replace("<startblock>7", "<startblock>6")),
        partition(
            'k',
            &full('k').replace(UUID, "416c5408-cc3e-4672-a776-9f522f05179b"),
        ),
        partition('k', &full('k').replace("more.bin", "other.bin")),
    ] {
        let temp = tempdir().unwrap();
        let root = temp.path().join("source");
        pair(&root, &ip, &dp);
        assert!(browse(&root, None, "", 1).is_err());
    }
}

#[test]
fn changed_payload_fails_the_stored_digest_and_rolls_back() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("source");
    let out = temp.path().join("restored");
    let mut ip = partition('k', &full('k'));
    let start = ip.windows(7).position(|s| s == b"__XYZ__").unwrap();
    ip[start + 3] ^= 1;
    pair(&root, &ip, &partition('m', &full('m')));
    assert!(restore(&root, None, NAME, &out).is_err());
    assert!(!out.exists());
}
