use super::*;
#[derive(Default)]
pub(super) struct Form {
    pub(super) ltfs: ltfs::Inputs,
    pub(super) invalid_path: bool,
    source: String,
    index_file: String,
    pub(super) archive: String,
    pub(super) destination: String,
    pub(super) destination_error: Option<String>,
    pub(super) drive: usize,
    medium: usize,
    pub(super) tape_source: String,
    pub(super) volume_id: String,
    pub(super) volume_name: String,
    pub(super) volume_uuid: String,
    pub(super) reference: reference::Reference,
    pub(super) catalog: String,
    pub(super) query: String,
    pub(super) page_offset: u32,
    pub(super) hardware_compression: bool,
    pub(super) confirmation: String,
}
const MEDIA: [&str; 7] = ["5", "6", "7", "8", "9", "10", "M8"];
const CONFIRM_WRITE: &str = "WRITE BLANK LTO-8";
impl Tab {
    pub(super) fn can_submit(&self) -> bool {
        if self.job.is_some()
            || (matches!(self.active, Action::RestoreItem | Action::ExportCatalog)
                && matches!(self.outcome, Some(Ok(_))))
        {
            return false;
        }
        let direct = || {
            cfg!(target_os = "macos")
                && self.cartridge_drive_id().is_some()
                && self.has_lto8_drive()
        };
        match self.active {
            action if ltfs::is_offline(action) => self.can_submit_ltfs(),
            Action::ReadCartridge => self.cartridge_drive_id().is_some(),
            Action::IndexTape => direct(),
            Action::SearchCatalog => !self.form.catalog.trim().is_empty(),
            Action::ExportCatalog => {
                !self.form.catalog.trim().is_empty()
                    && self.form.volume_uuid.len() == 36
                    && self.form.has_destination()
            }
            Action::RestoreItem => {
                direct() && self.form.reference.valid() && self.form.has_destination()
            }
            Action::ReadTape => direct() && !self.form.destination.is_empty(),
            Action::WriteTape => {
                direct()
                    && !self.form.tape_source.is_empty()
                    && core::validate_volume(&self.form.volume_id, &self.form.volume_name).is_ok()
                    && self.form.confirmation == CONFIRM_WRITE
            }
            _ => true,
        }
    }

    // Consume this exact confirmation before handing the request to the worker.
    // A retry after any error always requires a fresh confirmation.
    pub(super) fn take_request(&mut self) -> Option<Value> {
        if !self.can_submit() {
            return None;
        }
        if matches!(self.active, Action::RestoreItem | Action::ExportCatalog)
            && let Some(message) = reference::destination_error(&self.form.destination)
        {
            self.form.destination_error = Some(message);
            return None;
        }
        let arguments = self.arguments()?;
        if self.active == Action::PlanLtfs {
            self.form.ltfs.pending = Some(arguments.clone());
        } else if self.active == Action::ApplyLtfs {
            self.form.ltfs.pending = None;
        }
        self.form.confirmation.clear();
        Some(arguments)
    }

    pub(super) fn arguments(&self) -> Option<Value> {
        self.arguments_for(self.active)
    }

    pub(super) fn arguments_for(&self, action: Action) -> Option<Value> {
        let mut input = json!({});
        let ltfs = &self.form.ltfs;
        for field in spec(action).fields {
            input[field.key()] = match field {
                Field::Version => unreachable!("Updates own the version field"),
                Field::Image if action == Action::RestoreSpannedLtfs => json!(ltfs.spanned_root),
                Field::Image => json!(ltfs.image),
                Field::XmlVersion => json!(ltfs.xml_version()),
                Field::SegmentBytes => json!(ltfs.segment_size().unwrap_or_default()),
                Field::Generation => json!(ltfs.generation),
                Field::Change => json!(ltfs.change.key()),
                Field::Comment => json!(ltfs.comment),
                Field::Placement => json!(ltfs.placement()),
                Field::IncrementalInterval => json!(ltfs.incremental_interval),
                Field::ItemPath if action == Action::RestoreLtfs => json!(ltfs.restore_path),
                Field::ItemPath
                    if matches!(
                        action,
                        Action::CreateSpannedLtfs | Action::RestoreSpannedLtfs
                    ) =>
                {
                    json!(ltfs.spanned_path)
                }
                Field::ItemPath if !ltfs.change.needs_path() => json!(""),
                Field::ItemPath => json!(ltfs.item_path),
                Field::NewPath => json!(if ltfs.change == ltfs::Change::Rename {
                    ltfs.new_path.as_str()
                } else {
                    ""
                }),
                Field::PlanId => json!(self.plan_id().unwrap_or_default()),
                Field::Source if action == Action::CreateLtfs => json!(ltfs.create_source),
                Field::Source if action == Action::CreateSpannedLtfs => json!(ltfs.spanned_source),
                Field::Source if ltfs::is_offline(action) => json!(if ltfs.change.needs_source() {
                    ltfs.source.as_str()
                } else {
                    ""
                }),
                Field::Source if action == Action::WriteTape => json!(self.form.tape_source),
                Field::Source => json!(self.form.source),
                Field::IndexFile => json!(self.form.index_file),
                Field::Archive => json!(self.form.archive),
                Field::Destination => json!(self.form.destination),
                Field::DriveId => json!(self.cartridge_drive_id()?),
                Field::VolumeId => json!(self.form.volume_id),
                Field::VolumeName => json!(self.form.volume_name),
                Field::VolumeUuid => json!(self.form.volume_uuid),
                Field::Reference => json!(self.form.reference.path()),
                Field::Catalog => json!(self.form.catalog),
                Field::Query if action == Action::BrowseLtfs => json!(ltfs.query),
                Field::Query => json!(self.form.query),
                Field::Page => json!(self.form.page()),
                Field::Compression => json!(if self.form.hardware_compression {
                    "hardware"
                } else {
                    "off"
                }),
                Field::Confirmation => json!(self.form.confirmation),
                Field::Drive => json!(5 + self.form.drive),
                Field::Medium => json!(MEDIA[self.form.medium]),
            };
        }
        Some(input)
    }
}
impl Form {
    pub(super) fn draw(&mut self, ui: &mut Ui, spec: &Spec) -> bool {
        let mut changed = false;

        for field in spec.fields {
            if spec.action == Action::ApplyLtfs && *field != Field::Destination {
                continue; // Only the destination is editable on a reviewed plan.
            }
            let (label, value) = match field {
                Field::Image if spec.action == Action::RestoreSpannedLtfs => (
                    "Parent folder with 2–32 LTFS volume folders",
                    &mut self.ltfs.spanned_root,
                ),
                Field::Image => (
                    "LTFS folder with index.tap and data.tap",
                    &mut self.ltfs.image,
                ),
                Field::Generation
                | Field::Change
                | Field::Comment
                | Field::Placement
                | Field::IncrementalInterval
                | Field::SegmentBytes
                | Field::ItemPath
                | Field::NewPath
                | Field::XmlVersion => {
                    changed |= self.ltfs.field(ui, spec.action, *field);
                    continue;
                }
                Field::PlanId => continue,
                Field::Query if spec.action == Action::BrowseLtfs => {
                    changed |= self.ltfs.field(ui, spec.action, *field);
                    continue;
                }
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
                Field::DriveId => continue, // Shared inventory picker above this form.
                Field::VolumeId => {
                    changed |= self.volume_fields(ui);
                    if spec.action == Action::CreateSpannedLtfs {
                        let hint = "Start with a VOLSER ending in three digits, e.g. ARC001. Each volume increments the number up to 999.";
                        if !self.volume_id.is_empty() && !ltfs::valid_first_id(&self.volume_id) {
                            ui.colored_label(ui.visuals().error_fg_color, hint);
                        } else {
                            ui.label(caption(ui, hint));
                        }
                    }
                    continue;
                }
                Field::VolumeName => continue, // Paired with the volume ID.
                Field::VolumeUuid => {
                    let label = ui.label("LTFS UUID");
                    changed |= edit(
                        ui,
                        ui.available_width(),
                        TextEdit::singleline(&mut self.volume_uuid)
                            .hint_text("Paste a UUID or choose Export tape in Search catalog"),
                    )
                    .labelled_by(label.id)
                    .changed();
                    continue;
                }
                Field::Reference => {
                    if self.reference.draw(ui) {
                        self.destination.clear();
                        self.destination_error = None;
                        changed = true;
                    }
                    continue;
                }
                Field::Catalog => (
                    if matches!(spec.action, Action::SearchCatalog | Action::ExportCatalog) {
                        "Local catalog folder"
                    } else {
                        "Local catalog folder (optional)"
                    },
                    &mut self.catalog,
                ),
                Field::Query => {
                    let label = ui.label("VOLSER, volume name, file path or UUID");
                    changed |= edit(
                        ui,
                        ui.available_width(),
                        TextEdit::singleline(&mut self.query)
                            .hint_text("Leave empty to list all tapes"),
                    )
                    .labelled_by(label.id)
                    .changed();
                    continue;
                }
                Field::Page => continue, // Previous and next buttons in the results.
                Field::Compression => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Compression");
                        changed |= ui
                            .selectable_value(&mut self.hardware_compression, false, "Off")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut self.hardware_compression, true, "Hardware")
                            .changed();
                        ui.label(caption(ui, "No encryption"));
                    });
                    continue;
                }
                Field::Confirmation => {
                    if changed {
                        self.confirmation.clear();
                    }
                    ui.separator();
                    ui.strong("Formatting erases all data on this cartridge.");
                    ui.label("Use only a new, empty, expendable LTO-8 RW test cartridge. No append. Keep the original files.");
                    let label = ui.label(format!("Type {CONFIRM_WRITE} to confirm"));
                    changed |= edit(
                        ui,
                        ui.available_width(),
                        TextEdit::singleline(&mut self.confirmation).font(TextStyle::Monospace),
                    )
                    .labelled_by(label.id)
                    .changed();
                    continue;
                }
                Field::Source if spec.action == Action::WriteTape => {
                    ("Source folder", &mut self.tape_source)
                }
                Field::Source if spec.action == Action::CreateLtfs => {
                    ("Source folder", &mut self.ltfs.create_source)
                }
                Field::Source if spec.action == Action::CreateSpannedLtfs => {
                    ("Source file", &mut self.ltfs.spanned_source)
                }
                Field::Source if spec.action == Action::PlanLtfs => {
                    if !self.ltfs.change.needs_source() {
                        continue;
                    }
                    (
                        if self.ltfs.change == ltfs::Change::Append {
                            "Snapshot folder"
                        } else {
                            "Source file"
                        },
                        &mut self.ltfs.source,
                    )
                }
                Field::Source => ("Source folder", &mut self.source),
                Field::IndexFile => ("LTFS label or index XML", &mut self.index_file),
                Field::Archive => ("Archive folder", &mut self.archive),
                Field::Destination if spec.action == Action::IndexVolume => {
                    ("New local catalog folder", &mut self.destination)
                }
                Field::Destination if spec.action == Action::CreateSpannedLtfs => {
                    ("New LTFS volume set folder", &mut self.destination)
                }
                Field::Destination
                    if matches!(spec.action, Action::CreateLtfs | Action::ApplyLtfs) =>
                {
                    ("New LTFS folder", &mut self.destination)
                }
                Field::Destination => ("New destination folder", &mut self.destination),
            };
            let dest = *field == Field::Destination;
            let optional_catalog = *field == Field::Catalog
                && !matches!(spec.action, Action::SearchCatalog | Action::ExportCatalog);
            let file = *field == Field::IndexFile
                || (*field == Field::Source
                    && (spec.action == Action::CreateSpannedLtfs
                        || (spec.action == Action::PlanLtfs
                            && self.ltfs.change != ltfs::Change::Append)));
            let response = ui.label(label);
            ui.horizontal(|ui| {
                let editor = TextEdit::singleline(value).hint_text(if dest {
                    "Choose a parent or type a new path"
                } else if file {
                    "Choose a file or type an absolute path"
                } else if optional_catalog {
                    "Leave empty to skip saving"
                } else {
                    "Choose a folder or type an absolute path"
                });
                let edited = edit(ui, ui.available_width() - 122., editor)
                    .labelled_by(response.id)
                    .changed();
                if edited {
                    self.invalid_path = false;
                    changed = true;
                }
                if ui
                    .button(if dest { "Parent…" } else { "Browse…" })
                    .clicked()
                    && let Some(mut path) = {
                        let dialog = rfd::FileDialog::new().set_title(label);
                        if file {
                            dialog.pick_file()
                        } else {
                            dialog.pick_folder()
                        }
                    }
                {
                    if dest {
                        path.push(match spec.action {
                            Action::CreateLtfs => "LTFS partitions",
                            Action::CreateSpannedLtfs => "LTFS volume set",
                            Action::ApplyLtfs => "Updated LTFS partitions",
                            Action::Create => "TapeCraft Archive",
                            Action::IndexVolume => "Volume catalog",
                            Action::ExportCatalog => "TapeCraft references",
                            Action::CopyFiles => "Copied files",
                            _ => "Restored files",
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
            if optional_catalog && !value.is_empty() {
                ui.label(caption(
                    ui,
                    "File names and paths will be saved in this folder.",
                ));
            }
            if dest && matches!(spec.action, Action::RestoreItem | Action::ExportCatalog) {
                if changed {
                    self.destination_error = reference::destination_error(value);
                }
                if let Some(message) = &self.destination_error {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                }
            }
        }
        if self.invalid_path {
            ui.colored_label(ui.visuals().error_fg_color, "Choose a UTF-8 path.");
        }
        if changed {
            self.page_offset = 0;
        }
        changed
    }
}

pub(super) fn activity(ui: &mut Ui, out: &Outcome, action: Action) {
    ui.label(RichText::new(&out.summary).strong().size(15.));
    if matches!(
        action,
        Action::ReadTape | Action::IndexTape | Action::WriteTape | Action::RestoreItem
    ) {
        catalog::identity(ui, &out.details);
        if action == Action::RestoreItem {
            reference::selection(ui, &out.details);
        }
        catalog::performance(ui, &out.details);
        if let Some(status) = out.details["catalog_status"].as_str() {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Catalog");
                ui.label(status);
            });
        }
    }
    if action == Action::InspectLtfs {
        if let Some(message) = out.details["warning"].as_str() {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        for (key, title) in [
            ("volume_name", "Volume"),
            ("volume_uuid", "LTFS UUID"),
            ("creator", "Creator"),
            ("timestamp", "UTC"),
            ("partition", "Partition"),
            ("lock_state", "Advisory lock"),
            ("comment", "Index comment"),
        ] {
            if let Some(value) = out.details[key].as_str() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(caption(ui, title));
                    ui.add(
                        Label::new(RichText::new(value).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
            }
        }
        if let Some(n) = out.details["block_bytes"].as_u64() {
            ui.label(format!("{n} B per block"));
        }
    }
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
                let raw = row["path"].as_str().unwrap_or_default();
                let path = match (row["deleted"].as_bool(), row["directory"].as_bool()) {
                    (Some(true), _) => format!("Deleted · {raw}"),
                    (_, Some(true)) => format!("{raw}/"),
                    _ => raw.to_owned(),
                };
                let width = (ui.available_width() - 205.).max(60.);
                ui.add_sized(
                    [width, 20.],
                    Label::new(RichText::new(&path).monospace().size(13.)).truncate(),
                )
                .on_hover_text(path);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(caption(ui, hash.get(..12).unwrap_or(hash)).monospace())
                        .on_hover_text(hash);
                    if let Some(n) = row["bytes"].as_u64() {
                        ui.label(caption(ui, &format!("{n} B")));
                    }
                });
            });
        }
        if out.details["truncated"] == true {
            ui.label(caption(
                ui,
                match out.evidence {
                    _ if matches!(
                        action,
                        Action::ReadTape
                            | Action::IndexTape
                            | Action::WriteTape
                            | Action::RestoreItem
                    ) =>
                    {
                        "Showing a preview of the tape files."
                    }
                    "ltfs_index_xml" => "First 50 files shown. See the XML for the complete index.",
                    "filesystem_catalog" => {
                        "First 50 files shown. See catalog.json for the complete list."
                    }
                    "filesystem_copy" => "First 50 files shown. All files were checked.",
                    _ => "First 50 files shown. The manifest contains the full catalog.",
                },
            ));
        }
    }
}
