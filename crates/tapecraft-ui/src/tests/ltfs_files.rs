//! Exercise the real egui controls with synthetic outcomes and no device discovery.
use super::*;

const SIZE: Vec2 = vec2(1100., 1300.);

fn press(ctx: &Context, desktop: &mut Desktop, label: &str) {
    let labels = frame(ctx, desktop, vec![], SIZE);
    let pos = labels
        .iter()
        .rev()
        .find(|(text, p)| text == label && p.x > 205. && p.y > 55.)
        .unwrap_or_else(|| panic!("Missing {label} in {labels:?}"))
        .1;
    for pressed in [true, false] {
        let pointer = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, desktop, vec![Event::PointerMoved(pos), pointer], SIZE);
    }
}

fn history() -> Job {
    let mut details = volume();
    details["generation"] = json!(2);
    details["generations"] = json!([1, 2, 3]);
    details["consistent"] = json!(false);
    details["warning"] = json!("Partial history");
    details["match_count"] = json!(3);
    details["link_count"] = json!(1);
    details["truncated"] = json!(true);
    details["preview"] = json!([
        {"path":"Reports","uid":3,"directory":true,"bytes":0,"link":false},
        {"path":"Reports/file","uid":4,"directory":false,"bytes":17,"link":false},
        {"path":"alias","uid":5,"directory":false,"link":"Reports"}
    ]);
    Ok(Outcome {
        summary: "Stored partitions".into(),
        evidence: "ltfs_image",
        details,
    })
}

#[test]
fn history_warns_and_restore_pins_the_selected_generation_without_starting() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    press(&ctx, &mut desktop, "Browse LTFS…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::BrowseLtfs);
    assert!(!tab.can_submit());
    tab.form.ltfs.image = "pair".into();
    for invalid in ["+1", "0", "03", "newest"] {
        tab.form.ltfs.generation = invalid.into();
        assert!(!tab.can_submit());
    }
    tab.form.ltfs.generation.clear();
    assert_eq!(
        tab.take_request(),
        Some(json!({"image":"pair","generation":"","query":"","page":1}))
    );
    tab.outcome = Some(history());
    for w in [1100., 780., 390.] {
        let labels = frame(&ctx, &mut desktop, vec![], vec2(w, 1450.));
        for label in [
            "Partial history",
            "Inconsistent index chain",
            "Browse generation",
            "1",
            "2",
            "3",
            "ARC001",
            "Photos",
            "11111111-2222-4333-a444-555555555555",
            "17 B",
            "UID 4",
            "Next page",
            "Reports/file",
            "Link · never followed",
        ] {
            assert!(
                labels.iter().any(|(s, p)| s == label && p.x < w),
                "Missing {label} at {w} in {labels:?}"
            );
        }
        assert_eq!(labels.iter().filter(|(s, _)| s == "Restore…").count(), 2);
    }
    press(&ctx, &mut desktop, "Restore entire generation…");
    assert_eq!(desktop.tabs[0].active, Action::BrowseLtfs);
    press(&ctx, &mut desktop, "Restore…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::RestoreLtfs);
    assert!(tab.job.is_none() && !tab.can_submit());
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("restore");
    tab.form.destination = destination.to_str().unwrap().into();
    assert_eq!(
        tab.take_request(),
        Some(
            json!({"image":"pair","generation":"2","item_path":"Reports/file","destination":destination})
        )
    );
    tab.select(Action::BrowseLtfs);
    let mut without_links = history().unwrap();
    without_links.details["link_count"] = json!(0);
    without_links.details["preview"]
        .as_array_mut()
        .unwrap()
        .pop();
    tab.outcome = Some(Ok(without_links));
    press(&ctx, &mut desktop, "Restore entire generation…");
    let tab = &desktop.tabs[0];
    assert!(tab.form.ltfs.restore_path.is_empty());
    assert_eq!(tab.form.ltfs.generation, "2");
    assert!(tab.job.is_none() && !tab.can_submit());
}

#[test]
fn change_controls_reset_irrelevant_fields_and_always_send_the_registered_keys() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    press(&ctx, &mut desktop, "Plan LTFS update…");
    desktop.tabs[0].form.ltfs.image = "pair".into();
    for (button, key, source, new) in [
        ("Append folder", "append", "input", ""),
        ("Add file", "add", "input", ""),
        ("Replace file", "replace", "input", ""),
        ("Rename", "rename", "", "after"),
        ("Delete", "delete", "", ""),
    ] {
        press(&ctx, &mut desktop, button);
        let tab = &mut desktop.tabs[0];
        let f = &mut tab.form.ltfs;
        assert!(f.source.is_empty() && f.item_path.is_empty() && f.new_path.is_empty());
        assert!(!tab.can_submit());
        tab.form.ltfs.item_path = "before".into();
        if key != "delete" {
            assert!(!tab.can_submit());
        }
        tab.form.ltfs.source = source.into();
        tab.form.ltfs.new_path = new.into();
        assert_eq!(
            tab.take_request(),
            Some(json!({
                "image":"pair","change":key,"source":source,"item_path":"before","new_path":new
            }))
        );
        assert!(tab.job.is_none());
    }
}

fn reviewed_plan(tab: &mut Tab, token: &str) {
    tab.select(Action::PlanLtfs);
    tab.form.ltfs.image = "original".into();
    tab.form.ltfs.item_path = "week".into();
    tab.form.ltfs.source = "folder".into();
    tab.take_request().unwrap();
    let mut details = volume();
    details["plan_id"] = json!(token);
    details["previous_generation"] = json!(1);
    details["generation"] = json!(2);
    details["required_bytes"] = json!(9001);
    details["added_bytes"] = json!(42);
    details["item_path"] = json!("week");
    details["change"] = json!("append");
    tab.outcome = Some(Ok(Outcome {
        summary: "Planned copy".into(),
        evidence: "ltfs_plan",
        details,
    }));
}

#[test]
fn reviewed_copy_requires_a_valid_single_use_token_and_a_new_destination() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let token = "ab".repeat(32);
    for invalid in ["", "abc", &"G".repeat(64), &token.to_uppercase()] {
        reviewed_plan(&mut desktop.tabs[0], invalid);
        assert!(desktop.tabs[0].plan_id().is_none());
        assert!(
            !frame(&ctx, &mut desktop, vec![], SIZE)
                .iter()
                .any(|(s, _)| s == "Review copy…")
        );
    }
    reviewed_plan(&mut desktop.tabs[0], &token);
    press(&ctx, &mut desktop, "Review copy…");
    let fields = frame(&ctx, &mut desktop, vec![], SIZE);
    for label in [
        "Planned copy",
        "Previous generation 1",
        "42 B added",
        "9001 B required",
        &token,
        "original",
        "folder",
        "week",
        "Back to plan",
    ] {
        assert!(
            fields.iter().any(|(s, _)| s == label),
            "Missing {label} in {fields:?}"
        );
    }
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::ApplyLtfs);
    assert!(!tab.can_submit() && tab.job.is_none());
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("copy");
    tab.form.destination = destination.to_str().unwrap().into();
    assert_eq!(
        tab.take_request(),
        Some(json!({
            "image":"original","change":"append","source":"folder","item_path":"week",
            "new_path":"","plan_id":token,"destination":destination
        }))
    );
    assert!(tab.take_request().is_none());
    assert!(!destination.exists());
}

#[test]
fn editing_plans_or_switching_workspaces_invalidates_pending_approval() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let token = "01".repeat(32);
    reviewed_plan(&mut desktop.tabs[0], &token);
    press(&ctx, &mut desktop, "folder");
    frame(&ctx, &mut desktop, vec![Event::Text("x".into())], SIZE);
    let tab = &mut desktop.tabs[0];
    assert!(tab.outcome.is_none() && tab.form.ltfs.pending.is_none());
    reviewed_plan(tab, &token);
    press(&ctx, &mut desktop, "Review copy…");
    let tab = &mut desktop.tabs[0];
    let dir = tempfile::tempdir().unwrap();
    tab.form.destination = dir.path().join("copy").to_str().unwrap().into();
    assert!(tab.can_submit());
    tab.form.ltfs.image = "other".into();
    assert!(tab.take_request().is_none());
    tab.select(Action::BrowseLtfs);
    assert!(tab.form.ltfs.pending.is_none());
    tab.select(Action::ApplyLtfs);
    assert!(!tab.can_submit() && tab.job.is_none());
}

#[test]
fn create_uses_a_folder_source_and_keeps_physical_write_inputs_separate() {
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    press(&ctx, &mut desktop, "Create LTFS…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::CreateLtfs);
    tab.form.ltfs.create_source = "source folder".into();
    tab.form.volume_name = "Photos".into();
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("pair");
    tab.form.destination = destination.to_str().unwrap().into();
    assert!(tab.take_request().is_none());
    tab.form.volume_id = "ARC001".into();
    assert_eq!(
        tab.take_request(),
        Some(json!({
            "source":"source folder","volume_id":"ARC001","volume_name":"Photos","destination":destination
        }))
    );
    tab.outcome = Some(history());
    press(&ctx, &mut desktop, "Browse new copy…");
    let tab = &desktop.tabs[0];
    assert_eq!(tab.active, Action::BrowseLtfs);
    assert_eq!(tab.arguments().unwrap()["image"], json!(destination));
    assert!(tab.form.tape_source.is_empty() && tab.form.confirmation.is_empty());
    assert!(tab.job.is_none());
}

fn run_worker(ctx: &Context, desktop: &mut Desktop, button: &str) {
    press(ctx, desktop, button);
    let tab = &mut desktop.tabs[0];
    assert!(tab.job.is_some(), "{button} did not launch its worker");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while tab.job.is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out on {button}"
        );
        tab.poll(ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let outcome = tab.outcome.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(outcome.details["physical_io"], false);
}

#[test]
fn workers_create_update_and_restore_an_earlier_generation_without_a_drive() {
    let dir = tempfile::tempdir().unwrap();
    let folder = |name| dir.path().join(name).to_str().unwrap().to_owned();
    for (name, payload) in [("initial", "start"), ("snapshot", "next")] {
        std::fs::create_dir(folder(name)).unwrap();
        std::fs::write(dir.path().join(name).join("photo.txt"), payload).unwrap();
    }
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::CreateLtfs);
    tab.form.ltfs.create_source = folder("initial");
    tab.form.volume_name = "Album".into();
    tab.form.volume_id = "ARC001".into();
    tab.form.destination = folder("first");
    run_worker(&ctx, &mut desktop, "Create LTFS");
    press(&ctx, &mut desktop, "Browse new copy…");
    let tab = &mut desktop.tabs[0];
    tab.select(Action::PlanLtfs);
    tab.form.ltfs.source = folder("snapshot");
    tab.form.ltfs.item_path = "week-02".into();
    run_worker(&ctx, &mut desktop, "Plan LTFS update");
    press(&ctx, &mut desktop, "Review copy…");
    assert_eq!(desktop.tabs[0].active, Action::ApplyLtfs);
    assert!(desktop.tabs[0].job.is_none());
    desktop.tabs[0].form.destination = folder("second");
    run_worker(&ctx, &mut desktop, "Apply LTFS update");
    press(&ctx, &mut desktop, "Browse new copy…");
    run_worker(&ctx, &mut desktop, "Browse LTFS");
    run_worker(&ctx, &mut desktop, "1");
    press(&ctx, &mut desktop, "Restore entire generation…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.form.ltfs.generation, "1");
    assert_eq!(tab.form.ltfs.image, folder("second"));
    assert!(tab.job.is_none());
    tab.form.destination = folder("restored");
    run_worker(&ctx, &mut desktop, "Restore LTFS");
    assert_eq!(
        std::fs::read(dir.path().join("restored/photo.txt")).unwrap(),
        b"start"
    );
    assert!(!dir.path().join("restored/week-02").exists());
    assert!(desktop.tabs[0].inventory.is_none());
}
