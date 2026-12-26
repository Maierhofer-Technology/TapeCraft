use super::Drive;

#[cfg(windows)]
pub(super) fn discover() -> Result<Vec<Drive>, String> {
    use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

    // /enum-devices is available since Windows 10 version 1903.
    let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot is missing.")?);
    let output = Command::new(system.join(r"System32\pnputil.exe"))
        .args(["/enum-devices", "/connected", "/class", "TapeDrive"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map_err(|_| "Cannot run PnPUtil.")?;
    if !output.status.success() {
        return Err("Cannot enumerate connected Windows tape devices.".into());
    }
    Ok(parse(&output.stdout))
}

fn parse(bytes: &[u8]) -> Vec<Drive> {
    // Depending on the Windows version, redirected output is UTF-16LE or
    // console-encoded. The hardware ID components of interest are ASCII.
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.get(1) == Some(&0) {
        let units: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let mut drives = Vec::new();
    for line in text.lines() {
        // Match the bus and device portion of the instance ID independently
        // of localized field labels. Never retain the instance suffix.
        let Some((_, value)) = line.split_once(':') else {
            continue;
        };
        let mut fields = value.trim().split('\\');
        let Some(bus) = fields.next() else { continue };
        if !bus.eq_ignore_ascii_case("SCSI") && !bus.eq_ignore_ascii_case("USBSTOR") {
            continue;
        }
        let Some(device) = fields.next() else {
            continue;
        };
        if fields.next().is_none() {
            continue;
        }
        let Some((vendor, model)) = product_fields(device) else {
            continue;
        };
        let id = format!("pnp:{}", drives.len());
        if let Some(drive) =
            Drive::from_model(id, &vendor.replace('_', " "), &model.replace('_', " "))
        {
            drives.push(drive);
        }
    }
    drives
}

fn product_fields(device: &str) -> Option<(&str, &str)> {
    if device.contains('&') {
        let field = |key| {
            device
                .split('&')
                .filter_map(|s| s.split_once('_'))
                .find_map(|(name, value)| name.eq_ignore_ascii_case(key).then_some(value))
        };
        return Some((field("ven")?, field("prod")?));
    }
    // Older SCSI identifiers consist of type, vendor (8 bytes), product
    // (16 bytes), and firmware revision (4 bytes).
    let (kind, fields) = device.split_at_checked(device.len().checked_sub(28)?)?;
    if !kind.eq_ignore_ascii_case("Sequential") || !fields.is_ascii() {
        return None;
    }
    Some((&fields[..8], &fields[8..24]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_width_scsi_identifier_omits_revision() {
        assert_eq!(
            product_fields("SequentialACME____Ultrium_6-SCSI__1234"),
            Some(("ACME____", "Ultrium_6-SCSI__"))
        );
        assert_eq!(product_fields("SequentialACME"), None);
    }

    #[test]
    fn parses_localized_instance_ids_without_exposing_instance_suffixes() {
        let text = r"Instanz-ID: SCSI\Sequential&Ven_ACME&Prod_ULT3580-TDA\not-for-output
Device description: LTO Tape
Instance ID: SCSI\Sequential&Ven_ACME&Prod_ULT3580-TDA\second-device
Instance ID: USBSTOR\Sequential&VEN_TEST&PROD_HH_LTO_Gen_7&REV_1234\third-device
Instance ID: SCSI\Sequential&Ven_ACME&Prod_DAT_72\LTO-9";
        let entries = parse(text.as_bytes());
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries[0],
            Drive {
                id: "pnp:0".into(),
                vendor: "ACME".into(),
                model: "ULT3580-TDA".into(),
                generation: Some(10)
            }
        );
        assert_ne!(entries[0].id, entries[1].id);
        assert_eq!(entries[2].generation, Some(7));
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(parse(&wide), entries);
    }
}
