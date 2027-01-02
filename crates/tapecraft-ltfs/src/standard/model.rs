//! LTFS on-media fields. A path is relative to the root, whose name is carried separately.
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Label {
    /// The published on-media version. An empty field selects VERSION only on write.
    pub version: String,
    pub creator: String,
    pub format_time: String,
    pub uuid: String,
    pub partition: char,
    pub index_partition: char,
    pub data_partition: char,
    pub block_size: u64,
    pub compression: bool,
    pub extensions: Vec<Extension>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize)]
pub struct Position {
    pub partition: char,
    pub block: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Extent {
    pub start: Position,
    pub byte_offset: u64,
    pub byte_count: u64,
    pub file_offset: u64,
}

/// An unknown element retained as validated XML. Only the reader can create
/// nonempty extensions, never interpolate caller-provided markup on output.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Extension(pub(super) String);

impl Extension {
    pub fn xml(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Xattr {
    pub key: String,
    /// Decoded bytes. Text must be valid NFC UTF-8.
    pub value: Vec<u8>,
    pub binary: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Policy {
    pub size: u64,
    pub names: Vec<String>,
}

/// Presence bits distinguish omitted values from explicit zeroes, false
/// values and empty replacement lists in an incremental index (§9.2.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Delta {
    pub length: bool,
    pub readonly: bool,
    pub open_for_write: bool,
    pub extents: bool,
    pub xattrs: bool,
    pub contents: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// Empty for the root itself. Never join to an OS path without checking the extraction policy.
    pub path: String,
    pub uid: u64,
    pub directory: bool,
    pub deleted: bool,
    pub length: u64,
    pub symlink: Option<String>,
    pub extents: Vec<Extent>,
    pub readonly: bool,
    pub open_for_write: bool,
    pub creation_time: String,
    pub change_time: String,
    pub modify_time: String,
    pub access_time: String,
    pub backup_time: String,
    pub xattrs: Vec<Xattr>,
    pub extensions: Vec<Extension>,
    /// None means a complete entry or deletion. A missing time is an empty
    /// string in a delta. A missing UID on a navigation directory is zero.
    pub delta: Option<Delta>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Index {
    /// Independent of the label. An empty field selects VERSION only on write.
    pub version: String,
    pub incremental: bool,
    pub creator: String,
    pub uuid: String,
    pub generation: u64,
    pub update_time: String,
    pub location: Position,
    pub previous: Option<Position>,
    pub previous_incremental: Option<Position>,
    pub volume_name: String,
    pub highest_uid: u64,
    pub locked: bool,
    pub permanently_locked: bool,
    pub comment: Option<String>,
    /// None in an incremental index. For a new full index None defaults to true.
    pub allow_policy_update: Option<bool>,
    pub policy: Option<Policy>,
    pub extensions: Vec<Extension>,
    /// Includes the root. Paths identify entries even if their UID is absent in a delta.
    pub entries: Vec<Entry>,
}
