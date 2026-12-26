use super::Drive;
use std::{fs, io, path::Path};

/// Use the SCSI bus itself, so discovery also works when st or sg is unloaded.
/// One entry per host:channel:target:lun avoids aliases such as st0 and nst0.
pub(super) fn scan(root: &Path) -> Result<Vec<Drive>, String> {
    let inaccessible = |_: io::Error| "Cannot read the Linux SCSI inventory.".to_string();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e)
            if e.kind() == io::ErrorKind::NotFound
                && root.starts_with("/sys/bus")
                && Path::new("/sys/bus").is_dir() =>
        {
            return Ok(Vec::new());
        }
        Err(e) => return Err(inaccessible(e)),
    };
    let mut drives = Vec::new();
    for entry in entries {
        let entry = entry.map_err(inaccessible)?;
        let address = entry.file_name();
        let Some(address) = address.to_str() else {
            continue;
        };
        if address.split(':').count() != 4
            || !address
                .split(':')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let read = |key| match fs::read_to_string(entry.path().join(key)) {
            // A device can disappear during the scan.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            other => other.map_err(inaccessible),
        };
        if read("type")?.trim() == "1"
            && let Some(drive) =
                Drive::from_model(format!("scsi:{address}"), &read("vendor")?, &read("model")?)
        {
            drives.push(drive);
        }
    }
    drives.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(drives)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sequential_devices_and_real_scsi_addresses() {
        let root = std::env::temp_dir().join(format!(
            "tapecraft-scsi-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        for (addr, kind) in [
            ("1:2:3:0", "1"),
            ("1:2:3:1", "8"),
            ("2:0:1:0", "0"),
            ("host1", "1"),
        ] {
            let device = root.join(addr);
            fs::create_dir(&device).unwrap();
            fs::write(device.join("type"), kind).unwrap();
            fs::write(device.join("vendor"), "ACME    \n").unwrap();
            fs::write(device.join("model"), "Ultrium 6-SCSI  \n").unwrap();
        }
        let result = scan(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            result.unwrap(),
            [Drive {
                id: "scsi:1:2:3:0".into(),
                vendor: "ACME".into(),
                model: "Ultrium 6-SCSI".into(),
                generation: Some(6),
            }]
        );
    }
}
