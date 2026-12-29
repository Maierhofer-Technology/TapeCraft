//! Native Craft desktop. All product operations dispatch through the core catalog.
mod archive;
mod chrome;
mod settings;
mod setup;
mod updates;
use archive::Form;
use eframe::egui::*;
use serde_json::{Value, json};
use settings::Settings;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tapecraft_core::{self as core, Action, COMMANDS, Field, Outcome, Spec};
use updates::Updates;

const ORCHID: Color32 = Color32::from_rgb(177, 99, 163);
const PLUM: Color32 = Color32::from_rgb(125, 52, 111);
const WHITE: Color32 = Color32::WHITE;
const ICON: &[u8] = include_bytes!("../../../assets/tapecraft.png");
type Job = Result<Outcome, String>;

fn spec(action: Action) -> &'static Spec {
    COMMANDS
        .iter()
        .find(|s| s.action == action)
        .expect("registered operation")
}
fn caption(ui: &Ui, text: &str) -> RichText {
    RichText::new(text)
        .size(12.)
        .color(ui.visuals().weak_text_color())
}
fn panel(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(37, 40, 47)
    } else {
        WHITE
    }
}
fn tint(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(76, 46, 71)
    } else {
        Color32::from_rgb(250, 235, 247)
    }
}
fn card(ui: &Ui) -> Frame {
    Frame::new()
        .fill(panel(ui))
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(7)
        .inner_margin(16)
}
fn configure(ctx: &Context) {
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8., 7.);
        s.spacing.button_padding = vec2(10., 6.);
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.3, ORCHID);
        s.visuals.widgets.active.bg_stroke = Stroke::new(1.5, ORCHID);
        s.visuals.selection.bg_fill = if s.visuals.dark_mode {
            Color32::from_rgb(97, 53, 90)
        } else {
            Color32::from_rgb(242, 218, 238)
        };
        s.visuals.selection.stroke =
            Stroke::new(1.5, if s.visuals.dark_mode { WHITE } else { PLUM });
        if s.visuals.dark_mode {
            s.visuals.override_text_color = Some(Color32::from_rgb(233, 235, 240));
            s.visuals.weak_text_color = Some(Color32::from_rgb(180, 186, 198));
        } else {
            s.visuals.override_text_color = Some(Color32::from_rgb(35, 38, 43));
            s.visuals.weak_text_color = Some(Color32::from_rgb(89, 96, 109));
            s.visuals.widgets.noninteractive.bg_stroke =
                Stroke::new(1., Color32::from_rgb(213, 217, 224));
        }
    });
}

pub fn run() -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(ICON).map_err(|e| e.to_string())?;
    let image =
        ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let viewport = ViewportBuilder::default()
        .with_inner_size([1100., 700.])
        .with_min_inner_size([780., 530.])
        .with_icon(icon);
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "TapeCraft",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            configure(ctx);
            let logo = ctx.load_texture("TapeCraft", image, TextureOptions::LINEAR);
            let mut desktop = Desktop::new(logo);
            desktop.settings.apply(ctx);
            #[cfg(feature = "preview")]
            if let Ok(page) = std::env::var("TAPECRAFT_PREVIEW_SETTINGS") {
                if page != "dark" {
                    ctx.set_theme(Theme::Light);
                }
                if matches!(page.as_str(), "general" | "updates") {
                    desktop.settings.open(page == "updates");
                } else if page == "setup" || page == "setup-dark" {
                    if page == "setup-dark" {
                        ctx.set_theme(Theme::Dark);
                    }
                    desktop.tabs[0].active = Action::Diagnose;
                }
            }
            if desktop.tabs[0].active == Action::Diagnose {
                desktop.tabs[0].check_adapters(ctx);
            } else {
                desktop.startup(ctx);
            }
            Ok(Box::new(desktop))
        }),
    )
    .map_err(|e| e.to_string())
}

fn spawn(ctx: &Context, action: Action, args: Value, access: core::Access) -> Receiver<Job> {
    let (send, recv) = mpsc::channel();
    let ctx = ctx.clone();
    let name = spec(action).name;
    let fallback = send.clone();
    if let Err(e) = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = send.send(core::execute(name, args, &access));
            ctx.request_repaint();
        })
    {
        let _ = fallback.send(Err(e.to_string()));
    }
    recv
}
fn poll(task: &mut Option<Receiver<Job>>, ctx: &Context) -> Option<Job> {
    let result = match task.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Disconnected) => Err("Operation stopped before completion.".into()),
        Err(TryRecvError::Empty) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
            return None;
        }
    };
    *task = None;
    Some(result)
}

struct Tab {
    active: Action,
    form: Form,
    job: Option<Receiver<Job>>,
    outcome: Option<Job>,
    inventory: Option<Job>,
    setup_job: Option<Receiver<Job>>,
    selected: Option<usize>,
}
impl Default for Tab {
    fn default() -> Self {
        Self {
            active: Action::Discover,
            form: Form::default(),
            job: None,
            outcome: None,
            inventory: None,
            setup_job: None,
            selected: None,
        }
    }
}
impl Tab {
    fn select(&mut self, action: Action) {
        if self.job.is_none() && self.active != action {
            self.active = action;
            self.outcome = None;
            self.form.destination.clear();
            self.form.invalid_path = false;
        }
    }
    fn start(&mut self, ctx: &Context) {
        if self.job.is_some() {
            return;
        }
        if self.active == Action::Diagnose {
            self.check_adapters(ctx);
            return;
        }
        self.outcome = None;
        if self.active == Action::Discover {
            if self.setup_job.is_some() {
                return;
            }
            self.inventory = None;
            self.selected = None;
        }
        self.job = Some(spawn(
            ctx,
            self.active,
            self.form.args(spec(self.active)),
            core::Access::local(),
        ));
    }
    fn poll(&mut self, ctx: &Context) {
        if let Some(result) = poll(&mut self.setup_job, ctx) {
            self.selected = None;
            self.inventory = Some(result);
        }
        if let Some(out) = poll(&mut self.job, ctx) {
            if self.active == Action::Discover {
                self.inventory = Some(out);
                if self.drives().is_empty() {
                    self.check_adapters(ctx);
                }
            } else {
                if out.is_ok() && self.active == Action::Create {
                    self.form.archive = self.form.destination.clone();
                }
                self.outcome = Some(out);
            }
        }
    }
    fn drives(&self) -> &[Value] {
        self.inventory
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r.details["drives"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    fn label(&self) -> &str {
        if self.active != Action::Discover {
            return spec(self.active).label;
        }
        self.selected
            .and_then(|i| self.drives().get(i))
            .and_then(|d| d["model"].as_str())
            .unwrap_or("Choose drive")
    }
    fn workspace(&mut self, ui: &mut Ui) {
        if self.active == Action::Diagnose {
            self.setup(ui);
            return;
        }
        if self.active == Action::Discover {
            self.home(ui);
            return;
        }
        let spec = spec(self.active);
        ui.label(RichText::new(spec.label).size(28.));
        ui.add_space(10.);
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(spec.help);
            ui.add_space(6.);
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                if self.form.draw(ui, spec) {
                    self.outcome = None;
                }
                if spec.writes() {
                    ui.label(caption(
                        ui,
                        "Use a new folder. Files are stored without encryption.",
                    ));
                }
                ui.add_space(6.);
                let button = Button::new(RichText::new(spec.label).strong().color(WHITE))
                    .fill(PLUM)
                    .min_size(vec2(145., 34.))
                    .corner_radius(6);
                if ui.add(button).clicked() {
                    self.start(ui.ctx());
                }
            });
        });
        ui.add_space(8.);
        if let Some(out) = &self.outcome {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match out {
                    Ok(out) => archive::activity(ui, out),
                    Err(e) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                }
            });
        } else if self.job.is_some() {
            ui.spinner();
        }
        ui.label(caption(ui,if self.active==Action::Compatibility{"Generation compatibility cannot confirm the driver, tape format or write protection."}else{"Choose a local folder or a volume already mounted by an LTFS utility. Veeam tapes and raw devices are unsupported."}));
    }
}

struct Desktop {
    logo: TextureHandle,
    tabs: Vec<Tab>,
    current: usize,
    settings: Settings,
    updates: Updates,
}
impl Desktop {
    fn new(logo: TextureHandle) -> Self {
        Self {
            logo,
            tabs: vec![Tab::default()],
            current: 0,
            settings: Settings::load(),
            updates: Updates::default(),
        }
    }
    fn startup(&mut self, ctx: &Context) {
        if self.settings.discover_on_start() {
            self.tabs[self.current].start(ctx);
        }
        if self.settings.check_on_start() {
            self.updates.check(ctx);
        }
    }
    fn busy(&self) -> bool {
        self.tabs
            .iter()
            .any(|t| t.job.is_some() || t.setup_job.is_some())
    }
    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !self.settings.is_open() && !self.updates.installing {
            self.keys(&ctx);
        }
        self.chrome(ui);
        let locked = self.updates.installing;
        if ui.available_width() >= 645. {
            self.sidebar(ui);
        }
        let page = if ui.visuals().dark_mode {
            Color32::from_rgb(25, 27, 32)
        } else {
            Color32::from_rgb(244, 246, 248)
        };
        let margin = if ui.available_width() < 540. { 14 } else { 30 };
        CentralPanel::default()
            .frame(Frame::new().fill(page).inner_margin(margin))
            .show(ui, |ui| {
                if locked {
                    ui.disable();
                }
                ScrollArea::vertical()
                    .id_salt((self.current, self.tabs[self.current].active as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.tabs[self.current].workspace(ui));
            });
        let busy = self.busy();
        self.settings.show(&ctx, |ui| self.updates.draw(ui, busy));
    }
}
impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        for tab in &mut self.tabs {
            tab.poll(ctx);
        }
        self.updates.poll(ctx);
        if (self.busy() || self.updates.installing) && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
        // Opt-in native layout review. egui's built-in capture happens before
        // modal windows have finished their initial sizing pass.
        #[cfg(feature = "preview")]
        if let Ok(path) = std::env::var("TAPECRAFT_CAPTURE") {
            let ctx = ui.ctx();
            if let Some(frame) = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            }) {
                let pixels: Vec<_> = frame.pixels.iter().flat_map(|p| p.to_array()).collect();
                ::image::save_buffer(
                    path,
                    &pixels,
                    frame.width() as u32,
                    frame.height() as u32,
                    ::image::ColorType::Rgba8,
                )
                .expect("write native preview");
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if ctx.cumulative_pass_nr() >= 12 && !self.busy() {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(28));
        }
    }
}
#[cfg(test)]
mod tests;
