//! The worker, web-free guidance and structured results are the same ones
//! used by CLI and MCP. Only an explicit desktop click can open a support site.
use super::*;

fn text<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

fn label(row: &Value) -> &str {
    row["label"].as_str().unwrap_or(if row["model"] == "sas" {
        "SAS controller"
    } else {
        "Storage controller"
    })
}

fn link(row: &Value) -> String {
    let mut name = text(row, "connection_label").to_owned();
    if let Some(speed) = row["speed_gbps"].as_u64() {
        name.push_str(&format!("  ·  {speed} Gbit/s"));
    }
    name
}

fn driver(row: &Value) -> String {
    let mut name = text(row, "driver_label").to_owned();
    if let Some(id) = row["driver_display"].as_str() {
        name.push_str(&format!("  ·  {id}"));
    }
    if let Some(version) = row["driver_version"].as_str() {
        name.push_str(&format!("  v{version}"));
    }
    name
}

fn primary(ui: &mut Ui, title: &str) -> bool {
    ui.add(
        Button::new(RichText::new(title).color(WHITE).strong())
            .min_size(vec2(118., 32.))
            .fill(PLUM)
            .corner_radius(6),
    )
    .clicked()
}

fn step(ui: &mut Ui, number: &str, title: &str, value: &str, confirmed: bool) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(25., 25.), Sense::hover());
        let fill = if confirmed {
            Color32::from_rgb(28, 114, 89)
        } else {
            PLUM
        };
        ui.painter().circle_filled(rect.center(), 11., fill);
        if confirmed {
            let center = rect.center();
            ui.painter().add(Shape::line(
                vec![
                    center + vec2(-5., 0.),
                    center + vec2(-1., 4.),
                    center + vec2(5., -4.),
                ],
                Stroke::new(1.9, WHITE),
            ));
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                number,
                FontId::proportional(14.),
                WHITE,
            );
        }
        if ui.available_width() >= 410. {
            ui.allocate_ui_with_layout(
                vec2(96., 25.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(96.);
                    ui.strong(title);
                },
            );
            ui.add(Label::new(value).wrap());
        } else {
            ui.vertical(|ui| {
                ui.strong(title);
                ui.add(Label::new(value).wrap());
            });
        }
    });
}

fn recommendation(ui: &mut Ui, heading: &str, instruction: &str) {
    Frame::new()
        .fill(tint(ui))
        .corner_radius(6)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(heading);
            ui.label(instruction);
        });
}

fn controller(ui: &mut Ui, row: &Value) {
    card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(label(row)).size(19.).strong());
        ui.add_space(3.);
        step(
            ui,
            "1",
            "Connection",
            &link(row),
            matches!(text(row, "connection"), "pci" | "thunderbolt"),
        );
        step(ui, "2", "System", &driver(row), row["driver"] == "bound");
        step(ui, "3", "SAS target", text(row, "target_label"), false);
        ui.add_space(3.);
        recommendation(ui, text(row, "headline"), text(row, "instruction"));
        ui.label(caption(ui, &format!("Source  ·  {}", text(row, "source"))));
    });
}

fn instructions(ui: &mut Ui, details: &Value) {
    let guide = &details["guide"];
    ui.add_space(6.);
    card(ui).show(ui,|ui|{
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Connection guide").size(17.).strong());
        ui.label(caption(ui,"Available offline. Choose the connection you use."));
        for (heading,key) in [("Internal PCIe card","pci"),("External Thunderbolt adapter","thunderbolt"),
            ("Driver setup for this computer","driver"),("SAS cable and tape drive","sas")] {
            ui.collapsing(heading,|ui|{ui.label(text(guide,key));});
        }
        ui.separator();
        ui.strong("Manufacturer support");
        ui.label(caption(ui,"Opens the manufacturer's website. Match the exact card or server model and OS before installing a driver."));
        ui.horizontal_wrapped(|ui|{
            for &(name,url) in core::SUPPORT {
                ui.hyperlink_to(name,url).on_hover_text(url);
            }
        });
        ui.label(caption(ui,"Other cards · Use the support site for the card or server manufacturer."));
    });
}

impl Tab {
    pub(super) fn check_adapters(&mut self, ctx: &Context) {
        if self.setup_job.is_some() || self.job.is_some() {
            return;
        }
        self.selected = None;
        self.inventory = None;
        self.setup_job = Some(spawn(
            ctx,
            Action::Diagnose,
            json!({}),
            core::Access::local(),
        ));
    }

    fn diagnosis(&self) -> Option<&Outcome> {
        self.inventory
            .as_ref()?
            .as_ref()
            .ok()
            .filter(|o| o.evidence == "adapter_inventory")
    }

    pub(super) fn adapter_card(&mut self, ui: &mut Ui) {
        let open=card(ui).show(ui,|ui|{
            ui.set_width(ui.available_width());
            let result=self.diagnosis();
            if let Some(out)=result {
                let rows=out.details["adapters"].as_array().map(Vec::as_slice).unwrap_or_default();
                if let [row]=rows {
                    ui.label(RichText::new(label(row)).size(17.).strong());
                    ui.label(caption(ui,&format!("{}  ·  {}",link(row),driver(row))));
                }
                ui.strong(&out.summary);
                ui.label(text(&out.details,"instruction"));
            } else if self.setup_job.is_some() {
                ui.horizontal(|ui|{ui.spinner();ui.label("Checking SAS adapters…");});
            } else {
                ui.strong("Connect a SAS controller");
                ui.label("Check a PCIe card or external adapter, or prepare the driver before connecting.");
            }
            ui.add_space(2.);
            primary(ui,"Set up adapter…")
        }).inner;
        if open {
            self.select(Action::Diagnose);
            if self.diagnosis().is_none() {
                self.check_adapters(ui.ctx());
            }
        }
    }

    pub(super) fn setup(&mut self, ui: &mut Ui) {
        let mut actions = |ui: &mut Ui| {
            if ui
                .add_enabled(
                    self.setup_job.is_none(),
                    Button::new("Refresh drives").min_size(vec2(118., 32.)),
                )
                .clicked()
            {
                self.select(Action::Discover);
                self.start(ui.ctx());
            }
            if ui
                .add_enabled_ui(self.setup_job.is_none(), |ui| primary(ui, "Check again"))
                .inner
            {
                self.check_adapters(ui.ctx());
            }
        };
        let title = RichText::new(spec(Action::Diagnose).label).size(28.);
        if ui.available_width() > 475. {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.with_layout(Layout::right_to_left(Align::Center), actions);
            });
        } else {
            ui.label(title);
            ui.horizontal_wrapped(&mut actions);
        }
        ui.label(caption(
            ui,
            "Local check   ·   No software installation or tape access",
        ));
        ui.add_space(9.);
        if self.setup_job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking controllers, drivers and tape drives…");
            });
            return;
        }
        let Some(out) = self.diagnosis() else {
            if let Some(Err(message)) = &self.inventory {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            return;
        };
        let details = &out.details;
        if details["adapter_count"] != 1 {
            recommendation(ui, &out.summary, text(details, "instruction"));
        }
        if let Some(reason) = details["adapter_error"].as_str() {
            ui.label(reason);
        }
        if let Some(rows) = details["adapters"].as_array() {
            for row in rows {
                controller(ui, row);
            }
        }
        ui.add_space(3.);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Tape drives on this computer");
            if let Some(n) = details["drive_count"].as_u64() {
                ui.label(format!("{n} detected"));
            } else {
                ui.label(text(details, "drive_error"));
            }
        });
        for drive in self.drives() {
            ui.label(format!(
                "{}  {}",
                text(drive, "vendor"),
                text(drive, "model")
            ));
        }
        if details["truncated"] == true {
            ui.label("Showing up to 64 entries per inventory.");
        }
        instructions(ui, details);
    }
}
