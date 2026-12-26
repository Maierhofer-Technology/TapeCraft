use super::Drive;

#[cfg(target_os = "macos")]
pub(super) fn discover() -> Result<Vec<Drive>, String> {
    let output = std::process::Command::new("/usr/sbin/ioreg")
        .args([
            "-r",
            "-k",
            "Peripheral Device Type",
            "-d",
            "1",
            "-l",
            "-w",
            "0",
        ])
        .output()
        .map_err(|_| "Cannot run ioreg.")?;
    if !output.status.success() {
        return Err("Cannot read the macOS I/O Registry.".into());
    }
    Ok(parse(&String::from_utf8_lossy(&output.stdout)))
}

// Property names are defined in the macOS SDK's SCSICmds_INQUIRY_Definitions.h.
// Depth one gives one top-level object per matching service. Keep just the
// connection-local registry entry ID, type, vendor and product.
fn parse(text: &str) -> Vec<Drive> {
    let mut drives = Vec::new();
    for block in text.split("+-o ").skip(1) {
        let mut lines = block.lines();
        let Some((_, header)) = lines.next().unwrap_or_default().rsplit_once(", id 0x") else {
            continue;
        };
        let Some(id) = header
            .split(',')
            .next()
            .and_then(|s| u64::from_str_radix(s, 16).ok())
        else {
            continue;
        };
        let (mut tape, mut vendor, mut model) = (false, "", "");
        for line in lines {
            let Some((key, value)) = line.trim().split_once(" = ") else {
                continue;
            };
            let value = value.trim_matches('"');
            match key.trim_matches('"') {
                "Peripheral Device Type" => tape = matches!(value, "1" | "0x1" | "0x01"),
                "Vendor Identification" => vendor = value,
                "Product Identification" => model = value,
                _ => {}
            }
        }
        if tape && let Some(drive) = Drive::from_model(format!("ioreg:0x{id:x}"), vendor, model) {
            drives.push(drive);
        }
    }
    drives
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_ioreg_entries_and_discards_irrelevant_fields() {
        let entries = parse(
            r#"
+-o Other  <class Other, id 0x1, active>
    "Peripheral Device Type" = 8
    "Product Identification" = "LTO-9"
+-o Tape  <class Example, id 0x10f, active>
    "Product Identification" = "Ultrium-HH8   "
    "Serial Number" = "not-for-output"
    "Peripheral Device Type" = 1
    "Vendor Identification" = "ACME "
+-o Other  <class Other, id 0x2, active>
    "Peripheral Device Type" = 1
"#,
        );
        assert_eq!(
            entries,
            [Drive {
                id: "ioreg:0x10f".into(),
                vendor: "ACME".into(),
                model: "Ultrium-HH8".into(),
                generation: Some(8)
            }]
        );
        assert!(parse("").is_empty());
    }
}
