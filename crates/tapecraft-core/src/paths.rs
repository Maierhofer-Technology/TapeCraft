use std::path::{Component, Path, PathBuf};

/// Authority comes from the caller, never from tool arguments.
pub struct Access(Authority);
enum Authority {
    Local,
    Restricted(Root, Root),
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
    pub fn restricted(read: &Path, write: &Path) -> Result<Self, String> {
        Ok(Self(Authority::Restricted(
            Root::open(read)?,
            Root::open(write)?,
        )))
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
            Authority::Restricted(read, _) => read.resolve(Path::new(name), "read"),
            Authority::Local => existing(Path::new(name)),
            Authority::Install(_) => Err("Update approval does not grant folder access".into()),
        }
    }

    pub(crate) fn destination(&self, name: &str) -> Result<PathBuf, String> {
        let path = Path::new(name);
        let leaf = path
            .file_name()
            .ok_or("A new destination folder is required")?;
        let parent = path.parent().ok_or("Missing destination parent")?;
        let dir = match &self.0 {
            Authority::Restricted(_, write) => write.resolve(parent, "write")?,
            Authority::Local => existing(parent)?,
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
