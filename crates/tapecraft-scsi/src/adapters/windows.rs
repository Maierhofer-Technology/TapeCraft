//! A controller without a driver may have no SCSIAdapter setup class. Use PCI
//! class codes from both kinds of PnP IDs, including on directly attached cards.
use super::{Adapter, Connection, Driver, Model};

#[cfg(windows)]
pub(super) fn probe() -> Result<Vec<Adapter>, String> {
    use std::{path::PathBuf, process::Command};

    // A fixed local query. No profile, execution-policy override, interpolated
    // arguments, device instance IDs in stdout or localized console parsing.
    const QUERY: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$env:PSModulePath = $PSHOME + '\Modules'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$devices = Get-CimInstance -ClassName Win32_PnPEntity -Filter 'Present = TRUE AND DeviceID LIKE ''PCI%''' |
    Sort-Object -Property DeviceID
$rows = @(foreach ($d in $devices) {
    $ids = @((@($d.HardwareID) + @($d.CompatibleID)) -like 'PCI\*')
    if ($ids -match 'CC_01' -or $d.PNPClass -eq 'SCSIAdapter' -or !($ids -match 'CC_')) {
        $version = $null
        if ($d.Service) {
            try {
                $version = [string](Get-PnpDeviceProperty -InstanceId $d.DeviceID -KeyName 'DEVPKEY_Device_DriverVersion').Data
            } catch { }
        }
        @{
            ids = $ids
            scsi = ($d.PNPClass -eq 'SCSIAdapter')
            description = $d.Description
            code = $d.ConfigManagerErrorCode
            status = $d.Status
            service = $d.Service
            version = $version
        }
    }
})
ConvertTo-Json -Compress -Depth 3 -InputObject $rows
"#;
    let root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot is missing.")?);
    if !root.is_absolute() {
        return Err("Invalid Windows system directory.".into());
    }
    let shell = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let bytes = super::output(Command::new(shell).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        QUERY,
    ]))?;
    parse(&bytes)
}

#[derive(serde::Deserialize)]
struct Device {
    ids: Vec<String>,
    scsi: bool,
    description: Option<String>,
    code: Option<u32>,
    status: Option<String>,
    service: Option<String>,
    version: Option<String>,
}

fn parse(bytes: &[u8]) -> Result<Vec<Adapter>, String> {
    let devices: Vec<Device> = serde_json::from_slice(bytes)
        .map_err(|_| "Cannot read the Windows PCI inventory.".to_string())?;
    Ok(devices.into_iter().filter_map(adapter).collect())
}

// A public PCI vendor/product pair remains useful when there is no friendly
// name yet. Windows SUBSYS is the subsystem device followed by its vendor.
fn identity(fields: &str) -> Option<(String, Option<&'static str>)> {
    let mut parts = fields.split('&');
    let mut number = |prefix: &str, width| {
        let value = parts.next()?.strip_prefix(prefix)?;
        if value.len() != width || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(value, 16).ok()
    };
    let vendor = number("VEN_", 4)?;
    let device = number("DEV_", 4)?;
    let known = number("SUBSYS_", 8).and_then(|sub| {
        super::pci_model(vendor as u16, device as u16, sub as u16, (sub >> 16) as u16)
    });
    Some((format!("{vendor:04x}:{device:04x}"), known))
}

fn adapter(device: Device) -> Option<Adapter> {
    let mut class = None;
    let mut known = None;
    let mut pci = None;
    for id in device.ids {
        let upper = id.to_ascii_uppercase();
        let Some(fields) = upper.strip_prefix(r"PCI\") else {
            continue;
        };
        if known.is_none()
            && let Some((id, hint)) = identity(fields)
        {
            pci = Some(id);
            known = hint;
        }
        for field in fields.split('&') {
            if let Some(cc) = field.strip_prefix("CC_")
                && matches!(cc.len(), 4 | 6)
                && cc.bytes().all(|b| b.is_ascii_hexdigit())
            {
                class = u16::from_str_radix(&cc[..4], 16).ok();
            }
        }
    }
    let name = device
        .description
        .as_deref()
        .unwrap_or("")
        .to_ascii_uppercase();
    let words = || name.split(|c: char| !c.is_ascii_alphanumeric());
    let explicit_sas = words().any(|w| {
        w == "SAS"
            || w.strip_prefix("SAS")
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
    }) || name.contains("SERIAL ATTACHED SCSI");
    let unrelated = words().any(|w| {
        matches!(
            w,
            "AHCI" | "ISCSI" | "SATA" | "NVME" | "FIBRE" | "FCOE" | "VIRTUAL" | "VMD"
        )
    });

    // SCSI and RAID alone do not prove SAS support or access to a tape target.
    let model = if known.is_some()
        || class == Some(0x0107)
        || (explicit_sas && matches!(class, Some(0x0100 | 0x0104 | 0x0180)))
        || (explicit_sas && device.scsi && pci.is_some() && class.is_none())
    {
        Model::Sas
    } else if matches!(class, Some(0x0100 | 0x0104)) && !unrelated {
        Model::Storage
    } else {
        return None;
    };

    let service = device.service.filter(|s| {
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    });
    let driver = match device.code {
        Some(28) => Driver::Missing,
        Some(0) if service.is_some() && device.status.as_deref() == Some("OK") => Driver::Bound,
        Some(0 | 21 | 24..=26 | 45) | None => Driver::Unknown,
        Some(_) => Driver::Problem,
    };
    let mut report = Adapter::new(model, Connection::Pci, driver, "Windows PnP");
    report.label = known
        .map(str::to_owned)
        .or(device.description.filter(|s| {
            !s.trim().is_empty()
                && s.len() <= 96
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ()+,./&_-".contains(&b))
                && !words().any(|w| matches!(w, "SERIAL" | "WWN" | "SN"))
        }))
        .or(pci);
    if report.driver == Driver::Bound {
        report.driver_name = service;
        report.driver_version = device.version.filter(|v| {
            v.len() <= 32
                && v.split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        });
    }
    Some(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_pci_and_thunderbolt_hbas_use_per_device_evidence() {
        let devices = parse(br#"[
            {"ids":["PCI\\VEN_1234&DEV_5678", "pci\\cc_010700"],"scsi":true,
             "description":"Example HBA","code":0,"status":"OK","service":"hba_1","version":"2.3.4.5"},
            {"ids":["PCI\\VEN_117C&DEV_8070&SUBSYS_40AE117C&REV_06"],"scsi":false,"code":28},
            {"ids":["PCI\\VEN_117C&DEV_8070&SUBSYS_1234117C","PCI\\CC_0107"],"scsi":true,
             "code":22,"status":"Error","service":"disabled"},
            {"ids":["PCI\\VEN_1234&DEV_5678&CC_0100"],"scsi":true,"description":"SAS3008","code":0},
            {"ids":["PCI\\VEN_1234&DEV_5678&CC_0107"],"scsi":false,"code":28}
        ]"#).unwrap();
        assert_eq!(devices.len(), 5);
        assert_eq!(devices[0].model, Model::Sas);
        assert_eq!(devices[0].connection, Connection::Pci);
        assert_eq!(devices[0].driver, Driver::Bound);
        assert_eq!(devices[0].driver_name.as_deref(), Some("hba_1"));
        assert_eq!(devices[0].driver_version.as_deref(), Some("2.3.4.5"));
        assert_eq!(
            devices[1].label.as_deref(),
            Some("ATTO ThunderLink SH 3128")
        );
        assert_eq!(devices[1].driver, Driver::Missing);
        assert_eq!(devices[2].model, Model::Sas);
        assert_eq!(devices[2].label.as_deref(), Some("117c:8070"));
        assert_eq!(devices[2].driver, Driver::Problem);
        assert_eq!(devices[3].model, Model::Sas);
        assert_eq!(devices[3].driver, Driver::Unknown);
        assert_eq!(devices[4].model, Model::Sas);
        assert_eq!(devices[4].driver, Driver::Missing);
        assert_eq!(devices[4].label.as_deref(), Some("1234:5678"));
    }

    #[test]
    fn ambiguous_hardware_and_private_metadata_are_not_reported_as_ready() {
        let devices = parse(
            br#"[
            {"ids":["PCI\\CC_0104"],"scsi":true,"description":"RAID Controller","code":24},
            {"ids":["PCI\\CC_0107"],"scsi":true,"description":"Secret\nURL",
             "service":"bad\\instance","status":"OK","code":0},
            {"ids":["PCI\\CC_0108"],"scsi":true,"description":"NVM Express"},
            {"ids":["PCI\\CC_0106"],"scsi":true,"description":"SAS"},
            {"ids":["PCI\\CC_0104"],"scsi":true,"description":"SATA RAID"},
            {"ids":["PCI\\CC_0107ZZ"],"scsi":false},
            {"ids":["PCI\\VEN_117C&DEV_8070&SUBSYS_40AE117C0"],"scsi":false}
        ]"#,
        )
        .unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].model, Model::Storage);
        assert_eq!(devices[0].driver, Driver::Unknown);
        assert!(devices[1].label.is_none());
        assert!(devices[1].driver_name.is_none());
        assert_eq!(devices[1].driver, Driver::Unknown);
        assert!(parse(b"[]").unwrap().is_empty());
        assert!(parse(b"[{").is_err());
        assert!(parse(br#"[{"ids":"bad"}]"#).is_err());
    }
}
