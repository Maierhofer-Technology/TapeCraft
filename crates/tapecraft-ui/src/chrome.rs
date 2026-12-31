//! Compact application bar, session tabs, start page and persistent status.
use super::*;
const CHROME: Color32 = Color32::from_rgb(29, 32, 38);
const TEXT: Color32 = Color32::from_rgb(226, 230, 237);
const TAB: Color32 = Color32::from_rgb(51, 56, 67);
const PILL: Color32 = Color32::from_rgb(71, 47, 69);
const ISSUES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new/choose");

fn icon(ui: &Ui, origin: Pos2, action: Action) {
    let p = ui.painter();
    let at = |x, y| origin + vec2(x, y);
    let pen = Stroke::new(1.7, ui.visuals().text_color());
    let accent = Stroke::new(2., ORCHID);
    match action {
        Action::Discover => {
            let arc = (0..=26)
                .map(|i| {
                    let a = -1.42 + 5.25 * i as f32 / 26.;
                    at(11. + 9. * a.cos(), 12. + 9. * a.sin())
                })
                .collect();
            p.add(Shape::line(arc, pen));
            p.add(Shape::line(
                vec![at(12., 0.), at(12., 6.), at(18., 6.)],
                accent,
            ));
        }
        Action::Create => {
            p.rect_stroke(
                Rect::from_min_max(at(1., 5.), at(21., 21.)),
                2,
                pen,
                StrokeKind::Inside,
            );
            p.line_segment([at(2., 9.), at(20., 9.)], pen);
            p.line_segment([at(8., 15.), at(14., 15.)], accent);
            p.line_segment([at(11., 12.), at(11., 18.)], accent);
        }
        _ => {
            p.add(Shape::line(
                vec![
                    at(2., 19.),
                    at(2., 4.),
                    at(9., 4.),
                    at(11., 7.),
                    at(20., 7.),
                    at(20., 10.),
                ],
                pen,
            ));
            p.add(Shape::line(
                vec![
                    at(2., 19.),
                    at(6., 10.),
                    at(23., 10.),
                    at(19., 19.),
                    at(2., 19.),
                ],
                accent,
            ));
        }
    }
}
fn tile(ui: &mut Ui, width: f32, action: Action, label: &str, detail: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 112.), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let highlight = r.hovered() || r.has_focus();
    let border = if highlight {
        Stroke::new(1.5, ORCHID)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    ui.painter().rect(
        rect,
        7,
        if highlight { tint(ui) } else { panel(ui) },
        border,
        StrokeKind::Inside,
    );
    icon(ui, rect.min + vec2(16., 15.), action);
    let painter = ui.painter().with_clip_rect(rect.shrink(5.));
    painter.text(
        rect.min + vec2(15., 56.),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(17.),
        ui.visuals().text_color(),
    );
    painter.text(
        rect.min + vec2(15., 81.),
        Align2::LEFT_TOP,
        detail,
        FontId::proportional(12.5),
        ui.visuals().weak_text_color(),
    );
    r.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(spec(action).help)
        .clicked()
}

impl Tab {
    fn open_archive(&mut self, ctx: &Context) {
        if self.job.is_some() {
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open a TapeCraft archive folder")
            .pick_folder()
        {
            self.select(Action::Inspect);
            self.outcome = None;
            if let Some(path) = path.to_str() {
                self.form.archive = path.to_owned();
                self.form.invalid_path = false;
                self.start(ctx);
            } else {
                self.form.invalid_path = true;
                self.form.archive.clear();
            }
        }
    }
    pub(super) fn home(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Choose a tape drive").size(30.));
        ui.add_space(16.);
        let width = ui.available_width();
        let tile_width = if width < 515. {
            width
        } else {
            ((width - 26.) / 3.).floor()
        };
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            ui.spacing_mut().item_spacing = vec2(12., 10.);
            ui.horizontal_wrapped(|ui| {
                if tile(
                    ui,
                    tile_width,
                    Action::Discover,
                    if self.setup_job.is_some() {
                        "Checking…"
                    } else {
                        "Refresh drives"
                    },
                    "Find connected drives",
                ) {
                    self.start(ui.ctx());
                }
                if tile(
                    ui,
                    tile_width,
                    Action::Create,
                    "Create archive",
                    "Create a verified folder copy",
                ) {
                    self.select(Action::Create);
                }
                if tile(
                    ui,
                    tile_width,
                    Action::Inspect,
                    "Open archive",
                    "Inspect a TapeCraft folder",
                ) {
                    self.open_archive(ui.ctx());
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(caption(ui, "Offline LTFS files"));
            for action in [Action::BrowseLtfs, Action::CreateLtfs, Action::PlanLtfs] {
                let item = spec(action);
                if ui
                    .add_enabled(self.job.is_none(), Button::new(format!("{}…", item.label)))
                    .on_hover_text(item.help)
                    .clicked()
                {
                    self.select(action);
                }
            }
        });
        ui.add_space(20.);
        let compact = ui.available_width() < 370.;
        if compact {
            ui.label(RichText::new("LTO drives").size(19.));
        }
        ui.horizontal_wrapped(|ui| {
            if !compact {
                ui.label(RichText::new("LTO drives").size(19.));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.job.is_none(), Button::new("Check media…"))
                    .clicked()
                {
                    self.select(Action::ReadCartridge);
                }
                if ui
                    .add_enabled(self.job.is_none(), Button::new("Search catalog…"))
                    .on_hover_text("Find saved tapes and files offline")
                    .clicked()
                {
                    self.select(Action::SearchCatalog);
                }
            });
        });
        let (heading, help) = match &self.inventory {
            _ if self.setup_job.is_some() => (
                "Checking connections…",
                "Reading adapter, driver and tape device information.",
            ),
            _ if self.job.is_some() => (
                "Searching for drives…",
                "Reading the operating system inventory.",
            ),
            None => (
                "Ready for discovery",
                "Connect a tape drive and select Refresh drives.",
            ),
            Some(Err(e)) => ("Could not read the drive inventory", e.as_str()),
            Some(Ok(out)) if out.details["drive_error"].is_string() => (
                "Drive inventory unavailable",
                "Open adapter setup to review the system response.",
            ),
            Some(Ok(_)) => (
                "No tape drives detected",
                "Check adapter setup below, or connect a drive and refresh.",
            ),
        };
        if self.drives().is_empty() {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(42., 42.), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, 7, tint(ui));
                    let body = rect.shrink2(vec2(10., 13.));
                    p.rect_stroke(
                        body,
                        2,
                        Stroke::new(1.6, ui.visuals().text_color()),
                        StrokeKind::Inside,
                    );
                    p.line_segment(
                        [body.min + vec2(4., 5.), body.min + vec2(18., 5.)],
                        Stroke::new(1.5, ui.visuals().text_color()),
                    );
                    p.circle_filled(body.left_bottom() + vec2(5., -4.), 1.8, ORCHID);
                    ui.add_space(4.);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.;
                        ui.strong(heading);
                        ui.label(caption(ui, help));
                    });
                });
            });
        } else {
            self.drive_choices(ui);
            if let Some(i) = self.selected {
                ui.label(
                    self.drives()[i]["generation"]
                        .as_u64()
                        .map(|g| format!("Model suggests LTO-{g}."))
                        .unwrap_or_else(|| "Drive generation unknown.".into()),
                );
            }
        }
        ui.add_space(5.);
        ui.label(caption(
            ui,
            "Drive discovery reads the system inventory. Use Check media to request cartridge status.",
        ));
        if self.drives().is_empty() && self.job.is_none() {
            ui.add_space(12.);
            self.adapter_card(ui);
        }
    }
}

// Reserve the leading close target even when hidden, so hovering never
// shifts the title. Its hit area is separate from the tab selection.
fn session_tab(ui: &mut Ui, label: &str, active: bool, closable: bool) -> (bool, bool) {
    let title = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.), TEXT);
    let inset = if closable { 26. } else { 6. };
    let (id, rect) = ui.allocate_space(vec2(title.size().x.min(170.) + inset + 16., 28.));
    let mut body = rect;
    let close = closable.then(|| {
        body.min.x += inset;
        let target = Rect::from_min_max(rect.min, body.left_bottom());
        let response = ui.interact(target, id.with("close"), Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                format!("Close tab · {label}"),
            )
        });
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Close tab")
    });
    let select = ui.interact(body, id, Sense::click());
    select.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, label)
    });
    let hovered = select.hovered()
        || select.has_focus()
        || close.as_ref().is_some_and(|r| r.hovered() || r.has_focus());
    let p = ui.painter();
    p.rect_filled(
        rect,
        6,
        if active {
            TAB
        } else if hovered {
            Color32::from_rgb(44, 48, 57)
        } else {
            CHROME
        },
    );
    p.with_clip_rect(body).galley(
        body.left_center() + vec2(5., -title.size().y / 2.),
        title,
        TEXT,
    );
    if active {
        p.hline(
            rect.shrink(5.).x_range(),
            rect.bottom() - 1.,
            Stroke::new(2., ORCHID),
        );
    }
    if let Some(r) = &close
        && (active || hovered)
    {
        let center = r.rect.center() + vec2(2., 0.);
        if r.hovered() || r.has_focus() {
            p.rect_filled(
                Rect::from_center_size(center, Vec2::splat(18.)),
                4,
                Color32::from_white_alpha(36),
            );
        }
        p.text(
            center,
            Align2::CENTER_CENTER,
            "×",
            FontId::proportional(16.),
            TEXT,
        );
    }
    let selected = select
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
        .clicked();
    (selected, close.is_some_and(|r| r.clicked()))
}

impl Desktop {
    fn new_tab(&mut self, ctx: &Context) {
        self.current = self.tabs.len();
        self.tabs.push(Tab::default());
        if self.settings.discover_on_start() {
            self.tabs[self.current].start(ctx);
        }
    }
    fn can_close_tab(&self, index: usize) -> bool {
        self.tabs.len() > 1
            && self
                .tabs
                .get(index)
                .is_some_and(|t| t.job.is_none() && t.setup_job.is_none())
    }
    fn close_tab(&mut self, index: usize) {
        if self.can_close_tab(index) {
            self.tabs.remove(index);
            if index < self.current || self.current == self.tabs.len() {
                self.current -= 1;
            }
        }
    }
    pub(super) fn keys(&mut self, ctx: &Context) {
        let key = |key| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key));
        if key(Key::Comma) {
            self.settings.open(false);
        }
        if key(Key::T) {
            self.new_tab(ctx);
        }
        if key(Key::W) {
            self.close_tab(self.current);
        }
        if key(Key::O) {
            self.tabs[self.current].open_archive(ctx);
        }
    }
    fn menu(&mut self, ui: &mut Ui) {
        if ui.button("New drive tab").clicked() {
            ui.close();
            self.new_tab(ui.ctx());
        }
        if ui
            .add_enabled(self.can_close_tab(self.current), Button::new("Close tab"))
            .clicked()
        {
            ui.close();
            self.close_tab(self.current);
        }
        if self.tabs.len() > 1 {
            ui.menu_button("Switch tab", |ui| {
                for (i, t) in self.tabs.iter().enumerate() {
                    if ui
                        .selectable_label(i == self.current, format!("{} · {}", i + 1, t.label()))
                        .clicked()
                    {
                        self.current = i;
                        ui.close();
                    }
                }
            });
        }
        ui.separator();
        let tab = &mut self.tabs[self.current];
        ui.add_enabled_ui(tab.job.is_none(), |ui| {
            if ui.button("Open archive…").clicked() {
                ui.close();
                tab.open_archive(ui.ctx());
            }
            ui.menu_button("Offline LTFS files", |ui| {
                for item in COMMANDS
                    .iter()
                    .filter(|s| ltfs::is_offline(s.action) && s.action != Action::ApplyLtfs)
                {
                    if ui.button(item.label).clicked() {
                        ui.close();
                        tab.select(item.action);
                    }
                }
            });
            for item in COMMANDS.iter().filter(|s| {
                !ltfs::is_offline(s.action)
                    && !matches!(s.action, Action::CheckUpdate | Action::InstallUpdate)
            }) {
                if ui.button(item.label).clicked() {
                    ui.close();
                    tab.select(item.action);
                    if matches!(item.action, Action::Discover | Action::Diagnose) {
                        tab.start(ui.ctx());
                    }
                }
            }
        });
        ui.separator();
        if ui.button("Settings…").clicked() {
            ui.close();
            self.settings.open(false);
        }
        if ui.button("Search for Updates…").clicked() {
            ui.close();
            self.settings.open(true);
            self.updates.check(ui.ctx());
        }
        ui.hyperlink_to("New issue", ISSUES);
        ui.hyperlink_to("Donate", "https://ko-fi.com/maierhofertechnology");
    }
    fn bar(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let drag = ui.interact(ui.max_rect(), ui.id().with("drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(
                !ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false)),
            ));
        } else if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        ui.spacing_mut().item_spacing.x = 5.;
        ui.spacing_mut().button_padding = vec2(8., 4.);
        ui.horizontal_centered(|ui| {
            if width > 440. {
                ui.label(RichText::new("TapeCraft").size(16.).strong().color(TEXT));
                ui.add_space(6.);
                ui.separator();
            }
            let file = ui.add(
                Button::new(
                    RichText::new(if self.updates.available() {
                        "File •"
                    } else {
                        "File"
                    })
                    .color(TEXT),
                )
                .fill(CHROME),
            );
            Popup::menu(&file).show(|ui| self.menu(ui));
            let right = if width > 586. { 309. } else { 158. };
            if width > 470. {
                if ui
                    .add(Button::new(RichText::new("+").color(TEXT)).fill(TAB))
                    .on_hover_text("New drive tab (⌘T / Ctrl+T)")
                    .clicked()
                {
                    self.new_tab(ui.ctx());
                }
                let mut close = None;
                ui.allocate_ui_with_layout(
                    vec2((ui.available_width() - right).max(56.), 28.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ScrollArea::horizontal()
                            .id_salt("tabs")
                            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .show(ui, |ui| {
                                for (i, tab) in self.tabs.iter().enumerate() {
                                    let active = i == self.current;
                                    let (selected, dismissed) =
                                        session_tab(ui, tab.label(), active, self.can_close_tab(i));
                                    if selected {
                                        self.current = i;
                                    }
                                    if dismissed {
                                        close = Some(i);
                                    }
                                }
                            });
                    },
                );
                if let Some(index) = close {
                    self.close_tab(index);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                        .size(12.)
                        .color(Color32::from_rgb(186, 191, 202)),
                );
                if ui
                    .add(Button::new(RichText::new("⚙").color(TEXT).size(18.)).frame(false))
                    .on_hover_text("Settings (⌘, / Ctrl+,)")
                    .clicked()
                {
                    self.settings.open(false);
                }
                let pill = |name: &str, available: bool| {
                    Button::new(RichText::new(name.to_owned()).color(TEXT).size(11.5))
                        .min_size(vec2(0., 25.))
                        .corner_radius(13)
                        .fill(if available { PLUM } else { PILL })
                };
                if ui
                    .add(pill(
                        if self.updates.available() {
                            "Updates •"
                        } else {
                            "Updates"
                        },
                        self.updates.available(),
                    ))
                    .on_hover_text("Search for TapeCraft updates")
                    .clicked()
                {
                    self.settings.open(true);
                    if !self.updates.available() {
                        self.updates.check(ui.ctx());
                    }
                }
                if width > 586. {
                    for (label, url) in [
                        ("New issue", ISSUES),
                        ("☕ Donate", "https://ko-fi.com/maierhofertechnology"),
                    ] {
                        if ui.add(pill(label, false)).on_hover_text(url).clicked() {
                            ui.ctx().open_url(OpenUrl::new_tab(url));
                        }
                    }
                }
            });
        });
    }
    pub(super) fn chrome(&mut self, ui: &mut Ui) {
        let left = if cfg!(target_os = "macos") {
            (84. / ui.ctx().zoom_factor()).round() as i8
        } else {
            12
        };
        Panel::top("app")
            .exact_size(36.)
            .frame(Frame::new().fill(CHROME).inner_margin(Margin {
                left,
                right: 12,
                top: 4,
                bottom: 4,
            }))
            .show(ui, |ui| {
                if self.updates.installing {
                    ui.disable();
                }
                self.bar(ui);
            });
        Panel::bottom("status")
            .exact_size(29.)
            .frame(
                Frame::new()
                    .fill(panel(ui))
                    .inner_margin(Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let tab = &self.tabs[self.current];
                    ui.label(caption(
                        ui,
                        if self.updates.installing {
                            "Installing update…"
                        } else if self.busy() {
                            "Working…"
                        } else {
                            "Ready"
                        },
                    ));
                    ui.separator();
                    ui.label(caption(
                        ui,
                        match &tab.inventory {
                            Some(Ok(out)) => &out.summary,
                            Some(Err(_)) => "Inventory unavailable",
                            None => "Local workspace",
                        },
                    ));
                    if ui.available_width() > 175. {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(caption(ui, "Maierhofer Technology"));
                        });
                    }
                });
            });
    }
    pub(super) fn sidebar(&mut self, ui: &mut Ui) {
        let bg = if ui.visuals().dark_mode {
            panel(ui)
        } else {
            Color32::from_rgb(249, 250, 251)
        };
        Panel::left("tools")
            .exact_size(196.)
            .resizable(false)
            .frame(Frame::new().fill(bg).inner_margin(16))
            .show(ui, |ui| {
                if self.updates.installing {
                    ui.disable();
                }
                let row_height = ((ui.available_height() - 150.) / 16.).clamp(28., 34.);
                ScrollArea::vertical().show(ui, |ui| {
                    ui.set_width(164.);
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.horizontal(|ui| {
                        ui.image((self.logo.id(), vec2(32., 32.)));
                        ui.label(RichText::new("TapeCraft").size(20.));
                    });
                    ui.add_space(9.);
                    let tab = &mut self.tabs[self.current];
                    ui.add_enabled_ui(tab.job.is_none(), |ui| {
                        for item in COMMANDS {
                            let label = match item.action {
                                Action::CheckUpdate
                                | Action::InstallUpdate
                                | Action::ApplyLtfs
                                | Action::Compatibility => continue,
                                Action::Discover => "Start",
                                _ => item.label,
                            };
                            if let Some(title) = match item.action {
                                Action::BrowseLtfs => Some("Offline LTFS files"),
                                Action::IndexVolume => Some("Mounted volumes & XML"),
                                Action::Create => Some("TapeCraft folders"),
                                _ => None,
                            } {
                                ui.add_space(6.);
                                ui.label(caption(ui, title).strong());
                            }
                            let selected = tab.active == item.action
                                || (item.action == Action::PlanLtfs
                                    && tab.active == Action::ApplyLtfs)
                                || (item.action == Action::ReadCartridge
                                    && tab.active == Action::Compatibility);
                            let button = Button::new(label)
                                .fill(if selected {
                                    tint(ui)
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(6);
                            let r = ui
                                .add_sized([164., row_height], button)
                                .on_hover_text(item.help);
                            if selected {
                                ui.painter().rect_filled(
                                    Rect::from_center_size(
                                        r.rect.left_center() + vec2(2., 0.),
                                        vec2(4., 18.),
                                    ),
                                    2,
                                    ORCHID,
                                );
                            }
                            if r.clicked() {
                                tab.select(item.action);
                                if item.action == Action::Diagnose {
                                    tab.check_adapters(ui.ctx());
                                }
                            }
                        }
                    });
                    ui.add_space(8.);
                    ui.separator();
                    if ui
                        .add_sized([164., 34.], Button::new("Settings").frame(false))
                        .clicked()
                    {
                        self.settings.open(false);
                    }
                });
            });
    }
}
