# Set up a SAS adapter

Open **Set up adapter** from the sidebar, the File menu or the start page. You can open it before connecting hardware. If startup discovery is enabled and no drives are found, the start page shows a compact check. The desktop continues to support archive work while the check runs. Use **Check again** after a change or **Refresh drives** to return to the tape list. Nothing is installed by the check.

## Follow the connection

1. **Identify the controller.** Check the exact model and OS support. An internal PCIe SAS host bus adapter needs no Thunderbolt connection. Verify the slot in the system hardware inventory. For an external adapter check power, a direct Thunderbolt cable and authorization for the expected accessory. The USB-C connector alone cannot establish the connection type.
2. **Check the driver.** A visible PCI function may have no working driver. A driver package on disk may be inactive. Resolve the specific status shown for each controller. SCSI or RAID alone cannot establish that the controller supports SAS tape devices. Check the vendor's tape support before changing anything.
3. **Connect the tape drive.** Follow the hardware manuals. Check port type, SAS cable and drive power. Start the drive empty and let it initialize. Repeat the check. The tape list covers the whole computer. A tape drive elsewhere on the host does not verify this particular cable or controller.

## Driver help by OS

- **macOS** — Look in System Information under PCI and, if relevant, Thunderbolt/USB4. Choose a package for the exact macOS version and processor. Open the installed driver app and activate its extension. If prompted, use [Login Items & Extensions](https://support.apple.com/de-de/guide/mac-help/mtusr003/27/mac/27) to allow the matching driver and any required background service. For example, the SH 3128 uses ExpressSAS 4 in [ATTO360 Storage](https://www.atto.com/support/software-downloads/?product=thunderlink&tax%5Bwpdmcategory%5D=thunderlink-sh3128). Read the package instructions for activation and restart requirements.
- **Windows** — Look in Device Manager under Storage controllers, Other devices and Tape drives. Check hardware IDs, Device status and Driver. Follow the manufacturer's installation order. Some [external adapters](https://www.atto.com/wp-content/uploads/WebCollateral/manuals/ATTO_ThunderLink_IO_Manual.pdf#page=3) require the signed driver before the first connection. Check the server manufacturer's package for an OEM card.
- **Linux** — Check PCI class, ID and the bound driver with `lspci -nnk`. Prefer the distribution's supported kernel module. Check kernel and Secure Boot compatibility before installing a vendor module. Check [Thunderbolt authorization](https://docs.kernel.org/admin-guide/thunderbolt.html) only for external equipment. Check SCSI permissions separately.

The connection guide is available offline. Support links in the desktop open external sites only when clicked. Other suppliers work with the same inventory rules. Keep offline copies of the correct original packages and instructions for disaster recovery. Test installation on a clean spare machine before relying on them.

## What the status proves

The [shared command](AUTOMATION.md) distinguishes an unavailable query from an empty result. It never uses a drive count as a test of driver binding. Review every row when multiple controllers appear.

| Status | Meaning |
| --- | --- |
| `no_adapter`, `unavailable` | No matching PCI or recognized external evidence, or no usable controller inventory. |
| `multiple`, `candidate` | Check each adapter. A possible SCSI/RAID controller needs independent confirmation. |
| `authorize`, `check_cable`, `check_tunnel` | A recognized external adapter reports pending authorization, failed negotiation or no corresponding PCI function. |
| `check_driver`, `approve_driver`, `driver_problem`, `unknown_driver` | Driver unbound, approval pending, system problem, or insufficient evidence. |
| `check_drive`, `unknown_drives`, `no_sas_cable`, `bound` | A driver is active. The tape inventory is empty, unavailable, independently supplemented by cable evidence, or contains devices. |

PCI class 0107 is the generic starting point. On macOS TapeCraft inspects IORegistry PCI children, system profiler metadata and registered extensions. On Windows a fixed local PowerShell query reads present PCI PnP devices, class codes, status and service. On Linux it reads PCI, SAS host and driver metadata from sysfs. Hardware and driver coverage varies. Windows can report PCI without identifying an external bridge. Missing optional version, speed or cable information stays unknown.

On macOS, with a single matching ExpressSAS 4 controller and its authenticated installed ATTO utility, TapeCraft can additionally read local SAS port status with `atsasinfo -i all -p`. It reports a disconnected cable only for an unambiguous complete eight-PHY result. Other controllers and systems work without this utility. No vendor tool is distributed. The check never issues a tape command, changes a driver, flashes firmware or grants system permissions. Avoid sharing raw inventory or support screenshots without reviewing the contents.
