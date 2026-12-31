use super::*;
use Action::*;

pub(super) fn run(action: Action, input: Arguments, access: &Access) -> Result<Outcome, String> {
    let id = input
        .drive_id
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .ok_or("Select a tape drive")?;
    if action == WriteTape {
        access.allow_tape_write(id)?;
        if input.confirmation.as_deref() != Some("WRITE BLANK LTO-8") {
            return Err(
                "Type WRITE BLANK LTO-8 to confirm formatting a blank test cartridge.".into(),
            );
        }
        if !matches!(input.compression.as_deref(), Some("off" | "hardware")) {
            return Err("Compression must be off or hardware.".into());
        }
        validate_volume(
            input.volume_id.as_deref().unwrap_or_default(),
            input.volume_name.as_deref().unwrap_or_default(),
        )?;
    }
    // Load once before discovery. The session consumes this validated selection
    // even if the external reference is replaced while waiting for the drive.
    let selection = if action == RestoreItem {
        Some(
            access.reference(
                input
                    .reference
                    .as_deref()
                    .ok_or("Select a reference file.")?,
            )?,
        )
    } else {
        None
    };
    let drive = scsi::discover()?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or("Drive no longer available. Refresh drives and select the current device.")?;
    if action == ReadCartridge {
        let media = scsi::media::read(&drive)?;
        return Ok(report(
            format!("Cartridge status · {} · {}", media.state, media.kind),
            "cartridge_status",
            json!({"matrix":scsi::media::matrix(drive.generation),"drive":drive,"media":media}),
        ));
    }
    if drive.generation != Some(8) {
        return Err("The initial LTFS transport requires an LTO-8 drive.".into());
    }
    #[cfg(target_os = "macos")]
    return session::run(action, &drive, input, access, selection);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = selection;
        Err("Direct LTFS operations currently require macOS.".into())
    }
}

#[cfg(target_os = "macos")]
mod session;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_write_authority_from_tool_arguments_or_confirmation_alone() {
        let root = tempfile::tempdir().unwrap();
        let access = Access::restricted(root.path(), root.path()).unwrap();
        let args = json!({"source":root.path(),"drive_id":"test","volume_id":"ABC123","volume_name":"Archive","compression":"off","confirmation":"WRITE BLANK LTO-8"});
        assert!(
            execute("write_tape", args.clone(), &access)
                .err()
                .unwrap()
                .contains("disabled")
        );
        let access = access.with_blank_tape("different").unwrap();
        assert!(
            execute("write_tape", args.clone(), &access)
                .err()
                .unwrap()
                .contains("disabled")
        );
        for (field, invalid) in [("compression", "auto"), ("confirmation", "yes")] {
            let mut bad = args.clone();
            bad[field] = json!(invalid);
            assert!(execute("write_tape", bad, &Access::local()).is_err());
        }
    }
}
