//! Offline partition pairs. The core owns LTFS interpretation and all I/O.
use super::*;

pub(super) fn is_offline(action: Action) -> bool {
    matches!(
        action,
        Action::BrowseLtfs
            | Action::RestoreLtfs
            | Action::RestoreSpannedLtfs
            | Action::CreateLtfs
            | Action::PlanLtfs
            | Action::ApplyLtfs
    )
}

#[derive(Default)]
pub(super) struct Inputs {
    pub image: String,
    pub generation: String,
    pub query: String,
    pub restore_path: String,
    pub spanned_root: String,
    pub spanned_path: String,
    pub create_source: String,
    xml_version_index: usize,
    pub change: Change,
    pub source: String,
    pub item_path: String,
    pub new_path: String,
    // Snapshot of the exact request sent to the planning worker in this tab.
    pub pending: Option<Value>,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    #[default]
    Append,
    Add,
    Replace,
    Rename,
    Delete,
    Recover,
}

impl Change {
    pub fn key(self) -> &'static str {
        match self {
            Self::Append => "append",
            Self::Add => "add",
            Self::Replace => "replace",
            Self::Rename => "rename",
            Self::Delete => "delete",
            Self::Recover => "recover",
        }
    }

    pub fn needs_source(self) -> bool {
        matches!(self, Self::Append | Self::Add | Self::Replace)
    }
}

impl Inputs {
    pub fn xml_version(&self) -> &'static str {
        core::XML_VERSIONS[self.xml_version_index]
    }

    fn set_change(&mut self, change: Change) {
        self.change = change;
        self.source.clear();
        self.item_path.clear();
        self.new_path.clear();
        self.pending = None;
    }

    fn valid_generation(&self) -> bool {
        self.generation.is_empty()
            || (matches!(self.generation.as_bytes().first(), Some(b'1'..=b'9'))
                && self.generation.parse::<u64>().is_ok())
    }

    fn valid_spanned_path(&self) -> bool {
        let path = &self.spanned_path;
        !path.trim().is_empty()
            && !std::path::Path::new(path).is_absolute()
            && !path.split('/').any(|p| matches!(p, "" | "." | ".."))
            && !path
                .rsplit_once("-LTFSseg")
                .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    }

    pub fn field(&mut self, ui: &mut Ui, action: Action, field: Field) -> bool {
        let (title, value, hint) = match field {
            Field::XmlVersion => {
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("LTFS XML version");
                    for (i, version) in core::XML_VERSIONS.into_iter().enumerate() {
                        changed |= ui
                            .selectable_value(&mut self.xml_version_index, i, version)
                            .changed();
                    }
                });
                let hint = if self.xml_version_index == 0 {
                    "Recommended for exchange with the open LTFS reference software."
                } else {
                    "Choose 2.5.0 only if every writer supports it. A 2.4.0 index would fall below the label version."
                };
                ui.label(caption(ui, hint));
                return changed;
            }
            Field::Change => {
                let mut selected = self.change;
                ui.horizontal_wrapped(|ui| {
                    for (change, label) in [
                        (Change::Append, "Append folder"),
                        (Change::Add, "Add file"),
                        (Change::Replace, "Replace file"),
                        (Change::Rename, "Rename"),
                        (Change::Delete, "Delete"),
                        (Change::Recover, "Recover pair"),
                    ] {
                        ui.selectable_value(&mut selected, change, label);
                    }
                });
                if selected == self.change {
                    return false;
                }
                self.set_change(selected);
                return true;
            }
            Field::Generation => (
                "Generation",
                &mut self.generation,
                "Leave empty for the latest generation",
            ),
            Field::Query => (
                "Search paths",
                &mut self.query,
                "Leave empty to list every file and folder",
            ),
            Field::ItemPath if action == Action::RestoreLtfs => (
                "Relative file or folder path",
                &mut self.restore_path,
                "Leave empty to restore the entire generation",
            ),
            Field::ItemPath if action == Action::RestoreSpannedLtfs => (
                "Original relative file path",
                &mut self.spanned_path,
                "Projects/film.mov",
            ),
            Field::ItemPath => {
                let (title, hint) = match self.change {
                    Change::Append => ("New folder path", "2027-W01"),
                    Change::Add => ("New file path", "2027-W01/report.pdf"),
                    Change::Replace => ("Existing file path", "2027-W01/report.pdf"),
                    Change::Rename | Change::Delete => ("Existing file or folder path", "2027-W01"),
                    Change::Recover => return false,
                };
                (title, &mut self.item_path, hint)
            }
            Field::NewPath if self.change == Change::Rename => {
                ("New relative path", &mut self.new_path, "2027-W01-revised")
            }
            Field::NewPath => return false,
            _ => unreachable!("Expected an offline LTFS control"),
        };
        let label = ui.label(title);
        let changed = edit(
            ui,
            ui.available_width(),
            TextEdit::singleline(value).hint_text(hint),
        )
        .labelled_by(label.id)
        .changed();
        if field == Field::Generation && !self.valid_generation() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Enter a positive generation number or leave it empty.",
            );
        }
        if action == Action::RestoreSpannedLtfs
            && !self.spanned_path.is_empty()
            && !self.valid_spanned_path()
        {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Enter the original relative path without the -LTFSsegN suffix.",
            );
        }
        changed
    }
}

impl Tab {
    pub(super) fn plan_id(&self) -> Option<&str> {
        self.form.ltfs.pending.as_ref()?;
        let result = self.outcome.as_ref()?.as_ref().ok()?;
        if self.form.ltfs.change == Change::Recover
            && (result.details["change"] != "recover"
                || !result.details["generation"].is_u64()
                || !result.details["excluded_bytes"].is_u64()
                || !result.details["required_bytes"].is_u64())
        {
            return None;
        }
        result.details["plan_id"].as_str().filter(|id| {
            id.len() == 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    }

    fn current_plan(&self) -> bool {
        self.plan_id().is_some() && self.form.ltfs.pending == self.arguments_for(Action::PlanLtfs)
    }

    pub(super) fn can_submit_ltfs(&self) -> bool {
        let inputs = &self.form.ltfs;
        let has_image = !inputs.image.trim().is_empty();
        let new_output = self.form.has_destination() && !matches!(self.outcome, Some(Ok(_)));
        match self.active {
            Action::BrowseLtfs => has_image && inputs.valid_generation(),
            Action::RestoreLtfs => has_image && inputs.valid_generation() && new_output,
            Action::RestoreSpannedLtfs => {
                std::path::Path::new(&inputs.spanned_root).is_absolute()
                    && inputs.valid_spanned_path()
                    && new_output
            }
            Action::CreateLtfs => {
                !inputs.create_source.trim().is_empty()
                    && core::validate_volume(&self.form.volume_id, &self.form.volume_name).is_ok()
                    && new_output
            }
            Action::PlanLtfs if inputs.change == Change::Recover => {
                has_image
                    && inputs.source.is_empty()
                    && inputs.item_path.is_empty()
                    && inputs.new_path.is_empty()
            }
            Action::PlanLtfs => {
                has_image
                    && !inputs.item_path.trim().is_empty()
                    && (!inputs.change.needs_source() || !inputs.source.trim().is_empty())
                    && (inputs.change != Change::Rename || !inputs.new_path.trim().is_empty())
            }
            Action::ApplyLtfs => self.form.has_destination() && self.current_plan(),
            _ => false,
        }
    }

    pub(super) fn ltfs_workspace(&mut self, ui: &mut Ui) {
        let action = self.active;
        let item = spec(action);
        let review = action == Action::ApplyLtfs;
        ui.label(RichText::new(item.label).size(28.));
        ui.label(caption(ui, "Offline LTFS files · No drive access"));
        let mut next = None;
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if matches!(action, Action::PlanLtfs | Action::ApplyLtfs)
                && self.form.ltfs.change == Change::Recover
            {
                ui.label("Recovery requires an incomplete pair with an earlier confirmed generation.");
            } else {
                ui.label(item.help);
            }
            if review {
                if ui.add_enabled(self.job.is_none(), Button::new("Back to plan")).clicked() {
                    next = Some(Next::Edit);
                }
                if !self.current_plan() {
                    if self.outcome.is_none() && self.job.is_none() {
                        ui.label("Review a new plan before applying an update.");
                    }
                    return;
                }
                if let Some(Ok(plan)) = &self.outcome {
                    describe(ui, plan);
                    for (label, value) in [("Original", &self.form.ltfs.image), ("Source", &self.form.ltfs.source)] {
                        if !value.is_empty() {
                            detail(ui, label, value);
                        }
                    }
                    ui.separator();
                }
            }
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                if self.form.draw(ui, item) && !review {
                    self.form.ltfs.pending = None;
                    self.outcome = None;
                }
                if matches!(action, Action::PlanLtfs | Action::ApplyLtfs) && self.form.ltfs.change == Change::Recover {
                    ui.label(caption(ui, "TapeCraft checks both partition prefixes through the last confirmed index pair and copies them into a new folder. The original files stay intact."));
                } else if action == Action::PlanLtfs {
                    ui.label(caption(ui, "Use paths relative to the LTFS root. The plan describes a new copy. No files are changed yet."));
                }
                if action == Action::RestoreLtfs {
                    ui.label(caption(ui, "A selected file or folder keeps its name. Restoring a folder includes its contents."));
                }
                if action == Action::RestoreSpannedLtfs {
                    ui.label(caption(ui, "Include only distinct volume folders, each with index.tap and data.tap. Each volume must have a consistent latest generation."));
                }
                if item.writes() {
                    ui.label(caption(ui, "Choose a new destination folder. TapeCraft stores these files without encryption."));
                }
                if matches!(action, Action::PlanLtfs | Action::ApplyLtfs) && self.form.ltfs.change == Change::Delete {
                    ui.colored_label(ui.visuals().warn_fg_color, "Deletion affects the new generation only. Earlier generations retain the data.");
                }
                let button = Button::new(RichText::new(item.label).strong().color(WHITE))
                    .fill(PLUM).min_size(vec2(145., 34.)).corner_radius(6);
                if ui.add_enabled(self.can_submit(), button).clicked() {
                    self.form.page_offset = 0;
                    self.start(ui.ctx());
                }
            });
        });
        if self.job.is_some() {
            ui.spinner();
        } else if let Some(out) = &self.outcome
            && !(review && self.current_plan())
        {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let result = match out {
                    Err(message) => {
                        ui.colored_label(ui.visuals().error_fg_color, message);
                        return;
                    }
                    Ok(value) => value,
                };
                describe(ui, result);
                match action {
                    Action::PlanLtfs if self.current_plan() => {
                        if ui.button("Review copy…").clicked() {
                            next = Some(Next::Review);
                        }
                    }
                    Action::BrowseLtfs => next = browse(ui, &result.details, &self.form),
                    Action::CreateLtfs | Action::ApplyLtfs => {
                        detail(ui, "New LTFS folder", &self.form.destination);
                        if ui.button("Browse new copy…").clicked() {
                            next = Some(Next::OpenCopy);
                        }
                    }
                    Action::RestoreLtfs => detail(ui, "Restored files", &self.form.destination),
                    Action::RestoreSpannedLtfs => {
                        detail(ui, "Destination folder", &self.form.destination)
                    }
                    _ => {}
                }
            });
        }
        if let Some(next) = next {
            self.navigate_ltfs(next, ui.ctx());
        }
    }

    fn navigate_ltfs(&mut self, next: Next, ctx: &Context) {
        if self.job.is_some() {
            return;
        }
        match next {
            Next::Review if self.active == Action::PlanLtfs && self.current_plan() => {
                // Preserve the reviewed plan for this one transition only.
                self.active = Action::ApplyLtfs;
                self.form.destination.clear();
                self.form.destination_error = None;
            }
            Next::Review => (),
            Next::Recover => {
                self.select(Action::PlanLtfs);
                self.form.ltfs.set_change(Change::Recover);
            }
            Next::Edit => self.select(Action::PlanLtfs),
            Next::OpenCopy => {
                self.form.ltfs.image = self.form.destination.clone();
                self.form.ltfs.generation.clear();
                self.form.ltfs.restore_path.clear();
                self.form.ltfs.query.clear();
                self.select(Action::BrowseLtfs);
            }
            Next::Page(offset) => {
                self.form.page_offset = offset;
                self.start(ctx);
            }
            Next::Generation(generation) => {
                self.form.ltfs.generation = generation.to_string();
                self.form.page_offset = 0;
                self.start(ctx);
            }
            Next::Restore(generation, path) => {
                self.select(Action::RestoreLtfs);
                self.form.ltfs.restore_path = path;
                self.form.ltfs.generation = generation.to_string();
            }
        }
    }
}

enum Next {
    Review,
    Recover,
    Edit,
    OpenCopy,
    Page(u32),
    Generation(u64),
    Restore(u64, String),
}

fn detail(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(caption(ui, label));
        ui.add(
            Label::new(RichText::new(value).monospace().size(12.))
                .wrap()
                .selectable(true),
        );
    });
}

fn attributes(ui: &mut Ui, details: &Value) {
    if let Some(values) = details["ltfs"].as_object() {
        ui.collapsing("LTFS attributes", |ui| {
            for (name, value) in values {
                if !value.is_null() {
                    detail(
                        ui,
                        name,
                        &value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned),
                    );
                }
            }
            if let Some(acl) = details
                .get("permission_audit")
                .filter(|a| a.as_array().is_none_or(|v| !v.is_empty()))
            {
                detail(ui, "Recorded permissions", &acl.to_string());
            }
        });
    }
}
fn describe(ui: &mut Ui, out: &Outcome) {
    let details = &out.details;
    ui.strong(&out.summary);
    if let Some(version) = details["version"].as_str() {
        let label = if out.evidence == "ltfs_create" {
            "LTFS label and index"
        } else {
            "LTFS index"
        };
        detail(ui, label, version);
        if let Some(floor) = details["ltfs"]["ltfs.labelVersion"].as_str() {
            detail(ui, "LTFS label", floor);
        }
    }
    attributes(ui, details);
    if let Some(files) = details["restored_files"].as_u64() {
        ui.horizontal_wrapped(|ui| {
            ui.label(if files == 1 {
                "1 file restored".into()
            } else {
                format!("{files} files restored")
            });
            if let Some(bytes) = details["restored_bytes"].as_u64() {
                ui.label(format!("{bytes} B restored"));
            }
        });
    }
    if details["readback_verified"] == true {
        ui.label("Destination readback verified");
    }
    for (field, singular, plural) in [
        ("verified_index_hashes", "index hash", "index hashes"),
        (
            "verified_historical_hashes",
            "historical hash",
            "historical hashes",
        ),
        ("verified_new_files", "new file", "new files"),
    ] {
        if let Some(n) = details[field].as_u64() {
            let label = if n == 1 { singular } else { plural };
            ui.label(format!("{n} {label} checked"));
        }
    }
    if let (Some(segments), Some(volumes)) = (
        details["segment_count"].as_u64(),
        details["volume_count"].as_u64(),
    ) {
        ui.label(format!("{segments} segments across {volumes} volumes"));
        if let Some(hash) = details["sha256"].as_str() {
            detail(ui, "Restored SHA-256", hash);
        }
    } else if details["restored_files"].is_number() && details["volume_uuid"].is_string() {
        ui.separator();
        ui.label(caption(ui, "Source volume"));
    }
    if details["volume_uuid"].is_string() {
        catalog::identity(ui, details);
    }
    if let Some(warning) = details["warning"].as_str().filter(|s| !s.is_empty()) {
        ui.colored_label(ui.visuals().warn_fg_color, warning);
    }
    if details["change"] == "recover" {
        if let Some(n) = details["generation"].as_u64() {
            ui.strong(format!("Last confirmed generation {n}"));
        }
        if let Some(bytes) = details["excluded_bytes"].as_u64() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{bytes} B excluded from the copy"),
            );
        }
        ui.horizontal_wrapped(|ui| {
            for (file, key) in [
                ("index.tap", "index_partition_bytes"),
                ("data.tap", "data_partition_bytes"),
            ] {
                if let Some(n) = details[key].as_u64() {
                    ui.label(format!("{file} · {n} B retained"));
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(consistent) = details["consistent"].as_bool() {
            if consistent {
                ui.label("Consistent index chain");
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, "Inconsistent index chain");
            }
        }
        for (key, label) in [
            ("file_count", "files"),
            ("directory_count", "folders"),
            ("total_bytes", "B total"),
            ("block_bytes", "B per block"),
            ("match_count", "matches"),
        ] {
            if let Some(n) = details[key].as_u64() {
                let label = match (key, n) {
                    ("file_count", 1) => "file",
                    ("directory_count", 1) => "folder",
                    ("match_count", 1) => "match",
                    _ => label,
                };
                ui.label(format!("{n} {label}"));
            }
        }
    });
    for (key, label) in [
        ("change", "Change"),
        ("item_path", "Item"),
        ("new_path", "New path"),
        ("plan_id", "Plan ID"),
    ] {
        if let Some(value) = details[key].as_str().filter(|s| !s.is_empty()) {
            detail(ui, label, value);
        }
    }
    if details["previous_generation"].is_number() || details["required_bytes"].is_number() {
        ui.horizontal_wrapped(|ui| {
            if let Some(n) = details["previous_generation"].as_u64() {
                ui.label(format!("Previous generation {n}"));
            }
            for (key, label) in [
                ("added_bytes", "B added"),
                ("index_bytes", "B new index XML"),
                ("data_bytes", "B new data records"),
                ("required_bytes", "B required"),
            ] {
                if let Some(n) = details[key].as_u64() {
                    ui.label(format!("{n} {label}"));
                }
            }
        });
    }
    if let Some(version) = details["version"].as_str() {
        ui.collapsing("LTFS details", |ui| {
            detail(ui, "Format version", version);
            for (key, label) in [
                ("creator", "Creator"),
                ("index_partition", "Index partition"),
                ("data_partition", "Data partition"),
            ] {
                if let Some(value) = details[key].as_str() {
                    detail(ui, label, value);
                }
            }
            detail(ui, "Evidence", out.evidence);
        });
    }
}

fn browse(ui: &mut Ui, details: &Value, form: &Form) -> Option<Next> {
    let mut next = None;
    let selected = details["generation"].as_u64()?;
    if details["consistent"] == false && ui.button("Review recovery options…").clicked() {
        next = Some(Next::Recover);
    }
    if let Some(history) = details["generations"].as_array() {
        ui.horizontal_wrapped(|ui| {
            ui.label(caption(ui, "Browse generation"));
            let mut choice = |ui: &mut Ui, generation: u64| {
                if ui
                    .selectable_label(generation == selected, generation.to_string())
                    .clicked()
                {
                    next = Some(Next::Generation(generation));
                }
            };
            if history.len() <= 8 {
                for generation in history.iter().filter_map(Value::as_u64) {
                    choice(ui, generation);
                }
            } else {
                ComboBox::from_id_salt("ltfs_generations")
                    .selected_text(format!("{selected} · {} available", history.len()))
                    .show_ui(ui, |ui| {
                        for generation in history.iter().filter_map(Value::as_u64) {
                            choice(ui, generation);
                        }
                    });
            }
        });
    }
    if ui
        .add_enabled(
            details["link_count"].as_u64().unwrap_or_default() == 0,
            Button::new("Restore entire generation…"),
        )
        .on_disabled_hover_text("Select a regular file or a folder without links.")
        .clicked()
    {
        next = Some(Next::Restore(selected, String::new()));
    }
    if let Some(offset) = catalog::pager(ui, form, details["truncated"] == true) {
        next = Some(Next::Page(offset));
    }
    for row in details["preview"].as_array().into_iter().flatten() {
        let Some(path) = row["path"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let link = row["link"] == true || row["link"].is_string();
        ui.separator();
        ui.add(
            Label::new(RichText::new(path).monospace())
                .wrap()
                .selectable(true),
        );
        ui.horizontal_wrapped(|ui| {
            if link {
                ui.label("Link · never followed");
            } else if row["open_for_write"] == true {
                ui.colored_label(ui.visuals().warn_fg_color, "Unfinished file");
            } else {
                if row["directory"] == true {
                    ui.label("Folder");
                } else if let Some(bytes) = row["bytes"].as_u64() {
                    ui.label(format!("{bytes} B"));
                }
                if ui.small_button("Restore…").clicked() {
                    next = Some(Next::Restore(selected, path.to_owned()));
                }
            }
            if let Some(uid) = row["uid"].as_u64() {
                ui.label(caption(ui, &format!("UID {uid}")));
            }
            if row["readonly"] == true {
                ui.label(caption(ui, "Read-only"));
            }
            if let Some(sha) = row["sha256"].as_str() {
                ui.label(caption(ui, "Index SHA-256")).on_hover_text(sha);
            }
        });
        ui.push_id(path, |ui| attributes(ui, row));
    }
    next
}
