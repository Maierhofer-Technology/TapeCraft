use super::*;

#[derive(Default)]
pub(super) struct Updates {
    task: Option<Receiver<Job>>,
    last: Option<Job>,
    confirm: bool,
    pub installing: bool,
}
impl Updates {
    pub fn available(&self) -> bool {
        matches!(&self.last,Some(Ok(out)) if out.details["available"] == true)
    }
    pub fn check(&mut self, ctx: &Context) {
        if self.task.is_none() {
            self.last = None;
            self.confirm = false;
            self.task = Some(spawn(
                ctx,
                Action::CheckUpdate,
                json!({}),
                core::Access::local(),
            ));
        }
    }
    pub fn poll(&mut self, ctx: &Context) {
        if let Some(result) = poll(&mut self.task, ctx) {
            if self.installing && result.is_ok() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            self.installing = false;
            self.last = Some(result);
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, archive_busy: bool) {
        ui.heading("TapeCraft updates");
        ui.label(format!("Installed version   v{}", core::VERSION));
        ui.add_space(6.);
        ui.separator();
        if self.task.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.installing {
                    "Downloading and checking the application…"
                } else {
                    "Checking GitHub for a stable release…"
                });
            });
            return;
        }
        let mut install = None;
        match &self.last {
            Some(Ok(out)) => {
                ui.strong(&out.summary);
                let version = out.details["version"].as_str().unwrap_or_default();
                if let Some(url) = out.details["url"].as_str() {
                    ui.hyperlink_to(format!("Release notes for v{version}"), url);
                }
                if self.available() {
                    if out.details["supported"] == true {
                        if archive_busy {
                            ui.weak("Wait for active jobs to finish before installing.");
                        } else if self.confirm {
                            ui.label("The verified package will replace TapeCraft and restart the app. Open tabs and unsaved settings will close.");
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(format!("Install v{version} and restart"))
                                    .clicked()
                                {
                                    install = Some(version.to_owned());
                                }
                                if ui.button("Cancel").clicked() {
                                    self.confirm = false;
                                }
                            });
                        } else if ui.button(spec(Action::InstallUpdate).label).clicked() {
                            self.confirm = true;
                        }
                    } else {
                        ui.label("In-place installation needs the Apple silicon app in Applications and a matching release package.");
                    }
                }
            }
            Some(Err(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            None => {
                ui.label("No release check yet.");
            }
        }
        if let Some(version) = install {
            self.confirm = false;
            self.installing = true;
            self.task = Some(spawn(
                ui.ctx(),
                Action::InstallUpdate,
                json!({"version":version}),
                core::Access::approved_install(&version),
            ));
        } else if !self.confirm && ui.button(spec(Action::CheckUpdate).label).clicked() {
            self.check(ui.ctx());
        }
        ui.add_space(8.);
        ui.weak("Checks contact GitHub. Downloads start only after confirmation. The Mac app verifies the GitHub SHA-256 digest, bundle identity and code signature before replacement.");
    }
}
