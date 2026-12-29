//! Derive recommendations once. A system-wide drive count is never a
//! controller-to-target mapping.
use super::{Outcome, report, scsi};
use scsi::adapters::{self, Adapter, Connection, Driver, Model};
use serde_json::{Value, json};

/// Only these links may be opened by a desktop click. No device input or
/// operating system output participates in URL construction.
pub const SUPPORT: &[(&str, &str)] = &[
    (
        "Broadcom / LSI",
        "https://www.broadcom.com/support/download-search?pg=Storage+Adapters%2C+Controllers%2C+and+ICs",
    ),
    (
        "Microchip / Adaptec",
        "https://www.microchip.com/en-us/support",
    ),
    (
        "Dell",
        "https://www.dell.com/support/home/en-us?app=drivers",
    ),
    ("HPE", "https://support.hpe.com/connect/s/"),
    ("ATTO", "https://www.atto.com/support/software-downloads/"),
    (
        "ATTO ThunderLink SH 3128",
        "https://www.atto.com/support/software-downloads/?product=thunderlink&tax%5Bwpdmcategory%5D=thunderlink-sh3128",
    ),
];

fn guide(os: &str) -> Value {
    let driver = match os {
        "macos" => {
            "In System Information, check PCI and the controller driver. For a missing driver, use the signed package for your Mac and macOS version. Activate the driver in its app. If prompted, allow it in System Settings → General → Login Items & Extensions → Drivers. Check required background services there too."
        }
        "windows" => {
            "Check Device Manager → Storage controllers and Other devices. Look up the card or server model and Windows version. If required, install the manufacturer's signed driver before the first connection. Check Device status and the Driver tab, then look under Tape drives."
        }
        "linux" => {
            "Check the controller and ‘Kernel driver in use’ with lspci -nnk. Prefer your distribution's kernel driver. If unbound, check the exact PCI ID, kernel version and Secure Boot requirements with your distributor or card vendor. Check SCSI device permissions separately."
        }
        _ => "Check the controller and driver in the system device inventory.",
    };
    json!({
        "pci":"For an internal card, check the slot and firmware inventory. Shut down and disconnect power before reseating hardware. Confirm the adapter supports SAS tape targets. A RAID-only controller may hide them.",
        "thunderbolt":"For an external adapter, check power, a direct Thunderbolt cable and authorization for the known accessory. A USB-C plug alone does not establish a Thunderbolt link.",
        "driver":driver,
        "sas":"Follow the drive manual. With the drive off, check the SAS cable and power. Start the drive without a cartridge, wait for initialization and check again.",
        "support":SUPPORT.iter().map(|(name,url)|json!({"name":name,"url":url})).collect::<Vec<_>>(),
    })
}

fn describe(a: &Adapter, drives: Option<usize>, guide: &Value) -> Value {
    let (connection, driver) = (a.connection, a.driver);
    let link = match connection {
        Connection::Pci => "PCI / PCIe",
        Connection::Thunderbolt => "PCIe via Thunderbolt",
        Connection::ThunderboltOnly => "Thunderbolt only",
        Connection::ApprovalRequired => "Thunderbolt authorization pending",
        Connection::CableFailed => "Thunderbolt link failed",
        Connection::Unknown => "Connection unknown",
    };
    let driver_label = match driver {
        Driver::Missing => "No driver bound",
        Driver::ApprovalRequired => "Approval pending",
        Driver::Problem => "Needs attention",
        Driver::Bound => "Driver active",
        Driver::Unknown => "Driver status unknown",
    };
    let (status, headline, instruction) = match (connection, a.model, driver) {
        (Connection::CableFailed, _, _) => (
            "check_cable",
            "Check the Thunderbolt cable",
            "The connection fell back to USB. Use a certified Thunderbolt cable and connect the powered adapter directly.",
        ),
        (Connection::ApprovalRequired, _, _) => (
            "authorize",
            "Allow the adapter",
            "Authorize only the expected Thunderbolt device in the operating system, then check again.",
        ),
        (Connection::ThunderboltOnly, _, _) => (
            "check_tunnel",
            "PCIe controller not visible",
            "Check accessory authorization, power and the Thunderbolt connection. Reconnect and check again.",
        ),
        (_, Model::Storage, _) => (
            "candidate",
            "SAS support unconfirmed",
            "This SCSI or RAID controller may be unrelated. Confirm the exact model and support for tape devices before changing any driver.",
        ),
        (_, _, Driver::ApprovalRequired) => (
            "approve_driver",
            "Allow the installed driver",
            "Open System Settings → General → Login Items & Extensions → Drivers and approve the matching extension. Check any required background services.",
        ),
        (_, _, Driver::Missing) => (
            "check_driver",
            "Check the controller driver",
            guide["driver"].as_str().unwrap(),
        ),
        (_, _, Driver::Problem) => (
            "driver_problem",
            "Check driver status",
            "Inspect the controller's system status. Check for disabled hardware, a driver error or assignment to a virtual machine.",
        ),
        (_, _, Driver::Unknown) => (
            "unknown_driver",
            "Verify the driver",
            "Driver binding could not be verified. Check the system device inventory before making changes.",
        ),
        (_, _, Driver::Bound) if a.no_sas_cable == Some(true) => (
            "no_sas_cable",
            "No SAS cable detected",
            guide["sas"].as_str().unwrap(),
        ),
        (_, _, Driver::Bound) if drives == Some(0) => (
            "check_drive",
            "No tape drive detected",
            guide["sas"].as_str().unwrap(),
        ),
        (_, _, Driver::Bound) if drives.is_none() => (
            "unknown_drives",
            "Drive inventory unavailable",
            "The controller driver is active. Check system access to tape device information and try again.",
        ),
        (_, _, Driver::Bound) => (
            "bound",
            "Controller driver active",
            "Check the listed tape drives against your hardware. The system inventory does not establish which controller each drive uses.",
        ),
    };
    let mut row = json!(a);
    row["connection_label"] = json!(link);
    row["driver_label"] = json!(driver_label);
    row["driver_display"] = json!(match a.driver_name.as_deref() {
        Some("com.atto.esashba4driver") => Some("ExpressSAS 4"),
        name => name,
    });
    row["target_label"] = json!(match status {
        "candidate" => "SAS support unconfirmed",
        "no_sas_cable" => "Cable disconnected",
        "check_drive" => "No tape drive reported",
        "bound" => "See system-wide drive list",
        _ => "Unverified",
    });
    row["status"] = json!(status);
    row["headline"] = json!(headline);
    row["instruction"] = json!(instruction);
    row
}

fn build(
    controllers: Result<Vec<Adapter>, String>,
    inventory: Result<Vec<scsi::Drive>, String>,
) -> Outcome {
    let guide = guide(std::env::consts::OS);
    let count = inventory.as_ref().ok().map(Vec::len);
    let cards = controllers.as_deref().unwrap_or_default();
    let drives = inventory.as_deref().unwrap_or_default();
    let rows: Vec<_> = cards
        .iter()
        .take(64)
        .map(|a| describe(a, count, &guide))
        .collect();
    let (status, headline, instruction) = match rows.as_slice() {
        [] if controllers.is_err() => (
            "unavailable",
            "Adapter inventory unavailable",
            "Check system access or use the offline steps below. No conclusion about a missing driver is possible.",
        ),
        [] if count.is_some_and(|n| n > 0) => (
            "no_adapter",
            "No SAS controller identified",
            "The system reports tape drives. Their connection type could not be determined.",
        ),
        [] => (
            "no_adapter",
            "No SAS controller detected",
            "Check the PCIe card or external adapter. You can also prepare the driver before connecting hardware.",
        ),
        [one] => (
            one["status"].as_str().unwrap(),
            one["headline"].as_str().unwrap(),
            one["instruction"].as_str().unwrap(),
        ),
        _ => (
            "multiple",
            "Review the controllers",
            "Check each controller separately. Tape drives are listed for this computer as a whole.",
        ),
    };
    report(
        headline,
        "adapter_inventory",
        json!({
           "platform":std::env::consts::OS, "physical_io":false,
           "status":status,"instruction":instruction,"guide":guide,
           "adapter_error":controllers.as_ref().err(),"drive_error":inventory.as_ref().err(),
           "adapters":rows,"adapter_count":controllers.as_ref().ok().map(Vec::len),
           "drives": &drives[..drives.len().min(64)],"drive_count":count,
           "truncated":cards.len()>64 || drives.len()>64,
        }),
    )
}
pub(super) fn diagnose() -> Outcome {
    build(adapters::probe(), scsi::discover())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(model: Model, driver: Driver) -> Adapter {
        Adapter {
            model,
            label: None,
            driver,
            driver_name: None,
            driver_version: None,
            source: "fixture",
            connection: Connection::Pci,
            speed_gbps: None,
            no_sas_cable: None,
        }
    }

    #[test]
    fn absence_failure_and_ambiguous_cards_do_not_recommend_an_install() {
        let missing = build(Ok(vec![]), Ok(vec![]));
        assert_eq!(missing.details["status"], "no_adapter");
        let unavailable = build(Err("blocked".into()), Err("blocked".into()));
        assert_eq!(unavailable.details["status"], "unavailable");
        assert!(unavailable.details["drive_count"].is_null());
        for (model, driver, status) in [
            (Model::Storage, Driver::Missing, "candidate"),
            (Model::Sas, Driver::Missing, "check_driver"),
            (Model::Sas, Driver::Unknown, "unknown_driver"),
            (Model::Sas, Driver::Bound, "check_drive"),
            (Model::Sas, Driver::Problem, "driver_problem"),
        ] {
            let out = build(Ok(vec![card(model, driver)]), Ok(vec![]));
            assert_eq!(out.details["status"], status);
            assert_eq!(out.details["adapters"][0]["headline"], out.summary);
        }
    }

    #[test]
    fn host_drives_do_not_prove_a_mapping_or_cable_state() {
        let active = card(Model::Sas, Driver::Bound);
        let mut unplugged = active.clone();
        unplugged.no_sas_cable = Some(true);
        let report = build(
            Ok(vec![active.clone(), unplugged]),
            Ok(vec![scsi::Drive {
                id: "1".into(),
                vendor: "Example".into(),
                model: "LTO".into(),
                generation: None,
            }]),
        );
        assert_eq!(report.details["status"], "multiple");
        assert_eq!(report.details["adapters"][0]["status"], "bound");
        assert_eq!(report.details["adapters"][1]["status"], "no_sas_cable");
        assert_eq!(
            build(Ok(vec![active]), Err("blocked".into())).details["status"],
            "unknown_drives"
        );
    }
    #[test]
    fn instructions_and_links_work_offline() {
        for (os, marker) in [
            ("windows", "Device Manager"),
            ("linux", "lspci"),
            ("macos", "System Settings"),
        ] {
            let steps = guide(os);
            assert!(steps["driver"].as_str().unwrap().contains(marker));
            assert_eq!(steps["support"].as_array().unwrap().len(), SUPPORT.len());
            assert!(SUPPORT.iter().all(|(_, url)| url.starts_with("https://")));
        }
    }
}
