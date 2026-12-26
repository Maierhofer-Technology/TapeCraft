//! Published stable releases. Operator input never selects a URL, a program or an install path.
use serde_json::{Value, json};
use std::io::Read;
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
mod install;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = env!("CARGO_PKG_REPOSITORY");
const LATEST: &str = "https://api.github.com/repos/Maierhofer-Technology/TapeCraft/releases/latest";

fn number(version: &str) -> Result<[u32; 3], String> {
    let bad = "Expected a stable three-component version";
    let mut parts = version.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let s = parts.next().ok_or(bad)?;
        *n = s.parse().map_err(|_| bad)?;
        if s != n.to_string() {
            return Err(bad.into());
        }
    }
    if parts.next().is_some() {
        return Err(bad.into());
    }
    Ok(numbers)
}

fn latest_version(metadata: &Value) -> Result<&str, String> {
    if metadata["draft"] != false || metadata["prerelease"] != false {
        return Err("The release is not a published stable build.".into());
    }
    let version = metadata["tag_name"]
        .as_str()
        .and_then(|v| v.strip_prefix('v'))
        .ok_or("Unexpected release tag")?;
    number(version)?;
    Ok(version)
}

// The system HTTPS client keeps the platform trust store. Ignore curlrc and cap
// stdout as well as file size so chunked responses cannot exhaust memory.
fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    let curl =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or("Missing SystemRoot")?)
            .join(r"System32\curl.exe");
    #[cfg(not(windows))]
    let curl = "/usr/bin/curl";
    let mut child = Command::new(curl)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "8",
            "--max-time",
            if url == LATEST { "20" } else { "180" },
            "--max-filesize",
            &limit.to_string(),
            "--user-agent",
            concat!("TapeCraft/", env!("CARGO_PKG_VERSION")),
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Cannot start the system HTTPS client (curl). {e}"))?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(limit + 1)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() as u64 > limit {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    result.map_err(|e| e.to_string())?;
    if !status.success() || bytes.len() as u64 > limit {
        return Err("Cannot retrieve the public release from GitHub. Check the connection, release availability and API limits.".into());
    }
    Ok(bytes)
}
fn metadata() -> Result<Value, String> {
    serde_json::from_slice(&fetch(LATEST, 2_097_152)?)
        .map_err(|e| format!("Invalid GitHub response. {e}"))
}

#[cfg(any(target_os = "macos", test))]
fn asset(data: &Value, version: &str) -> Result<(String, String), String> {
    number(version)?;
    let name = format!("TapeCraft-{version}-macos-arm64.zip");
    let url = format!("{REPO}/releases/download/v{version}/{name}");
    let file = data["assets"]
        .as_array()
        .and_then(|items| {
            items.iter().find(|f| {
                f["name"] == name && f["browser_download_url"] == url && f["state"] == "uploaded"
            })
        })
        .ok_or("No matching Apple silicon package was published.")?;
    let hash = file["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("GitHub did not supply a valid SHA-256 digest.")?;
    Ok((url, hash.to_ascii_lowercase()))
}

fn status(data: &Value, installed: bool) -> Result<Value, String> {
    let version = latest_version(data)?;
    let available = number(version)? > number(CURRENT)?;
    let summary = if available {
        format!("TapeCraft {version} is available.")
    } else {
        format!("TapeCraft {CURRENT} is up to date.")
    };
    Ok(
        json!({"current":CURRENT,"version":version,"available":available,"supported":installed,
        "summary":summary,"url":format!("{REPO}/releases/tag/v{version}")}),
    )
}

pub fn check() -> Result<Value, String> {
    let data = metadata()?;
    #[cfg(target_os = "macos")]
    let supported = cfg!(target_arch = "aarch64")
        && install::supported()
        && asset(&data, latest_version(&data)?).is_ok();
    #[cfg(not(target_os = "macos"))]
    let supported = false;
    status(&data, supported)
}

#[cfg(target_os = "macos")]
fn verified(bytes: &[u8], digest: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if format!("{:x}", Sha256::digest(bytes)) != digest {
        return Err("Update checksum mismatch. The current installation is unchanged.".into());
    }
    Ok(())
}

/// Call only after a local operator approved the specific version.
pub fn install(version: &str) -> Result<(), String> {
    if number(version)? <= number(CURRENT)? {
        return Err("Refusing to reinstall or downgrade.".into());
    }
    #[cfg(target_os = "macos")]
    if cfg!(target_arch = "aarch64") && install::supported() {
        let data = metadata()?;
        if latest_version(&data)? != version {
            return Err("The published version changed. Check again before installing.".into());
        }
        let (url, digest) = asset(&data, version)?;
        let bytes = fetch(&url, 128 * 1024 * 1024)?;
        verified(&bytes, &digest)?;
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = temp.path().join("release.zip");
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        return install::install(&path, version);
    }
    Err("In-place installation requires the Apple silicon application in Applications.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_releases_only_and_numeric_comparison() {
        assert!(number("0.12.0").unwrap() > number("0.3.8").unwrap());
        for v in [
            "0.01.0",
            "0.1.1-alpha",
            "1.2",
            "1.0.0.0",
            "0.2.0/../",
            "0.+2.0",
        ] {
            assert!(number(v).is_err());
        }
        let mut data = json!({"tag_name":format!("v{CURRENT}"),"draft":false,"prerelease":false});
        assert_eq!(status(&data, true).unwrap()["available"], false);
        data["tag_name"] = json!("v42.0.1");
        assert_eq!(status(&data, true).unwrap()["available"], true);
        data["prerelease"] = json!(true);
        assert!(status(&data, true).is_err());
        assert!(install(CURRENT).is_err());
    }
    #[test]
    fn strict_asset_identity_and_digest() {
        let name = "TapeCraft-1.2.3-macos-arm64.zip";
        let url = format!("{REPO}/releases/download/v1.2.3/{name}");
        let mut data = json!({"assets":[{"name":name,"browser_download_url":url,"state":"uploaded","digest":format!("sha256:{}","0".repeat(64))}]});
        assert!(asset(&data, "1.2.3").is_ok());
        assert!(asset(&data, "1.2.4").is_err());
        data["assets"][0]["digest"] = json!("sha256:abcd");
        assert!(asset(&data, "1.2.3").is_err());
        data["assets"][0]["digest"] = json!(format!("sha256:{}", "0".repeat(64)));
        data["assets"][0]["browser_download_url"] = json!("https://example.invalid/");
        assert!(asset(&data, "1.2.3").is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn invalid_download_cannot_reach_installer() {
        assert!(verified(b"substitution", &"a".repeat(64)).is_err());
    }
}
