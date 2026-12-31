//! SNIA LTFS 2.5.1 §§8.1.2, 9.2, Annexes A/B. Most elements are
//! unordered (xs:all). Decode the name before descending into contents.
use super::xmltree::{Node, boolean, document};
use super::*;

pub fn parse_label(xml: &[u8]) -> Result<Label> {
    let (mut root, version, _) = document(xml, LABEL_LIMIT)?;
    if root.name != "ltfslabel" {
        return Err("Expected an LTFS label.".into());
    }
    let mut location = root.required("location")?;
    let mut partitions = root.required("partitions")?;
    let label = Label {
        version,
        creator: root.field("creator")?,
        format_time: root.field("formattime")?,
        uuid: root.field("volumeuuid")?,
        partition: location.partition("partition")?,
        index_partition: partitions.partition("index")?,
        data_partition: partitions.partition("data")?,
        block_size: root.number("blocksize")?,
        compression: root.required("compression")?.flag()?,
        extensions: root.extensions()?,
    };
    location.finish()?;
    partitions.finish()?;
    check_label(&label)?;
    Ok(label)
}

fn position(mut node: Node) -> Result<Position> {
    let result = Position {
        partition: node.partition("partition")?,
        block: node.number("startblock")?,
    };
    node.finish()?;
    Ok(result)
}

fn name(mut node: Node, kind: Name, version: Version) -> Result<String> {
    // The deprecated 2.3 sibling element is rejected as a misplaced tag.
    // Never interpret an unmarked literal percent as an encoding.
    let encoded = version >= Version::V2_4
        && node
            .attr("percentencoded")?
            .as_deref()
            .map(boolean)
            .transpose()?
            .unwrap_or(false);
    text::decode_name(node.scalar()?, encoded, kind)
}

fn policy(mut node: Node, version: Version) -> Result<Policy> {
    let mut criteria = node
        .required("indexpartitioncriteria")?
        .children()?
        .into_iter();
    node.finish()?;
    let first = criteria.next().ok_or("Missing LTFS policy size.")?;
    if first.name != "size" {
        return Err(INVALID.into());
    }
    let mut policy = Policy {
        size: first.numeric()?,
        names: Vec::new(),
    };
    for child in criteria {
        if child.name != "name" {
            return Err(INVALID.into());
        }
        policy.names.push(name(child, Name::Pattern, version)?);
    }
    Ok(policy)
}

fn attributes(node: Node, version: Version) -> Result<Vec<Xattr>> {
    let mut attrs = Vec::new();
    for mut item in node.children()? {
        if item.name != "xattr" {
            return Err(INVALID.into());
        }
        let key = name(item.required("key")?, Name::Key, version)?;
        let mut value = item.required("value")?;
        item.finish()?;
        let binary = match value.attr("type")?.as_deref() {
            None | Some("text") => false,
            Some("base64") => true,
            _ => return Err("Unknown LTFS extended attribute encoding.".into()),
        };
        let s = value.scalar()?;
        let value = if binary {
            text::binary(&s)?
        } else {
            s.into_bytes()
        };
        attrs.push(Xattr { key, binary, value });
    }
    Ok(attrs)
}

fn extents(node: Node) -> Result<Vec<Extent>> {
    let mut result = Vec::new();
    for mut item in node.children()? {
        if item.name != "extent" {
            return Err(INVALID.into());
        }
        result.push(Extent {
            start: Position {
                partition: item.partition("partition")?,
                block: item.number("startblock")?,
            },
            byte_count: item.number("bytecount")?,
            byte_offset: item.number("byteoffset")?,
            file_offset: item.number("fileoffset")?,
        });
        item.finish()?;
    }
    result.sort_unstable_by_key(|e| e.file_offset);
    Ok(result)
}

fn time(node: &mut Node, name: &str, incremental: bool) -> Result<String> {
    match node.take(name)? {
        None if incremental => Ok(String::new()),
        None => Err(format!("Missing LTFS {name}.")),
        Some(n) => {
            let time = n.scalar()?;
            timestamp(&time)?;
            Ok(time)
        }
    }
}

fn object(
    index: &mut Index,
    mut node: Node,
    version: Version,
    parent: Option<usize>,
    budget: &mut usize,
) -> Result<()> {
    let directory = match node.name.as_str() {
        "file" if parent.is_some() => false,
        "directory" => true,
        _ => return Err("Invalid LTFS directory contents.".into()),
    };
    let path = if let Some(i) = parent {
        let leaf = name(node.required("name")?, Name::Component, version)?;
        let base = &index.entries[i].path;
        if base.is_empty() {
            leaf
        } else {
            format!("{base}/{leaf}")
        }
    } else {
        index.volume_name = name(node.required("name")?, Name::Volume, version)?;
        String::new()
    };
    *budget = budget.checked_sub(path.len()).ok_or(LIMIT)?;
    if path.len() > MAX_PATH || index.entries.len() >= 100_000 {
        return Err(LIMIT.into());
    }
    let mut entry = Entry {
        path,
        directory,
        ..Entry::default()
    };
    if let Some(deleted) = node.take("deleted")? {
        if !index.incremental || parent.is_none() || !deleted.scalar()?.is_empty() {
            return Err("Invalid LTFS deletion.".into());
        }
        node.finish()?;
        entry.deleted = true;
        index.entries.push(entry);
        return Ok(());
    }

    let delta = index.incremental;
    let uid = node.take("fileuid")?.map(Node::numeric).transpose()?;
    if uid == Some(0) || (uid.is_none() && !(delta && directory)) {
        return Err("Missing or invalid LTFS file UID.".into());
    }
    entry.uid = uid.unwrap_or(0);
    entry.creation_time = time(&mut node, "creationtime", delta)?;
    entry.change_time = time(&mut node, "changetime", delta)?;
    entry.modify_time = time(&mut node, "modifytime", delta)?;
    entry.access_time = time(&mut node, "accesstime", delta)?;
    entry.backup_time = time(&mut node, "backuptime", delta)?;
    let readonly = node.take("readonly")?.map(Node::flag).transpose()?;
    if !delta && readonly.is_none() {
        return Err("Missing LTFS readonly flag.".into());
    }
    entry.readonly = readonly.unwrap_or(false);
    let mut presence = Delta {
        readonly: readonly.is_some(),
        ..Delta::default()
    };
    if let Some(attrs) = node.take("extendedattributes")? {
        presence.xattrs = true;
        entry.xattrs = attributes(attrs, version)?;
    }

    let mut children = Vec::new();
    if directory {
        children = node.required("contents")?.children()?;
        presence.contents = true;
    } else {
        let length = node.take("length")?.map(Node::numeric).transpose()?;
        if !delta && length.is_none() {
            return Err("Missing LTFS file length.".into());
        }
        presence.length = length.is_some();
        entry.length = length.unwrap_or_default();
        if let Some(flag) = node.take("openforwrite")? {
            version.check_open_for_write()?;
            presence.open_for_write = true;
            entry.open_for_write = flag.flag()?;
        }
        if let Some(info) = node.take("extentinfo")? {
            presence.extents = true;
            entry.extents = extents(info)?;
        }
        if let Some(target) = node.take("symlink")? {
            if presence.extents {
                return Err("LTFS links cannot also have extents.".into());
            }
            entry.symlink = Some(name(target, Name::Target, version)?);
        }
    }
    if delta {
        entry.delta = Some(presence);
    }
    entry.extensions = node.extensions()?;
    let here = index.entries.len();
    index.entries.push(entry);
    for child in children {
        object(index, child, version, Some(here), budget)?;
    }
    Ok(())
}

pub fn parse_index(xml: &[u8]) -> Result<Index> {
    let (mut root, value, version) = document(xml, MAX_INDEX_BYTES)?;
    let incremental = match root.name.as_str() {
        "ltfsindex" => false,
        "ltfsincrementalindex" => true,
        _ => return Err("Expected a full or incremental LTFS index.".into()),
    };
    let previous_incremental = root.take("previousincrementallocation")?;
    let lock = root
        .take("volumelockstate")?
        .map(Node::scalar)
        .transpose()?;
    version.check_index_fields(
        incremental || previous_incremental.is_some(),
        lock.is_some(),
    )?;
    let (locked, permanently_locked) = match lock.as_deref() {
        None | Some("unlocked") => (false, false),
        Some("locked") => (true, false),
        Some("permlocked") => (true, true),
        _ => return Err("Invalid LTFS volume lock state.".into()),
    };
    let tree = root.required("directory")?;
    let mut index = Index {
        incremental,
        version: value,
        creator: root.field("creator")?,
        uuid: root.field("volumeuuid")?,
        comment: root.take("comment")?.map(Node::scalar).transpose()?,
        generation: root.number("generationnumber")?,
        update_time: root.field("updatetime")?,
        location: position(root.required("location")?)?,
        previous: root
            .take("previousgenerationlocation")?
            .map(position)
            .transpose()?,
        previous_incremental: previous_incremental.map(position).transpose()?,
        allow_policy_update: if incremental {
            None
        } else {
            Some(root.required("allowpolicyupdate")?.flag()?)
        },
        policy: root
            .take("dataplacementpolicy")?
            .map(|node| policy(node, version))
            .transpose()?,
        highest_uid: root.number("highestfileuid")?,
        locked,
        permanently_locked,
        extensions: root.extensions()?,
        ..Index::default()
    };
    let mut budget = MAX_INDEX_BYTES;
    object(&mut index, tree, version, None, &mut budget)?;
    check_tree(&index)?;
    Ok(index)
}
