//! A single canonical generation on two fresh partitions. SNIA LTFS 2.5.1
//! §§5–9 and annexes A/B. The label and Full Index schema versions are 2.5.0.
//! Nothing here formats media, negotiates compression or updates MAM.

use super::{MAX_INDEX_BYTES, MAX_PATH, Scan, scanner};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use unicode_normalization::is_nfc;
use xml::escape::escape_str_pcdata;

pub const BLOCK: usize = 524_288;
const CREATOR: &str = concat!(
    "Maierhofer TapeCraft ",
    env!("CARGO_PKG_VERSION"),
    " - macOS - tapecraft"
);
// Preserve the writer's exact identity when rebuilding both indexes for
// verification. Only explicitly compatible layouts may be read.
const LEGACY_CREATOR: &str = "Maierhofer TapeCraft 0.1.2 - macOS - tapecraft";
const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
const LIMIT: &str = "Initial LTFS layout exceeds the metadata limits.";
const UNKNOWN: &str = "Expected a supported initial TapeCraft LTFS layout.";
// Bounds also keep every generated index within the preview node/depth limits.
const MAX_ITEMS: usize = 50_000;
const MAX_COMPONENTS: usize = 60;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Payload {
    pub path: String,
    pub bytes: u64,
}

/// Both partitions start VOL1, file mark, label, file mark. On b only,
/// follow with file records in payload order (short final records, no padding).
/// Finish each with a separate file mark, index records and one file mark.
/// Complete b before a. Split indexes into BLOCK-sized chunks without padding.
#[derive(Debug, Eq, PartialEq)]
pub struct Plan {
    pub volume_id: String,
    pub volume_name: String,
    pub volume_uuid: String,
    pub timestamp: String,
    pub vol1: Vec<u8>,
    pub label_a: Vec<u8>,
    pub label_b: Vec<u8>,
    pub index_a: Vec<u8>,
    pub index_b: Vec<u8>,
    pub data_blocks: u64,
    /// Drive compression declared in both labels. The transport must enforce it.
    pub compression: bool,
}

/// TapeCraft's portable subset. The six ASCII bytes in VOL1 (§8.1.1) are
/// independent of the human-readable root directory name (§9.2.6).
pub fn validate_volume(volume_id: &str, volume_name: &str) -> Result<(), String> {
    // Excludes cleaning IDs (CLN...) and diagnostic IDs (DG followed by a space).
    if volume_id.len() != 6
        || !volume_id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        || volume_id.starts_with("CLN")
    {
        return Err(
            "Use six uppercase letters A–Z or digits for the volume ID. CLN is reserved.".into(),
        );
    }
    if volume_name.len() > 64 || volume_name.trim() != volume_name || !portable(volume_name) {
        return Err(
            "Use a portable NFC volume name of 1–64 UTF-8 bytes without surrounding spaces.".into(),
        );
    }
    Ok(())
}

/// Supply a fresh volume UUID and UTC format time with nine fractional digits.
/// Use relative NFC paths with explicit parent directories. The root is implicit.
pub fn plan(
    uuid: &str,
    timestamp: &str,
    directories: &[String],
    files: &[Payload],
    compression: bool,
    volume_id: &str,
    volume_name: &str,
) -> Result<Plan, String> {
    render(
        uuid,
        timestamp,
        directories,
        files,
        compression,
        (volume_id, volume_name),
        CREATOR,
    )
}

fn render(
    uuid: &str,
    timestamp: &str,
    directories: &[String],
    files: &[Payload],
    compression: bool,
    (volume_id, volume_name): (&str, &str),
    creator: &str,
) -> Result<Plan, String> {
    validate_volume(volume_id, volume_name)?;
    if !valid_uuid(uuid) || !valid_time(timestamp) {
        return Err("Invalid LTFS UUID or UTC timestamp.".into());
    }
    if directories.len().saturating_add(files.len()) > MAX_ITEMS {
        return Err(LIMIT.into());
    }
    let mut root = Folder {
        uid: 1,
        ..Folder::default()
    };
    let mut budget = MAX_INDEX_BYTES;
    let mut dirs: Vec<_> = directories.iter().map(String::as_str).collect();
    dirs.sort_unstable();
    for (i, path) in dirs.into_iter().enumerate() {
        let (parent, name) = root.insert(path, &mut budget)?;
        parent.dirs.insert(
            name,
            Folder {
                uid: 2 + files.len() + i,
                ..Folder::default()
            },
        );
    }
    let mut total = 0u64;
    let mut data_blocks = 0;
    for (i, file) in files.iter().enumerate() {
        let (parent, name) = root.insert(&file.path, &mut budget)?;
        total = total
            .checked_add(file.bytes)
            .ok_or("LTFS byte count overflow.")?;
        parent.files.push(Record {
            name,
            uid: i + 2,
            bytes: file.bytes,
            start: 4 + data_blocks,
        });
        // Bounded by total/BLOCK + MAX_ITEMS even for u64::MAX total.
        data_blocks += file.bytes.div_ceil(BLOCK as u64);
    }

    // ANSI VOL1 record, §8.1.1 table 16. The owner field is blank.
    let mut vol1 = vec![b' '; 80];
    vol1[..4].copy_from_slice(b"VOL1");
    vol1[4..10].copy_from_slice(volume_id.as_bytes());
    vol1[10] = b'L';
    vol1[24..28].copy_from_slice(b"LTFS");
    vol1[79] = b'4';
    let label = |partition| {
        format!(
            r#"{HEADER}
<ltfslabel version="2.5.0">
<creator>{creator}</creator>
<formattime>{timestamp}</formattime>
<volumeuuid>{uuid}</volumeuuid>
<location><partition>{partition}</partition></location>
<partitions><index>a</index><data>b</data></partitions>
<blocksize>{BLOCK}</blocksize>
<compression>{compression}</compression>
</ltfslabel>"#
        )
        .into_bytes()
    };

    // §5.4. One generation, identical content except for self and back pointers.
    // Block 4 is the first data record or the leading file mark if there is none.
    let b = 5 + data_blocks;
    let mut common = format!(
        "<allowpolicyupdate>true</allowpolicyupdate>
<volumelockstate>unlocked</volumelockstate>
<highestfileuid>{}</highestfileuid>\n",
        1 + directories.len() + files.len()
    );
    let times = format!(
        "<creationtime>{timestamp}</creationtime>
<changetime>{timestamp}</changetime>
<modifytime>{timestamp}</modifytime>
<accesstime>{timestamp}</accesstime>
<backuptime>{timestamp}</backuptime>
<readonly>false</readonly>"
    );
    root.xml(volume_name, &times, &mut common)?;
    let index = |partition, start, back: &str| {
        format!(
            r#"{HEADER}
<ltfsindex version="2.5.0">
<creator>{creator}</creator>
<volumeuuid>{uuid}</volumeuuid>
<generationnumber>1</generationnumber>
<updatetime>{timestamp}</updatetime>
<location><partition>{partition}</partition><startblock>{start}</startblock></location>
{back}{common}</ltfsindex>"#
        )
        .into_bytes()
    };
    let back = format!(
        "<previousgenerationlocation><partition>b</partition><startblock>{b}</startblock></previousgenerationlocation>\n"
    );
    let index_a = index('a', 5, &back);
    if index_a.len() > MAX_INDEX_BYTES {
        return Err(LIMIT.into());
    }
    Ok(Plan {
        volume_id: volume_id.to_owned(),
        volume_name: volume_name.to_owned(),
        volume_uuid: uuid.to_owned(),
        timestamp: timestamp.to_owned(),
        vol1,
        label_a: label('a'),
        label_b: label('b'),
        index_a,
        index_b: index('b', b, ""),
        data_blocks,
        compression,
    })
}

#[derive(Default)]
struct Folder<'a> {
    uid: usize,
    names: HashSet<String>,
    dirs: BTreeMap<&'a str, Folder<'a>>,
    files: Vec<Record<'a>>,
}

struct Record<'a> {
    name: &'a str,
    uid: usize,
    bytes: u64,
    start: u64,
}

impl<'a> Folder<'a> {
    fn insert(
        &mut self,
        path: &'a str,
        budget: &mut usize,
    ) -> Result<(&mut Self, &'a str), String> {
        *budget = budget.checked_sub(path.len()).ok_or(LIMIT)?;
        if path.len() > MAX_PATH || path.split('/').count() > MAX_COMPONENTS {
            return Err(LIMIT.into());
        }
        let mut parent = self;
        let mut pieces = path.split('/');
        let leaf = pieces.next_back().ok_or("Empty path.")?;
        for component in pieces {
            parent = parent
                .dirs
                .get_mut(component)
                .ok_or("Missing or invalid parent in LTFS tree.")?;
        }
        if !portable(leaf) {
            return Err("Expected portable NFC names in the LTFS tree.".into());
        }
        if !parent.names.insert(leaf.to_uppercase()) {
            return Err("Duplicate or case-conflicting name in LTFS tree.".into());
        }
        Ok((parent, leaf))
    }

    fn xml(&self, name: &str, times: &str, out: &mut String) -> Result<(), String> {
        writeln!(
            out,
            "<directory><fileuid>{}</fileuid><name>{}</name>\n{times}\n<contents>",
            self.uid,
            escape_str_pcdata(name)
        )
        .unwrap();
        for (name, dir) in &self.dirs {
            dir.xml(name, times, out)?;
        }
        for file in &self.files {
            writeln!(
                out,
                "<file><fileuid>{}</fileuid><name>{}</name><length>{}</length>\n{times}",
                file.uid,
                escape_str_pcdata(file.name),
                file.bytes
            )
            .unwrap();
            if file.bytes > 0 {
                writeln!(out, "<extentinfo><extent><partition>b</partition><startblock>{}</startblock>
<byteoffset>0</byteoffset><bytecount>{}</bytecount><fileoffset>0</fileoffset></extent></extentinfo>",
                    file.start, file.bytes).unwrap();
            }
            out.push_str("</file>\n");
            if out.len() > MAX_INDEX_BYTES {
                return Err(LIMIT.into());
            }
        }
        out.push_str("</contents></directory>\n");
        if out.len() > MAX_INDEX_BYTES {
            return Err(LIMIT.into());
        }
        Ok(())
    }
}

fn portable(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 255
        || name.ends_with([' ', '.'])
        || !is_nfc(name)
        || name.chars().any(|c| {
            c.is_control() || r#"<>:"/\|?*"#.contains(c) || matches!(c, '\u{fffe}' | '\u{ffff}')
        })
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) && !matches!(
        stem.strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

fn valid_uuid(id: &str) -> bool {
    id.len() == 36
        && id != "00000000-0000-0000-0000-000000000000"
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn valid_time(time: &str) -> bool {
    let pattern = b"0000-00-00T00:00:00.000000000Z";
    if time.len() != pattern.len()
        || !time.bytes().zip(pattern).all(|(b, &p)| {
            if p == b'0' {
                b.is_ascii_digit()
            } else {
                b == p
            }
        })
    {
        return false;
    }
    let number = |a, b| time[a..b].parse::<u32>().unwrap();
    let year = number(0, 4);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match number(5, 7) {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year > 0
        && (1..=days).contains(&number(8, 10))
        && number(11, 13) < 24
        && number(14, 16) < 60
        && number(17, 19) < 60
}

/// Recover only this writer's initial layout. No untrusted extent or pointer
/// determines a device operation. Rebuild the entire layout and require exact
/// input bytes. The caller must independently verify index_b and all payloads.
pub fn read_plan(
    vol1: &[u8],
    label_a: &[u8],
    label_b: &[u8],
    index_a: &[u8],
) -> Result<(Plan, Vec<String>, Vec<Payload>), String> {
    if vol1.len() != 80 || label_a.len() > BLOCK || label_b.len() > BLOCK {
        return Err(UNKNOWN.into());
    }
    let volume_id = std::str::from_utf8(&vol1[4..10]).map_err(|_| UNKNOWN)?;
    let compression = std::str::from_utf8(label_a)
        .map_err(|_| UNKNOWN)?
        .contains("<compression>true</compression>");
    let mut scan = scanner(index_a)?;
    if scan.child()?.ok_or(UNKNOWN)?.0 != "ltfsindex"
        || scan.child()?.ok_or(UNKNOWN)?.0 != "creator"
    {
        return Err(UNKNOWN.into());
    }
    let creator = scan.text()?;
    if ![CREATOR, LEGACY_CREATOR].contains(&creator.as_str()) {
        return Err(UNKNOWN.into());
    }
    let (mut uuid, mut time) = (String::new(), String::new());
    let mut tree = Decoded {
        volume_name: String::new(),
        directories: Vec::new(),
        files: Vec::new(),
        budget: MAX_INDEX_BYTES,
    };
    while let Some((tag, _)) = scan.child()? {
        match tag.as_str() {
            "volumeuuid" => uuid = scan.text()?,
            "updatetime" => time = scan.text()?,
            "generationnumber" => {
                if scan.number()? != 1 {
                    return Err(UNKNOWN.into());
                }
            }
            "directory" => tree.entry(&mut scan, "", super::Kind::Root)?,
            _ => scan.metadata(&tag)?,
        }
    }
    if scan.child()?.is_some() {
        return Err(UNKNOWN.into());
    }
    tree.directories.sort_unstable();
    // In this profile file UIDs reflect physical order, even for empty files.
    tree.files.sort_unstable_by_key(|(uid, _)| *uid);
    let files: Vec<_> = tree.files.into_iter().map(|(_, file)| file).collect();
    let result = render(
        &uuid,
        &time,
        &tree.directories,
        &files,
        compression,
        (volume_id, &tree.volume_name),
        &creator,
    )?;
    if result.vol1 != vol1
        || result.label_a != label_a
        || result.label_b != label_b
        || result.index_a != index_a
    {
        return Err(UNKNOWN.into());
    }
    Ok((result, tree.directories, files))
}

struct Decoded {
    volume_name: String,
    directories: Vec<String>,
    files: Vec<(u64, Payload)>,
    budget: usize,
}

impl Decoded {
    fn entry(
        &mut self,
        scan: &mut Scan<'_>,
        parent: &str,
        kind: super::Kind,
    ) -> Result<(), String> {
        use super::Kind;
        let (mut uid, mut path, mut bytes) = (0, String::new(), 0);
        while let Some((tag, _)) = scan.child()? {
            match tag.as_str() {
                "fileuid" => uid = scan.number()?,
                "name" => {
                    let name = scan.text()?;
                    if matches!(kind, Kind::Root) {
                        self.volume_name = name;
                    } else {
                        if !portable(&name) {
                            return Err(UNKNOWN.into());
                        }
                        path = if parent.is_empty() {
                            name
                        } else {
                            format!("{parent}/{name}")
                        };
                        if path.len() > MAX_PATH {
                            return Err(LIMIT.into());
                        }
                        self.budget = self.budget.checked_sub(path.len()).ok_or(LIMIT)?;
                    }
                }
                "length" => bytes = scan.number()?,
                "contents" if !matches!(kind, Kind::File) => {
                    while let Some((child, _)) = scan.child()? {
                        let child_kind = match child.as_str() {
                            "directory" => Kind::Directory,
                            "file" => Kind::File,
                            _ => return Err(UNKNOWN.into()),
                        };
                        self.entry(scan, &path, child_kind)?;
                    }
                }
                _ => scan.metadata(&tag)?,
            }
        }
        match kind {
            Kind::Root => (),
            Kind::Directory => self.directories.push(path),
            Kind::File => self.files.push((uid, Payload { path, bytes })),
        }
        if self.directories.len() + self.files.len() > MAX_ITEMS {
            return Err(LIMIT.into());
        }
        Ok(())
    }
}
