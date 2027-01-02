use super::*;

fn ui_fixture(ctx: &Context) -> Desktop {
    configure(ctx);
    Desktop::new(ctx.load_texture(
        "fixture",
        ColorImage::filled([8, 8], WHITE),
        TextureOptions::default(),
    ))
}

fn frame(
    ctx: &Context,
    desktop: &mut Desktop,
    events: Vec<Event>,
    size: Vec2,
) -> Vec<(String, Pos2)> {
    let mut output = ctx.run_ui(
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| desktop.draw(ui),
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            epaint::Shape::Text(t) => {
                Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.))
            }
            _ => None,
        })
        .collect()
}
fn click(ctx: &Context, desktop: &mut Desktop, label: &str) {
    let size = vec2(1100., 700.);
    let locate = frame(ctx, desktop, vec![], size);
    let pos = locate
        .iter()
        .find(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("Missing {label} in {locate:?}"))
        .1;
    click_at(ctx, desktop, pos);
}
fn click_at(ctx: &Context, desktop: &mut Desktop, pos: Pos2) {
    let size = vec2(1100., 700.);
    let pointer = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(
        ctx,
        desktop,
        vec![Event::PointerMoved(pos), pointer(true)],
        size,
    );
    frame(ctx, desktop, vec![pointer(false)], size);
}

#[test]
fn close_targets_belong_to_each_tab_and_preserve_the_active_workspace() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let size = vec2(1100., 700.);
    let has_close = |s: &(String, Pos2)| s.0 == "×";
    assert!(
        !frame(&ctx, &mut desktop, vec![], size)
            .iter()
            .any(has_close)
    );
    desktop.tabs[0].select(Action::Inspect);
    desktop.tabs.push(Tab::default());
    desktop.tabs.push(Tab::default());
    desktop.tabs[1].select(Action::Verify);
    desktop.tabs[2].form.archive = "keep this workspace".into();
    desktop.current = 2;
    let layout = frame(&ctx, &mut desktop, vec![], size);
    let title = layout
        .iter()
        .find(|(t, p)| t == "Inspect archive" && p.y < 50.)
        .unwrap()
        .1;
    let hover = frame(&ctx, &mut desktop, vec![Event::PointerMoved(title)], size);
    let buttons: Vec<_> = hover.iter().filter(|s| has_close(s)).collect();
    assert_eq!(buttons.len(), 2);
    let first = buttons[0].1;
    assert!(first.x < title.x && (first.y - title.y).abs() < 2.);
    click_at(&ctx, &mut desktop, first);
    assert_eq!(desktop.tabs.len(), 2);
    assert_eq!(desktop.current, 1);
    assert_eq!(desktop.tabs[0].active, Action::Verify);
    assert_eq!(desktop.tabs[1].form.archive, "keep this workspace");

    let (_send, receive) = mpsc::channel();
    desktop.tabs[0].job = Some(receive);
    frame(&ctx, &mut desktop, vec![], size);
    click_at(&ctx, &mut desktop, first);
    assert_eq!(desktop.tabs.len(), 2);
    assert_eq!(desktop.current, 0);
    let fields = frame(&ctx, &mut desktop, vec![], size);
    assert!(!fields.iter().any(has_close));
    let shortcut = Event::Key {
        key: Key::W,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    frame(&ctx, &mut desktop, vec![shortcut.clone()], size);
    assert_eq!(desktop.tabs.len(), 2);
    desktop.tabs[0].job = None;
    frame(&ctx, &mut desktop, vec![shortcut], size);
    assert_eq!(desktop.tabs.len(), 1);
    assert_eq!(desktop.tabs[0].form.archive, "keep this workspace");
}

#[test]
fn start_page_uses_real_inventory_and_the_craft_header() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let fields = frame(&ctx, &mut desktop, vec![], vec2(1100., 700.));
    let loc = |s: &str| {
        fields
            .iter()
            .find(|(text, _)| text == s)
            .unwrap_or_else(|| panic!("Missing {s} in {fields:?}"))
            .1
    };
    assert_eq!(loc("Refresh drives").y, loc("Open archive").y);
    assert!(loc("Updates").x < loc("⚙").x);
    assert!(loc("⚙").x < loc(concat!("v", env!("CARGO_PKG_VERSION"))).x);
    assert!(
        fields
            .iter()
            .all(|(s, _)| !s.to_lowercase().contains("simulat"))
    );
    assert!(COMMANDS.iter().all(|s| !s.name.contains("simulat")));
    click(&ctx, &mut desktop, "Refresh drives");
    let result = desktop.tabs[0]
        .job
        .take()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap();
    // A machine without the platform inventory tool can report an OS error.
    match result {
        Ok(report) => {
            assert_eq!(report.evidence, "os_inventory");
            assert_eq!(report.details["physical_io"], false);
        }
        Err(message) => assert!(!message.is_empty()),
    }
    click(&ctx, &mut desktop, "⚙");
    assert!(desktop.settings.is_open());
}

#[test]
fn real_workspaces_survive_compact_layout_and_session_switches() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    click(&ctx, &mut desktop, "Create archive");
    assert_eq!(desktop.tabs[0].active, Action::Create);
    desktop.tabs[0].form.archive = "kept".into();
    click(&ctx, &mut desktop, "+");
    assert_eq!(desktop.current, 1);
    assert!(desktop.tabs[1].form.archive.is_empty());
    if let Some(task) = desktop.tabs[1].job.take() {
        let _ = task
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();
    }
    click(&ctx, &mut desktop, "×");
    assert_eq!(desktop.tabs[0].form.archive, "kept");
    for item in COMMANDS {
        match item.action {
            Action::CheckUpdate | Action::InstallUpdate => {
                desktop.settings.open(true);
            }
            _ => {
                desktop.tabs[0].select(item.action);
                if item.fields.contains(&Field::DriveId) {
                    desktop.tabs[0].selected = None;
                    assert!(desktop.tabs[0].arguments().is_none());
                    desktop.tabs[0].inventory = Some(drives(&["one"]));
                    desktop.tabs[0].preselect_cartridge_drive();
                }
                let input = desktop.tabs[0].arguments().unwrap();
                assert_eq!(input.as_object().unwrap().len(), item.fields.len());
                for f in item.fields {
                    assert!(!input[f.key()].is_null());
                }
            }
        }
        for size in [vec2(780., 530.), vec2(390., 265.)] {
            let fields = frame(&ctx, &mut desktop, vec![], size);
            assert!(fields.iter().any(|(s, _)| s == "File"));
            assert!(fields.iter().any(|(s, _)| s == "⚙"));
        }
    }
    assert!(desktop.settings.is_open());
}

fn drives(ids: &[&str]) -> Job {
    let rows = ids
        .iter()
        .map(|id| {
            json!({
                "id":id, "vendor":"Example", "model":"LTO-8", "generation":8
            })
        })
        .collect::<Vec<_>>();
    Ok(Outcome {
        summary: "Drive inventory".into(),
        evidence: "os_inventory",
        details: json!({"drives":rows}),
    })
}

fn cartridge_result(id: &str, state: &str) -> Job {
    Ok(Outcome {
        summary: "Cartridge status".into(),
        evidence: "cartridge_status",
        details: json!({
            "drive":{"id":id,"generation":8},
            "media":{"state":state, "kind":"worm", "generation":8,
                "write_protected":true,"partitions":2,"remaining_mib":123,
                "maximum_mib":456,"loads":null,"written_mb":0,"ltfs_hint":null},
            "matrix":[
                {"medium":"M8","read":true,"write":false,"worm":null},
                {"medium":"cleaning","read":null,"write":null,"worm":null}
            ]
        }),
    })
}

#[test]
fn cartridge_home_navigation_does_not_read_media_or_guess_between_drives() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    desktop.tabs[0].inventory = Some(drives(&["A", "B"]));
    click(&ctx, &mut desktop, "Check media…");
    let tab = &desktop.tabs[0];
    assert_eq!(spec(tab.active).name, "read_cartridge");
    assert!(tab.arguments().is_none());
    assert!(tab.job.is_none());
    click(&ctx, &mut desktop, "Example LTO-8   ·   B");
    assert_eq!(desktop.tabs[0].arguments(), Some(json!({"drive_id":"B"})));
    assert!(desktop.tabs[0].job.is_none());
    desktop.tabs[0].outcome = Some(cartridge_result("B", "ready"));
    click(&ctx, &mut desktop, "Example LTO-8   ·   A");
    assert!(desktop.tabs[0].outcome.is_none());
    assert_eq!(desktop.tabs[0].arguments(), Some(json!({"drive_id":"A"})));
    click(&ctx, &mut desktop, "Check generations…");
    assert_eq!(spec(desktop.tabs[0].active).name, "check_media");
    assert_eq!(desktop.tabs[0].arguments().unwrap()["drive"], 8);
    click(&ctx, &mut desktop, "Check media…");
    assert_eq!(desktop.tabs[0].arguments(), Some(json!({"drive_id":"A"})));
    assert!(desktop.tabs[0].job.is_none());
    if cfg!(target_os = "macos") {
        click(&ctx, &mut desktop, "Index tape…");
        assert_eq!(desktop.tabs[0].active, Action::IndexTape);
        assert!(desktop.tabs[0].job.is_none());
    }
}

#[test]
fn cartridge_preselects_the_only_drive_and_uses_reported_values() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::ReadCartridge);
    assert!(tab.arguments().is_none());
    let (send, receive) = mpsc::channel();
    tab.setup_job = Some(receive);
    send.send(drives(&["one"])).unwrap();
    tab.poll(&ctx);
    assert_eq!(tab.arguments(), Some(json!({"drive_id":"one"})));
    assert!(tab.job.is_none());
    tab.outcome = Some(cartridge_result("one", "ready"));
    for width in [1100., 780., 390.] {
        let fields = frame(&ctx, &mut desktop, vec![], vec2(width, 1200.));
        for label in [
            "Read cartridge",
            "LTO-8 · WORM",
            "123 MiB",
            "456 MiB",
            "0 MiB",
            "Counters cannot prove a tape is blank.",
            "M8",
            "Cleaning",
            "Yes",
            "No",
            "Unknown",
        ] {
            assert!(
                fields.iter().any(|(s, p)| s == label && p.x < width),
                "Missing {label} at {width} in {fields:?}"
            );
        }
        assert!(fields.iter().all(|(s, _)| s != "LTO-7"));
    }
}

#[test]
fn cartridge_missing_busy_and_unavailable_states_keep_the_drive_matrix() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    desktop.tabs[0].inventory = Some(drives(&["one"]));
    desktop.tabs[0].select(Action::ReadCartridge);
    for (state, expected) in [
        ("no_medium", "No cartridge loaded"),
        ("not_ready", "Not ready"),
        ("busy", "Drive busy"),
        ("unavailable", "Status unavailable"),
    ] {
        desktop.tabs[0].outcome = Some(cartridge_result("one", state));
        let fields = frame(&ctx, &mut desktop, vec![], vec2(1100., 700.));
        assert!(fields.iter().any(|(s, _)| s == expected));
        assert!(fields.iter().any(|(s, _)| s == "M8"));
        assert!(fields.iter().all(|(s, _)| s != "123 MiB"));
    }
}

#[test]
fn cartridge_m8_and_cleaning_use_the_reported_kind() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    desktop.tabs[0].inventory = Some(drives(&["one"]));
    desktop.tabs[0].select(Action::ReadCartridge);
    for (state, kind, generation, label) in [
        ("ready", "data", json!(136), "M8 · Data"),
        ("cleaning", "cleaning", Value::Null, "Cleaning"),
    ] {
        let mut outcome = cartridge_result("one", state).unwrap();
        outcome.details["media"]["kind"] = json!(kind);
        outcome.details["media"]["generation"] = generation;
        outcome.details["matrix"] = json!([]);
        desktop.tabs[0].outcome = Some(Ok(outcome));
        let fields = frame(&ctx, &mut desktop, vec![], vec2(1100., 700.));
        assert!(fields.iter().any(|(s, _)| s == label));
        assert!(fields.iter().all(|(s, _)| !s.contains("LTO-136")));
    }
}

#[test]
fn cartridge_write_confirmation_is_explicit_and_single_use() {
    let mut tab = Tab::default();
    tab.select(Action::WriteTape);
    assert!(tab.take_request().is_none());
    tab.inventory = Some(drives(&["only"]));
    tab.preselect_cartridge_drive();
    assert_eq!(tab.arguments().unwrap()["compression"], "off");
    tab.form.confirmation = "WRITE BLANK LTO-8".into();
    assert!(tab.take_request().is_none());
    tab.form.tape_source = "/input".into();
    assert!(tab.take_request().is_none());
    for (id, name) in [
        ("ARC001L8", "Photos"),
        ("CLN001", "Photos"),
        ("abc123", "Photos"),
        ("ARC001", " Photos"),
        ("ARC001", "Cafe\u{301}"),
        ("ARC001", "Photos/Today"),
    ] {
        tab.form.volume_id = id.into();
        tab.form.volume_name = name.into();
        assert!(tab.take_request().is_none());
    }
    tab.form.volume_name = "é".repeat(33);
    assert!(tab.take_request().is_none());
    tab.form.volume_name = "Photos".into();
    for typo in ["", "WRITE BLANK LTO-8 ", "write blank lto-8"] {
        tab.form.confirmation = typo.into();
        assert!(tab.take_request().is_none());
    }
    tab.form.confirmation = "WRITE BLANK LTO-8".into();
    if cfg!(target_os = "macos") {
        assert_eq!(
            tab.take_request(),
            Some(json!({
                "drive_id":"only", "source":"/input","compression":"off",
                "volume_id":"ARC001", "volume_name":"Photos", "catalog":"",
                "confirmation":"WRITE BLANK LTO-8"
            }))
        );
        assert!(tab.form.confirmation.is_empty());
    }
    assert!(tab.take_request().is_none());
    tab.form.confirmation = "WRITE BLANK LTO-8".into();
    tab.select(Action::IndexTape);
    assert!(tab.form.confirmation.is_empty());
    assert_eq!(
        tab.arguments(),
        Some(json!({"drive_id":"only","catalog":""}))
    );
    tab.form.catalog = "/catalog".into();
    tab.select(Action::ReadTape);
    assert!(!tab.can_submit());
    tab.form.destination = "/output".into();
    assert_eq!(
        tab.arguments(),
        Some(json!({"drive_id":"only","destination":"/output","catalog":"/catalog"}))
    );
    assert_eq!(tab.can_submit(), cfg!(target_os = "macos"));
    tab.inventory.as_mut().unwrap().as_mut().unwrap().details["drives"][0]["generation"] = json!(7);
    assert!(!tab.can_submit());
    assert!(tab.job.is_none());
}

#[test]
fn cartridge_write_screen_discloses_the_format_and_resets_on_input_changes() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    desktop.tabs[0].inventory = Some(drives(&["A", "B"]));
    desktop.tabs[0].select(Action::WriteTape);
    let fields = frame(&ctx, &mut desktop, vec![], vec2(1100., 1200.));
    for label in [
        "Volume ID (VOLSER)",
        "Volume name",
        "Local catalog folder (optional)",
        "No encryption",
        "Type WRITE BLANK LTO-8 to confirm",
        "Formatting erases all data on this cartridge.",
        "Hardware",
        "Off",
    ] {
        assert!(
            fields.iter().any(|(s, _)| s == label),
            "Missing {label} in {fields:?}"
        );
    }
    if cfg!(target_os = "macos") {
        desktop.tabs[0].form.confirmation = "WRITE BLANK LTO-8".into();
        click(&ctx, &mut desktop, "Example LTO-8   ·   B");
        assert!(desktop.tabs[0].form.confirmation.is_empty());
        desktop.tabs[0].form.confirmation = "WRITE BLANK LTO-8".into();
        click(&ctx, &mut desktop, "Hardware");
        assert!(desktop.tabs[0].form.confirmation.is_empty());
        desktop.tabs[0].form.confirmation = "WRITE BLANK LTO-8".into();
        click(&ctx, &mut desktop, "ARC001");
        frame(
            &ctx,
            &mut desktop,
            vec![Event::Text("VOL007".into())],
            vec2(1100., 700.),
        );
        assert_eq!(desktop.tabs[0].form.volume_id, "VOL007");
        assert!(desktop.tabs[0].form.confirmation.is_empty());
        assert_eq!(
            desktop.tabs[0].arguments().unwrap()["compression"],
            "hardware"
        );
    } else {
        assert!(
            fields
                .iter()
                .any(|(s, _)| s == "Direct LTFS access is available only on macOS.")
        );
    }
    assert!(desktop.tabs[0].job.is_none());
}

#[test]
fn catalog_home_search_needs_only_a_folder_and_shares_it_with_tape_actions() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    click(&ctx, &mut desktop, "Search catalog…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(spec(tab.active).name, "search_catalog");
    assert!(tab.drives().is_empty() && tab.job.is_none());
    assert!(tab.take_request().is_none());
    tab.form.catalog = "/catalog".into();
    assert_eq!(
        tab.take_request(),
        Some(json!({"catalog":"/catalog","query":"","page":1}))
    );
    tab.form.query = "2026/photo.jpg".into();
    tab.form.page_offset = 1;
    assert_eq!(
        tab.take_request(),
        Some(json!({"catalog":"/catalog","query":"2026/photo.jpg","page":2}))
    );
    tab.inventory = Some(drives(&["one"]));
    for action in [Action::IndexTape, Action::ReadTape, Action::WriteTape] {
        tab.select(action);
        assert_eq!(tab.arguments().unwrap()["catalog"], "/catalog");
    }
    tab.select(Action::SearchCatalog);
    assert_eq!(tab.arguments().unwrap()["page"], 1);
    assert!(tab.job.is_none());
}

#[test]
fn catalog_page_buttons_search_the_local_folder_and_edits_reset_the_page() {
    let root = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::SearchCatalog);
    tab.form.catalog = root.path().to_str().unwrap().into();
    let page = |more: bool| {
        Ok(Outcome {
            summary: "Local results".into(),
            evidence: "tape_catalog",
            details: json!({"preview":[],"truncated":more}),
        })
    };
    tab.outcome = Some(page(true));
    click(&ctx, &mut desktop, "Previous page");
    assert!(desktop.tabs[0].job.is_none());
    for (button, number) in [("Next page", 2), ("Previous page", 1)] {
        click(&ctx, &mut desktop, button);
        let tab = &mut desktop.tabs[0];
        assert_eq!(tab.arguments().unwrap()["page"], number);
        let result = tab
            .job
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(result.evidence, "tape_catalog");
        tab.outcome = Some(page(false));
    }
    click(&ctx, &mut desktop, "Next page");
    assert!(desktop.tabs[0].job.is_none());
    desktop.tabs[0].form.page_offset = 2;
    click(&ctx, &mut desktop, "Leave empty to list all tapes");
    frame(
        &ctx,
        &mut desktop,
        vec![Event::Text("ARC001".into())],
        vec2(1100., 700.),
    );
    let tab = &desktop.tabs[0];
    assert!(tab.job.is_none() && tab.outcome.is_none());
    assert_eq!(tab.arguments().unwrap()["page"], 1);
    assert_eq!(tab.arguments().unwrap()["query"], "ARC001");
}

fn volume() -> Value {
    json!({
        "volume_id":"ARC001", "volume_name":"Photos", "generation":1,
        "volume_uuid":"11111111-2222-4333-a444-555555555555",
        "timestamp":"2026-01-02T03:04:05Z", "file_count":2, "total_bytes":42,
        "path":null,"bytes":null,"conflict":false,"verified":true
    })
}

#[test]
fn catalog_export_prefills_the_selected_volume_without_starting_a_job() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::SearchCatalog);
    tab.form.catalog = "/catalog".into();
    tab.outcome = Some(Ok(Outcome {
        summary: "One volume".into(),
        evidence: "tape_catalog",
        details: json!({"preview":[volume()],"truncated":false}),
    }));
    click(&ctx, &mut desktop, "Export tape…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(spec(tab.active).name, "export_catalog");
    assert!(tab.job.is_none() && tab.take_request().is_none());
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("Export");
    tab.form.destination = dest.to_str().unwrap().into();
    assert_eq!(
        tab.take_request(),
        Some(json!({
            "catalog":"/catalog","volume_uuid":volume()["volume_uuid"],"destination":dest
        }))
    );
    assert!(!dest.exists());
    assert!(reference::destination_error(root.path().to_str().unwrap()).is_some());
    assert!(reference::destination_error("relative").is_some());
}

fn reference_document(path: &str, directory: bool) -> String {
    json!({
        "volume_id":"ARC001", "volume_name":"Photos", "generation":1,
        "volume_uuid":"11111111-2222-4333-a444-555555555555",
        "path":path,"directory":directory
    })
    .to_string()
}

#[test]
fn catalog_reference_opens_for_review_and_never_auto_restores() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("example.tapecraft");
    let dest = root.path().join("Recovered");
    for (path, directory, kind) in [
        ("Photos/example.jpg", false, "File"),
        ("Photos", true, "Folder and all contents"),
        ("", true, "Folder and all contents"),
    ] {
        std::fs::write(&file, reference_document(path, directory)).unwrap();
        let tab = &mut desktop.tabs[0];
        tab.inventory = None;
        tab.selected = None;
        tab.open_reference(file.to_str().unwrap().into());
        assert_eq!(spec(tab.active).name, "restore_item");
        assert!(tab.form.reference.valid());
        assert!(tab.form.reference.access().is_ok());
        assert!(tab.form.destination.is_empty() && tab.job.is_none());
        assert!(tab.take_request().is_none());
        tab.inventory = Some(drives(&["only"]));
        tab.preselect_cartridge_drive();
        assert!(tab.take_request().is_none());
        tab.form.destination = dest.to_str().unwrap().into();
        let fields = frame(&ctx, &mut desktop, vec![], vec2(780., 1100.));
        for label in [
            "ARC001",
            "Photos",
            "11111111-2222-4333-a444-555555555555",
            kind,
            if path.is_empty() {
                "Entire volume"
            } else {
                path
            },
        ] {
            assert!(
                fields.iter().any(|(s, _)| s == label),
                "Missing {label} in {fields:?}"
            );
        }
        let tab = &mut desktop.tabs[0];
        assert!(tab.job.is_none());
        assert_eq!(tab.can_submit(), cfg!(target_os = "macos"));
        let request = json!({"drive_id":"only","reference":file,"destination":dest});
        assert_eq!(tab.arguments(), Some(request.clone()));
        assert_eq!(
            tab.take_request(),
            cfg!(target_os = "macos").then_some(request)
        );
        assert!(!dest.exists());
    }
}

#[test]
fn catalog_missing_or_invalid_reference_cannot_start_a_restore() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("reference.tapecraft");
    let mut tab = Tab {
        inventory: Some(drives(&["one"])),
        ..Default::default()
    };
    assert!(tab.form.reference.access().is_err());
    for contents in ["{}".to_owned(), reference_document("../escape", false)] {
        std::fs::write(&file, &contents).unwrap();
        tab.open_reference(file.to_str().unwrap().into());
        tab.form.destination = root.path().join("output").to_str().unwrap().into();
        assert!(tab.form.reference.access().is_err());
        assert!(tab.take_request().is_none());
        assert!(!tab.form.reference.valid() && tab.job.is_none());
    }
}

#[test]
fn catalog_editors_show_a_gray_outline_and_orchid_focus_in_both_themes() {
    for (theme, gray) in [(Theme::Light, 162), (Theme::Dark, 112)] {
        let ctx = Context::default();
        configure(&ctx);
        ctx.set_theme(theme);
        let mut text = String::new();
        for color in [Color32::from_gray(gray), ORCHID] {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                edit(ui, 240., TextEdit::singleline(&mut text)).request_focus();
            });
            output.textures_delta.clear();
            assert!(
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                epaint::Shape::Rect(rect) if rect.stroke.color==color && rect.stroke.width >= 1.)),
                "Missing {color:?} in {theme:?}"
            );
        }
    }
}

#[test]
fn catalog_identifiers_wrap_instead_of_truncating_or_clipping() {
    let ctx = Context::default();
    configure(&ctx);
    let mut details = volume();
    details["volume_name"] = json!("W".repeat(64));
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(310., 480.))),
            ..Default::default()
        },
        |ui| catalog::identity(ui, &details),
    );
    output.textures_delta.clear();
    for key in ["volume_id", "volume_name", "volume_uuid"] {
        let value = details[key].as_str().unwrap();
        assert!(
            output.shapes.iter().any(|shape| {
                let epaint::Shape::Text(t) = &shape.shape else {
                    return false;
                };
                t.galley.text() == value
                    && !t.galley.elided
                    && t.pos.x + t.galley.rect.right() <= shape.clip_rect.right() + 1.
            }),
            "{key} must remain fully visible"
        );
    }
}

#[test]
fn catalog_results_show_identity_conflicts_and_verification_at_compact_widths() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::SearchCatalog);
    let mut hit = volume();
    hit["volume_id"] = json!("DUPE01");
    let long_name = "W".repeat(64);
    hit["volume_name"] = json!(long_name);
    hit["conflict"] = json!(true);
    hit["verified"] = json!(false);
    hit["bytes"] = json!(13);
    hit["path"] = json!("2026/photo.jpg");
    let mut folder = volume();
    folder["path"] = json!("2026");
    tab.outcome = Some(Ok(Outcome {
        summary: "Three results".into(),
        evidence: "tape_catalog",
        details: json!({"preview":[volume(),hit,folder],"truncated":true}),
    }));
    for width in [1100., 780., 390.] {
        let fields = frame(&ctx, &mut desktop, vec![], vec2(width, 1200.));
        for label in [
            "Three results",
            "Folder",
            "ARC001",
            "Photos",
            "VOLSER",
            "Volume name",
            "LTFS UUID",
            long_name.as_str(),
            "11111111-2222-4333-a444-555555555555",
            "Generation 1 · 2026-01-02T03:04:05Z",
            "2 files · 42 B",
            "SHA-256 checked",
            "VOLSER conflict · check UUID",
            "Index only",
            "2026/photo.jpg",
            "13 B",
            "Page 1",
            "Previous page",
            "Next page",
        ] {
            assert!(
                fields.iter().any(|(s, p)| s == label && p.x < width),
                "Missing {label} at {width} in {fields:?}"
            );
        }
        assert!(fields.iter().all(|(s, _)| !s.contains("null")));
    }
    assert!(desktop.tabs[0].job.is_none());
}

#[test]
fn catalog_direct_results_include_the_saved_status_and_identity() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    for action in [Action::IndexTape, Action::ReadTape, Action::WriteTape] {
        let tab = &mut desktop.tabs[0];
        tab.select(action);
        let mut details = volume();
        details["catalog_status"] = json!("Catalog update failed");
        details["compression"] = json!("hardware");
        if action != Action::IndexTape {
            details["performance"]["block_bytes"] = json!(524288);
            details["performance"]["total_seconds"] = json!(8.77779999);
            details["performance"]["read"] = json!({"bytes":3125000,"seconds":0.5,"mb_per_s":6.25});
        }
        if action == Action::WriteTape {
            details["performance"]["source"] =
                json!({"bytes":3125000,"seconds":0.0,"mb_per_s":null});
            details["performance"]["write_buffered"] =
                json!({"bytes":3125000,"seconds":0.2,"mb_per_s":15.625});
            details["performance"]["write"] =
                json!({"bytes":3125000,"seconds":1.25,"mb_per_s":2.5});
        }
        tab.outcome = Some(Ok(Outcome {
            summary: "Result".into(),
            evidence: "tape_index",
            details,
        }));
        let fields = frame(&ctx, &mut desktop, vec![], vec2(780., 1400.));
        for label in [
            "Catalog update failed",
            "hardware",
            "ARC001",
            "Photos",
            "VOLSER",
            "Volume name",
            "LTFS UUID",
            "11111111-2222-4333-a444-555555555555",
        ] {
            assert!(
                fields.iter().any(|(s, _)| s == label),
                "Missing {label} in {fields:?}"
            );
        }
        for label in [
            "Read including SHA-256 verification",
            "524288 B",
            "8.778 s",
            "3125000 B",
            "0.5 s",
            "6.25 MB/s",
        ] {
            assert_eq!(
                fields.iter().any(|(s, _)| s == label),
                action != Action::IndexTape,
                "{label} in {fields:?}"
            );
        }
        for label in [
            "Source hashing",
            "Rate unavailable",
            "Buffered write before filemark",
            "15.625 MB/s",
            "Write including closing filemark",
            "1.25 s",
            "2.5 MB/s",
        ] {
            assert_eq!(
                fields.iter().any(|(s, _)| s == label),
                action == Action::WriteTape,
                "{label} in {fields:?}"
            );
        }
        assert!(desktop.tabs[0].job.is_none());
    }
}

#[test]
fn common_folder_actions_stay_visible_after_adding_offline_ltfs() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    desktop.tabs[0].active = Action::Diagnose;
    desktop.tabs[0].inventory = Some(drives(&[]));
    click(&ctx, &mut desktop, "Create archive");
    assert_eq!(desktop.tabs[0].active, Action::Create);
}

#[test]
fn setup_uses_the_registered_worker_and_rescans_without_stale_results() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    click(&ctx, &mut desktop, "Set up adapter…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::Diagnose);
    assert_eq!(spec(tab.active).name, "diagnose_adapters");
    let result = tab
        .setup_job
        .take()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(65))
        .unwrap()
        .unwrap();
    assert_eq!(result.evidence, "adapter_inventory");
    let headline = result.summary.clone();
    let cli = core::execute("diagnose_adapters", json!({}), &core::Access::local()).unwrap();
    assert_eq!(result.details, cli.details);
    tab.inventory = Some(Ok(result));
    let full = vec2(1100., 700.);
    let fields = frame(&ctx, &mut desktop, vec![], full);
    assert!(fields.iter().any(|(s, _)| s == &headline));
    let control = |name: &str| fields.iter().find(|(s, _)| s == name).unwrap().1;
    assert!(control("Check again").x < full.x - 50.);
    assert_eq!(control("Check again").y, control("Refresh drives").y);
    click(&ctx, &mut desktop, "Check again");
    assert!(desktop.tabs[0].inventory.is_none());
    assert!(desktop.tabs[0].setup_job.is_some());
    click(&ctx, &mut desktop, "Create archive");
    assert_eq!(desktop.tabs[0].active, Action::Create);
    let response = desktop.tabs[0]
        .setup_job
        .take()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(65))
        .unwrap()
        .unwrap();
    assert_eq!(response.evidence, "adapter_inventory");
}

#[test]
fn guide_remains_available_before_connecting_a_card() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.active = Action::Diagnose;
    tab.inventory = Some(Ok(Outcome {
        summary: "No SAS controller detected".into(),
        evidence: "adapter_inventory",
        details: json!({"adapters":[],"drives":[],"adapter_count":0,"drive_count":0,
            "instruction":"Check the card","guide":{"pci":"Check the slot","driver":"Check the OS driver"}}),
    }));
    for width in [1100., 780., 390.] {
        let fields = frame(&ctx, &mut desktop, vec![], vec2(width, 700.));
        for label in [
            "Check again",
            "Refresh drives",
            "Connection guide",
            "No SAS controller detected",
        ] {
            let pt = fields.iter().find(|(s, _)| s == label).unwrap().1;
            assert!(pt.x > 0. && pt.x < width, "{label} at {pt:?} in {width}");
        }
    }
    let size = vec2(1100., 700.);
    frame(&ctx, &mut desktop, vec![], size);
    click(&ctx, &mut desktop, "Internal PCIe card");
    let fields = frame(&ctx, &mut desktop, vec![], size);
    assert!(fields.iter().any(|(s, _)| s == "Check the slot"));
    assert!(desktop.tabs[0].setup_job.is_none());
}

mod ltfs_files;
