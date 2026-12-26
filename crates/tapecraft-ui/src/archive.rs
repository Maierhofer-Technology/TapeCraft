use super::*;
#[derive(Default)]
pub(super) struct Form {
    pub(super) invalid_path: bool,
    source: String,
    pub(super) archive: String,
    pub(super) destination: String,
    pub(super) drive: usize,
    medium: usize,
}
const MEDIA: [&str; 7] = ["5", "6", "7", "8", "9", "10", "M8"];
impl Form {
    pub(super) fn args(&self, spec: &Spec) -> Value {
        let mut input = json!({});
        for field in spec.fields {
            input[field.key()] = match field {
                Field::Version => unreachable!("Updates own the version field"),
                Field::Source => json!(self.source),
                Field::Archive => json!(self.archive),
                Field::Destination => json!(self.destination),
                Field::Drive => json!(5 + self.drive),
                Field::Medium => json!(MEDIA[self.medium]),
            };
        }
        input
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, spec: &Spec) -> bool {
        let mut changed = false;

        for field in spec.fields {
            let (label, value) = match field {
                Field::Drive | Field::Medium => {
                    let drive = *field == Field::Drive;
                    let current = if drive {
                        &mut self.drive
                    } else {
                        &mut self.medium
                    };
                    ui.label(if drive {
                        "Drive generation"
                    } else {
                        "Cartridge"
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (i, name) in MEDIA.iter().enumerate().take(if drive { 6 } else { 7 }) {
                            let label = if *name == "M8" {
                                "M8".into()
                            } else {
                                format!("LTO-{name}")
                            };
                            changed |= ui.selectable_value(current, i, label).changed();
                        }
                    });
                    continue;
                }
                Field::Version => unreachable!("Updates own the version field"),
                Field::Source => ("Source folder", &mut self.source),
                Field::Archive => ("Archive folder", &mut self.archive),
                Field::Destination => ("New destination folder", &mut self.destination),
            };
            let dest = *field == Field::Destination;
            let response = ui.label(label);
            ui.horizontal(|ui| {
                let editor = TextEdit::singleline(value).hint_text(if dest {
                    "Choose a parent or type a new path"
                } else {
                    "Choose a folder or type an absolute path"
                });
                let edited = ui
                    .add_sized([ui.available_width() - 122., 34.], editor)
                    .labelled_by(response.id)
                    .changed();
                if edited {
                    self.invalid_path = false;
                    changed = true;
                }
                if ui
                    .button(if dest { "Parent…" } else { "Browse…" })
                    .clicked()
                    && let Some(mut path) = rfd::FileDialog::new().set_title(label).pick_folder()
                {
                    if dest {
                        path.push(if spec.action == Action::Create {
                            "TapeCraft Archive"
                        } else {
                            "Restored files"
                        });
                    }
                    self.invalid_path = false;
                    if let Some(name) = path.to_str() {
                        *value = name.to_owned();
                    } else {
                        value.clear();
                        self.invalid_path = true;
                    }
                    changed = true;
                }
            });
        }
        if self.invalid_path {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Choose a folder with a UTF-8 path.",
            );
        }
        changed
    }
}

pub(super) fn activity(ui: &mut Ui, out: &Outcome) {
    ui.label(RichText::new(&out.summary).strong().size(15.));
    if let Some(drives) = out.details["drives"].as_array() {
        for d in drives {
            ui.label(format!(
                "{} {}   ·   {}",
                d["vendor"].as_str().unwrap_or_default(),
                d["model"].as_str().unwrap_or_default(),
                d["id"].as_str().unwrap_or_default()
            ));
        }
    }
    if let Some(files) = out.details["preview"].as_array() {
        ui.add_space(3.);
        for row in files {
            let hash = row["sha256"].as_str().unwrap_or_default();
            ui.horizontal(|ui| {
                let path = row["path"].as_str().unwrap_or_default();
                let width = (ui.available_width() - 205.).max(60.);
                ui.add_sized(
                    [width, 20.],
                    Label::new(RichText::new(path).monospace().size(13.)).truncate(),
                )
                .on_hover_text(path);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(caption(ui, hash.get(..12).unwrap_or(hash)).monospace())
                        .on_hover_text(hash);
                    ui.label(caption(ui, &format!("{} B", row["bytes"])));
                });
            });
        }
        if out.details["truncated"] == true {
            ui.label(caption(
                ui,
                "First 50 files shown. The manifest contains the full catalog.",
            ));
        }
    }
}
