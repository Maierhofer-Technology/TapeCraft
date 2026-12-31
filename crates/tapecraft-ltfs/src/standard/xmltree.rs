//! Small bounded, order-independent XML record layer for Annexes A and B.
//! No DTD, external resources, non-UTF-8 encodings or processing instructions.
use super::{Extension, FIELD_LIMIT, INVALID, LIMIT, MAX_DEPTH, MAX_NODES, Result, Version};
use xml::attribute::OwnedAttribute;
use xml::common::XmlVersion;
use xml::reader::{ParserConfig, XmlEvent};

#[derive(Default)]
pub(super) struct Node {
    pub name: String,
    attributes: Vec<OwnedAttribute>,
    text: String,
    // Preserve mixed text order inside an otherwise opaque extension.
    offset: usize,
    children: Vec<Node>,
}

fn whitespace(c: char) -> bool {
    matches!(c, '\r' | '\n' | ' ' | '\t')
}

pub(super) fn document(bytes: &[u8], limit: usize) -> Result<(Node, String, Version)> {
    if bytes.len() > limit {
        return Err(LIMIT.into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "LTFS requires UTF-8.")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains("<!DOCTYPE") || text.contains('\0') {
        return Err("DTD declarations and NUL bytes are forbidden in LTFS XML.".into());
    }
    let declaration = text.split_once("?>").map(|(s, _)| s).unwrap_or_default();
    if !declaration.starts_with("<?xml")
        || !declaration.contains("encoding")
        || declaration.contains(['\n', '\r'])
    {
        return Err("Missing LTFS XML declaration with UTF-8 encoding.".into());
    }
    let reader = ParserConfig::new()
        .allow_multiple_root_elements(false)
        .max_entity_expansion_length(0)
        .max_entity_expansion_depth(0)
        .max_name_length(128)
        .max_attributes(16)
        .max_attribute_length(4096)
        .max_data_length(FIELD_LIMIT * 2)
        .create_reader(text.as_bytes());
    let mut stack = vec![Node::default()];
    let mut nodes = 0;
    for event in reader {
        match event.map_err(|_| "Malformed or oversized LTFS XML.")? {
            XmlEvent::StartDocument {
                encoding, version, ..
            } => {
                if version != XmlVersion::Version10 || !encoding.eq_ignore_ascii_case("UTF-8") {
                    return Err("Expected LTFS XML 1.0 in UTF-8.".into());
                }
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                nodes += 1;
                if nodes > MAX_NODES || stack.len() > MAX_DEPTH {
                    return Err(LIMIT.into());
                }
                if name.namespace.is_some()
                    || name.prefix.is_some()
                    || attributes
                        .iter()
                        .any(|a| a.name.namespace.is_some() || a.name.prefix.is_some())
                {
                    return Err("Cannot safely preserve XML namespaces in LTFS metadata.".into());
                }
                stack.push(Node {
                    name: name.local_name,
                    attributes,
                    offset: stack.last().ok_or(INVALID)?.text.len(),
                    ..Node::default()
                });
            }
            XmlEvent::EndElement { .. } => {
                let child = stack.pop().ok_or(INVALID)?;
                stack.last_mut().ok_or(INVALID)?.children.push(child);
            }
            XmlEvent::Characters(s) | XmlEvent::CData(s) | XmlEvent::Whitespace(s) => {
                let parent = stack.last_mut().ok_or(INVALID)?;
                if parent.text.len() + s.len() > FIELD_LIMIT * 2 {
                    return Err(LIMIT.into());
                }
                parent.text.push_str(&s);
            }
            XmlEvent::ProcessingInstruction { .. } => return Err(INVALID.into()),
            XmlEvent::EndDocument | XmlEvent::Comment(_) => (),
        }
    }
    if stack.len() != 1 {
        return Err(INVALID.into());
    }
    let mut doc = stack.pop().ok_or(INVALID)?;
    if doc.children.len() != 1 {
        return Err(INVALID.into());
    }
    let mut root = doc.children.pop().ok_or(INVALID)?;
    doc.finish()?;
    let value = root.attr("version")?.ok_or("Missing LTFS XML version.")?;
    let version = Version::supported(&value)?;
    root.container()?;
    Ok((root, value, version))
}

impl Node {
    fn container(&self) -> Result<()> {
        if self.attributes.is_empty() && self.text.chars().all(whitespace) {
            Ok(())
        } else {
            Err(format!(
                "Unexpected LTFS text or attribute in {}.",
                self.name
            ))
        }
    }

    pub fn attr(&mut self, key: &str) -> Result<Option<String>> {
        match self.attributes.as_slice() {
            [] => Ok(None),
            [a] if a.name.local_name == key => Ok(self.attributes.pop().map(|a| a.value)),
            _ => Err("Invalid LTFS XML attribute.".into()),
        }
    }

    pub fn children(self) -> Result<Vec<Node>> {
        self.container()?;
        Ok(self.children)
    }

    pub fn finish(self) -> Result<()> {
        if !self.children()?.is_empty() {
            return Err("Unexpected LTFS subelement.".into());
        }
        Ok(())
    }

    pub fn scalar(self) -> Result<String> {
        if !self.attributes.is_empty() || !self.children.is_empty() {
            return Err(INVALID.into());
        }
        Ok(self.text)
    }

    pub fn numeric(self) -> Result<u64> {
        let s = self.scalar()?;
        let digits = s.trim_matches(whitespace);
        if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return Err("Invalid LTFS integer.".into());
        }
        digits
            .parse()
            .map_err(|_| "LTFS integer out of range.".into())
    }

    pub fn flag(self) -> Result<bool> {
        boolean(&self.scalar()?)
    }

    pub fn take(&mut self, tag: &str) -> Result<Option<Node>> {
        let Some(i) = self.children.iter().position(|child| child.name == tag) else {
            return Ok(None);
        };
        if self.children[i + 1..].iter().any(|child| child.name == tag) {
            return Err(format!("Duplicate LTFS element {tag}."));
        }
        Ok(Some(self.children.remove(i)))
    }

    pub fn required(&mut self, tag: &str) -> Result<Node> {
        self.take(tag)?
            .ok_or_else(|| format!("Missing LTFS element {tag}."))
    }

    pub fn field(&mut self, tag: &str) -> Result<String> {
        self.required(tag)?.scalar()
    }

    pub fn number(&mut self, tag: &str) -> Result<u64> {
        self.required(tag)?.numeric()
    }

    pub fn partition(&mut self, tag: &str) -> Result<char> {
        let s = self.field(tag)?;
        match s.as_bytes() {
            [c] if c.is_ascii_lowercase() => Ok(*c as char),
            _ => Err("Invalid LTFS partition identifier.".into()),
        }
    }

    // Only the four extensible contexts may call this. A misplaced known
    // element must never pass as an unknown tag (e.g. policy in a delta).
    pub fn extensions(self) -> Result<Vec<Extension>> {
        let mut budget = FIELD_LIMIT;
        let mut extensions = Vec::new();
        for child in self.children()? {
            if matches!(
                child.name.as_str(),
                "ltfsindex"
                    | "ltfsincrementalindex"
                    | "ltfslabel"
                    | "creator"
                    | "volumeuuid"
                    | "formattime"
                    | "location"
                    | "partition"
                    | "partitions"
                    | "index"
                    | "data"
                    | "blocksize"
                    | "compression"
                    | "generationnumber"
                    | "comment"
                    | "updatetime"
                    | "previousgenerationlocation"
                    | "previousincrementallocation"
                    | "highestfileuid"
                    | "allowpolicyupdate"
                    | "dataplacementpolicy"
                    | "indexpartitioncriteria"
                    | "size"
                    | "volumelockstate"
                    | "file"
                    | "directory"
                    | "contents"
                    | "fileuid"
                    | "name"
                    | "percentencoded"
                    | "creationtime"
                    | "changetime"
                    | "modifytime"
                    | "accesstime"
                    | "backuptime"
                    | "readonly"
                    | "deleted"
                    | "length"
                    | "openforwrite"
                    | "symlink"
                    | "extentinfo"
                    | "extent"
                    | "startblock"
                    | "bytecount"
                    | "byteoffset"
                    | "fileoffset"
                    | "extendedattributes"
                    | "xattr"
                    | "key"
                    | "value"
            ) {
                return Err(format!("Misplaced LTFS element {}.", child.name));
            }
            let mut xml = String::new();
            child.preserve(&mut xml, budget)?;
            budget -= xml.len();
            extensions.push(Extension(xml));
        }
        Ok(extensions)
    }

    fn preserve(self, out: &mut String, limit: usize) -> Result<()> {
        use std::fmt::Write;
        if self.text.len() > limit.saturating_sub(out.len()) {
            return Err(LIMIT.into());
        }
        write!(out, "<{}", self.name).unwrap();
        for attr in self.attributes {
            write!(
                out,
                " {}=\"{}\"",
                attr.name.local_name,
                xml::escape::escape_str_attribute(&attr.value)
                    .replace('\n', "&#10;")
                    .replace('\r', "&#13;")
                    .replace('\t', "&#9;")
            )
            .unwrap();
        }
        out.push('>');
        let mut offset = 0;
        for child in self.children {
            out.push_str(&escaped(&self.text[offset..child.offset]));
            offset = child.offset;
            child.preserve(out, limit)?;
        }
        out.push_str(&escaped(&self.text[offset..]));
        write!(out, "</{}>", self.name).unwrap();
        if out.len() > limit {
            return Err(LIMIT.into());
        }
        Ok(())
    }
}

pub(super) fn boolean(value: &str) -> Result<bool> {
    match value.trim_matches(whitespace) {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err("Invalid LTFS boolean.".into()),
    }
}

pub(super) fn escaped(text: &str) -> String {
    xml::escape::escape_str_pcdata(text).replace('\r', "&#13;")
}
