use std::path::{Component, Path, PathBuf};

/// Filesystem authority is supplied by the caller and never through tool arguments.
pub struct Access(Option<(PathBuf, PathBuf)>);

fn existing(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Use an absolute directory path without '..'".into());
    }
    if path
        .symlink_metadata()
        .map_err(|e| e.to_string())?
        .is_symlink()
        || !path.is_dir()
    {
        return Err("Choose a directory, not a file or symbolic link".into());
    }
    path.canonicalize().map_err(|e| e.to_string())
}

impl Access {
    pub fn local() -> Self {
        Self(None)
    }
    pub fn restricted(read: &Path, write: &Path) -> Result<Self, String> {
        Ok(Self(Some((existing(read)?, existing(write)?))))
    }

    pub(crate) fn input(&self, name: &str) -> Result<PathBuf, String> {
        let dir = existing(Path::new(name))?;
        if let Some((root, _)) = &self.0
            && !dir.starts_with(root)
        {
            return Err("Folder is outside the automation read root".into());
        }
        Ok(dir)
    }

    pub(crate) fn destination(&self, name: &str) -> Result<PathBuf, String> {
        let path = Path::new(name);
        let leaf = path
            .file_name()
            .ok_or("A new destination folder is required")?;
        let dir = existing(path.parent().ok_or("Missing destination parent")?)?;
        if let Some((_, root)) = &self.0
            && !dir.starts_with(root)
        {
            return Err("Destination is outside the automation write root".into());
        }
        Ok(dir.join(leaf))
    }
}
