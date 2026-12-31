//! The drive picker only uses the current tab's inventory. Reading a cartridge
//! requires a separate click, even when there is exactly one drive.
use super::*;

impl Tab {
    fn choose_drive(&mut self, i: usize) {
        self.selected = Some(i);
        self.outcome = None;
        self.form.confirmation.clear();
        if let Some(g) = self.drives()[i]["generation"]
            .as_u64()
            .filter(|v| (5..=10).contains(v))
        {
            self.form.drive = g as usize - 5;
        }
    }

    pub(super) fn preselect_cartridge_drive(&mut self) {
        if spec(self.active).fields.contains(&Field::DriveId) && self.drives().len() == 1 {
            self.choose_drive(0);
        }
    }

    pub(super) fn cartridge_drive_id(&self) -> Option<&str> {
        if self.setup_job.is_some() {
            return None;
        }
        self.drives().get(self.selected?)?["id"]
            .as_str()
            .filter(|id| !id.trim().is_empty())
    }

    pub(super) fn has_lto8_drive(&self) -> bool {
        self.selected
            .and_then(|i| self.drives().get(i))
            .is_some_and(|drive| drive["generation"] == 8)
    }

    pub(super) fn drive_choices(&mut self, ui: &mut Ui) {
        for i in 0..self.drives().len() {
            let drive = &self.drives()[i];
            let text = format!(
                "{} {}   ·   {}",
                drive["vendor"].as_str().unwrap_or_default(),
                drive["model"].as_str().unwrap_or_default(),
                drive["id"].as_str().unwrap_or_default()
            );
            if ui
                .add_sized(
                    [ui.available_width(), 42.],
                    Button::selectable(self.selected == Some(i), &text).truncate(),
                )
                .on_hover_text(text)
                .clicked()
            {
                self.choose_drive(i);
            }
        }
    }

    pub(super) fn tape_picker(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Tape drive");
            if ui
                .add_enabled(self.setup_job.is_none(), Button::new("Check connections"))
                .clicked()
            {
                self.form.confirmation.clear();
                self.outcome = None;
                self.check_adapters(ui.ctx());
            }
        });
        if self.setup_job.is_some() {
            ui.label("Checking connections…");
        } else if let Some(Err(message)) = &self.inventory {
            ui.colored_label(ui.visuals().error_fg_color, message);
        } else if self.drives().is_empty() {
            ui.label("Connect a tape drive and check connections.");
        } else {
            if self.selected.is_none() {
                ui.label("Choose a tape drive");
            }
            self.drive_choices(ui);
            if self.active != Action::ReadCartridge
                && self.selected.is_some()
                && !self.has_lto8_drive()
            {
                ui.strong("Direct LTFS operations require an identified LTO-8 drive.");
            }
        }
    }

    pub(super) fn cartridge(&mut self, ui: &mut Ui) {
        let action = spec(Action::ReadCartridge);
        ui.label(RichText::new(action.label).size(28.));
        ui.label(action.help);
        ui.add_space(6.);
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                self.tape_picker(ui);
                ui.horizontal_wrapped(|ui| {
                    let read = Button::new(RichText::new("Read cartridge").color(WHITE).strong())
                        .min_size(vec2(135., 32.))
                        .fill(PLUM)
                        .corner_radius(6);
                    if ui.add_enabled(self.can_submit(), read).clicked() {
                        self.start(ui.ctx());
                    }
                    if ui
                        .button(format!("{}…", spec(Action::Compatibility).label))
                        .clicked()
                    {
                        self.select(Action::Compatibility);
                    }
                });
            });
        });
        ui.label(caption(ui, "Use Index tape on macOS to read the VOLSER, volume name and LTFS UUID. This moves the tape and requires TapeCraft’s initial LTO-8 layout."));
        if cfg!(target_os = "macos")
            && self.has_lto8_drive()
            && ui
                .add_enabled(self.job.is_none(), Button::new("Index tape…"))
                .clicked()
        {
            self.select(Action::IndexTape);
            return;
        }
        ui.add_space(6.);
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading cartridge status…");
            });
        } else if let Some(result) = &self.outcome {
            match result {
                Ok(out)
                    if self
                        .cartridge_drive_id()
                        .is_some_and(|id| out.details["drive"]["id"] == id) =>
                {
                    ui.label(caption(
                        ui,
                        "Last check   ·   Read the cartridge again after a media change.",
                    ));
                    if ui.available_width() >= 710. {
                        ui.columns(2, |cols| {
                            status(&mut cols[0], out);
                            matrix(&mut cols[1], &out.details);
                        });
                    } else {
                        status(ui, out);
                        matrix(ui, &out.details);
                    }
                }
                Ok(_) => {
                    ui.label("The selected drive changed. Refresh the drive list.");
                }
                Err(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                }
            }
        }
    }
}

fn flag(value: &Value) -> &'static str {
    match value.as_bool() {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unknown",
    }
}

fn quantity(value: &Value, suffix: &str) -> String {
    value
        .as_u64()
        .map(|n| format!("{n}{suffix}"))
        .unwrap_or_else(|| "Unknown".into())
}

fn status(ui: &mut Ui, out: &Outcome) {
    let media = &out.details["media"];
    let state = match media["state"].as_str() {
        Some("ready") => "Ready",
        Some("not_ready") => "Not ready",
        Some("cleaning") => "Cleaning",
        Some("no_medium") => "No cartridge loaded",
        Some("busy") => "Drive busy",
        _ => "Status unavailable",
    };
    card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(state).size(18.).strong());
        match media["state"].as_str() {
            Some("busy") => {
                ui.label("Wait until the drive is idle, then check again.");
            }
            Some("not_ready") => {
                ui.label("Wait for the drive to finish loading or report an error.");
            }
            Some("unavailable") if !cfg!(target_os = "macos") => {
                ui.label("Cartridge status currently requires macOS.");
            }
            Some("unavailable") => {
                ui.label("The drive could not report cartridge status.");
            }
            _ => {}
        }
        if let Some(sense) = media["sense"].as_str() {
            ui.label(caption(ui, sense));
        }
        if media["state"] != "ready" && media["state"] != "cleaning" {
            return;
        }
        let kind = match media["kind"].as_str() {
            Some("data") => "Data",
            Some("worm") => "WORM",
            Some("cleaning") => "Cleaning",
            _ => "Unknown",
        };
        let cartridge = match media["generation"].as_u64() {
            Some(0x88) => format!("M8 · {kind}"),
            Some(g) => format!("LTO-{g} · {kind}"),
            None => kind.to_owned(),
        };
        ui.separator();
        Grid::new("media-status").min_col_width(0.).show(ui, |ui| {
            for (key, value) in [
                ("Cartridge", cartridge),
                ("Write protected", flag(&media["write_protected"]).into()),
                ("LTFS hint", flag(&media["ltfs_hint"]).into()),
                ("Partitions", quantity(&media["partitions"], "")),
                (
                    "Partition 0 free",
                    quantity(&media["remaining_mib"], " MiB"),
                ),
                ("Partition 0 size", quantity(&media["maximum_mib"], " MiB")),
                ("Loads", quantity(&media["loads"], "")),
                ("Lifetime written", quantity(&media["written_mb"], " MiB")),
            ] {
                ui.label(caption(ui, key));
                ui.label(value);
                ui.end_row();
            }
        });
        ui.separator();
        ui.strong("Counters cannot prove a tape is blank.");
        ui.label(caption(
            ui,
            "Keep unknown tapes write-protected. An LTFS hint does not verify the tape index.",
        ));
    });
}

fn matrix(ui: &mut Ui, details: &Value) {
    card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let title = details["drive"]["generation"].as_u64()
            .map(|g| format!("LTO-{g} drive compatibility"))
            .unwrap_or_else(|| "Drive compatibility".to_owned());
        ui.label(RichText::new(title).size(18.).strong());
        let Some(rows) = details["matrix"].as_array().filter(|v| !v.is_empty()) else {
            ui.label("No compatibility data for this drive.");
            return;
        };
        ui.separator();
        Grid::new("media-matrix").striped(true).min_col_width(0.).show(ui, |ui| {
            for heading in ["Medium", "Read", "Write", "WORM"] {
                ui.strong(heading);
            }
            ui.end_row();
            for row in rows {
                let label = match row["medium"].as_str() {
                    Some("M8") => "M8".into(),
                    Some("cleaning") => "Cleaning".into(),
                    Some(s) => format!("LTO-{s}"),
                    None => "Unknown".into(),
                };
                ui.label(label);
                for key in ["read", "write", "worm"] {
                    ui.label(flag(&row[key]));
                }
                ui.end_row();
            }
        });
        ui.separator();
        ui.label(caption(ui, "Generation support only. The WORM column shows read support for write-once media. Cleaning cartridges service the drive."));
    });
}
