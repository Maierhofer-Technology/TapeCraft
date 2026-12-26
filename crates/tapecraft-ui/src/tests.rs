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
                let input = desktop.tabs[0].form.args(item);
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
