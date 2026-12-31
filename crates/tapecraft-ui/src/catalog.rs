//! Per-tab tape identity and offline catalog. Only the core reads or saves a catalog.
use super::*;

impl Form {
    pub(super) fn page(&self) -> u32 {
        self.page_offset.saturating_add(1)
    }

    pub(super) fn volume_fields(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.columns(2, |cols| {
            for (ui, (label, value, hint)) in cols.iter_mut().zip([
                ("Volume ID (VOLSER)", &mut self.volume_id, "ARC001"),
                ("Volume name", &mut self.volume_name, "Family photos"),
            ]) {
                let label = ui.label(label);
                changed |= edit(
                    ui,
                    ui.available_width(),
                    TextEdit::singleline(value).hint_text(hint),
                )
                .labelled_by(label.id)
                .changed();
            }
        });
        ui.label(caption(ui, "For barcode ARC001L8 enter ARC001. Choose a name up to 64 UTF-8 bytes. TapeCraft assigns the UUID."));
        if ((!self.volume_id.is_empty() && !self.volume_name.is_empty())
            || !self.confirmation.is_empty())
            && let Err(message) = core::validate_volume(&self.volume_id, &self.volume_name)
        {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        changed
    }
}

pub(super) fn identity(ui: &mut Ui, details: &Value) {
    let text = |key: &str| details[key].as_str().unwrap_or("Unknown");
    // Keep each identifier selectable on its own. Long names and UUIDs wrap
    // even at the smallest workspace width.
    ui.horizontal_wrapped(|ui| {
        ui.label(caption(ui, "VOLSER"));
        ui.add(
            Label::new(RichText::new(text("volume_id")).monospace().strong())
                .wrap()
                .selectable(true),
        );
        ui.label(caption(ui, "Volume name"));
        ui.add(
            Label::new(RichText::new(text("volume_name")).strong())
                .wrap()
                .selectable(true),
        );
        if details["conflict"] == true {
            ui.colored_label(ui.visuals().warn_fg_color, "VOLSER conflict · check UUID");
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(caption(ui, "LTFS UUID"));
        ui.add(
            Label::new(RichText::new(text("volume_uuid")).monospace().size(12.))
                .wrap()
                .selectable(true),
        );
        let mut generation = format!("Generation {}", details["generation"]);
        if let Some(timestamp) = details["timestamp"].as_str() {
            generation.push_str(" · ");
            generation.push_str(timestamp);
        }
        ui.label(caption(ui, &generation));
    });
}

fn measurement(ui: &mut Ui, value: &Value, unit: &str) {
    let Some(number) = value.as_number() else {
        return;
    };
    let exact = format!("{number} {unit}");
    let text = if let Some(v) = number.as_f64()
        && number.is_f64()
        && v >= 0.001
    {
        let rounded = format!("{v:.3}");
        format!(
            "{} {unit}",
            rounded.trim_end_matches('0').trim_end_matches('.')
        )
    } else {
        exact.clone()
    };
    ui.add(Label::new(text).selectable(true))
        .on_hover_text(exact);
}

pub(super) fn performance(ui: &mut Ui, details: &Value) {
    let performance = &details["performance"];
    if details["compression"].is_string() || performance.is_object() {
        ui.horizontal_wrapped(|ui| {
            if let Some(mode) = details["compression"].as_str() {
                ui.label(caption(ui, "Compression"));
                ui.label(mode);
            }
            if performance["block_bytes"].is_number() {
                ui.label(caption(ui, "Block size"));
                measurement(ui, &performance["block_bytes"], "B");
            }
            if performance["total_seconds"].is_number() {
                ui.label(caption(ui, "Total time"));
                measurement(ui, &performance["total_seconds"], "s");
            }
        });
    }
    for (key, label) in [
        ("source", "Source hashing"),
        ("write_buffered", "Buffered write before filemark"),
        ("write", "Write including closing filemark"),
        ("read", "Read including SHA-256 verification"),
        ("destination", "Restored file hash check"),
    ] {
        let metrics = &performance[key];
        if metrics.is_object() {
            ui.horizontal_wrapped(|ui| {
                ui.label(caption(ui, label));
                for (field, unit) in [("bytes", "B"), ("seconds", "s"), ("mb_per_s", "MB/s")] {
                    measurement(ui, &metrics[field], unit);
                }
                if metrics["mb_per_s"].is_null() {
                    ui.label(caption(ui, "Rate unavailable"));
                }
            });
        }
    }
}

pub(super) enum Navigation {
    Page(u32),
    Export(String),
}

pub(super) fn pager(ui: &mut Ui, form: &Form, more: bool) -> Option<u32> {
    let mut offset = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(form.page_offset > 0, Button::new("Previous page"))
            .clicked()
        {
            offset = form.page_offset.checked_sub(1);
        }
        ui.label(format!("Page {}", form.page()));
        if ui
            .add_enabled(form.page() < u32::MAX && more, Button::new("Next page"))
            .clicked()
        {
            offset = form.page_offset.checked_add(1);
        }
    });
    offset
}

pub(super) fn results(ui: &mut Ui, out: &Outcome, form: &Form) -> Option<Navigation> {
    ui.strong(&out.summary);
    let mut navigation = pager(ui, form, out.details["truncated"] == true).map(Navigation::Page);
    if let Some(rows) = out.details["preview"].as_array() {
        for row in rows {
            ui.separator();
            identity(ui, row);
            if let Some(path) = row["path"].as_str() {
                ui.add(Label::new(RichText::new(path).monospace()).truncate())
                    .on_hover_text(path);
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(bytes) = row["bytes"].as_u64() {
                    ui.label(format!("{bytes} B"));
                } else if row["path"].is_string() {
                    ui.label("Folder");
                } else {
                    ui.label(format!(
                        "{} files · {} B",
                        row["file_count"], row["total_bytes"]
                    ));
                }
                ui.label(caption(
                    ui,
                    if row["verified"] == true {
                        "SHA-256 checked"
                    } else {
                        "Index only"
                    },
                ));
                if let Some(uuid) = row["volume_uuid"].as_str()
                    && ui
                        .small_button("Export tape…")
                        .on_hover_text("Create offline references for this entire tape")
                        .clicked()
                {
                    navigation = Some(Navigation::Export(uuid.to_owned()));
                }
            });
        }
    }
    navigation
}
