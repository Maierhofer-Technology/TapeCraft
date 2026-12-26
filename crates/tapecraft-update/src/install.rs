//! macOS installation of an approved, authenticated and digest-checked release.
//! The caller owns the private download directory throughout this operation.
use rustix::fs::{self as unix, CWD, RenameFlags, XattrFlags};
use std::fs::{self, File, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const APP: &str = "TapeCraft.app";
const EXECUTABLE: &str = "Contents/MacOS/tapecraft";
const IDENTIFIER: &str = "technology.maierhofer.tapecraft";
const QUARANTINE: &str = "com.apple.quarantine";
const MAX_OUTPUT: u64 = 256 * 1024 * 1024;

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn installed() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(error)?;
    let mut locations = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::home_dir() {
        locations.push(home.join("Applications"));
    }
    for parent in locations {
        let app = parent.join(APP);
        if app.join(EXECUTABLE) == exe && exe.canonicalize().map_err(error)? == exe {
            return Ok(app);
        }
    }
    Err("Launch TapeCraft.app from Applications to install an update.".into())
}

pub fn supported() -> bool {
    installed().is_ok()
}

fn lock_executable(app: &Path) -> Result<File, String> {
    let file = File::open(app.join(EXECUTABLE)).map_err(error)?;
    file.try_lock()
        .map_err(|e| format!("Cannot lock TapeCraft for updating: {e}"))?;
    Ok(file)
}

pub fn install(archive: &Path, version: &str) -> Result<(), String> {
    let current = installed()?;
    let old = lock_executable(&current)?;
    let signer = validate(&current, env!("CARGO_PKG_VERSION"))?;
    let stage = tempfile::Builder::new()
        .prefix(".TapeCraft-update-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(current.parent().ok_or("Missing Applications directory")?)
        .map_err(|e| format!("Cannot stage the update in Applications: {e}"))?;
    let candidate = extract(archive, stage.path())?;
    let _new = lock_executable(&candidate)?;
    let replacement = validate(&candidate, version)?;
    if signer.is_some() && replacement != signer {
        return Err("The release does not match the installed Apple signing team.".into());
    }
    propagate_quarantine(archive, &candidate)?;
    if gatekeeper_accepts(&current)? && !gatekeeper_accepts(&candidate)? {
        return Err("Gatekeeper rejected the replacement for an accepted installation.".into());
    }
    let before = old.metadata().map_err(error)?;
    let now = fs::metadata(current.join(EXECUTABLE)).map_err(error)?;
    if installed()? != current || (before.dev(), before.ino()) != (now.dev(), now.ino()) {
        return Err("The installed application changed while staging the update.".into());
    }
    activate(&current, stage, |app| {
        run("/usr/bin/open", &["-n"], app).map(|_| ())
    })
}

// spctl distinguishes policy rejection (3) from assessment errors (1 or 2).
// Never treat an unavailable assessment service as an ad hoc installation.
fn gatekeeper_accepts(app: &Path) -> Result<bool, String> {
    let result = Command::new("/usr/sbin/spctl")
        .args(["--assess", "--type", "execute"])
        .arg(app)
        .output()
        .map_err(error)?;
    match result.status.code() {
        Some(0) => Ok(true),
        Some(3) => Ok(false),
        _ => Err("Gatekeeper could not assess the application.".into()),
    }
}

// A same-volume atomic exchange keeps a valid application at the installed
// path at all times. Retain the backup if a second exchange is impossible.
fn activate(
    current: &Path,
    stage: TempDir,
    launch: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let staged = stage.path().join(APP);
    let swap = || unix::renameat_with(CWD, &staged, CWD, current, RenameFlags::EXCHANGE);
    swap().map_err(|e| format!("Cannot replace TapeCraft atomically: {e}"))?;
    if let Err(failure) = launch(current) {
        if let Err(e) = swap() {
            let _ = stage.keep();
            return Err(format!(
                "Launch failed ({failure}). Rollback failed ({e}). Previous app retained at {}",
                staged.display()
            ));
        }
        return Err(format!(
            "Launch failed ({failure}). The previous app was restored."
        ));
    }
    Ok(())
}

fn propagate_quarantine(archive: &Path, candidate: &Path) -> Result<(), String> {
    let mut value = [0; 4096];
    match unix::getxattr(archive, QUARANTINE, &mut value) {
        Ok(n) => {
            unix::setxattr(candidate, QUARANTINE, &value[..n], XattrFlags::CREATE).map_err(error)
        }
        Err(rustix::io::Errno::NOATTR) => Ok(()),
        Err(e) => Err(format!("Cannot read release quarantine metadata: {e}")),
    }
}

fn run(tool: &str, args: &[&str], path: &Path) -> Result<Output, String> {
    let output = Command::new(tool)
        .env("LC_ALL", "C")
        .args(args)
        .arg(path)
        .output()
        .map_err(error)?;
    if !output.status.success() {
        return Err(format!("{tool} failed ({})", output.status));
    }
    Ok(output)
}

fn validate(app: &Path, version: &str) -> Result<Option<String>, String> {
    let plist = app.join("Contents/Info.plist");
    for (key, expected) in [
        ("CFBundleIdentifier", IDENTIFIER),
        ("CFBundleExecutable", "tapecraft"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
    ] {
        let value = run(
            "/usr/bin/plutil",
            &["-extract", key, "raw", "-expect", "string", "-n", "-o", "-"],
            &plist,
        )?;
        if value.stdout != expected.as_bytes() {
            return Err(format!("Unexpected TapeCraft bundle property: {key}"));
        }
    }
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    run(
        "/usr/bin/lipo",
        &["-verify_arch", arch],
        &app.join(EXECUTABLE),
    )?;
    let output = run("/usr/bin/codesign", &["-d", "--verbose=4"], app)?;
    let description = String::from_utf8_lossy(&output.stderr);
    let team = description
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="));
    let mut requirement = format!("=identifier \"{IDENTIFIER}\"");
    let signer = match team {
        Some("not set") if description.lines().any(|l| l == "Signature=adhoc") => None,
        Some(id)
            if id.len() == 10
                && id
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) =>
        {
            requirement.push_str(&format!(
                " and anchor apple generic and certificate leaf[subject.OU] = \"{id}\""
            ));
            Some(id.to_owned())
        }
        _ => return Err("Cannot determine the TapeCraft signing identity.".into()),
    };
    run(
        "/usr/bin/codesign",
        &["--verify", "--deep", "--strict", "-R", &requirement],
        app,
    )?;
    Ok(signer)
}

// Accept the single-bundle layout emitted by scripts/package-macos.sh.
// Write ordinary files ourselves, ignoring extra fields and archived permissions.
fn entry_allowed(name: &str, mode: u32) -> bool {
    let dir = name.ends_with('/');
    let path = name.strip_suffix('/').unwrap_or(name);
    if mode & 0o177000 != if dir { 0o040000 } else { 0o100000 }
        || path.len() > 512
        || path.split('/').count() > 12
        || path.split('/').any(|p| {
            matches!(p, "" | "." | "..")
                || !p
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return false;
    }
    if dir {
        return matches!(
            path,
            "TapeCraft.app"
                | "TapeCraft.app/Contents"
                | "TapeCraft.app/Contents/MacOS"
                | "TapeCraft.app/Contents/_CodeSignature"
                | "TapeCraft.app/Contents/Resources"
        ) || path.starts_with("TapeCraft.app/Contents/Resources/");
    }
    if matches!(
        path,
        "TapeCraft.app/Contents/MacOS/tapecraft"
            | "TapeCraft.app/Contents/Info.plist"
            | "TapeCraft.app/Contents/_CodeSignature/CodeResources"
    ) {
        return true;
    }
    path.strip_prefix("TapeCraft.app/Contents/Resources/")
        .is_some_and(|resource| {
            resource == "LICENSE"
                || resource == "TapeCraft.icns"
                || [".md", ".txt", ".png", ".yml"]
                    .iter()
                    .any(|suffix| resource.ends_with(suffix))
        })
}

fn extract(archive: &Path, base: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(archive).map_err(error)?;
    if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
        return Err("Invalid or oversized release file.".into());
    }
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(error)?).map_err(error)?;
    if zip.is_empty() || zip.len() > 2048 || zip.has_overlapping_entries().map_err(error)? {
        return Err("Unexpected entry count or overlapping files in release ZIP.".into());
    }
    let mut remaining = MAX_OUTPUT;
    let app = base.join(APP);
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(error)?;
        let name = std::str::from_utf8(entry.name_raw()).map_err(error)?;
        if entry.is_symlink()
            || entry.encrypted()
            || !entry_allowed(name, entry.unix_mode().unwrap_or_default())
        {
            return Err("Unexpected file type or path in release ZIP.".into());
        }
        let path = base.join(name);
        let size = entry.size();
        if entry.is_dir() {
            if size != 0 {
                return Err("Unexpected data in a release directory.".into());
            }
            fs::create_dir(path).map_err(error)?;
            continue;
        }
        remaining = remaining
            .checked_sub(size)
            .ok_or("Expanded release exceeds 256 MiB.")?;
        if path == app.join("Contents/Info.plist") && size > 65536 {
            return Err("Oversized application property list.".into());
        }
        let mut file = File::create_new(&path).map_err(error)?;
        if io::copy(&mut entry.take(size + 1), &mut file).map_err(error)? != size {
            return Err("Invalid expanded size in release ZIP.".into());
        }
        let mode = if path == app.join(EXECUTABLE) {
            0o755
        } else {
            0o644
        };
        file.set_permissions(Permissions::from_mode(mode))
            .map_err(error)?;
        file.sync_all().map_err(error)?;
    }
    for required in [
        EXECUTABLE,
        "Contents/Info.plist",
        "Contents/_CodeSignature/CodeResources",
    ] {
        if !app.join(required).is_file() {
            return Err("The release does not contain a complete TapeCraft.app.".into());
        }
    }
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escape_links_devices_and_extra_programs() {
        let path = "TapeCraft.app/Contents/MacOS/tapecraft";
        assert!(entry_allowed(path, 0o100755));
        for mode in [0o120777, 0o020600, 0o104755, 0o040755, 0] {
            assert!(!entry_allowed(path, mode));
        }
        for bad in [
            "../TapeCraft.app/Contents/Info.plist",
            "/TapeCraft.app/Contents/Info.plist",
            "TapeCraft.app/Contents/Resources/../../escape.md",
            "TapeCraft.app/Contents/Resources/a//b.md",
            r"TapeCraft.app/Contents/Resources/..\escape.md",
            "TapeCraft.app/Contents/MacOS/helper",
            "Other.app/Contents/Info.plist",
        ] {
            assert!(!entry_allowed(bad, 0o100644));
        }
    }

    #[test]
    fn malformed_zip_cannot_populate_staging() {
        let root = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir().unwrap();
        let file = root.path().join("bad.zip");
        fs::write(&file, b"PK\x03\x04").unwrap();
        assert!(extract(&file, stage.path()).is_err());
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
    }

    #[test]
    fn launch_failure_rolls_back_atomic_swap() {
        let root = tempfile::tempdir().unwrap();
        let current = root.path().join(APP);
        let stage = tempfile::tempdir_in(root.path()).unwrap();
        fs::create_dir(&current).unwrap();
        fs::create_dir(stage.path().join(APP)).unwrap();
        fs::write(current.join("version"), "old").unwrap();
        fs::write(stage.path().join(APP).join("version"), "new").unwrap();
        let result = activate(&current, stage, |app| {
            assert_eq!(fs::read_to_string(app.join("version")).unwrap(), "new");
            Err("simulated failure".into())
        });
        assert!(result.unwrap_err().contains("restored"));
        assert_eq!(fs::read_to_string(current.join("version")).unwrap(), "old");
    }

    #[test]
    #[ignore = "set TC_TEST_ZIP to the output of scripts/package-macos.sh"]
    fn packaged_app_validation() {
        let file = PathBuf::from(std::env::var_os("TC_TEST_ZIP").unwrap());
        let stage = tempfile::tempdir().unwrap();
        let app = extract(&file, stage.path()).unwrap();
        validate(&app, env!("CARGO_PKG_VERSION")).unwrap();
        assert!(validate(&app, "wrong-version").is_err());
    }
}
