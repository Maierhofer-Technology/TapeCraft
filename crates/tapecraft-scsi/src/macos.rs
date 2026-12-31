use super::Drive;
use std::collections::HashSet;

#[cfg(target_os = "macos")]
pub(super) fn discover() -> Result<Vec<Drive>, String> {
    // Keep the hierarchy. A depth-one listing turns each layer of one tape
    // device into an unrelated root. The shared output/time bounds still apply.
    let output = super::adapters::output(std::process::Command::new("/usr/sbin/ioreg").args([
        "-r",
        "-k",
        "Peripheral Device Type",
        "-l",
        "-w",
        "0",
    ]))?;
    Ok(parse(&String::from_utf8_lossy(&output)))
}

// Property names are defined in the macOS SDK's SCSICmds_INQUIRY_Definitions.h.
// In ioreg's preorder traversal the target and several layers of logical
// units may all report the same inquiry data. Prefer the device interface
// over child clients, falling back to the deepest recognizable tape per branch.
fn parse(text: &str) -> Vec<Drive> {
    let mut candidates = Vec::new();
    let mut path = Vec::new();
    let mut excluded = HashSet::new();
    let mut lines = text
        .lines()
        .map(|line| {
            let body = line.trim_start_matches([' ', '|', '\t']);
            (line.len() - body.len(), body)
        })
        .peekable();
    while let Some((indent, line)) = lines.next() {
        if !line.starts_with("+-o ") {
            continue;
        }
        // Even a non-tape or invalid sibling ends the preceding branch.
        while path.last().is_some_and(|&(depth, _, _)| depth >= indent) {
            path.pop();
        }
        let Some((_, header)) = line.rsplit_once(", id 0x") else {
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
        while let Some((_, line)) = lines.next_if(|(_, line)| !line.starts_with("+-o ")) {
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
            let unit = line.contains("<class IOSCSIMultipathedLogicalUnit,");
            if let Some(&(_, parent, is_unit)) = path.last() {
                if is_unit && !unit {
                    excluded.insert(id);
                    continue;
                }
                excluded.insert(parent);
            }
            path.push((indent, id, unit));
            candidates.push((id, drive));
        }
    }
    // A service may also appear under another root. Suppress ancestors
    // across the entire snapshot and emit each surviving registry ID once.
    candidates
        .into_iter()
        .filter_map(|(id, drive)| excluded.insert(id).then_some(drive))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_deepest_tape_even_when_ioreg_repeats_a_subtree() {
        let entries = parse(
            r#"
+-o Target  <class IOSCSITargetDevice, id 0xa, active>
  | {
  |   "Peripheral Device Type" = 1
  |   "Product Identification" = "LTO-8"
  | }
  +-o Unit  <class IOSCSIHierarchicalLogicalUnit, id 0xb, active>
    | "Peripheral Device Type" = 1
    | "Product Identification" = "LTO-8"
    +-o Unit  <class IOSCSIMultipathedLogicalUnit, id 0xc, active>
      | "Peripheral Device Type" = 1
      | "Vendor Identification" = "EXAMPLE"
      | "Product Identification" = "LTO-8"
      +-o Client  <class Client, id 0xd, active>
        | "Peripheral Device Type" = 1
        | "Product Identification" = "LTO-8"
+-o Client  <class Client, id 0xd, active>
    "Peripheral Device Type" = 1
    "Product Identification" = "LTO-8"
+-o Unit  <class IOSCSIHierarchicalLogicalUnit, id 0xb, active>
    "Peripheral Device Type" = 1
    "Product Identification" = "LTO-8"
+-o Unit  <class IOSCSIMultipathedLogicalUnit, id 0xc, active>
    "Peripheral Device Type" = 1
    "Product Identification" = "LTO-8"
"#,
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "ioreg:0xc");
        assert_eq!(entries[0].vendor, "EXAMPLE");
        assert_eq!(entries[0].generation, Some(8));
    }

    #[test]
    fn keeps_distinct_units_with_identical_models_and_ignores_changers() {
        let entries = parse(
            r#"
+-o Target  <class Target, id 0x10, active>
  | "Peripheral Device Type" = 1
  | "Product Identification" = "LTO-9"
  +-o Unit  <class Unit, id 0x11, active>
  |   "Peripheral Device Type" = 0x1
  |   "Product Identification" = "LTO-9"
  +-o Changer  <class Unit, id 0x12, active>
  |   "Peripheral Device Type" = 8
  |   "Product Identification" = "LTO-9"
  +-o Wrapper  <class Container, id 0x13, active>
    +-o Unit  <class Unit, id 0x14, active>
        "Peripheral Device Type" = 1
        "Product Identification" = "LTO-9"
+-o Target  <class Target, id 0x20, active>
  | "Peripheral Device Type" = 0x01
  | "Product Identification" = "LTO-9"
  +-o Unit  <class Unit, id 0x21, active>
      "Peripheral Device Type" = 1
"#,
        );
        let ids: Vec<_> = entries.iter().map(|drive| drive.id.as_str()).collect();
        assert_eq!(ids, ["ioreg:0x11", "ioreg:0x14", "ioreg:0x20"]);
    }

    #[test]
    fn a_sibling_subtree_cannot_hide_a_tape_or_borrow_its_fields() {
        let entries = parse(
            r#"
+-o Unit  <class Unit, id 0x30, active>
    "Peripheral Device Type" = 1
    "Product Identification" = "LTO-7"
    "Note" = "+-o text, id 0xdead, active"
+-o Broken  <class Unit, id invalid>
  | "Product Identification" = "LTO-6"
  +-o Unit  <class Unit, id 0x31, active>
  |   "Peripheral Device Type" = 1
  +-o Unit  <class Unit, id 0x32, active>
      "Peripheral Device Type" = 1
      "Product Identification" = "LTO-7"
"#,
        );
        let ids: Vec<_> = entries.iter().map(|drive| drive.id.as_str()).collect();
        assert_eq!(ids, ["ioreg:0x30", "ioreg:0x32"]);
    }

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
