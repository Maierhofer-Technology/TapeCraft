//! Match PCI functions by class and inspect only their immediate children.
//! Optional system and vendor tools enrich the evidence, never define eligibility.
use super::{Adapter, Connection, Driver, Model};
use serde_json::Value;

#[cfg(target_os = "macos")]
pub(super) fn probe() -> Result<Vec<Adapter>, String> {
    use super::output;
    use std::process::Command;

    let registry = output(Command::new("/usr/sbin/ioreg").args([
        "-p",
        "IOService",
        "-r",
        "-c",
        "IOPCIDevice",
        "-l",
        "-d",
        "2",
        "-w",
        "0",
    ]))?;
    let profile = output(Command::new("/usr/sbin/system_profiler").args([
        "-json",
        "SPPCIDataType",
        "SPThunderboltDataType",
        "-detailLevel",
        "mini",
    ]))
    .ok()
    .and_then(|b| serde_json::from_slice(&b).ok())
    .unwrap_or_default();
    let extensions =
        output(Command::new("/usr/bin/systemextensionsctl").arg("list")).unwrap_or_default();
    let usb = output(Command::new("/usr/sbin/ioreg").args([
        "-r",
        "-c",
        "AppleUSBHostBillboardDevice",
        "-l",
        "-d",
        "1",
        "-w",
        "0",
    ]))
    .unwrap_or_default();
    let mut adapters = parse(
        &String::from_utf8_lossy(&registry),
        &profile,
        &String::from_utf8_lossy(&extensions),
        &String::from_utf8_lossy(&usb),
    )?;
    if let [adapter] = adapters.as_mut_slice()
        && adapter.driver == Driver::Bound
        && adapter.driver_name.as_deref() == Some("com.atto.esashba4driver")
    {
        // Only use the installed, signed tool for this driver family. No PATH
        // lookup, arguments from devices, authorization or firmware operations.
        const TOOL: &str = "/Applications/ATTO ExpressSAS 4.app/Contents/Resources/atsasinfo";
        let signature = r#"=anchor apple generic and certificate leaf[subject.OU] = "FC94733TZD" and identifier "atsasinfo""#;
        if output(
            Command::new("/usr/bin/codesign").args(["--verify", "--strict", "-R", signature, TOOL]),
        )
        .is_ok()
            && let Ok(data) = output(Command::new(TOOL).args(["-i", "all", "-p"]))
            && all_unplugged(&String::from_utf8_lossy(&data))
        {
            adapter.no_sas_cable = Some(true);
            adapter.source = "macOS I/O Registry + ATTO SAS status";
        }
    }
    Ok(adapters)
}

fn all_unplugged(report: &str) -> bool {
    let count = |prefix: &str| {
        report
            .lines()
            .filter(|l| l.trim().starts_with(prefix))
            .count()
    };
    // Reject partial output and mixed channel reports.
    count("Channel ") == 1
        && count("No PHYs have devices attached.") == 1
        && count("Controller PHY ") == 8
        && count("PHY State:") == 8
        && (0..8).all(|n| {
            report
                .split_once(&format!("Controller PHY {n} Information"))
                .and_then(|(_, section)| section.split("Controller PHY ").next())
                .and_then(|section| {
                    section
                        .lines()
                        .find_map(|l| l.trim().strip_prefix("PHY State:"))
                })
                .is_some_and(|s| s.trim() == "Disabled (no cable)")
        })
}

fn field<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    block.lines().find_map(|line| {
        let (k, v) = line
            .trim_start_matches([' ', '|', '\t'])
            .split_once(" = ")?;
        (k.trim_matches('"') == key).then(|| v.trim_matches('"'))
    })
}

fn little_endian(block: &str, key: &str) -> Option<u32> {
    let value = field(block, key)?.strip_prefix('<')?.strip_suffix('>')?;
    if value.len() != 8 {
        return None;
    }
    u32::from_str_radix(value, 16).ok().map(u32::swap_bytes)
}

fn driver_child(child: &str) -> Option<&str> {
    let head = child.lines().next()?;
    if !head.contains(", active,") || !head.contains(", matched,") {
        return None;
    }
    let class = field(child, "IOClass").unwrap_or("");
    if field(child, "Physical Interconnect") != Some("SAS")
        && !(class.contains("SCSI") && class.ends_with("Controller"))
    {
        return None;
    }
    let id = field(child, "IOUserServerName").or_else(|| field(child, "CFBundleIdentifier"))?;
    (!id.starts_with("com.apple.iokit.IOPCI")
        && !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    .then_some(id)
}

fn extensions(adapter: &mut Adapter, list: &str) {
    for line in list.lines() {
        let mut words = line.split_whitespace().filter(|s| *s != "*");
        let (Some(team), Some(id), Some(version)) = (words.next(), words.next(), words.next())
        else {
            continue;
        };
        if adapter.driver_name.as_deref() == Some(id) && line.contains("[activated enabled]") {
            adapter.driver_version = version
                .strip_prefix('(')
                .and_then(|v| v.split_once('/'))
                .map(|v| v.0)
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 32
                        && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                })
                .map(str::to_owned);
        }
        // Only attach a pending approval to a controller with a known match.
        if adapter.driver != Driver::Bound
            && adapter.label.as_deref() == Some("ATTO ThunderLink SH 3128")
            && team == "FC94733TZD"
            && id == "com.atto.esashba4driver"
            && line.contains("waiting for user")
        {
            adapter.driver = Driver::ApprovalRequired;
            adapter.driver_name = Some(id.to_owned());
            adapter.source = "macOS I/O Registry + system extensions";
        }
    }
}

fn hex(field: &Value) -> Option<u16> {
    u16::from_str_radix(field.as_str()?.strip_prefix("0x")?, 16).ok()
}

fn parse(registry: &str, profile: &Value, list: &str, usb: &str) -> Result<Vec<Adapter>, String> {
    let mut adapters = Vec::new();
    if !registry.trim().is_empty() && !registry.starts_with("+-o ") {
        return Err("Cannot interpret the macOS PCI inventory.".into());
    }
    let mut counts = std::collections::BTreeMap::new();
    for block in registry.split("\n+-o ") {
        let parent = block.split("\n  +-o ").next().unwrap_or_default();
        let ids = (
            little_endian(parent, "vendor-id"),
            little_endian(parent, "device-id"),
        );
        *counts.entry(ids).or_insert(0usize) += 1;
    }
    for block in registry.split("\n+-o ") {
        let mut nodes = block.split("\n  +-o ");
        let parent = nodes.next().unwrap_or_default();
        let Some(class) = little_endian(parent, "class-code").map(|v| v >> 8) else {
            continue;
        };
        let sas_child = nodes.clone().any(|child| {
            field(child, "Physical Interconnect") == Some("SAS") && driver_child(child).is_some()
        });
        let model = match class {
            0x0100 | 0x0104 | 0x0180 if sas_child => Model::Sas,
            0x0107 => Model::Sas,
            0x0100 | 0x0104 => Model::Storage,
            _ => continue,
        };
        let number = |key| little_endian(parent, key).and_then(|n| u16::try_from(n).ok());
        let vendor = number("vendor-id");
        let device = number("device-id");
        let mut a = Adapter::new(
            model,
            if field(parent, "IOPCITunnelled") == Some("Yes") {
                Connection::Thunderbolt
            } else {
                Connection::Pci
            },
            Driver::Unknown,
            "macOS I/O Registry",
        );
        if let (Some(v), Some(d)) = (vendor, device) {
            a.label = Some(
                super::pci_model(
                    v,
                    d,
                    number("subsystem-vendor-id").unwrap_or(0),
                    number("subsystem-id").unwrap_or(0),
                )
                .map(str::to_owned)
                .unwrap_or_else(|| format!("PCI {v:04x}:{d:04x}")),
            );
        }
        if let Some(id) = nodes.find_map(driver_child) {
            a.driver = Driver::Bound;
            a.driver_name = Some(id.to_owned());
        } else if let Some(rows) = profile["SPPCIDataType"].as_array() {
            let mut matching = rows.iter().filter(|r| {
                vendor.is_some()
                    && device.is_some()
                    && hex(&r["sppci_vendor-id"]) == vendor
                    && hex(&r["sppci_device-id"]) == device
            });
            if let Some(row) = matching.next()
                && matching.next().is_none()
                && counts.get(&(vendor.map(u32::from), device.map(u32::from))) == Some(&1)
                && hex(&row["sppci_subsystem-vendor-id"]) == number("subsystem-vendor-id")
                && hex(&row["sppci_subsystem-id"]) == number("subsystem-id")
                && row["sppci_driver_installed"] == "negative_string"
            {
                a.driver = Driver::Missing;
                a.source = "macOS I/O Registry + System Information";
            }
        }
        extensions(&mut a, list);
        adapters.push(a);
    }
    let mut devices = Vec::new();
    thunderbolt(profile.get("SPThunderboltDataType"), &mut devices);
    for &(label, speed) in &devices {
        let mut matching = adapters.iter_mut().filter(|a| {
            a.connection == Connection::Thunderbolt && a.label.as_deref() == Some(label)
        });
        if let Some(a) = matching.next() {
            if matching.next().is_none() && devices.iter().filter(|d| d.0 == label).count() == 1 {
                a.speed_gbps = speed;
            }
        } else if !adapters.iter().any(|a| a.label.as_deref() == Some(label)) {
            let mut a = Adapter::new(
                Model::Sas,
                Connection::ThunderboltOnly,
                Driver::Unknown,
                "macOS System Information",
            );
            a.label = Some(label.into());
            a.speed_gbps = speed;
            adapters.push(a);
        }
    }
    for block in usb.split("\n+-o ") {
        if field(block, "UsbBillboardPreferredMode") == Some("Thunderbolt")
            && field(block, "UsbBillboardAltModeFailed") == Some("Yes")
            && let Some(label) = super::thunderbolt_model(
                field(block, "USB Vendor Name").unwrap_or(""),
                field(block, "USB Product Name").unwrap_or(""),
            )
            && !adapters.iter().any(|a| a.label.as_deref() == Some(label))
        {
            let mut a = Adapter::new(
                Model::Sas,
                Connection::CableFailed,
                Driver::Unknown,
                "macOS USB Billboard",
            );
            a.label = Some(label.into());
            adapters.push(a);
        }
    }
    Ok(adapters)
}

fn thunderbolt(items: Option<&Value>, found: &mut Vec<(&'static str, Option<u16>)>) {
    for item in items.and_then(Value::as_array).into_iter().flatten() {
        if let Some(label) = super::thunderbolt_model(
            item["vendor_name_key"].as_str().unwrap_or(""),
            item["device_name_key"].as_str().unwrap_or(""),
        ) {
            let speed = item
                .as_object()
                .and_then(|o| {
                    o.iter()
                        .find(|(k, _)| k.starts_with("receptacle_upstream_"))
                })
                .and_then(|(_, link)| link["current_speed_key"].as_str())
                .and_then(|s| s.strip_suffix(" Gb/s"))
                .and_then(|s| s.parse().ok());
            found.push((label, speed));
        }
        thunderbolt(item.get("_items"), found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const CARD: &str = r#"+-o Example <class IOPCIDevice>
  |   "class-code" = <00070100>
  |   "vendor-id" = <34120000>
  |   "device-id" = <cdab0000>"#;
    const CHILD: &str = r#"  +-o Controller <class Driver, registered, matched, active, retain 1>
        "IOClass" = "IOUserSCSIParallelInterfaceController"
        "IOUserServerName" = "org.example.driver"
        "Serial Number" = "private""#;

    #[test]
    fn pci_cards_do_not_require_a_tunnel_or_registered_extension() {
        let input = format!(
            "{CARD}\n{CHILD}\n{CARD}\n{}",
            CARD.replace("00070100", "00080100")
        );
        let rows = parse(&input, &Value::Null, "", "").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].connection, Connection::Pci);
        assert_eq!(rows[0].driver, Driver::Bound);
        assert_eq!(rows[1].driver, Driver::Unknown);
        assert!(!format!("{rows:?}").contains("private"));
        assert!(parse("truncated", &Value::Null, "", "").is_err());
    }
    #[test]
    fn unbound_requires_evidence() {
        let row = json!({"sppci_vendor-id":"0x1234","sppci_device-id":"0xabcd","sppci_driver_installed":"negative_string"});
        let profile = json!({"SPPCIDataType":[row]});
        let pair = format!("{CARD}\n{CARD}");
        assert!(
            parse(&pair, &profile, "", "")
                .unwrap()
                .iter()
                .all(|a| a.driver == Driver::Unknown)
        );
        let other = format!("{CARD}\n{CHILD}")
            .replace("IOUserSCSIParallelInterfaceController", "Auxiliary");
        assert_eq!(
            parse(&other, &profile, "", "").unwrap()[0].driver,
            Driver::Missing
        );
        let sub = format!("{CARD}\n  |   \"subsystem-id\" = <03000000>");
        assert_eq!(
            parse(&sub, &profile, "", "").unwrap()[0].driver,
            Driver::Unknown
        );
        assert_eq!(
            parse(CARD, &profile, "", "").unwrap()[0].driver,
            Driver::Missing
        );
        let ambiguous = json!({"SPPCIDataType":[row,row]});
        assert_eq!(
            parse(CARD, &ambiguous, "", "").unwrap()[0].driver,
            Driver::Unknown
        );
    }
    #[test]
    fn approval_and_cable_require_the_right_hardware() {
        let pending =
            "FC94733TZD com.atto.esashba4driver (1/1) Driver [activated waiting for user]";
        let external = CARD
            .replace("3412", "7c11")
            .replace("cdab", "7080")
            .to_string()
            + "\n  |   \"subsystem-vendor-id\" = <7c110000>\n  |   \"subsystem-id\" = <ae400000>\n  |   \"IOPCITunnelled\" = Yes";
        let profile = json!({"SPThunderboltDataType":[{"_items":[{"device_name_key":"ThunderLink SH 3128","vendor_name_key":"ATTO","receptacle_upstream_ambiguous_tag":{"current_speed_key":"40 Gb/s"}}]}]});
        let rows = parse(&external, &profile, pending, "").unwrap();
        assert_eq!(rows[0].driver, Driver::ApprovalRequired);
        assert_eq!(rows[0].speed_gbps, Some(40));
        assert_eq!(
            parse(CARD, &profile, pending, "").unwrap()[1].connection,
            Connection::ThunderboltOnly
        );
        let usb = "\"UsbBillboardPreferredMode\" = \"Thunderbolt\"\n\"UsbBillboardAltModeFailed\" = Yes\n\"USB Vendor Name\" = \"ATTO\"\n\"USB Product Name\" = \"ThunderLink SH 3128\"";
        assert_eq!(
            parse("", &Value::Null, "", usb).unwrap()[0].connection,
            Connection::CableFailed
        );
        assert!(
            parse("", &Value::Null, "", &usb.replace("ATTO", "Other"))
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn missing_cable_requires_complete_evidence() {
        let mut data = "Channel 1: Example\nNo PHYs have devices attached.\n".to_string();
        for n in 0..8 {
            assert!(!all_unplugged(&data));
            data += &format!("Controller PHY {n} Information\nPHY State: Disabled (no cable)\n");
        }
        assert!(all_unplugged(&data));
        assert!(!all_unplugged(&data.replace("PHY 5", "PHY 6")));
        assert!(!all_unplugged(&(data + "Channel 2: Example")));
    }
}
