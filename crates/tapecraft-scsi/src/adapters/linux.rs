//! Linux sysfs metadata only. Never open a device, authorize a tunnel or load a module.
use super::{Adapter, Connection, Driver, Model};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
pub(super) fn probe() -> Result<Vec<Adapter>, String> {
    scan(Path::new("/sys")).map_err(|_| "Cannot read the Linux adapter inventory.".into())
}

fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        if paths.len() == 4096 {
            return Err(ErrorKind::InvalidData.into());
        }
        paths.push(entry?.path());
    }
    paths.sort_unstable();
    Ok(paths)
}

fn attr(dir: &Path, name: &str) -> io::Result<String> {
    let mut value = String::new();
    fs::File::open(dir.join(name))?
        .take(257)
        .read_to_string(&mut value)?;
    if value.len() > 256 {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(value.trim().to_owned())
}

fn number(dir: &Path, name: &str, digits: usize) -> io::Result<u32> {
    let value = attr(dir, name)?;
    value
        .strip_prefix("0x")
        .filter(|s| s.len() == digits && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

// Keep a local PCI location for distinguishing identical cards. Never echo paths.
fn location(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let (domain, rest) = name.split_once(':')?;
    let (bus, rest) = rest.split_once(':')?;
    let (slot, function) = rest.split_once('.')?;
    ((4..=8).contains(&domain.len())
        && bus.len() == 2
        && slot.len() == 2
        && function.len() == 1
        && [domain, bus, slot, function]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_hexdigit())))
    .then_some(name)
}

// Some SAS HBAs advertise the broader SCSI or RAID class. Require positive
// evidence from the *nearest* PCI ancestor of a kernel SAS host to refine it.
fn sas_controllers(sys: &Path) -> HashSet<PathBuf> {
    entries(&sys.join("class/sas_host"))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|host| host.canonicalize().ok())
        .filter_map(|host| {
            host.ancestors()
                .find(|p| location(p).is_some())
                .map(Path::to_owned)
        })
        .collect()
}

fn safe_token(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

fn controller(path: &Path, sas_hosts: &HashSet<PathBuf>) -> io::Result<Option<Adapter>> {
    let class = number(path, "class", 6)? >> 8;
    if !matches!(class, 0x0107 | 0x0100 | 0x0104 | 0x0180) {
        return Ok(None);
    }
    let device = path.canonicalize()?;
    let vendor = number(&device, "vendor", 4)?;
    let product = number(&device, "device", 4)?;
    let known = number(&device, "subsystem_vendor", 4)
        .ok()
        .zip(number(&device, "subsystem_device", 4).ok())
        .and_then(|(sv, sd)| super::pci_model(vendor as u16, product as u16, sv as u16, sd as u16));
    let model = if class == 0x0107 || sas_hosts.contains(&device) || known.is_some() {
        Model::Sas
    } else if matches!(class, 0x0100 | 0x0104) {
        Model::Storage
    } else {
        return Ok(None);
    };

    let source = if sas_hosts.contains(&device) {
        "Linux PCI and SAS host sysfs"
    } else {
        "Linux PCI sysfs"
    };
    let mut adapter = Adapter::new(model, Connection::Pci, Driver::Unknown, source);
    let kind = match (model, class) {
        (Model::Sas, _) => "SAS",
        (_, 0x0104) => "RAID",
        _ => "SCSI",
    };
    let id = format!("{kind} {vendor:04x}:{product:04x}");
    adapter.label = Some(
        known
            .map(str::to_owned)
            .unwrap_or_else(|| match location(path) {
                Some(slot) => format!("{id} · {slot}"),
                None => id,
            }),
    );
    let link = device.join("driver");
    match fs::read_link(&link) {
        Ok(target) if link.is_dir() => {
            if let Some(name) = target
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| safe_token(n))
            {
                adapter.driver_name = Some(name.to_owned());
                // A passthrough or placeholder driver cannot present local tape devices.
                adapter.driver = match name {
                    "vfio-pci" | "pci-stub" | "xen-pciback" | "uio_pci_generic" => Driver::Problem,
                    _ => Driver::Bound,
                };
                adapter.driver_version =
                    attr(&link, "module/version").ok().filter(|v| safe_token(v));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => adapter.driver = Driver::Missing,
        _ => {}
    }
    // Hot-unplug or address reuse must not produce an installation prompt.
    if number(&device, "vendor", 4)? != vendor || number(&device, "device", 4)? != product {
        return Err(ErrorKind::NotFound.into());
    }
    Ok(Some(adapter))
}

fn link_speed(device: &Path) -> Option<u16> {
    let rate = |speed, lanes| {
        let value = attr(device, speed).ok()?;
        let speed = value.strip_suffix(" Gb/s")?;
        let gbps = speed
            .strip_suffix(".0")
            .unwrap_or(speed)
            .parse::<u16>()
            .ok()?;
        let count = attr(device, lanes).ok()?.parse::<u16>().ok()?;
        gbps.checked_mul(count).filter(|n| *n > 0)
    };
    let rx = rate("rx_speed", "rx_lanes")?;
    (rx == rate("tx_speed", "tx_lanes")?).then_some(rx)
}

// On domains with PCIe disabled, user authorization will not create a tunnel.
fn needs_approval(bus: &Path, bridge: &Path) -> bool {
    let Some((id, _)) = bridge
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.split_once('-'))
    else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && matches!(attr(bridge, "authorized").as_deref(), Ok("0"))
        && matches!(
            attr(&bus.join(format!("domain{id}")), "security").as_deref(),
            Ok("user" | "secure")
        )
}

// Thunderbolt is optional. Only join an authorized, uniquely recognized bridge
// to an unambiguous PCI match. Direct PCI cards never depend on this bus.
fn thunderbolt(sys: &Path, adapters: &mut Vec<Adapter>, deadline: Instant) {
    let bus = sys.join("bus/thunderbolt/devices");
    let Ok(paths) = entries(&bus) else { return };
    let mut bridges = BTreeMap::<_, Vec<_>>::new();
    for path in paths {
        if Instant::now() >= deadline {
            return;
        }
        if let Ok(vendor) = attr(&path, "vendor_name")
            && let Ok(product) = attr(&path, "device_name")
            && let Some(label) = super::thunderbolt_model(&vendor, &product)
        {
            bridges.entry(label).or_default().push(path);
        }
    }
    for (label, paths) in bridges {
        let mut matching = adapters
            .iter_mut()
            .filter(|a| a.label.as_deref() == Some(label));
        if let Some(pci) = matching.next() {
            if let [bridge] = &paths[..]
                && matching.next().is_none()
                && matches!(attr(bridge, "authorized").as_deref(), Ok("1" | "2"))
            {
                pci.connection = Connection::Thunderbolt;
                pci.speed_gbps = link_speed(bridge);
                pci.source = "Linux PCI and Thunderbolt sysfs";
            }
            continue;
        }
        for bridge in paths {
            let connection = if needs_approval(&bus, &bridge) {
                Connection::ApprovalRequired
            } else {
                Connection::ThunderboltOnly
            };
            let mut adapter = Adapter::new(
                Model::Sas,
                connection,
                Driver::Unknown,
                "Linux Thunderbolt sysfs",
            );
            adapter.label = Some(label.into());
            adapter.speed_gbps = link_speed(&bridge);
            adapters.push(adapter);
        }
    }
}

fn scan(sys: &Path) -> io::Result<Vec<Adapter>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let sas_hosts = sas_controllers(sys);
    let mut adapters = Vec::new();
    for path in entries(&sys.join("bus/pci/devices"))? {
        if Instant::now() >= deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        if let Some(adapter) = controller(&path, &sas_hosts)? {
            adapters.push(adapter);
        }
    }
    thunderbolt(sys, &mut adapters, deadline);
    Ok(adapters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn pci(root: &Path, bus: u8, class: &str) -> PathBuf {
        let bus_dir = root.join("bus/pci/devices");
        fs::create_dir_all(&bus_dir).unwrap();
        let id = format!("0000:{bus:02x}:00.0");
        let path = root.join("devices/pci0000:00").join(&id);
        fs::create_dir_all(&path).unwrap();
        symlink(&path, bus_dir.join(id)).unwrap();
        fs::write(path.join("class"), class).unwrap();
        fs::write(path.join("vendor"), "0x1234\n").unwrap();
        fs::write(path.join("device"), "0xabcd\n").unwrap();
        path
    }

    fn bind(card: &Path, name: &str) {
        let target = card.join("drivers").join(name);
        fs::create_dir_all(target.join("module")).unwrap();
        fs::write(target.join("module/version"), "1.2.3\n").unwrap();
        symlink(target, card.join("driver")).unwrap();
    }

    #[test]
    fn direct_pci_cards_are_distinct_and_do_not_need_thunderbolt() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        bind(&pci(root, 1, "0x010700"), "example_sas");
        pci(root, 2, "0x010701");
        pci(root, 3, "0x010601");
        pci(root, 4, "0x010802");
        bind(&pci(root, 5, "0x010700"), "vfio-pci");
        let cards = scan(root).unwrap();
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].model, Model::Sas);
        assert_eq!(cards[0].connection, Connection::Pci);
        assert_eq!(cards[0].driver, Driver::Bound);
        assert_eq!(cards[0].driver_name.as_deref(), Some("example_sas"));
        assert_eq!(cards[0].driver_version.as_deref(), Some("1.2.3"));
        assert_eq!(cards[1].driver, Driver::Missing);
        assert_ne!(cards[0].label, cards[1].label);
        assert_eq!(cards[2].driver, Driver::Problem);
    }

    #[test]
    fn ambiguous_scsi_and_raid_require_positive_sas_host_evidence() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let scsi = pci(root, 1, "0x010000");
        pci(root, 2, "0x010400");
        assert!(
            scan(root)
                .unwrap()
                .iter()
                .all(|a| a.model == Model::Storage)
        );
        let host = scsi.join("host0/sas_host/host0");
        fs::create_dir_all(&host).unwrap();
        let hosts = root.join("class/sas_host");
        fs::create_dir_all(&hosts).unwrap();
        symlink(host, hosts.join("host0")).unwrap();
        let cards = scan(root).unwrap();
        assert_eq!(cards[0].model, Model::Sas);
        assert_eq!(cards[1].model, Model::Storage);
    }

    #[test]
    fn unavailable_or_incomplete_reads_never_mean_driver_missing() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(scan(root).is_err());
        let card = pci(root, 1, "0x010700");
        fs::write(card.join("driver"), "not a symlink").unwrap();
        assert_eq!(scan(root).unwrap()[0].driver, Driver::Unknown);
        fs::write(card.join("class"), "0x010700".repeat(512)).unwrap();
        assert!(scan(root).is_err());
        fs::remove_dir_all(&card).unwrap();
        assert!(scan(root).is_err());
        fs::remove_file(root.join("bus/pci/devices/0000:01:00.0")).unwrap();
        assert!(scan(root).unwrap().is_empty());
        assert!(controller(&card, &HashSet::new()).is_err());
    }

    #[test]
    fn bridge_approval_and_speed_are_never_inferred_from_another_card() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        pci(root, 1, "0x010700");
        let bridge = root.join("bus/thunderbolt/devices/0-1");
        fs::create_dir_all(&bridge).unwrap();
        let domain = root.join("bus/thunderbolt/devices/domain0");
        fs::create_dir_all(&domain).unwrap();
        fs::write(domain.join("security"), "user").unwrap();
        for (key, value) in [
            ("vendor_name", "ATTO Technology, Inc."),
            ("device_name", "ThunderLink SH 3128"),
            ("authorized", "0"),
            ("rx_speed", "20.0 Gb/s"),
            ("tx_speed", "20 Gb/s"),
            ("rx_lanes", "2"),
            ("tx_lanes", "2"),
        ] {
            fs::write(bridge.join(key), value).unwrap();
        }
        let cards = scan(root).unwrap();
        assert_eq!(cards[0].connection, Connection::Pci);
        assert_eq!(cards[1].connection, Connection::ApprovalRequired);
        assert_eq!(cards[1].driver, Driver::Unknown);
        fs::write(bridge.join("tx_lanes"), "1").unwrap();
        assert_eq!(link_speed(&bridge), None);
        fs::write(bridge.join("tx_lanes"), "2").unwrap();
        fs::write(domain.join("security"), "nopcie").unwrap();
        assert_eq!(
            scan(root).unwrap()[1].connection,
            Connection::ThunderboltOnly
        );
        fs::write(bridge.join("authorized"), "1").unwrap();
        assert_eq!(
            scan(root).unwrap()[1].connection,
            Connection::ThunderboltOnly
        );
        for bus in [2, 3] {
            let card = pci(root, bus, "0x010700");
            for (key, value) in [
                ("vendor", "0x117c"),
                ("device", "0x8070"),
                ("subsystem_vendor", "0x117c"),
                ("subsystem_device", "0x40ae"),
            ] {
                fs::write(card.join(key), value).unwrap();
            }
            let cards = scan(root).unwrap();
            assert_eq!(cards.len(), bus as usize);
            assert_eq!(cards[1].model, Model::Sas);
            assert_eq!(cards[1].label.as_deref(), Some("ATTO ThunderLink SH 3128"));
            if bus == 2 {
                assert_eq!(cards[1].connection, Connection::Thunderbolt);
                assert_eq!(cards[1].speed_gbps, Some(40));
            } else {
                assert!(cards.iter().all(|a| a.speed_gbps.is_none()));
            }
        }
    }
}
