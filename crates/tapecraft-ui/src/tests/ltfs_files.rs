//! Exercise the real egui controls with synthetic outcomes and no device discovery.
use super::*;

const SIZE: Vec2 = vec2(1100., 1300.);

fn press(ctx: &Context, desktop: &mut Desktop, label: &str) {
    let labels = frame(ctx, desktop, vec![], SIZE);
    let pos = labels
        .iter()
        .rev()
        .find(|(text, p)| text == label && p.y > 55.)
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
    for action in [Action::PlanLtfs, Action::ApplyLtfs] {
        let schema = &spec(action).tool()["inputSchema"]["properties"];
        assert_eq!(
            schema["change"]["enum"],
            json!(ltfs::Change::CHOICES.map(|(change, _)| change.key()))
        );
        let args = desktop.tabs[0].arguments_for(action).unwrap();
        for key in ["placement", "comment", "incremental_interval"] {
            assert_eq!(args[key], schema[key]["default"]);
        }
    }
    for width in [390., 780., 1100.] {
        let fields = frame(&ctx, &mut desktop, vec![], vec2(width, 1450.));
        for label in ltfs::Change::CHOICES
            .iter()
            .map(|(_, label)| *label)
            .chain([
                "Index comment (optional)",
                "Index partition",
                "Data partition",
                "Incremental Indexes between Full Indexes",
            ])
        {
            assert!(
                fields.iter().any(|(s, p)| s == label && p.x < width),
                "Missing {label} at {width}"
            );
        }
    }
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
                "image":"pair","change":key,"source":source,"item_path":"before","new_path":new,
                "comment":"","placement":"data","incremental_interval":0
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
    details["comment"] = json!("");
    details["placement"] = json!("data");
    details["incremental_interval"] = json!(0);
    details["incremental_count"] = json!(0);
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
            "new_path":"","plan_id":token,"destination":destination,
            "comment":"","placement":"data","incremental_interval":0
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
            "source":"source folder","volume_id":"ARC001","volume_name":"Photos",
            "xml_version":"2.4.0","destination":destination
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

fn finish_worker(ctx: &Context, desktop: &mut Desktop, button: &str) {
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
}

fn run_worker(ctx: &Context, desktop: &mut Desktop, button: &str) {
    finish_worker(ctx, desktop, button);
    let outcome = desktop.tabs[0].outcome.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(outcome.details["physical_io"], false);
}

fn visible(ctx: &Context, desktop: &mut Desktop, expected: &[&str]) {
    let labels = frame(ctx, desktop, vec![], SIZE);
    for label in expected {
        assert!(
            labels.iter().any(|(s, _)| s == label),
            "Missing {label} in {labels:?}"
        );
    }
}

#[test]
fn create_xml_version_choice_is_local_and_controls_verified_partitions() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("tree");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("data"), b"version test").unwrap();
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::CreateLtfs);
    tab.form.ltfs.create_source = src.to_str().unwrap().into();
    tab.form.volume_id = "ARC001".into();
    tab.form.volume_name = "Album".into();
    for width in [1100., 780., 390.] {
        let labels = frame(&ctx, &mut desktop, vec![], vec2(width, 1000.));
        for label in ["LTFS XML version", "2.4.0", "2.5.0"] {
            assert!(labels.iter().any(|(s, p)| s == label && p.x < width));
        }
    }
    assert_eq!(desktop.tabs[0].arguments().unwrap()["xml_version"], "2.4.0");
    for version in ["2.5.0", "2.4.0"] {
        press(&ctx, &mut desktop, version);
        let tab = &mut desktop.tabs[0];
        assert!(tab.outcome.is_none());
        tab.form.destination = dir.path().join(version).to_str().unwrap().into();
        assert_eq!(tab.arguments().unwrap()["xml_version"], version);
        run_worker(&ctx, &mut desktop, "Create LTFS");
        visible(&ctx, &mut desktop, &["LTFS label and index"]);
        let result = desktop.tabs[0].outcome.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(result.details["version"], version);
        assert_eq!(result.details["readback_verified"], true);
    }
    press(&ctx, &mut desktop, "Browse new copy…");
    assert!(
        desktop.tabs[0]
            .arguments()
            .unwrap()
            .get("xml_version")
            .is_none()
    );
    assert!(desktop.tabs[0].inventory.is_none());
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
    visible(&ctx, &mut desktop, &["1 new file checked"]);
    press(&ctx, &mut desktop, "Browse new copy…");
    let tab = &mut desktop.tabs[0];
    tab.select(Action::PlanLtfs);
    tab.form.ltfs.source = folder("snapshot");
    tab.form.ltfs.item_path = "week-02".into();
    run_worker(&ctx, &mut desktop, "Plan LTFS update");
    visible(&ctx, &mut desktop, &["1 historical hash checked"]);
    press(&ctx, &mut desktop, "Review copy…");
    assert_eq!(desktop.tabs[0].active, Action::ApplyLtfs);
    assert!(desktop.tabs[0].job.is_none());
    desktop.tabs[0].form.destination = folder("second");
    run_worker(&ctx, &mut desktop, "Apply LTFS update");
    visible(
        &ctx,
        &mut desktop,
        &["1 historical hash checked", "1 new file checked"],
    );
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
    visible(&ctx, &mut desktop, &["1 index hash checked"]);
    assert_eq!(
        std::fs::read(dir.path().join("restored/photo.txt")).unwrap(),
        b"start"
    );
    assert!(!dir.path().join("restored/week-02").exists());
    assert!(desktop.tabs[0].inventory.is_none());
}

#[test]
fn recover_requires_a_fresh_plan_for_both_prefixes_and_keeps_the_original_tails() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let folder = |name| dir.path().join(name).to_str().unwrap().to_owned();
    fs::create_dir(folder("source")).unwrap();
    fs::write(dir.path().join("source/file"), b"confirmed").unwrap();
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::CreateLtfs);
    tab.form.ltfs.create_source = folder("source");
    tab.form.volume_name = "Album".into();
    tab.form.volume_id = "ARC001".into();
    tab.form.destination = folder("pair");
    run_worker(&ctx, &mut desktop, "Create LTFS");
    press(&ctx, &mut desktop, "Browse new copy…");
    run_worker(&ctx, &mut desktop, "Browse LTFS");
    assert!(
        !frame(&ctx, &mut desktop, vec![], SIZE)
            .iter()
            .any(|(s, _)| s == "Review recovery options…")
    );
    let tab = &mut desktop.tabs[0];
    tab.select(Action::PlanLtfs);
    tab.form.ltfs.item_path = "stale".into();
    tab.form.ltfs.source = folder("source");
    press(&ctx, &mut desktop, "Recover pair");
    let request = json!({"image":folder("pair"),"change":"recover","item_path":"","new_path":"","source":"",
            "comment":"","placement":"data","incremental_interval":0});
    assert_eq!(desktop.tabs[0].arguments().unwrap(), request);
    assert!(desktop.tabs[0].job.is_none());
    finish_worker(&ctx, &mut desktop, "Plan LTFS update");
    assert!(matches!(desktop.tabs[0].outcome, Some(Err(_))));
    assert!(desktop.tabs[0].plan_id().is_none());

    // Interrupt a record just after the confirmed index on both partitions.
    let names = ["index.tap", "data.tap"];
    let originals = names.map(|file| dir.path().join("pair").join(file));
    let intact = originals.each_ref().map(|p| fs::read(p).unwrap());
    let partial = intact
        .each_ref()
        .map(|bytes| [bytes.as_slice(), &[1, 2]].concat());
    for (path, data) in originals.iter().zip(&partial) {
        fs::write(path, data).unwrap();
    }
    desktop.tabs[0].select(Action::BrowseLtfs);
    run_worker(&ctx, &mut desktop, "Browse LTFS");
    press(&ctx, &mut desktop, "Review recovery options…");
    let tab = &desktop.tabs[0];
    assert!(tab.job.is_none() && tab.outcome.is_none());
    assert_eq!(tab.active, Action::PlanLtfs);
    assert_eq!(tab.arguments().unwrap(), request);
    run_worker(&ctx, &mut desktop, "Plan LTFS update");
    let token = desktop.tabs[0].plan_id().unwrap().to_owned();
    let required = intact[0].len() + intact[1].len();
    let labels = [
        "Last confirmed generation 1",
        "4 B excluded from the copy",
        "1 historical hash checked",
        &format!("index.tap · {} B retained", intact[0].len()),
        &format!("data.tap · {} B retained", intact[1].len()),
        &format!("{required} B required"),
        &token,
    ];
    visible(&ctx, &mut desktop, &labels);
    press(&ctx, &mut desktop, "Review copy…");
    visible(&ctx, &mut desktop, &labels);
    let tab = &mut desktop.tabs[0];
    assert!(!tab.can_submit() && tab.job.is_none());
    tab.form.destination = folder("recovered");
    assert_eq!(tab.arguments().unwrap()["plan_id"], token);
    let mut altered = partial[1].clone();
    *altered.last_mut().unwrap() = 3;
    fs::write(&originals[1], altered).unwrap();
    finish_worker(&ctx, &mut desktop, "Apply LTFS update");
    assert!(matches!(desktop.tabs[0].outcome, Some(Err(_))));
    assert!(!desktop.tabs[0].can_submit() && !dir.path().join("recovered").exists());

    fs::write(&originals[1], &partial[1]).unwrap();
    press(&ctx, &mut desktop, "Back to plan");
    run_worker(&ctx, &mut desktop, "Plan LTFS update");
    press(&ctx, &mut desktop, "Review copy…");
    desktop.tabs[0].form.destination = folder("recovered");
    run_worker(&ctx, &mut desktop, "Apply LTFS update");
    visible(
        &ctx,
        &mut desktop,
        &[
            "Destination readback verified",
            "4 B excluded from the copy",
        ],
    );
    for (i, name) in names.into_iter().enumerate() {
        assert_eq!(fs::read(&originals[i]).unwrap(), partial[i]);
        assert_eq!(
            fs::read(dir.path().join("recovered").join(name)).unwrap(),
            intact[i]
        );
    }
    assert!(desktop.tabs[0].inventory.is_none());
}

#[test]
fn create_spanned_and_restore_use_distinct_paths_and_verify_the_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    let set = dir.path().join("set");
    let output = dir.path().join("restored");
    std::fs::write(&source, b"abcde").unwrap();
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    press(&ctx, &mut desktop, "Create spanned file");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::CreateSpannedLtfs);
    tab.form.ltfs.spanned_source = source.to_str().unwrap().into();
    tab.form.ltfs.spanned_path = "docs/test.txt".into();
    tab.form.volume_name = "Album".into();
    tab.form.volume_id = "ARC001".into();
    tab.form.destination = set.to_str().unwrap().into();
    for bad in ["", "-1", "0", "1.5"] {
        tab.form.ltfs.segment_bytes = bad.into();
        assert!(tab.take_request().is_none());
    }
    tab.form.ltfs.segment_bytes = "2".into();
    tab.form.volume_id = "ARCXYZ".into();
    assert!(!tab.can_submit());
    tab.form.volume_id = "ARC001".into();
    assert_eq!(
        tab.take_request(),
        Some(json!({
            "source":source,"item_path":"docs/test.txt","volume_name":"Album","volume_id":"ARC001",
            "segment_bytes":2,"xml_version":"2.4.0","destination":set
        }))
    );
    press(&ctx, &mut desktop, "2.5.0");
    run_worker(&ctx, &mut desktop, "Create spanned file");
    visible(
        &ctx,
        &mut desktop,
        &[
            "3 segments across 3 volumes",
            "Source SHA-256",
            "Media pool UUID",
            "ARC001 · 2 B",
            "ARC003 · 1 B",
            "New LTFS volume set",
            "Destination readback verified",
        ],
    );
    let details = &desktop.tabs[0]
        .outcome
        .as_ref()
        .unwrap()
        .as_ref()
        .unwrap()
        .details;
    assert_eq!(details["xml_version"], "2.5.0");
    let hash = details["sha256"].clone();
    let pool = details["media_pool_uuid"].clone();
    press(&ctx, &mut desktop, "Restore from this set…");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::RestoreSpannedLtfs);
    assert!(tab.form.destination.is_empty() && !tab.can_submit());
    tab.form.destination = output.to_str().unwrap().into();
    assert_eq!(
        tab.arguments(),
        Some(json!({
            "image":set,"item_path":"docs/test.txt","destination":output
        }))
    );
    run_worker(&ctx, &mut desktop, "Restore spanned file");
    assert_eq!(std::fs::read(output.join("test.txt")).unwrap(), b"abcde");
    visible(
        &ctx,
        &mut desktop,
        &[
            "Restored SHA-256",
            hash.as_str().unwrap(),
            "Media pool UUID",
            pool.as_str().unwrap(),
        ],
    );
    assert!(desktop.tabs[0].inventory.is_none());
}

#[test]
fn advanced_updates_require_review_and_reset_controls_between_changes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = |name| dir.path().join(name).to_str().unwrap().to_owned();
    std::fs::create_dir(folder("tree")).unwrap();
    std::fs::write(dir.path().join("tree/file"), b"small").unwrap();
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    let tab = &mut desktop.tabs[0];
    tab.select(Action::CreateLtfs);
    tab.form.ltfs.create_source = folder("tree");
    tab.form.volume_name = "Album".into();
    tab.form.volume_id = "ARC001".into();
    tab.form.destination = folder("original");
    press(&ctx, &mut desktop, "2.5.0");
    run_worker(&ctx, &mut desktop, "Create LTFS");
    press(&ctx, &mut desktop, "Browse new copy…");
    let tab = &mut desktop.tabs[0];
    tab.select(Action::PlanLtfs);
    tab.form.ltfs.source = folder("tree");
    tab.form.ltfs.item_path = "week-02".into();
    tab.form.ltfs.comment = "Weekly snapshot".into();
    tab.form.ltfs.incremental_interval = 2;
    press(&ctx, &mut desktop, "Index partition");
    run_worker(&ctx, &mut desktop, "Plan LTFS update");
    let expected = [
        "Weekly snapshot",
        "index",
        "Incremental Indexes · 1 total · up to 2 between Full Indexes",
    ];
    visible(&ctx, &mut desktop, &expected);
    press(&ctx, &mut desktop, "Data partition");
    assert!(desktop.tabs[0].form.ltfs.pending.is_none());
    assert!(desktop.tabs[0].outcome.is_none());
    press(&ctx, &mut desktop, "Index partition");
    run_worker(&ctx, &mut desktop, "Plan LTFS update");
    press(&ctx, &mut desktop, "Review copy…");
    visible(&ctx, &mut desktop, &expected);
    let tab = &mut desktop.tabs[0];
    tab.form.destination = folder("append");
    assert!(tab.can_submit());
    tab.form.ltfs.incremental_interval = 3;
    assert!(tab.take_request().is_none());
    tab.form.ltfs.incremental_interval = 2;
    run_worker(&ctx, &mut desktop, "Apply LTFS update");
    press(&ctx, &mut desktop, "Browse new copy…");
    for (button, change, generation) in [
        ("Commit", "commit", 4),
        ("Sync copy", "sync", 4),
        ("Lock copy", "lock", 5),
        ("Unlock copy", "unlock", 6),
        ("Lock permanently", "permlock", 7),
    ] {
        desktop.tabs[0].select(Action::PlanLtfs);
        press(&ctx, &mut desktop, button);
        let tab = &mut desktop.tabs[0];
        let args = tab.arguments().unwrap();
        assert_eq!(args["change"], change);
        for field in ["source", "item_path", "new_path", "comment"] {
            assert_eq!(args[field], "");
        }
        assert_eq!(args["placement"], "data");
        assert_eq!(args["incremental_interval"], 0);
        if change == "commit" {
            assert!(!tab.can_submit());
            tab.form.ltfs.comment = "é".repeat(32_769);
            assert!(!tab.can_submit());
            tab.form.ltfs.comment = "é".repeat(32_768);
            assert!(tab.can_submit());
            tab.form.ltfs.comment = "Signed off".into();
        }
        run_worker(&ctx, &mut desktop, "Plan LTFS update");
        press(&ctx, &mut desktop, "Review copy…");
        if change == "permlock" {
            visible(
                &ctx,
                &mut desktop,
                &[
                    "permlocked",
                    "The permanent lock cannot be cleared on this copy.",
                ],
            );
        }
        desktop.tabs[0].form.destination = folder(change);
        run_worker(&ctx, &mut desktop, "Apply LTFS update");
        let outcome = desktop.tabs[0].outcome.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(outcome.details["generation"], generation);
        assert_eq!(outcome.details["readback_verified"], true);
        press(&ctx, &mut desktop, "Browse new copy…");
    }
    run_worker(&ctx, &mut desktop, "Browse LTFS");
    visible(&ctx, &mut desktop, &["permlocked"]);
    assert!(desktop.tabs[0].inventory.is_none());
}

#[test]
fn spanned_restore_needs_the_set_and_original_path_and_shows_assembly_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("set");
    let destination = dir.path().join("assembled");
    std::fs::create_dir(&root).unwrap();
    let ctx = Context::default();
    let mut desktop = ui_fixture(&ctx);
    press(&ctx, &mut desktop, "Restore spanned file");
    let tab = &mut desktop.tabs[0];
    assert_eq!(tab.active, Action::RestoreSpannedLtfs);
    assert_eq!(spec(tab.active).name, "restore_spanned_ltfs");
    assert!(tab.job.is_none() && !tab.can_submit());
    // Inputs from a previous single-volume job must never be sent.
    tab.form.ltfs.image = "single pair".into();
    tab.form.ltfs.generation = "1".into();
    tab.form.ltfs.restore_path = "old selection".into();
    tab.form.ltfs.change = ltfs::Change::Recover;
    tab.form.destination = destination.to_str().unwrap().into();
    tab.form.ltfs.spanned_path = "Projects/film.mov".into();
    assert!(!tab.can_submit());
    tab.form.ltfs.spanned_root = root.to_str().unwrap().into();
    for invalid in [
        "",
        "/absolute",
        "folder/../film.mov",
        "Projects/film.mov-LTFSseg1",
    ] {
        tab.form.ltfs.spanned_path = invalid.into();
        assert!(tab.take_request().is_none());
    }
    tab.form.ltfs.spanned_path = "Projects/film.mov".into();
    assert_eq!(
        tab.take_request(),
        Some(json!({
            "image":root, "item_path":"Projects/film.mov", "destination":destination
        }))
    );
    finish_worker(&ctx, &mut desktop, "Restore spanned file");
    assert!(matches!(desktop.tabs[0].outcome, Some(Err(_))));
    assert!(!destination.exists());

    let sha256 = "0123456789abcdef".repeat(4);
    desktop.tabs[0].outcome = Some(Ok(Outcome {
        summary: "Assembled file".into(),
        evidence: "ltfs_spanned_restore",
        details: json!({
            "restored_files":1, "restored_bytes":8192, "segment_count":3, "volume_count":2,
            "verified_index_hashes":2, "readback_verified":true, "physical_io":false,
            "sha256":sha256, "warning":"Check against independent records."
        }),
    }));
    for width in [1100., 780., 390.] {
        let labels = frame(&ctx, &mut desktop, vec![], vec2(width, 1450.));
        for label in [
            "Parent folder with 2–32 LTFS volume folders",
            "Original relative file path",
            "3 segments across 2 volumes",
            "1 file restored",
            "8192 B restored",
            "2 index hashes checked",
            "Destination readback verified",
            "Restored SHA-256",
            &sha256,
            "Check against independent records.",
        ] {
            assert!(
                labels.iter().any(|(s, p)| s == label && p.x < width),
                "Missing {label} at {width} in {labels:?}"
            );
        }
        assert!(!labels.iter().any(|(s, _)| matches!(
            s.as_str(),
            "LTFS UUID" | "Source volume" | "Generation" | "Unknown"
        )));
    }
    assert!(desktop.tabs[0].job.is_none() && !desktop.tabs[0].can_submit());
}
