//! Canonical output ordering. Only validated opaque subtrees from the XML
//! reader may enter the output unescaped.
use super::xmltree::escaped;
use super::*;
use std::fmt::{Display, Write};

struct Xml {
    version: Version,
    source: String,
    remaining: usize,
    nodes: usize,
    extensions: bool,
}

impl Xml {
    fn new(tag: &str, limit: usize, value: &str) -> Result<Self> {
        let (value, version) = Version::output(value)?;
        let mut xml = Self {
            version,
            source: String::new(),
            remaining: limit,
            nodes: 1,
            extensions: false,
        };
        xml.push(&format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{tag} version=\"{value}\">"
        ))?;
        Ok(xml)
    }

    fn push(&mut self, text: &str) -> Result<()> {
        self.remaining = self.remaining.checked_sub(text.len()).ok_or(LIMIT)?;
        self.source.push_str(text);
        Ok(())
    }

    fn start(&mut self, tag: &str) -> Result<()> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(LIMIT.into());
        }
        self.push(&format!("<{tag}>"))
    }

    fn end(&mut self, tag: &str) -> Result<()> {
        self.push(&format!("</{tag}>"))
    }

    fn tag(&mut self, tag: &str, value: impl Display) -> Result<()> {
        self.start(tag)?;
        self.push(&escaped(&value.to_string()))?;
        self.end(tag)
    }

    fn extensions(&mut self, extensions: &[Extension]) -> Result<()> {
        let mut budget = FIELD_LIMIT;
        for extension in extensions {
            if extension.xml().is_empty() {
                return Err(INVALID.into());
            }
            budget = budget.checked_sub(extension.xml().len()).ok_or(LIMIT)?;
            self.extensions = true;
            self.push(extension.xml())?;
        }
        Ok(())
    }

    fn name(&mut self, tag: &str, value: &str) -> Result<()> {
        let reserved = |c| c == ':' || (tag == "key" && c == '/') || text::encoded_control(c);
        if !value.contains(reserved) {
            return self.tag(tag, value);
        }
        if self.version < Version::V2_4 {
            return Err("Use LTFS 2.4.0 or later to write percent-encoded names.".into());
        }
        let mut encoded = String::new();
        for c in value.chars() {
            if reserved(c) || c == '%' {
                write!(encoded, "%{:02X}", c as u8).unwrap();
            } else {
                encoded.push(c);
            }
        }
        self.start(&format!("{tag} percentencoded=\"true\""))?;
        self.push(&escaped(&encoded))?;
        self.end(tag)
    }

    fn position(&mut self, tag: &str, p: Position) -> Result<()> {
        self.start(tag)?;
        self.tag("partition", p.partition)?;
        self.tag("startblock", p.block)?;
        self.end(tag)
    }

    fn policy(&mut self, policy: &Policy) -> Result<()> {
        self.start("dataplacementpolicy")?;
        self.start("indexpartitioncriteria")?;
        self.tag("size", policy.size)?;
        for pattern in &policy.names {
            self.name("name", pattern)?;
        }
        self.end("indexpartitioncriteria")?;
        self.end("dataplacementpolicy")
    }

    fn attrs(&mut self, attrs: &[Xattr]) -> Result<()> {
        self.start("extendedattributes")?;
        for attr in attrs {
            self.start("xattr")?;
            self.name("key", &attr.key)?;
            if attr.binary {
                self.start("value type=\"base64\"")?;
                self.push(&text::base64(&attr.value))?;
                self.end("value")?;
            } else {
                self.tag(
                    "value",
                    std::str::from_utf8(&attr.value).map_err(|_| INVALID)?,
                )?;
            }
            self.end("xattr")?;
        }
        self.end("extendedattributes")
    }

    fn extents(&mut self, extents: &[Extent]) -> Result<()> {
        self.start("extentinfo")?;
        for extent in extents {
            self.start("extent")?;
            self.tag("partition", extent.start.partition)?;
            self.tag("startblock", extent.start.block)?;
            self.tag("byteoffset", extent.byte_offset)?;
            self.tag("bytecount", extent.byte_count)?;
            self.tag("fileoffset", extent.file_offset)?;
            self.end("extent")?;
        }
        self.end("extentinfo")
    }

    fn object(&mut self, index: &Index, entry: &Entry, children: &Children<'_>) -> Result<()> {
        let tag = if entry.directory { "directory" } else { "file" };
        self.start(tag)?;
        let name = if entry.path.is_empty() {
            &index.volume_name
        } else {
            entry.path.rsplit('/').next().ok_or(INVALID)?
        };
        self.name("name", name)?;
        if entry.deleted {
            self.tag("deleted", "")?;
            return self.end(tag);
        }
        if entry.uid != 0 {
            self.tag("fileuid", entry.uid)?;
            if !entry.directory && entry.delta.is_none_or(|d| d.length) {
                self.tag("length", entry.length)?;
            }
            let keys = [
                "creationtime",
                "changetime",
                "modifytime",
                "accesstime",
                "backuptime",
            ];
            for (key, time) in keys.into_iter().zip(entry.times()) {
                if !time.is_empty() {
                    self.tag(key, time)?;
                } else if entry.delta.is_none() {
                    // §§9.2.6 and 9.2.8 use the creation time for a file
                    // or directory that has never been backed up.
                    let default = if key == "backuptime" && !entry.creation_time.is_empty() {
                        &entry.creation_time
                    } else {
                        &index.update_time
                    };
                    self.tag(key, default)?;
                }
            }
            if entry.delta.is_none_or(|d| d.readonly) {
                self.tag("readonly", entry.readonly)?;
            }
            // In an incremental index absent lists mean "unchanged". A
            // complete replacement must make empty lists explicit, too.
            let complete_delta = index.incremental && entry.delta.is_none();
            if complete_delta || !entry.xattrs.is_empty() || entry.delta.is_some_and(|d| d.xattrs) {
                self.attrs(&entry.xattrs)?;
            }
            if (complete_delta && !entry.directory)
                || entry.open_for_write
                || entry.delta.is_some_and(|d| d.open_for_write)
            {
                self.version.check_open_for_write()?;
                self.tag("openforwrite", entry.open_for_write)?;
            }
            if let Some(target) = &entry.symlink {
                self.name("symlink", target)?;
            } else if (complete_delta && !entry.directory)
                || !entry.extents.is_empty()
                || entry.delta.is_some_and(|d| d.extents)
            {
                self.extents(&entry.extents)?;
            }
        }
        if entry.directory && entry.delta.is_none_or(|d| d.contents) {
            self.start("contents")?;
            if let Some(subtree) = children.get(entry.path.as_str()) {
                for child in subtree {
                    self.object(index, child, children)?;
                }
            }
            self.end("contents")?;
        }
        self.extensions(&entry.extensions)?;
        self.end(tag)
    }
}

pub fn write_label(label: &Label) -> Result<Vec<u8>> {
    check_label(label)?;
    let mut xml = Xml::new("ltfslabel", LABEL_LIMIT, &label.version)?;
    xml.tag("creator", &label.creator)?;
    xml.tag("formattime", &label.format_time)?;
    xml.tag("volumeuuid", &label.uuid)?;
    xml.start("location")?;
    xml.tag("partition", label.partition)?;
    xml.end("location")?;
    xml.start("partitions")?;
    xml.tag("index", label.index_partition)?;
    xml.tag("data", label.data_partition)?;
    xml.end("partitions")?;
    xml.tag("blocksize", label.block_size)?;
    xml.tag("compression", label.compression)?;
    xml.extensions(&label.extensions)?;
    xml.end("ltfslabel")?;
    if xml.extensions {
        parse_label(xml.source.as_bytes())?;
    }
    Ok(xml.source.into_bytes())
}

pub fn write_index(index: &Index) -> Result<Vec<u8>> {
    let (root, children) = check_tree(index)?;
    let tag = if index.incremental {
        "ltfsincrementalindex"
    } else {
        "ltfsindex"
    };
    let mut xml = Xml::new(tag, MAX_INDEX_BYTES, &index.version)?;
    xml.version.check_index_fields(
        index.incremental || index.previous_incremental.is_some(),
        index.locked,
    )?;
    xml.tag("creator", &index.creator)?;
    if let Some(comment) = &index.comment {
        xml.tag("comment", comment)?;
    }
    xml.tag("volumeuuid", &index.uuid)?;
    xml.tag("generationnumber", index.generation)?;
    xml.tag("updatetime", &index.update_time)?;
    xml.position("location", index.location)?;
    if let Some(position) = index.previous {
        xml.position("previousgenerationlocation", position)?;
    }
    if let Some(position) = index.previous_incremental {
        xml.position("previousincrementallocation", position)?;
    }
    if !index.incremental {
        xml.tag(
            "allowpolicyupdate",
            index.allow_policy_update.unwrap_or(true),
        )?;
        if let Some(policy) = &index.policy {
            xml.policy(policy)?;
        }
    }
    let lock = if index.permanently_locked {
        "permlocked"
    } else if index.locked {
        "locked"
    } else {
        "unlocked"
    };
    if xml.version >= Version::V2_3 {
        xml.tag("volumelockstate", lock)?;
    }
    xml.tag("highestfileuid", index.highest_uid)?;
    xml.extensions(&index.extensions)?;
    xml.object(index, root, &children)?;
    xml.end(tag)?;
    // Extensions may have moved beneath a deeper parent after an edit.
    if xml.extensions {
        parse_index(xml.source.as_bytes())?;
    }
    Ok(xml.source.into_bytes())
}
