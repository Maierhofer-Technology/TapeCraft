//! Desktop preferences. The editor previews the theme and commits all changes together.
use super::ORCHID;
use eframe::egui::{
    Align, Align2, Button, Color32, Context, FontId, Frame, Id, Label, Layout, Modal, Rect,
    RichText, ScrollArea, Sense, Slider, StrokeKind, ThemePreference, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const SCHEMA: u8 = 1;
const LIMIT: u64 = 4096;
const SCALE: std::ops::RangeInclusive<u16> = 75..=200;
const DIALOG: &str = "tapecraft.settings";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Appearance {
    System,
    Light,
    Dark,
}

impl Appearance {
    fn preview(self, ctx: &Context) {
        ctx.set_theme(match self {
            Self::System => ThemePreference::System,
            Self::Dark => ThemePreference::Dark,
            Self::Light => ThemePreference::Light,
        });
        ctx.request_repaint();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    version: u8,
    appearance: Appearance,
    scale_percent: u16,
    refresh_drives: bool,
    check_updates: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: SCHEMA,
            appearance: Appearance::System,
            scale_percent: 100,
            refresh_drives: true,
            check_updates: false,
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    let absolute = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        absolute("APPDATA")?.join("TapeCraft")
    } else if cfg!(target_os = "macos") {
        env::home_dir()?.join("Library/Application Support/TapeCraft")
    } else {
        absolute("XDG_CONFIG_HOME")
            .or_else(|| env::home_dir().map(|home| home.join(".config")))?
            .join("tapecraft")
    };
    base.is_absolute().then(|| base.join("settings.json"))
}

impl Preferences {
    fn read(path: &Path) -> io::Result<Self> {
        let invalid = |reason| io::Error::new(io::ErrorKind::InvalidData, reason);
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
            Ok(meta) if !meta.is_file() => {
                return Err(invalid("Expected a regular settings file."));
            }
            _ => {}
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("Settings exceed 4 KiB."));
        }
        let prefs: Self =
            serde_json::from_slice(&bytes).map_err(|_| invalid("Invalid settings file."))?;
        if prefs.version != SCHEMA || !SCALE.contains(&prefs.scale_percent) {
            return Err(invalid("Unsupported settings version or interface scale."));
        }
        Ok(prefs)
    }

    fn store(&self, path: &Path) -> io::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing settings folder."))?;
        fs::create_dir_all(parent)?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut staged, self)?;
        staged.write_all(b"\n")?;
        staged.as_file().sync_all()?;
        staged.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Page {
    General,
    Updates,
    About,
}

struct Editor {
    page: Page,
    draft: Preferences,
}

pub(super) struct Settings {
    file: Option<PathBuf>,
    saved: Preferences,
    editor: Option<Editor>,
    warning: Option<String>,
}

impl Settings {
    pub fn load() -> Self {
        Self::from_file(settings_path())
    }

    fn from_file(file: Option<PathBuf>) -> Self {
        let mut settings = Self {
            file,
            saved: Preferences::default(),
            editor: None,
            warning: None,
        };
        match &settings.file {
            Some(path) => match Preferences::read(path) {
                Ok(saved) => settings.saved = saved,
                Err(e) => {
                    settings.warning = Some(format!(
                        "Using defaults. {e} Save to replace the settings file."
                    ))
                }
            },
            None => settings.warning = Some("The user configuration folder is unavailable.".into()),
        }
        settings
    }

    pub fn apply(&self, ctx: &Context) {
        self.saved.appearance.preview(ctx);
        ctx.set_zoom_factor(f32::from(self.saved.scale_percent) / 100.);
    }

    pub fn discover_on_start(&self) -> bool {
        self.saved.refresh_drives
    }

    pub fn check_on_start(&self) -> bool {
        self.saved.check_updates
    }

    pub fn is_open(&self) -> bool {
        self.editor.is_some()
    }

    pub fn open(&mut self, updates: bool) {
        let editor = self.editor.get_or_insert(Editor {
            page: Page::General,
            draft: self.saved,
        });
        editor.page = if updates {
            Page::Updates
        } else {
            Page::General
        };
    }

    fn save(&mut self, ctx: &Context) {
        let (Some(editor), Some(path)) = (&self.editor, &self.file) else {
            return;
        };
        if let Err(e) = editor.draft.store(path) {
            self.warning = Some(format!("Could not save settings. {e}"));
            return;
        }
        self.saved = editor.draft;
        self.editor = None;
        self.warning = None;
        self.apply(ctx);
    }

    pub fn show(&mut self, ctx: &Context, updates: impl FnOnce(&mut Ui)) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let old_theme = editor.draft.appearance;
        let screen = ctx.content_rect().size();
        let width = (screen.x - 52.).clamp(270., 700.);
        let compact = width < 510.;
        let mut height = screen.y - if compact { 184. } else { 150. };
        if self.warning.is_some() {
            height -= 27.;
        }
        let height = height.clamp(42., 388.);
        let mut save = false;
        let mut cancel = false;
        let frame = Frame::window(&ctx.global_style())
            .inner_margin(15)
            .corner_radius(10);
        let modal = Modal::new(Id::new(DIALOG))
            .area(Modal::default_area(Id::new(DIALOG)).fade_in(false))
            .frame(frame.fill(ctx.global_style().visuals.window_fill.to_opaque()))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                ui.spacing_mut().button_padding = vec2(9., 5.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⚙").color(ORCHID).size(23.));
                    ui.label(RichText::new("Settings").strong().size(21.));
                });
                ui.separator();
                if compact {
                    ui.horizontal(|ui| navigation(ui, &mut editor.page, true));
                    editor.content(ui, height, updates);
                } else {
                    ui.horizontal_top(|ui| {
                        ui.set_height(height);
                        ui.vertical(|ui| {
                            ui.set_width(124.);
                            navigation(ui, &mut editor.page, false);
                        });
                        ui.separator();
                        ui.vertical(|ui| editor.content(ui, height, updates));
                    });
                }
                if let Some(message) = &self.warning {
                    let warning = RichText::new(message).color(ui.visuals().error_fg_color);
                    ui.add(Label::new(warning).truncate())
                        .on_hover_text(message);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Restore defaults").clicked() {
                        editor.draft = Preferences::default();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button =
                            Button::new(RichText::new("Save").strong().color(Color32::WHITE))
                                .fill(Color32::from_rgb(125, 52, 111))
                                .min_size(vec2(72., 28.));
                        save = ui.add_enabled(self.file.is_some(), button).clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            });
        if cancel || modal.should_close() {
            self.editor = None;
            self.saved.appearance.preview(ctx);
        } else {
            if old_theme != editor.draft.appearance {
                editor.draft.appearance.preview(ctx);
            }
            if save {
                self.save(ctx);
            }
        }
    }
}

fn navigation(ui: &mut Ui, current: &mut Page, compact: bool) {
    let width = if compact {
        (ui.available_width() - 16.) / 3.
    } else {
        124.
    };
    for (page, label) in [
        (Page::General, "General"),
        (Page::Updates, "Updates"),
        (Page::About, "About"),
    ] {
        let selected = *current == page;
        let tab = ui.add_sized([width, 31.], Button::selectable(selected, label));
        if selected {
            let marker =
                Rect::from_center_size(tab.rect.left_center() + vec2(3., 0.), vec2(3., 18.));
            ui.painter().rect_filled(marker, 1, ORCHID);
        }
        if tab.clicked() {
            *current = page;
        }
    }
}

impl Editor {
    fn content(&mut self, ui: &mut Ui, height: f32, updates: impl FnOnce(&mut Ui)) {
        ScrollArea::vertical()
            .id_salt(("settings-content", self.page))
            .auto_shrink([false, false])
            .min_scrolled_height(42.)
            .max_height(height)
            .show(ui, |ui| {
                match self.page {
                    Page::General => {
                        ui.strong("Appearance");
                        appearance_picker(ui, &mut self.draft.appearance, height < 150.);
                        ui.add_space(6.);
                        ui.strong("Interface scale");
                        ui.spacing_mut().slider_width = (ui.available_width() - 88.).clamp(70., 300.);
                        ui.add(Slider::new(&mut self.draft.scale_percent, SCALE).suffix("%"));
                        ui.weak("Save to apply the new scale.");
                        ui.separator();
                        ui.strong("Startup");
                        ui.checkbox(&mut self.draft.refresh_drives, "Refresh drive inventory at startup");
                        ui.checkbox(&mut self.draft.check_updates, "Check GitHub for updates at startup");
                    }
                    Page::Updates => updates(ui),
                    Page::About => {
                        const REPO: &str = env!("CARGO_PKG_REPOSITORY");
                        ui.heading("TapeCraft");
                        ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                        ui.label("Create portable archives, check file integrity and restore files to a new folder.");
                        ui.separator();
                        ui.strong("Maierhofer Technology");
                        ui.hyperlink_to("Project and documentation", REPO);
                        ui.hyperlink_to("Release notes", format!("{REPO}/releases"));
                        ui.hyperlink_to("Apache License 2.0", format!("{REPO}/blob/main/LICENSE"));
                    }
                }
            });
    }
}

fn appearance_picker(ui: &mut Ui, current: &mut Appearance, compact: bool) {
    let width = ((ui.available_width() - 16.) / 3.).min(146.);
    ui.horizontal(|ui| {
        for (choice, label) in [
            (Appearance::System, "System"),
            (Appearance::Light, "Light"),
            (Appearance::Dark, "Dark"),
        ] {
            let selected = choice == *current;
            if compact {
                if ui
                    .add_sized([width, 28.], Button::selectable(selected, label))
                    .clicked()
                {
                    *current = choice;
                }
                continue;
            }
            let (card, response) = ui.allocate_exact_size(vec2(width, 82.), Sense::click());
            response
                .widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, label));
            let painter = ui.painter();
            let border = if selected || response.has_focus() || response.hovered() {
                (2., ORCHID)
            } else {
                (1., ui.visuals().widgets.noninteractive.bg_stroke.color)
            };
            painter.rect_stroke(card, 6, border, StrokeKind::Inside);
            let sample = Rect::from_min_size(card.min + vec2(7., 7.), vec2(width - 14., 46.));
            let light = Color32::from_gray(232);
            let dark = Color32::from_gray(45);
            let split = sample.center().x;
            let left = if choice == Appearance::Dark {
                dark
            } else {
                light
            };
            let right = if choice == Appearance::Light {
                light
            } else {
                dark
            };
            painter.rect_filled(sample, 3, left);
            painter.rect_filled(
                Rect::from_min_max(pos2(split, sample.top()), sample.max),
                2,
                right,
            );
            painter.rect_filled(
                Rect::from_min_size(sample.min, vec2(sample.width(), 8.)),
                2,
                Color32::from_rgb(37, 34, 47),
            );
            for row in 0..3 {
                let start = sample.min + vec2(6., 14. + row as f32 * 10.);
                painter.rect_filled(Rect::from_min_size(start, vec2(5., 5.)), 1, ORCHID);
                painter.line_segment(
                    [
                        start + vec2(9., 2.5),
                        pos2(sample.right() - 7., start.y + 2.5),
                    ],
                    (2., Color32::GRAY),
                );
            }
            painter.text(
                card.center_bottom() - vec2(0., 15.),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(13.),
                ui.visuals().text_color(),
            );
            if response.clicked() {
                *current = choice;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Key, Modifiers, Pos2, RawInput, Theme};

    #[test]
    fn startup_is_offline_until_explicitly_saved() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config/settings.json");
        let mut settings = Settings::from_file(Some(path.clone()));
        assert!(settings.discover_on_start());
        assert!(!settings.check_on_start());
        assert!(!path.exists());
        settings.open(false);
        let new = Preferences {
            appearance: Appearance::Dark,
            scale_percent: 135,
            check_updates: true,
            refresh_drives: false,
            ..Default::default()
        };
        settings.editor.as_mut().unwrap().draft = new;
        settings.open(true);
        assert!(!settings.check_on_start());
        let ctx = Context::default();
        settings.save(&ctx);
        assert_eq!(ctx.theme(), Theme::Dark);
        assert!(!settings.is_open());
        assert_eq!(Settings::from_file(Some(path.clone())).saved, new);
        Preferences::default().store(&path).unwrap();
        assert_eq!(Preferences::read(&path).unwrap(), Preferences::default());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn bad_settings_fall_back_without_rewriting_the_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.json");
        for (field, invalid) in [
            ("version", serde_json::json!(2)),
            ("scale_percent", serde_json::json!(74)),
            ("scale_percent", serde_json::json!(201)),
            ("appearance", serde_json::json!("gray")),
            ("refresh_drives", serde_json::json!("yes")),
            ("extra", serde_json::json!(true)),
        ] {
            let mut value = serde_json::to_value(Preferences::default()).unwrap();
            value["check_updates"] = true.into();
            value[field] = invalid;
            let raw = value.to_string();
            fs::write(&path, &raw).unwrap();
            let settings = Settings::from_file(Some(path.clone()));
            assert!(settings.warning.is_some());
            assert!(!settings.check_on_start());
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
        }
        fs::write(&path, " ".repeat(LIMIT as usize + 1)).unwrap();
        assert_eq!(
            Preferences::read(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn failed_save_keeps_the_editor_and_the_last_good_settings() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::from_file(Some(temp.path().join("settings.json")));
        settings.open(false);
        settings.editor.as_mut().unwrap().draft.check_updates = true;
        fs::create_dir(temp.path().join("settings.json")).unwrap();
        settings.save(&Context::default());
        assert!(settings.is_open());
        assert!(settings.warning.is_some());
        assert!(!settings.check_on_start());
        assert!(temp.path().join("settings.json").is_dir());
    }

    #[test]
    fn updates_render_in_compact_mode_and_escape_discards_the_preview() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.json");
        let mut settings = Settings::from_file(Some(path.clone()));
        settings.saved.appearance = Appearance::Light;
        settings.open(true);
        let ctx = Context::default();
        Appearance::Dark.preview(&ctx);
        settings.editor.as_mut().unwrap().draft.appearance = Appearance::Dark;
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(390., 270.));
        let mut rendered = false;
        for escape in [false, false, false, true] {
            let mut input = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            if escape {
                input.events.push(Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
            ctx.run_ui(input, |_| {
                settings.show(&ctx, |ui| {
                    rendered = true;
                    ui.label("Release notes");
                });
            })
            .drop_without_applying_deltas();
        }
        assert!(rendered);
        assert!(!settings.is_open());
        assert_eq!(ctx.theme(), Theme::Light);
        assert!(!path.exists());
    }
}
