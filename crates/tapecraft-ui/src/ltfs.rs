//! Offline partition pairs. The core owns LTFS interpretation and all I/O.
use super::*;

pub(super) fn is_offline(action: Action) -> bool {
    matches!(
        action,
        Action::BrowseLtfs
            | Action::RestoreLtfs
            | Action::RestoreSpannedLtfs
            | Action::CreateSpannedLtfs
            | Action::CreateLtfs
            | Action::PlanLtfs
            | Action::ApplyLtfs
    )
}

pub(super) fn valid_first_id(id: &str) -> bool {
    id.len() == 6 && id.as_bytes()[3..].iter().all(u8::is_ascii_digit) && !id.ends_with("999")
}

#[derive(Default)]
pub(super) struct Inputs {
    pub image: String,
    pub generation: String,
    pub query: String,
    pub restore_path: String,
    pub spanned_root: String,
    pub spanned_path: String,
    pub spanned_source: String,
    pub segment_bytes: String,
    pub create_source: String,
    xml_version_index: usize,
    pub change: Change,
    pub source: String,
    pub item_path: String,
    pub new_path: String,
    pub comment: String,
    pub index_placement: bool,
    pub incremental_interval: u64,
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
    Commit,
    Sync,
    Recover,
    Lock,
    Unlock,
    PermLock,
}

impl Change {
    pub const CHOICES: [(Self, &'static str); 11] = [
        (Self::Append, "Append folder"),
        (Self::Add, "Add file"),
        (Self::Replace, "Replace file"),
        (Self::Rename, "Rename"),
        (Self::Delete, "Delete"),
        (Self::Commit, "Commit"),
        (Self::Sync, "Sync copy"),
        (Self::Recover, "Recover pair"),
        (Self::Lock, "Lock copy"),
        (Self::Unlock, "Unlock copy"),
        (Self::PermLock, "Lock permanently"),
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Append => "append",
            Self::Add => "add",
            Self::Replace => "replace",
            Self::Rename => "rename",
            Self::Delete => "delete",
            Self::Commit => "commit",
            Self::Sync => "sync",
            Self::Recover => "recover",
            Self::Lock => "lock",
            Self::Unlock => "unlock",
            Self::PermLock => "permlock",
        }
    }

    pub fn needs_source(self) -> bool {
        matches!(self, Self::Append | Self::Add | Self::Replace)
    }

    pub fn needs_path(self) -> bool {
        self.needs_source() || matches!(self, Self::Rename | Self::Delete)
    }

    fn allows_comment(self) -> bool {
        self.needs_path() || self == Self::Commit
    }

    fn lock_target(self) -> Option<&'static str> {
        match self {
            Self::Lock => Some("locked"),
            Self::Unlock => Some("unlocked"),
            Self::PermLock => Some("permlocked"),
            _ => None,
        }
    }
}

impl Inputs {
    pub fn xml_version(&self) -> &'static str {
        core::XML_VERSIONS[self.xml_version_index]
    }

    pub fn segment_size(&self) -> Option<u64> {
        self.segment_bytes.parse().ok().filter(|n| *n > 0)
    }

    pub fn placement(&self) -> &'static str {
        if self.index_placement {
            "index"
        } else {
            "data"
        }
    }

    fn set_change(&mut self, change: Change) {
        self.change = change;
        self.source.clear();
        self.item_path.clear();
        self.new_path.clear();
        self.comment.clear();
        self.index_placement = false;
        self.incremental_interval = 0;
        self.pending = None;
    }

    fn valid_change(&self) -> bool {
        let change = self.change;
        let present = |value: &str, required| {
            if required {
                !value.trim().is_empty()
            } else {
                value.is_empty()
            }
        };
        present(&self.item_path, change.needs_path())
            && present(&self.new_path, change == Change::Rename)
            && present(&self.source, change.needs_source())
            && self.comment.len() <= core::MAX_LTFS_COMMENT_BYTES
            && (change != Change::Commit || !self.comment.trim().is_empty())
            && (change.allows_comment() || self.comment.is_empty())
            && (change.needs_source() || !self.index_placement)
            && (self.incremental_interval == 0
                || (change == Change::Append && self.incremental_interval <= 32))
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
                    for (change, label) in Change::CHOICES {
                        ui.selectable_value(&mut selected, change, label);
                    }
                });
                if selected == self.change {
                    return false;
                }
                self.set_change(selected);
                return true;
            }
            Field::SegmentBytes => (
                "Segment size in bytes",
                &mut self.segment_bytes,
                "For example, 1073741824 for 1 GiB",
            ),
            Field::Comment if self.change.allows_comment() => (
                if self.change == Change::Commit {
                    "Index comment (required)"
                } else {
                    "Index comment (optional)"
                },
                &mut self.comment,
                "Describe this generation",
            ),
            Field::Placement if self.change.needs_source() => {
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("New file contents");
                    changed |= ui
                        .selectable_value(&mut self.index_placement, false, "Data partition")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut self.index_placement, true, "Index partition")
                        .changed();
                });
                return changed;
            }
            Field::IncrementalInterval if self.change == Change::Append => {
                let changed = ui
                    .horizontal_wrapped(|ui| {
                        ui.label("Incremental Indexes between Full Indexes");
                        ui.add(Slider::new(&mut self.incremental_interval, 0..=32))
                            .changed()
                    })
                    .inner;
                ui.label(caption(ui, "Zero disables increments. Values 1–32 require an LTFS 2.5.0 volume. Each append ends with Full Indexes."));
                return changed;
            }
            Field::Comment | Field::Placement | Field::IncrementalInterval => return false,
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
            Field::ItemPath
                if matches!(
                    action,
                    Action::RestoreSpannedLtfs | Action::CreateSpannedLtfs
                ) =>
            {
                (
                    "Original relative file path",
                    &mut self.spanned_path,
                    "Projects/film.mov",
                )
            }
            Field::ItemPath => {
                let (title, hint) = match self.change {
                    Change::Append => ("New folder path", "2027-W01"),
                    Change::Add => ("New file path", "2027-W01/report.pdf"),
                    Change::Replace => ("Existing file path", "2027-W01/report.pdf"),
                    Change::Rename | Change::Delete => ("Existing file or folder path", "2027-W01"),
                    _ => return false,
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
        if field == Field::SegmentBytes
            && !self.segment_bytes.is_empty()
            && self.segment_size().is_none()
        {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Enter a positive whole number of bytes.",
            );
        }
        if field == Field::Comment && self.comment.len() > core::MAX_LTFS_COMMENT_BYTES {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Use at most 65536 UTF-8 bytes.",
            );
        }
        if field == Field::ItemPath
            && matches!(
                action,
                Action::RestoreSpannedLtfs | Action::CreateSpannedLtfs
            )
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
        let inputs = &self.form.ltfs;
        if result.evidence != "ltfs_plan"
            || result.details["change"] != inputs.change.key()
            || !result.details["generation"].is_u64()
            || !result.details["required_bytes"].is_u64()
            || (inputs.change == Change::Recover && !result.details["excluded_bytes"].is_u64())
            || inputs
                .change
                .lock_target()
                .is_some_and(|target| result.details["lock_state"] != target)
            || (inputs.change == Change::Sync
                && (result.details["previous_generation"] != result.details["generation"]
                    || result.details["excluded_bytes"] != 0))
            || (inputs.change.allows_comment()
                && (result.details["comment"] != inputs.comment
                    || result.details["placement"] != inputs.placement()
                    || result.details["incremental_interval"] != inputs.incremental_interval
                    || !result.details["incremental_count"].is_u64()))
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
        self.form.ltfs.valid_change()
            && self.plan_id().is_some()
            && self.form.ltfs.pending == self.arguments_for(Action::PlanLtfs)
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
            Action::CreateSpannedLtfs => {
                std::path::Path::new(&inputs.spanned_source).is_absolute()
                    && inputs.valid_spanned_path()
                    && inputs.segment_size().is_some()
                    && core::validate_volume(&self.form.volume_id, &self.form.volume_name).is_ok()
                    && valid_first_id(&self.form.volume_id)
                    && new_output
            }
            Action::PlanLtfs => has_image && inputs.valid_change(),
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
                if matches!(action, Action::PlanLtfs | Action::ApplyLtfs) && self.form.ltfs.change.lock_target().is_some() {
                    ui.label(caption(ui, "Only the new copy’s advisory LTFS lock changes. This does not enable physical write protection."));
                    if self.form.ltfs.change == Change::PermLock {
                        ui.colored_label(ui.visuals().warn_fg_color, "The permanent lock cannot be cleared on this copy.");
                    }
                } else if matches!(action, Action::PlanLtfs | Action::ApplyLtfs) && self.form.ltfs.change == Change::Recover {
                    ui.label(caption(ui, "TapeCraft checks both partition prefixes through the last confirmed index pair and copies them into a new folder. The original files stay intact."));
                } else if action == Action::PlanLtfs {
                    let hint = match self.form.ltfs.change {
                        Change::Commit => "Save a comment in a new generation without changing the file tree.",
                        Change::Sync => "Verify and flush a new copy of both partitions. The generation stays the same.",
                        _ => "Use paths relative to the LTFS root. The plan describes a new copy. No files are changed yet.",
                    };
                    ui.label(caption(ui, hint));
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
                    Action::CreateSpannedLtfs => {
                        detail(ui, "New LTFS volume set", &self.form.destination);
                        if ui.button("Restore from this set…").clicked() {
                            next = Some(Next::RestoreSet);
                        }
                    }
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
            Next::RestoreSet => {
                self.form.ltfs.spanned_root = self.form.destination.clone();
                self.select(Action::RestoreSpannedLtfs);
            }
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
    RestoreSet,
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
        if let Some(uuid) = details["media_pool_uuid"].as_str() {
            detail(ui, "Media pool UUID", uuid);
        }
        if let Some(hash) = details["sha256"].as_str() {
            detail(
                ui,
                if out.evidence == "ltfs_spanned_create" {
                    "Source SHA-256"
                } else {
                    "Restored SHA-256"
                },
                hash,
            );
        }
        if let Some(set) = details["segments"].as_array() {
            if let Some(version) = details["xml_version"].as_str() {
                detail(ui, "LTFS label and index", version);
            }
            if let Some(name) = details["volume_name"].as_str() {
                detail(ui, "Volume name", name);
            }
            for entry in set {
                let Some(id) = entry["volume_id"].as_str() else {
                    continue;
                };
                ui.collapsing(format!("{id} · {} B", entry["length"]), |ui| {
                    for (key, label) in [
                        ("uuid", "LTFS UUID"),
                        ("path", "Segment"),
                        ("sha256", "SHA-256"),
                    ] {
                        if let Some(value) = entry[key].as_str() {
                            detail(ui, label, value);
                        }
                    }
                    ui.label(format!("Offset {} B", entry["offset"]));
                });
            }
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
        ("lock_state", "Advisory lock"),
        ("comment", "Index comment"),
        ("placement", "New payload partition"),
        ("plan_id", "Plan ID"),
    ] {
        if key == "placement"
            && !matches!(
                details["change"].as_str(),
                Some("append" | "replace" | "add")
            )
        {
            continue;
        }
        if let Some(value) = details[key].as_str().filter(|s| !s.is_empty()) {
            detail(ui, label, value);
        }
    }
    if let Some(n) = details["incremental_count"].as_u64() {
        let interval = details["incremental_interval"].as_u64().unwrap_or_default();
        if interval > 0 || n > 0 {
            ui.label(format!(
                "Incremental Indexes · {n} total · up to {interval} between Full Indexes"
            ));
        } else if details["change"] == "append" {
            ui.label("Full Indexes only");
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
