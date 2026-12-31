//! Portable data-only documents for a file manager. The caller must match
//! every selection against the actual tape before offering a restore.

use super::store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use tapecraft_archive::{canonical_directory, checked_metadata, new_child};
use unicode_normalization::is_nfc;

const MAX_REFERENCE: u64 = 8192;
const FOLDER_LINK: &str = "Restore this folder.tapecraft";
const INVALID: &str = "Invalid TapeCraft reference.";
const UUID_ERROR: &str = "Select one catalog volume by its LTFS UUID.";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub volume_id: String,
    pub volume_uuid: String,
    pub volume_name: String,
    pub generation: u64,
    pub path: String,
    pub directory: bool,
}

fn validate_uuid(uuid: &str) -> Result<(), String> {
    if uuid.len() == 36
        && uuid != "00000000-0000-0000-0000-000000000000"
        && uuid.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    {
        Ok(())
    } else {
        Err(UUID_ERROR.into())
    }
}

impl Reference {
    fn validate(&self) -> Result<(), String> {
        validate_uuid(&self.volume_uuid)?;
        tapecraft_ltfs::validate_volume(&self.volume_id, &self.volume_name)?;
        // The LTFS profile includes the implicit "data/" in both limits.
        if self.generation != 1
            || self.path.len() + 5 > 4096
            || self.path.split('/').count() > 59
            || !is_nfc(&self.path)
            || self.path.chars().chain(self.volume_name.chars()).any(|c| {
                matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{fffe}' | '\u{ffff}')
            })
        {
            return Err(INVALID.into());
        }
        if self.directory && self.path.is_empty() {
            return Ok(());
        }
        for part in self.path.split('/') {
            if part.len() > 255 {
                return Err(INVALID.into());
            }
            // Validate one component without opening any path from JSON.
            new_child(Path::new("data"), part.as_ref())?;
        }
        Ok(())
    }
}

// Require an existing parent and check each ancestor before walking deeper.
// The operator may open a document directly, without a catalog or MCP root.
fn local_path(path: &Path) -> Result<PathBuf, String> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Choose a path without '..'.".into());
    }
    let leaf = path.file_name().ok_or("Missing file or folder name.")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = std::path::absolute(parent).map_err(|e| e.to_string())?;
    // The macOS system temporary directory uses these system aliases.
    #[cfg(target_os = "macos")]
    let parent = if parent.starts_with("/var") || parent.starts_with("/tmp") {
        Path::new("/private").join(parent.strip_prefix("/").map_err(|_| INVALID)?)
    } else {
        parent
    };
    for dir in parent
        .ancestors()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if !checked_metadata(dir)?.is_dir() {
            return Err("Expected a regular parent directory.".into());
        }
    }
    new_child(&canonical_directory(&parent)?, leaf)
}

/// Parse one bounded, untrusted JSON document. Never follow the selection.
pub fn read_reference(path: &Path) -> Result<Reference, String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tapecraft"))
    {
        return Err("Choose a .tapecraft reference file.".into());
    }
    let path = local_path(path)?;
    let meta = checked_metadata(&path)?;
    if !meta.is_file() || meta.len() > MAX_REFERENCE {
        return Err(INVALID.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(INVALID.into());
        }
    }
    let mut bytes = vec![];
    File::open(path)
        .and_then(|f| f.take(MAX_REFERENCE + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != meta.len() || !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(INVALID.into());
    }
    let item: Reference = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    item.validate()?;
    Ok(item)
}

// Reserve a prefix for visible aliases. Each alias has a unique ordinal,
// including when the original path itself happens to use our reserved prefix.
fn display_name(name: &str, directory: bool, ordinal: usize) -> String {
    let suffix = if directory { "" } else { ".tapecraft" };
    let candidate = format!("{name}{suffix}");
    let upper = candidate.to_uppercase();
    let package = directory
        && matches!(
            upper.rsplit_once('.').map(|(_, ext)| ext),
            Some("TAPECRAFT" | "APP" | "PKG" | "FRAMEWORK" | "BUNDLE" | "PHOTOSLIBRARY" | "RTFD")
        );
    if !name.starts_with('.')
        && !upper.starts_with("TC~")
        && upper != FOLDER_LINK.to_uppercase()
        && !package
        && candidate.len() <= 255
    {
        return candidate;
    }
    let prefix = format!("TC~{ordinal} ");
    let suffix = if directory { " (folder)" } else { suffix };
    let end = name.floor_char_boundary(255 - prefix.len() - suffix.len());
    format!("{prefix}{}{suffix}", &name[..end])
}

#[derive(Default)]
struct Output {
    directories: Vec<PathBuf>,
    files: Vec<PathBuf>,
    complete: bool,
}

impl Drop for Output {
    fn drop(&mut self) {
        if !self.complete {
            for file in &self.files {
                let _ = fs::remove_file(file);
            }
            for dir in self.directories.iter().rev() {
                let _ = fs::remove_dir(dir);
            }
        }
    }
}

impl Output {
    fn mkdir(&mut self, path: PathBuf) -> Result<usize, String> {
        store::mkdir(&path)?;
        self.directories.push(path);
        Ok(self.directories.len() - 1)
    }

    fn reference(&mut self, path: PathBuf, item: &Reference) -> Result<(), String> {
        item.validate()?;
        let bytes = serde_json::to_vec_pretty(item).map_err(|_| INVALID)?;
        if bytes.len() as u64 > MAX_REFERENCE {
            return Err(INVALID.into());
        }
        store::write_new(&path, &bytes, store::Document::Reference)?;
        self.files.push(path);
        Ok(())
    }
}

/// Mirror one catalog volume into a new directory. No payloads, local paths
/// or commands are stored. The root also gets a folder selection document.
pub fn export(root: &Path, volume_uuid: &str, destination: &Path) -> Result<Value, String> {
    validate_uuid(volume_uuid)?;
    let root = canonical_directory(root)?;
    let dest = local_path(destination)?;
    // Forbid exports into the catalog, including its reserved folder itself.
    if dest
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(store::FOLDER))
    {
        return Err("Keep the reference tree outside the catalog metadata folder.".into());
    }
    let mut selected = None;
    store::scan(&root, |snapshot, _| {
        let plan = &snapshot.plan;
        if plan.volume_uuid.eq_ignore_ascii_case(volume_uuid) {
            let item = Reference {
                volume_id: plan.volume_id.clone(),
                volume_uuid: plan.volume_uuid.clone(),
                volume_name: plan.volume_name.clone(),
                generation: 1,
                path: String::new(),
                directory: true,
            };
            let files: Vec<_> = snapshot.files.iter().map(|f| f.path.clone()).collect();
            selected = Some((item, snapshot.directories.clone(), files));
        }
        Ok(())
    })?;
    let (mut item, directories, files) = selected.ok_or(UUID_ERROR)?;
    let mut output = Output::default();
    let root_id = output.mkdir(dest)?;
    let mut folders = HashMap::from([("", root_id)]);
    output.reference(output.directories[root_id].join(FOLDER_LINK), &item)?;
    // Source directories are already in parent-first order. Resolve each
    // component only under a directory exclusively created by this export.
    for (i, path) in directories.iter().chain(&files).enumerate() {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
        item.directory = i < directories.len();
        item.path.clone_from(path);
        let id = *folders.get(parent).ok_or(INVALID)?;
        let name = display_name(name, item.directory, i + 1);
        let child = new_child(&output.directories[id], name.as_ref())?;
        let link = if item.directory {
            let id = output.mkdir(child)?;
            folders.insert(path.as_str(), id);
            output.directories[id].join(FOLDER_LINK)
        } else {
            child
        };
        output.reference(link, &item)?;
    }
    output.complete = true;
    Ok(json!({
        "file_count": files.len(),
        "directory_count": directories.len(),
        "reference_count": output.files.len()
    }))
}
