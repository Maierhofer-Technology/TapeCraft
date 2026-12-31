use std::path::{Component, Path, PathBuf};

/// Authority comes from the caller, never from tool arguments.
pub struct Access(Authority);
enum Authority {
    Local,
    Restore(Box<tapecraft_catalog::Reference>),
    Restricted(Root, Root, Option<String>),
    Install(String),
}
struct Root {
    supplied: PathBuf,
    physical: PathBuf,
}

fn existing(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Use an absolute directory path without '..'".into());
    }
    tapecraft_archive::canonical_directory(path)
}

impl Root {
    fn open(path: &Path) -> Result<Self, String> {
        Ok(Self {
            supplied: path.to_owned(),
            physical: existing(path)?,
        })
    }

    fn resolve(&self, path: &Path, kind: &str) -> Result<PathBuf, String> {
        // Check the prefix before any filesystem query, including UNC lookups.
        let error = || format!("Folder is outside the automation {kind} root");
        let relative = path
            .strip_prefix(&self.supplied)
            .or_else(|_| path.strip_prefix(&self.physical))
            .map_err(|_| error())?;
        let mut dir = self.physical.clone();
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err(error());
            };
            // Revalidate one level at a time to reject intermediate links and junctions.
            let child = tapecraft_archive::new_child(&dir, name)?;
            dir = existing(&child)?;
            if !dir.starts_with(&self.physical) {
                return Err(error());
            }
        }
        Ok(dir)
    }
}

impl Access {
    pub fn local() -> Self {
        Self(Authority::Local)
    }

    /// Bind the desktop request to the exact selection the operator reviewed.
    /// Neither CLI nor MCP accepts this authority as a tool argument.
    pub fn confirmed_reference(preview: &serde_json::Value) -> Result<Self, String> {
        let item = serde_json::from_value(preview.clone())
            .map_err(|_| "Review the reference before restoring.")?;
        Ok(Self(Authority::Restore(item)))
    }

    pub(crate) fn check_action(&self, action: super::Action) -> Result<(), String> {
        if matches!(self.0, Authority::Restore(_)) && action != super::Action::RestoreItem {
            return Err("The approved selection only permits restoring that item.".into());
        }
        Ok(())
    }
    pub fn restricted(read: &Path, write: &Path) -> Result<Self, String> {
        Ok(Self(Authority::Restricted(
            Root::open(read)?,
            Root::open(write)?,
            None,
        )))
    }

    /// Only the operator starting the server may bind it to a writable drive.
    pub fn with_blank_tape(mut self, drive: &str) -> Result<Self, String> {
        let Authority::Restricted(_, _, allowed) = &mut self.0 else {
            return Err("Expected restricted automation roots".into());
        };
        if drive.is_empty() || drive.len() > 256 {
            return Err("Specify one current drive ID".into());
        }
        *allowed = Some(drive.to_owned());
        Ok(self)
    }

    pub(crate) fn allow_tape_write(&self, drive: &str) -> Result<(), String> {
        match &self.0 {
            Authority::Local => Ok(()),
            Authority::Restricted(_, _, Some(id)) if id == drive => Ok(()),
            _ => Err("Tape writing is disabled. Start MCP with --allow-blank-tape DRIVE_ID for this drive.".into()),
        }
    }

    /// Mint only after the desktop operator has confirmed this exact version.
    pub fn approved_install(version: &str) -> Self {
        Self(Authority::Install(version.to_owned()))
    }

    pub(crate) fn authorize_install(&self, version: &str) -> Result<(), String> {
        match &self.0 {
            Authority::Install(approved) if approved == version && !version.trim().is_empty() => {
                Ok(())
            }
            _ => Err("Confirm this update in the TapeCraft desktop app before installing".into()),
        }
    }

    pub(crate) fn input(&self, name: &str) -> Result<PathBuf, String> {
        match &self.0 {
            Authority::Restricted(read, _, _) => read.resolve(Path::new(name), "read"),
            Authority::Local | Authority::Restore(_) => existing(Path::new(name)),
            Authority::Install(_) => Err("Update approval does not grant folder access".into()),
        }
    }

    // Saving a snapshot also reads existing evidence to detect conflicts.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn catalog(&self, name: &str) -> Result<PathBuf, String> {
        let root = self.input(name)?;
        if let Authority::Restricted(_, write, _) = &self.0
            && write.resolve(Path::new(name), "write")? != root
        {
            return Err("Catalog must be inside both automation roots".into());
        }
        Ok(root)
    }

    /// Resolve the parent under the read root before inspecting the final file.
    pub(crate) fn reference(&self, name: &str) -> Result<tapecraft_catalog::Reference, String> {
        let path = Path::new(name);
        let parent = path
            .parent()
            .and_then(Path::to_str)
            .ok_or("Missing reference folder")?;
        let file = tapecraft_archive::new_child(
            &self.input(parent)?,
            path.file_name().ok_or("Missing reference")?,
        )?;
        let item = tapecraft_catalog::read_reference(&file)?;
        if let Authority::Restore(expected) = &self.0
            && expected.as_ref() != &item
        {
            return Err("Reference changed. Open it again and review the selection.".into());
        }
        Ok(item)
    }

    pub(crate) fn index_xml(&self, name: &str) -> Result<Vec<u8>, String> {
        use std::io::Read;
        const LIMIT: u64 = tapecraft_ltfs::MAX_INDEX_BYTES as u64;
        let path = Path::new(name);
        let parent = path
            .parent()
            .and_then(Path::to_str)
            .ok_or("Missing index folder")?;
        let file = tapecraft_archive::new_child(
            &self.input(parent)?,
            path.file_name().ok_or("Missing XML file")?,
        )?;
        let metadata = tapecraft_archive::checked_metadata(&file)?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return Err("Choose a regular LTFS XML file of at most 64 MiB.".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("Cannot read LTFS XML: {e}"))?;
        Ok(bytes)
    }

    pub(crate) fn destination(&self, name: &str) -> Result<PathBuf, String> {
        let path = Path::new(name);
        let leaf = path
            .file_name()
            .ok_or("A new destination folder is required")?;
        let parent = path.parent().ok_or("Missing destination parent")?;
        let dir = match &self.0 {
            Authority::Restricted(_, write, _) => write.resolve(parent, "write")?,
            Authority::Local | Authority::Restore(_) => existing(parent)?,
            Authority::Install(_) => {
                return Err("Update approval does not grant folder access".into());
            }
        };
        tapecraft_archive::new_child(&dir, leaf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_approval_binds_the_displayed_selection_before_discovery() {
        use crate::Action;
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("entry.tapecraft");
        let name = path.to_str().unwrap();
        let preview = json!({
            "volume_id":"ARC001", "volume_name":"Photos", "generation":1,
            "volume_uuid":"11111111-2222-4333-a444-555555555555",
            "path":"photos/one.jpg", "directory":false
        });
        std::fs::write(&path, preview.to_string()).unwrap();
        let shown = crate::reference_info(name).unwrap();
        assert_eq!(shown, preview);
        assert!(Access::confirmed_reference(&json!(null)).is_err());
        let approved = Access::confirmed_reference(&shown).unwrap();
        assert!(approved.check_action(Action::RestoreItem).is_ok());
        assert!(approved.check_action(Action::ReadTape).is_err());
        assert!(approved.allow_tape_write("test").is_err());
        let selected = approved.reference(name).unwrap();
        for (field, changed) in [
            ("path", json!("photos/two.jpg")),
            ("volume_id", json!("ARC002")),
            ("volume_name", json!("Other")),
            ("volume_uuid", json!("22222222-2222-4333-a444-555555555555")),
            ("directory", json!(true)),
        ] {
            let mut other = shown.clone();
            other[field] = changed;
            std::fs::write(&path, other.to_string()).unwrap();
            assert!(approved.reference(name).unwrap_err().contains("changed"));
        }
        let mut whole = shown;
        whole["path"] = json!("");
        whole["directory"] = json!(true);
        std::fs::write(&path, whole.to_string()).unwrap();
        assert!(approved.reference(name).unwrap_err().contains("changed"));
        // A selection already passed to the session remains the confirmed file.
        assert_eq!(json!(selected), preview);
        // Headless callers still read their current selection under their own roots.
        let restricted = Access::restricted(root.path(), root.path()).unwrap();
        assert_eq!(json!(restricted.reference(name).unwrap()), whole);
        let other = tempfile::tempdir().unwrap();
        let outside = Access::restricted(other.path(), other.path()).unwrap();
        assert!(outside.reference(name).is_err());
    }

    #[test]
    fn update_approval_is_specific_to_one_version() {
        let access = Access::approved_install("1.2.3");
        assert!(access.authorize_install("1.2.3").is_ok());
        assert!(access.authorize_install("1.2.4").is_err());
        assert!(Access::approved_install("").authorize_install("").is_err());
        let root = tempfile::tempdir().unwrap();
        assert!(access.input(root.path().to_str().unwrap()).is_err());
        assert!(
            access
                .destination(root.path().join("copy").to_str().unwrap())
                .is_err()
        );
    }
    #[test]
    fn only_a_child_of_the_write_root_can_be_created() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let access = Access::restricted(root.path(), other.path()).unwrap();
        assert!(access.catalog(root.path().to_str().unwrap()).is_err());
        assert!(access.catalog(other.path().to_str().unwrap()).is_err());
        for leaf in ["C:folder", "NUL", "folder:stream", "../file"] {
            let path = std::path::PathBuf::from(format!("{}/{}", other.path().display(), leaf));
            assert!(access.destination(path.to_str().unwrap()).is_err());
        }
        assert!(
            access
                .destination(root.path().join("copy").to_str().unwrap())
                .is_err()
        );
        assert_eq!(
            access
                .destination(other.path().join("copy").to_str().unwrap())
                .unwrap(),
            other.path().canonicalize().unwrap().join("copy")
        );
    }
    #[cfg(unix)]
    #[test]
    fn intermediate_links_do_not_grant_authority() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let alias = root.path().join("linked");
        std::os::unix::fs::symlink(other.path(), &alias).unwrap();
        std::fs::create_dir(other.path().join("data")).unwrap();
        let access = Access::restricted(root.path(), root.path()).unwrap();
        assert!(access.input(alias.join("data").to_str().unwrap()).is_err());
        assert!(
            access
                .destination(alias.join("data/copy").to_str().unwrap())
                .is_err()
        );
        assert!(
            Access::local()
                .input(alias.join(".").to_str().unwrap())
                .is_err()
        );
    }
}
