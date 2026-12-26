//! Native TapeCraft desktop. Buttons and forms come from the public command catalog.
use eframe::egui::*;
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tapecraft_core::{self as core, Action, COMMANDS, Field, Outcome, Spec};

const ORCHID: Color32 = Color32::from_rgb(177, 99, 163);
const INK: Color32 = Color32::from_rgb(37, 34, 47);
const PLUM: Color32 = Color32::from_rgb(125, 52, 111);
const TINT: Color32 = Color32::from_rgb(248, 233, 246);
const PAGE: Color32 = Color32::from_rgb(245, 245, 248);
const MUTED: Color32 = Color32::from_rgb(99, 95, 113);
const RULE: Color32 = Color32::from_rgb(225, 223, 230);
const WHITE: Color32 = Color32::WHITE;
const ICON: &[u8] = include_bytes!("../../../assets/tapecraft.png");
type Job = Result<Outcome, String>;

pub fn run() -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(ICON).map_err(|e| e.to_string())?;
    let image =
        ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1060.0, 720.0])
            .with_min_inner_size([780.0, 540.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "TapeCraft",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            ctx.set_theme(Theme::Light);
            ctx.global_style_mut(|s| {
                s.spacing.item_spacing = vec2(9., 8.);
                s.spacing.button_padding = vec2(13., 8.);
                s.visuals.override_text_color = Some(INK);
                s.visuals.selection.bg_fill = TINT;
                s.visuals.selection.stroke = Stroke::new(1.5, PLUM);
                s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.5, ORCHID);
                s.visuals.widgets.active.bg_stroke = Stroke::new(2., PLUM);
                s.visuals.widgets.inactive.weak_bg_fill = PAGE;
            });
            let logo = ctx.load_texture("TapeCraft", image, TextureOptions::LINEAR);
            Ok(Box::new(Desktop {
                logo,
                active: COMMANDS
                    .iter()
                    .position(|s| s.action == Action::Simulate)
                    .unwrap_or_default(),
                form: Form::default(),
                outcome: None,
                job: None,
                about: false,
            }))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(Default)]
struct Form {
    invalid_path: bool,
    source: String,
    archive: String,
    destination: String,
    drive: usize,
    medium: usize,
}
const MEDIA: [&str; 7] = ["5", "6", "7", "8", "9", "10", "M8"];
impl Form {
    fn args(&self, spec: &Spec) -> Value {
        let mut input = json!({});
        for field in spec.fields {
            input[field.key()] = match field {
                Field::Source => json!(self.source),
                Field::Archive => json!(self.archive),
                Field::Destination => json!(self.destination),
                Field::Drive => json!(5 + self.drive),
                Field::Medium => json!(MEDIA[self.medium]),
            };
        }
        input
    }
    fn draw(&mut self, ui: &mut Ui, spec: &Spec) -> bool {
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
            ui.colored_label(PLUM, "Choose a folder with a UTF-8 path.");
        }
        changed
    }
}

struct Desktop {
    logo: TextureHandle,
    active: usize,
    form: Form,
    outcome: Option<Job>,
    job: Option<Receiver<Job>>,
    about: bool,
}

fn caption(text: &str) -> RichText {
    RichText::new(text).size(12.).color(MUTED)
}
fn card() -> Frame {
    Frame::new()
        .fill(WHITE)
        .stroke(Stroke::new(1., RULE))
        .corner_radius(12)
        .inner_margin(21)
}
fn badge(ui: &mut Ui, label: &str) {
    Frame::new()
        .fill(TINT)
        .corner_radius(6)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.).strong().color(PLUM));
        });
}
fn title(action: Action) -> &'static str {
    match action {
        Action::Simulate => "Test a recovery",
        Action::Compatibility => "Drive compatibility",
        Action::Discover => "Connected drives",
        Action::Create => "Create an archive",
        Action::Inspect => "Inspect an archive",
        Action::Verify => "Verify an archive",
        Action::Restore => "Restore your files",
    }
}

impl Desktop {
    fn start(&mut self, ctx: &Context, spec: &'static Spec) {
        let args = self.form.args(spec);
        let (send, recv) = mpsc::channel();
        self.job = Some(recv);
        self.outcome = None;
        let ctx = ctx.clone();
        let launch = std::thread::Builder::new()
            .name("archive-job".into())
            .spawn(move || {
                let result = core::execute(spec.name, args, &core::Access::local());
                let _ = send.send(result);
                ctx.request_repaint();
            });
        if let Err(e) = launch {
            self.outcome = Some(Err(e.to_string()));
            self.job = None;
        }
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.set_width(178.);
        ui.add_space(13.);
        for (i, spec) in COMMANDS.iter().enumerate() {
            match spec.action {
                Action::Discover => {
                    ui.label(caption("  EQUIPMENT"));
                }
                Action::Create => {
                    ui.add_space(16.);
                    ui.separator();
                    ui.add_space(12.);
                    ui.label(caption("  ARCHIVES"));
                }
                _ => {}
            }
            let selected = self.active == i;
            let label =
                RichText::new(spec.label)
                    .size(14.)
                    .color(if selected { PLUM } else { INK });
            let b = Button::new(label)
                .selected(selected)
                .fill(if selected { TINT } else { WHITE })
                .corner_radius(7)
                .stroke(if selected {
                    Stroke::new(1., ORCHID)
                } else {
                    Stroke::NONE
                });
            if ui
                .add_sized([178., 39.], b)
                .on_hover_text(spec.help)
                .clicked()
                && !selected
            {
                self.active = i;
                self.outcome = None;
                self.form.destination.clear();
                self.form.invalid_path = false;
            }
        }
    }

    fn work(&mut self, ui: &mut Ui) {
        let spec = &COMMANDS[self.active];
        let busy = self.job.is_some();
        let simulated = spec.action == Action::Simulate;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title(spec.action)).size(26.).strong());
            ui.add_space(5.);
            badge(
                ui,
                match spec.action {
                    Action::Simulate => "SIMULATED",
                    Action::Discover => "OS INVENTORY",
                    Action::Compatibility => "LTO 5–10",
                    _ => "FILE SYSTEM",
                },
            );
        });
        ui.add_space(9.);
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                if simulated {
                    ui.image((self.logo.id(), vec2(112., 112.)));
                    ui.add_space(13.);
                }
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    if simulated {
                        ui.label(RichText::new("Virtual cartridge").size(18.).strong());
                    }
                    ui.label(RichText::new(spec.help).size(15.).color(MUTED));
                    ui.add_space(4.);
                    ui.add_enabled_ui(!busy, |ui| {
                        if self.form.draw(ui, spec) {
                            self.outcome = None;
                        }
                        if spec.writes() {
                            ui.label(caption(
                                "The destination must be new. Files are stored without encryption.",
                            ));
                        }
                        if !spec.fields.is_empty() {
                            ui.add_space(5.);
                        }
                        let button =
                            Button::new(RichText::new(spec.label).color(WHITE).strong().size(14.))
                                .fill(PLUM)
                                .corner_radius(7)
                                .min_size(vec2(148., 38.));
                        if ui.add(button).clicked() {
                            self.start(ui.ctx(), spec);
                        }
                    });
                });
            });
        });
        ui.add_space(11.);
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Activity").size(17.).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(caption(spec.name).monospace());
                });
            });
            ui.separator();
            match &self.outcome {
                _ if busy => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Working locally…");
                    });
                }
                Some(Ok(out)) => activity(ui, out),
                Some(Err(error)) => {
                    ui.colored_label(Color32::from_rgb(158, 44, 55), error);
                }
                None if simulated => {
                    for (n, title, description) in [
                        (
                            "01",
                            "Create",
                            "Write sample files and a portable manifest.",
                        ),
                        (
                            "02",
                            "Verify",
                            "Read the archive and check every SHA-256 digest.",
                        ),
                        (
                            "03",
                            "Restore",
                            "Compare the recovered files with the originals.",
                        ),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(n).monospace().color(PLUM));
                            ui.add_sized([75., 26.], Label::new(RichText::new(title).strong()));
                            ui.label(RichText::new(description).color(MUTED));
                        });
                    }
                }
                None => {
                    ui.label(
                        RichText::new("Run the command above to see its result.").color(MUTED),
                    );
                }
            }
        });
        ui.add_space(5.);
        ui.label(caption(match spec.action{
            Action::Simulate=>"Uses temporary files only. No physical drive is accessed.",
            Action::Discover=>"Discovery is read-only. Direct tape commands are unavailable in this release.",
            Action::Compatibility=>"Generation support alone cannot confirm the format, driver or write protection.",
            _=>"Use a local folder or an already mounted volume. Veeam tapes and raw devices are unsupported.",
        }));
    }
}

fn activity(ui: &mut Ui, out: &Outcome) {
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
                    ui.label(caption(hash.get(..12).unwrap_or(hash)).monospace())
                        .on_hover_text(hash);
                    ui.label(caption(&format!("{} B", row["bytes"])));
                });
            });
        }
        if out.details["truncated"] == true {
            ui.label(caption(
                "First 50 files shown. The manifest contains the full catalog.",
            ));
        }
    }
}

impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if let Some(job) = &self.job {
            let result = match job.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => {
                    Err("Worker stopped before completing the operation".into())
                }
                Err(TryRecvError::Empty) => {
                    if ctx.input(|i| i.viewport().close_requested()) {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(150));
                    return;
                }
            };
            if result.is_ok() && COMMANDS[self.active].action == Action::Create {
                self.form.archive = self.form.destination.clone();
            }
            self.outcome = Some(result);
            self.job = None;
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let busy = self.job.is_some();
        Panel::top("app")
            .exact_size(54.)
            .frame(
                Frame::new()
                    .fill(INK)
                    .inner_margin(Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.image((self.logo.id(), vec2(34., 34.)));
                    ui.label(RichText::new("TapeCraft").size(19.).strong().color(WHITE));
                    ui.label(
                        RichText::new("  /   Archive workspace")
                            .size(14.)
                            .color(Color32::from_gray(201)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let b = Button::new(RichText::new("About").color(WHITE))
                            .fill(Color32::from_rgb(65, 59, 76))
                            .corner_radius(6);
                        if ui.add(b).clicked() {
                            self.about = true;
                        }
                    });
                });
            });
        Panel::bottom("status")
            .exact_size(34.)
            .frame(
                Frame::new()
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(17, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4., ORCHID);
                    ui.label(caption(if busy {
                        "Operation running · wait before closing"
                    } else {
                        "Local workspace"
                    }));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(caption(&format!("TapeCraft   v{}", core::VERSION)));
                    });
                });
            });
        Panel::left("tools")
            .exact_size(210.)
            .resizable(false)
            .frame(Frame::new().fill(WHITE).inner_margin(16))
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| self.sidebar(ui));
                });
            });
        CentralPanel::default()
            .frame(Frame::new().fill(PAGE).inner_margin(26))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.work(ui));
            });
        Window::new("About TapeCraft").open(&mut self.about).collapsible(false).resizable(false)
            .anchor(Align2::CENTER_CENTER,Vec2::ZERO).show(ui.ctx(),|ui|{
                ui.set_width(400.);
                ui.heading(format!("TapeCraft {}",core::VERSION));
                ui.label("Archive files locally or on an externally mounted LTFS volume. Use a new destination and keep a separate backup.");
                ui.label("Hardware inventory is read-only. Raw tape access, encryption and Veeam recovery are unavailable.");
                ui.separator();
                ui.label("The desktop, JSON CLI and MCP server share one command catalog. See the bundled documentation for automation.");
                ui.label(caption("Maierhofer Technology   /   Apache-2.0"));
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starting_a_simulation_from_the_desktop_verifies_restored_bytes() {
        let ctx = Context::default();
        let texture = ctx.load_texture(
            "fixture",
            ColorImage::filled([8, 8], WHITE),
            TextureOptions::default(),
        );
        let index = COMMANDS
            .iter()
            .position(|s| s.action == Action::Simulate)
            .unwrap();
        let mut desktop = Desktop {
            active: index,
            form: Form::default(),
            outcome: None,
            job: None,
            about: false,
            logo: texture,
        };
        let mut draw = |events: Vec<Event>| {
            let mut frame = ctx.run_ui(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(740., 620.))),
                    ..Default::default()
                },
                |ui| {
                    desktop.work(ui);
                },
            );
            frame.textures_delta.clear();
            frame.shapes.iter().find_map(|s| match &s.shape {
                epaint::Shape::Text(t) if t.galley.text() == COMMANDS[index].label => {
                    Some(t.pos + t.galley.size() / 2.)
                }
                _ => None,
            })
        };
        let pos = draw(vec![]).unwrap();
        let pointer = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(vec![Event::PointerMoved(pos), pointer(true)]);
        draw(vec![pointer(false)]);
        let result = desktop
            .job
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!(result.evidence, "synthetic");
        assert_eq!(result.details["file_count"], 4);
    }

    #[test]
    fn every_action_builds_a_complete_form_at_minimum_size() {
        let ctx = Context::default();
        for spec in COMMANDS {
            let mut form = Form {
                source: "source".into(),
                archive: "archive".into(),
                destination: "output".into(),
                ..Default::default()
            };
            let mut frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(780., 540.))),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(455.);
                    form.draw(ui, spec);
                },
            );
            // This headless test has no GPU texture consumer.
            frame.textures_delta.clear();
            assert!(!frame.shapes.is_empty() || spec.fields.is_empty());
            let args = form.args(spec);
            let tool = spec.tool();
            assert_eq!(
                args.as_object().unwrap().len(),
                tool["inputSchema"]["properties"].as_object().unwrap().len()
            );
            for required in tool["inputSchema"]["required"].as_array().unwrap() {
                assert!(!args[required.as_str().unwrap()].is_null());
            }
        }
    }
}
