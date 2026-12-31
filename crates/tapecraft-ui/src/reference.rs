//! A Finder document supplies a selection only. The operator chooses the
//! drive, a new destination and when to begin reading.
use super::*;
use std::path::{Component, Path};

#[derive(Default)]
pub(super) struct Reference {
    path: String,
    preview: Option<Result<Value, String>>,
}

impl Reference {
    fn open(&mut self, path: String) {
        self.preview = Some(core::reference_info(&path));
        self.path = path;
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    pub(super) fn valid(&self) -> bool {
        matches!(&self.preview, Some(Ok(_)))
    }

    pub(super) fn access(&self) -> Result<core::Access, String> {
        let Some(Ok(preview)) = &self.preview else {
            return Err("Review the reference before restoring.".into());
        };
        core::Access::confirmed_reference(preview)
    }

    pub(super) fn draw(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("TapeCraft reference");
            if ui.button("Open reference…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a TapeCraft file or folder reference")
                    .add_filter("TapeCraft reference", &["tapecraft"])
                    .pick_file()
            {
                if let Some(path) = path.to_str() {
                    self.open(path.to_owned());
                } else {
                    self.path.clear();
                    self.preview = Some(Err("Choose a UTF-8 path.".into()));
                }
                changed = true;
            }
        });
        if !self.path.is_empty() {
            ui.add(Label::new(caption(ui, &self.path)).wrap().selectable(true));
        }
        match &self.preview {
            Some(Ok(info)) => {
                catalog::identity(ui, info);
                selection(ui, info);
            }
            Some(Err(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            None => {
                ui.label(caption(
                    ui,
                    "Choose a .tapecraft file from an exported catalog.",
                ));
            }
        }
        changed
    }
}

pub(super) fn selection(ui: &mut Ui, details: &Value) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(if details["directory"] == true {
            "Folder and all contents"
        } else {
            "File"
        });
        let path = details["path"]
            .as_str()
            .filter(|p| !p.is_empty())
            .unwrap_or("Entire volume");
        ui.add(
            Label::new(RichText::new(path).monospace())
                .wrap()
                .selectable(true),
        );
    });
}

impl Tab {
    pub(super) fn open_reference(&mut self, path: String) {
        self.select(Action::RestoreItem);
        self.form.destination.clear();
        self.form.destination_error = None;
        self.outcome = None;
        self.form.reference.open(path);
    }
}

impl Form {
    pub(super) fn has_destination(&self) -> bool {
        self.destination_error.is_none()
            && Path::new(&self.destination).is_absolute()
            && Path::new(&self.destination).file_name().is_some()
    }
}

// Give immediate feedback when editing a target. The core enforces the path
// policy again on submission, even if the destination changed in the meantime.
pub(super) fn destination_error(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let path = Path::new(value);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Some("Choose an absolute path without '..'.".into());
    }
    if !matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        || !path.parent().is_some_and(Path::is_dir)
    {
        return Some("Choose a new folder inside an existing directory.".into());
    }
    None
}
