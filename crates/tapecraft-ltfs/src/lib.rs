//! LTFS metadata, coherency and the initial direct-session layout (SNIA 2.5.1).
//! No device or filesystem I/O. Payload verification belongs to the caller.

use serde::Serialize;
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, ParserConfig, XmlEvent};

pub mod coherency;
pub mod health;
mod layout;
pub mod standard;
pub use layout::{BLOCK, Payload, Plan, plan, read_plan, validate_volume};

pub const MAX_INDEX_BYTES: usize = 64 * 1024 * 1024;
const MAX_PATH: usize = 4096;
const MAX_PREVIEW: usize = 50;
const INVALID: &str = "Invalid or incomplete LTFS Full Index tree.";

#[derive(Debug, Serialize)]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Default, Serialize)]
pub struct Index {
    pub version: String,
    pub generation: u64,
    /// Root name stored in this index. The separate VOL1 ID isn't in this XML.
    pub volume_name: String,
    /// Includes the root directory. Its name is the volume label.
    pub directory_count: usize,
    pub file_count: usize,
    pub total_bytes: u64,
    pub preview: Vec<Entry>,
    pub truncated: bool,
}

fn scanner(xml: &[u8]) -> Result<Scan<'_>, String> {
    if xml.len() > MAX_INDEX_BYTES {
        return Err("LTFS index exceeds 64 MiB.".into());
    }
    let text = std::str::from_utf8(xml).map_err(|_| "LTFS requires UTF-8.")?;
    if text.contains("<!DOCTYPE") || text.contains('\0') {
        return Err("DTD declarations and NUL bytes are not allowed in LTFS XML.".into());
    }
    let reader = ParserConfig::new()
        .allow_multiple_root_elements(false)
        .max_entity_expansion_length(0)
        .max_entity_expansion_depth(0)
        .max_name_length(128)
        .max_attributes(16)
        .max_attribute_length(4096)
        .max_data_length(65536)
        .create_reader(xml);
    Ok(Scan {
        reader,
        depth: 0,
        nodes: 0,
        index: Index::default(),
    })
}

/// Display-only summary. Neither a schema check nor an extraction plan.
pub fn inspect(xml: &[u8]) -> Result<Index, String> {
    let mut scan = scanner(xml)?;
    let (tag, attrs) = scan.child()?.ok_or(INVALID)?;
    match tag.as_str() {
        "ltfsincrementalindex" => {
            return Err(
                "Incremental index requires a complete LTFS preface and valid change records."
                    .into(),
            );
        }
        "ltfsindex" => (),
        _ => return Err("Expected an LTFS Full Index.".into()),
    }
    let version = attrs
        .iter()
        .find(|a| a.name.local_name == "version" && a.name.namespace.is_none())
        .ok_or("Missing LTFS version.")?;
    standard::check_index_version(&version.value, None, &version.value)?;
    scan.index.version.clone_from(&version.value);
    while let Some((tag, _)) = scan.child()? {
        match tag.as_str() {
            "generationnumber" if scan.index.generation == 0 => {
                scan.index.generation = scan.number()?;
                if scan.index.generation == 0 {
                    return Err("Invalid LTFS generation.".into());
                }
            }
            "directory" if scan.index.directory_count == 0 => {
                scan.index.volume_name = scan.entry(Kind::Root)?.0;
            }
            _ => scan.metadata(&tag)?,
        }
    }
    if scan.child()?.is_some() || scan.index.generation == 0 || scan.index.directory_count == 0 {
        return Err(INVALID.into());
    }
    Ok(scan.index)
}

enum Kind {
    Root,
    Directory,
    File,
}

struct Scan<'a> {
    reader: EventReader<&'a [u8]>,
    depth: usize,
    nodes: usize,
    index: Index,
}

impl Scan<'_> {
    // All reads, including skipped metadata, share the same bounds.
    fn event(&mut self) -> Result<XmlEvent, String> {
        let event = self
            .reader
            .next()
            .map_err(|_| "Malformed XML or XML limit exceeded.")?;
        match &event {
            XmlEvent::StartDocument { encoding, .. } if !encoding.eq_ignore_ascii_case("UTF-8") => {
                return Err("LTFS requires UTF-8.".into());
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                self.depth += 1;
                self.nodes += 1;
                if self.depth > 128 || self.nodes > 1_000_000 {
                    return Err("LTFS XML depth or element limit exceeded.".into());
                }
                if name.namespace.is_some() || attributes.iter().any(|a| a.name.namespace.is_some())
                {
                    return Err("XML namespaces are unsupported in LTFS indexes.".into());
                }
            }
            XmlEvent::EndElement { .. } => self.depth -= 1,
            _ => (),
        }
        Ok(event)
    }

    fn child(&mut self) -> Result<Option<(String, Vec<OwnedAttribute>)>, String> {
        loop {
            match self.event()? {
                XmlEvent::StartElement {
                    name, attributes, ..
                } => {
                    return Ok(Some((name.local_name, attributes)));
                }
                XmlEvent::EndElement { .. } | XmlEvent::EndDocument => return Ok(None),
                XmlEvent::Characters(_) | XmlEvent::CData(_) => return Err(INVALID.into()),
                _ => (),
            }
        }
    }

    fn metadata(&mut self, tag: &str) -> Result<(), String> {
        match tag {
            "symlink" => return Err("LTFS symbolic links are unsupported.".into()),
            "directory"
            | "contents"
            | "file"
            | "name"
            | "length"
            | "generationnumber"
            | "ltfsindex"
            | "ltfsincrementalindex" => return Err(INVALID.into()),
            _ => (),
        }
        let depth = self.depth;
        while self.depth >= depth {
            self.event()?;
        }
        Ok(())
    }

    fn text(&mut self) -> Result<String, String> {
        let mut value = String::new();
        loop {
            match self.event()? {
                XmlEvent::Characters(s) | XmlEvent::CData(s) | XmlEvent::Whitespace(s)
                    if value.len() + s.len() <= MAX_PATH =>
                {
                    value.push_str(&s)
                }
                XmlEvent::EndElement { .. } => return Ok(value),
                _ => return Err(INVALID.into()),
            }
        }
    }

    fn number(&mut self) -> Result<u64, String> {
        self.text()?
            .trim()
            .parse()
            .map_err(|_| "Invalid LTFS number.".into())
    }

    fn contents(&mut self) -> Result<usize, String> {
        let mut longest = 0;
        let mut names = std::collections::HashSet::new();
        while let Some((tag, _)) = self.child()? {
            let kind = match tag.as_str() {
                "file" => Kind::File,
                "directory" => Kind::Directory,
                _ => return Err("Unsupported entry in LTFS directory contents.".into()),
            };
            let (name, width) = self.entry(kind)?;
            if !names.insert(name) {
                return Err("Duplicate name in LTFS directory.".into());
            }
            longest = longest.max(width);
        }
        Ok(longest)
    }

    // Children may precede the directory name. Prefix only the preview on
    // return, but check the longest path even after the preview is full.
    fn entry(&mut self, kind: Kind) -> Result<(String, usize), String> {
        let first = self.index.preview.len();
        let (mut name, mut length, mut longest) = (None, None, None);
        while let Some((tag, attrs)) = self.child()? {
            match tag.as_str() {
                "name" if name.is_none() => {
                    if attrs.iter().any(|a| {
                        a.name.local_name != "percentencoded"
                            || !matches!(a.value.as_str(), "false" | "0")
                    }) {
                        return Err("Encoded LTFS names are unsupported.".into());
                    }
                    let value = self.text()?;
                    if matches!(value.as_str(), "." | "..")
                        || (value.is_empty() && !matches!(kind, Kind::Root))
                        || value.chars().count() > 255
                        || value.contains(['/', '\\', ':'])
                        || value.contains(char::is_control)
                    {
                        return Err("Unsupported LTFS name.".into());
                    }
                    name = Some(value);
                }
                "length" if matches!(kind, Kind::File) && length.is_none() => {
                    length = Some(self.number()?)
                }
                "contents" if !matches!(kind, Kind::File) && longest.is_none() => {
                    longest = Some(self.contents()?)
                }
                _ => self.metadata(&tag)?,
            }
        }
        let name = name.ok_or("Missing LTFS entry name.")?;
        let width = name.len();
        if matches!(kind, Kind::File) {
            let bytes = length.ok_or("Missing LTFS file length.")?;
            self.index.file_count += 1;
            self.index.total_bytes = self
                .index
                .total_bytes
                .checked_add(bytes)
                .ok_or("LTFS total size overflow.")?;
            if first < MAX_PREVIEW {
                self.index.preview.push(Entry {
                    path: name.clone(),
                    bytes,
                });
            } else {
                self.index.truncated = true;
            }
            return Ok((name, width));
        }
        self.index.directory_count += 1;
        let longest = longest.ok_or("Missing LTFS directory contents.")?;
        if matches!(kind, Kind::Root) {
            return Ok((name, longest));
        }
        let path_bytes = width + usize::from(longest > 0) + longest;
        if path_bytes > MAX_PATH {
            return Err("LTFS path exceeds 4096 bytes.".into());
        }
        for item in &mut self.index.preview[first..] {
            item.path = format!("{name}/{}", item.path);
        }
        Ok((name, path_bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(contents: &str) -> String {
        format!(
            r#"<ltfsindex version="2.5.0"><generationnumber>7</generationnumber>
          <directory><name>Example</name><contents>{contents}</contents></directory></ltfsindex>"#
        )
    }

    #[test]
    fn previews_declared_lengths_in_tree_order_and_skips_metadata() {
        let xml = full(
            r#"<directory><contents><file><length>9</length>
            <name percentencoded="false">Ä &amp; B</name><extentinfo><length>999</length></extentinfo>
            </file></contents><name>folder</name></directory>
            <file><name>empty</name><length>0</length></file>"#,
        );
        let index = inspect(xml.as_bytes()).unwrap();
        assert_eq!(index.version, "2.5.0");
        for version in ["2.2.0", "2.3.0", "2.4.0"] {
            let xml = full("").replace("2.5.0", version);
            assert_eq!(inspect(xml.as_bytes()).unwrap().version, version);
        }
        assert_eq!(index.volume_name, "Example");
        assert_eq!(
            (index.generation, index.directory_count, index.file_count),
            (7, 2, 2)
        );
        assert_eq!(index.preview[0].path, "folder/Ä & B");
        assert_eq!(index.preview[1].path, "empty");
        assert_eq!(index.total_bytes, 9);
        assert!(!index.truncated);
    }

    #[test]
    fn bounds_only_the_preview_and_checks_the_rest_of_the_tree() {
        let files = (0..51)
            .map(|i| format!("<file><name>{i}</name><length>3</length></file>"))
            .collect::<String>();
        let index = inspect(full(&files).as_bytes()).unwrap();
        assert!(index.truncated);
        let collision = full(&format!(
            "{files}<directory><name>50</name><contents/></directory>"
        ));
        assert!(
            inspect(collision.as_bytes())
                .unwrap_err()
                .contains("Duplicate")
        );
        assert_eq!(
            (index.preview.len(), index.file_count, index.total_bytes),
            (50, 51, 153)
        );
        let long_path = format!("<directory><name>{}</name><contents>", "a".repeat(255)).repeat(17)
            + &"</contents></directory>".repeat(17);
        assert!(
            inspect(full(&(files + &long_path)).as_bytes())
                .unwrap_err()
                .contains("4096")
        );
    }

    #[test]
    fn rejects_incomplete_ambiguous_or_unsupported_entries() {
        for entry in [
            "<directory><name>d</name></directory>",
            "<file><name>x</name></file>",
            "<file><name>x</name><length>1</length><length>2</length></file>",
            "<file><name>..</name><length>1</length></file>",
            "<file><name>a/b</name><length>1</length></file>",
            r#"<file><name percentencoded="true">a%3Ab</name><length>1</length></file>"#,
            "<file><name>x</name><length>1</length><symlink>y</symlink></file>",
            "<file><name>x</name><length>18446744073709551615</length></file><file><name>y</name><length>1</length></file>",
        ] {
            assert!(inspect(full(entry).as_bytes()).is_err());
        }
    }

    #[test]
    fn rejects_malformed_documents_and_limits_even_ignored_metadata() {
        let xml = full("");
        for invalid in [
            xml.replace("ltfsindex", "ltfsincrementalindex"),
            xml.replace("2.5.0", "3.0.0"),
            xml.replace("<generationnumber>7</generationnumber>", ""),
            xml.replace("</ltfsindex>", ""),
            xml.repeat(2),
            format!("<!DOCTYPE ltfsindex [<!ENTITY x 'abc'>]>{xml}"),
            format!("<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>{xml}"),
            xml.replace(
                "<name>",
                &format!("{}{}<name>", "<m>".repeat(130), "</m>".repeat(130)),
            ),
        ] {
            assert!(inspect(invalid.as_bytes()).is_err());
        }
        assert!(inspect(&[0xff]).is_err());
    }
}

#[cfg(test)]
mod layout_tests;
