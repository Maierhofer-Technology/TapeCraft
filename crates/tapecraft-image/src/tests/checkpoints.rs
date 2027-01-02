use super::*;

fn updated(base: &Path, change: &Change, options: &Options, dest: &Path) -> Value {
    let request = plan_with(base, change, options).unwrap();
    let result = apply_with(
        base,
        change,
        options,
        request["plan_id"].as_str().unwrap(),
        dest,
    )
    .unwrap();
    assert_eq!(
        request["required_bytes"],
        NAMES
            .iter()
            .map(|name| fs::metadata(dest.join(name)).unwrap().len())
            .sum::<u64>()
    );
    assert_eq!(result["readback_verified"], true);
    result
}

#[test]
fn interval_and_placement_bind_the_plan_and_replay_all_intermediate_states() {
    let (dir, src, root) = fixture();
    for i in 0..5 {
        fs::write(src.join(format!("extra{i}")), [i; 3]).unwrap();
    }
    let update = append(&src, "folder/week");
    let opts = Options {
        placement: "index",
        incremental_interval: 5,
        comment: "Ä & 茶",
    };
    let plan = plan_with(&root, &update, &opts).unwrap();
    let dest = dir.path().join("checkpoint");
    for other in [
        Options {
            placement: "data",
            ..opts
        },
        Options {
            incremental_interval: 4,
            ..opts
        },
        Options {
            comment: "different",
            ..opts
        },
    ] {
        assert!(
            apply_with(
                &root,
                &update,
                &other,
                plan["plan_id"].as_str().unwrap(),
                &dest
            )
            .is_err()
        );
        assert!(!dest.exists());
    }
    let report = updated(&root, &update, &opts, &dest);
    assert_eq!(report["previous_generation"], 1);
    assert_eq!(report["generation"], 9);
    assert_eq!(report["incremental_count"], 6);
    let volume = Volume::open(&dest).unwrap();
    let delta = Partition::open(&dest.join(NAMES[1])).unwrap().indexes;
    let parent = delta[2]
        .entries
        .iter()
        .find(|e| e.path == "folder/week")
        .unwrap();
    assert_ne!(parent.uid, 0);
    assert!(!parent.modify_time.is_empty());
    assert!(
        delta[2]
            .entries
            .iter()
            .any(|e| e.path == "folder" && e.uid == 0)
    );
    assert_eq!(volume.head().comment.as_deref(), Some(opts.comment));
    for (n, count) in [
        (2, 1),
        (3, 2),
        (4, 3),
        (5, 4),
        (6, 5),
        (7, 5),
        (8, 6),
        (9, 6),
    ] {
        let state = volume.selected(Some(n)).unwrap();
        let added: Vec<_> = state
            .entries
            .iter()
            .filter(|e| !e.directory && e.path.starts_with("folder/week/"))
            .collect();
        assert_eq!(added.len(), count);
        assert!(added.iter().all(|e| e.extents[0].start.partition == 'a'));
        let out = dir.path().join(format!("past{n}"));
        restore(&dest, Some(n), "", &out).unwrap();
        for e in added {
            assert_eq!(
                fs::read(out.join(&e.path)).unwrap(),
                fs::read(src.join(e.path.strip_prefix("folder/week/").unwrap())).unwrap()
            );
        }
    }
    assert_eq!(volume.increments[&6], 5);
    assert_eq!(volume.increments[&8], 1);
    assert_eq!(
        volume.selected(Some(8)).unwrap().entries,
        volume.head().entries
    );
    assert_eq!(
        volume.selected(Some(7)).unwrap().entries,
        volume.selected(Some(6)).unwrap().entries
    );
}

#[test]
fn delta_base_includes_ip_only_changes_and_keeps_unknown_xml() {
    let (dir, src, root) = fixture();
    let mut ip = Volume::open(&root).unwrap().head().clone();
    ip.generation += 1;
    ip.entries
        .iter_mut()
        .find(|e| e.path == "first")
        .unwrap()
        .path = "renamed".into();
    let bytes = String::from_utf8(write_index(&ip).unwrap())
        .unwrap()
        .replace("</ltfsindex>", "<extra>retain</extra></ltfsindex>");
    let mut ip = parse_index(bytes.as_bytes()).unwrap();
    add_index(&root, 0, &mut ip);
    let out = dir.path().join("changed");
    let opts = Options {
        incremental_interval: 1,
        ..Default::default()
    };
    let info = updated(&root, &append(&src, "week"), &opts, &out);
    assert_eq!(info["generation"], 5);
    let volume = Volume::open(&out).unwrap();
    for n in 2..=5 {
        let state = volume.selected(Some(n)).unwrap();
        assert_eq!(state.extensions, ip.extensions);
        assert!(state.entries.iter().any(|e| e.path == "renamed"));
        assert!(!state.entries.iter().any(|e| e.path == "first"));
    }
    let dp = Partition::open(&out.join(NAMES[1])).unwrap().indexes;
    assert!(!dp[1].incremental && dp[2].incremental);
    assert_eq!(dp[2].extensions, ip.extensions);
}

#[test]
fn placement_limits_and_incremental_budgets_are_enforced_before_output() {
    let (dir, src, root) = fixture();
    let mut old = Volume::open(&root).unwrap().head().clone();
    old.generation += 1;
    old.allow_policy_update = Some(false);
    old.policy = Some(Policy {
        size: 14,
        names: vec!["f*".into()],
    });
    finish(&root, &mut old);
    let opts = Options {
        placement: "index",
        incremental_interval: 1,
        ..Default::default()
    };
    let update = append(&src, "week");
    assert!(plan_with(&root, &update, &opts).is_ok());
    fs::write(src.join("first"), [0; 14]).unwrap();
    assert!(plan_with(&root, &update, &opts).is_err());
    fs::write(src.join("other"), [1]).unwrap();
    fs::write(src.join("first"), [2]).unwrap();
    assert!(plan_with(&root, &update, &opts).is_err());
    let opts = Options {
        placement: "data",
        ..opts
    };
    let mut vol = Volume::open(&root).unwrap();
    let before = vol.remaining;
    vol.remaining.constructs = 4; // Two deltas, a Full, and both final Full copies need five.
    assert!(update::next(&mut vol, &update, &opts).is_err());
    vol.remaining = before;
    vol.remaining.entries = 25;
    assert!(update::next(&mut vol, &update, &opts).is_err());
    vol.remaining = before;
    vol.parts[1].remaining_xml = 500;
    assert!(update::next(&mut vol, &update, &opts).is_err());
    let legacy = dir.path().join("v24");
    create(&src, "ARC002", "Test", &legacy).unwrap();
    assert!(plan_with(&legacy, &update, &opts).is_err());
    assert!(
        plan_with(
            &root,
            &update,
            &Options {
                incremental_interval: 33,
                ..opts
            }
        )
        .is_err()
    );
    assert!(plan(&root, &update).is_ok());
}

#[test]
fn commit_advances_history_but_sync_copies_both_streams_even_with_end_markers() {
    let (dir, _, root) = fixture();
    let commit = change("commit", "", "", None);
    let sync = change("sync", "", "", None);
    for comment in ["", "  ", "bad\rvalue", "a\0b", &"x".repeat(65537)] {
        assert!(
            plan_with(
                &root,
                &commit,
                &Options {
                    comment,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    let opts = Options {
        comment: "Reviewed & accepted",
        ..Default::default()
    };
    let dest = dir.path().join("message");
    updated(&root, &commit, &opts, &dest);
    let original = Volume::open(&root).unwrap();
    let next = Volume::open(&dest).unwrap();
    assert_eq!(next.head().entries, original.head().entries);
    assert_eq!(next.head().comment.as_deref(), Some(opts.comment));
    assert!(plan_with(&dest, &sync, &opts).is_err());
    let before = plan(&dest, &sync).unwrap();
    let copy = dir.path().join("copy");
    for name in NAMES {
        OpenOptions::new()
            .append(true)
            .open(dest.join(name))
            .unwrap()
            .write_all(&u32::MAX.to_le_bytes())
            .unwrap();
    }
    assert!(apply(&dest, &sync, before["plan_id"].as_str().unwrap(), &copy).is_err());
    assert!(!copy.exists());
    let info = advance(&dest, &sync, &copy);
    assert_eq!(info["generation"], 2);
    for name in NAMES {
        assert_eq!(
            fs::read(dest.join(name)).unwrap(),
            fs::read(copy.join(name)).unwrap()
        );
    }
}

#[test]
fn advisory_changes_are_isolated_and_permanent_locks_survive_reopening() {
    let (dir, src, root) = fixture();
    let mut base = root;
    let original = Volume::open(&base).unwrap().head().entries.clone();
    for (step, kind, bits) in [(0, "lock", 1), (1, "unlock", 0), (2, "permlock", 2)] {
        let copy = dir.path().join(step.to_string());
        let request = change(kind, "", "", None);
        assert!(
            plan_with(
                &base,
                &request,
                &Options {
                    comment: "forbidden",
                    ..Default::default()
                }
            )
            .is_err()
        );
        advance(&base, &request, &copy);
        assert_eq!(
            browse(&copy, None, "", 1).unwrap()["ltfs"]["ltfs.volumeLockState"],
            bits
        );
        assert_eq!(Volume::open(&copy).unwrap().head().entries, original);
        assert!(plan(&copy, &request).is_err());
        assert_eq!(plan(&copy, &append(&src, "later")).is_ok(), bits == 0);
        base = copy;
    }
    assert!(plan(&base, &change("unlock", "", "", None)).is_err());
}

#[test]
fn interrupted_ip_payload_and_delta_streak_recover_only_the_original_pair() {
    let (dir, src, base) = fixture();
    fs::write(src.join("other"), b"new").unwrap();
    let dest = dir.path().join("updated");
    let opts = Options {
        placement: "index",
        incremental_interval: 1,
        ..Default::default()
    };
    let update = append(&src, "week");
    updated(&base, &update, &opts, &dest);
    let load = |root: &Path| NAMES.map(|n| fs::read(root.join(n)).unwrap());
    let old = load(&base);
    let new = load(&dest);
    let mut progress = [old[0].len(), old[1].len()];
    let interrupted = dir.path().join("interrupted");
    fs::create_dir(&interrupted).unwrap();
    let recover = change("recover", "", "", None);
    let mut n = 0;
    // The writer persists IP data, then all DP checkpoints and finally
    // the IP Full. Interrupt inside each frame and at each record boundary.
    for side in [0, 1, 0] {
        while progress[side] < new[side].len() {
            let from = progress[side];
            let length = u32::from_le_bytes(new[side][from..from + 4].try_into().unwrap());
            if side == 0 && progress[1] == old[1].len() && length == 0 {
                break;
            }
            let end = from + records::frame_size(length as u64) as usize;
            for cut in [from + 1, end - 1, end] {
                progress[side] = cut;
                if progress == [new[0].len(), new[1].len()] {
                    continue;
                }
                for i in [0, 1] {
                    fs::write(interrupted.join(NAMES[i]), &new[i][..progress[i]]).unwrap();
                }
                let info = browse(&interrupted, None, "", 1).unwrap();
                assert_eq!(info["generations"], json!([1]));
                assert_eq!(info["consistent"], false);
                assert!(plan_with(&interrupted, &update, &opts).is_err());
                assert!(plan(&interrupted, &change("sync", "", "", None)).is_err());
                let safe = dir.path().join(format!("saved{n}"));
                advance(&interrupted, &recover, &safe);
                assert_eq!(load(&safe), old);
                n += 1;
            }
        }
    }
    assert!(n > 40);
    assert_eq!(progress, [new[0].len(), new[1].len()]);
}

#[test]
fn explicit_sync_read_and_write_use_the_same_reviewed_flush() {
    let (dir, _, root) = fixture();
    assert!(
        Change::from_control("ltfs.commitMessage", None)
            .unwrap()
            .is_none()
    );
    assert!(
        Change::from_control("ltfs.sync.extra", Some(&[]))
            .unwrap()
            .is_none()
    );
    assert!(Change::from_control("ltfs.commitMessage", Some(&[0xff])).is_err());
    let (commit, options) = Change::from_control("ltfs.commitMessage", Some(b"reviewed"))
        .unwrap()
        .unwrap();
    let saved = dir.path().join("commit");
    let report = updated(&root, &commit, &options, &saved);
    assert_eq!(report["generation"], 2);
    let id = plan(&saved, &change("sync", "", "", None)).unwrap()["plan_id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (n, write) in [None, Some(&[][..]), Some(&[0xff, 0][..])]
        .into_iter()
        .enumerate()
    {
        let (sync, options) = Change::from_control("ltfs.sync", write).unwrap().unwrap();
        let copy = dir.path().join(n.to_string());
        assert!(!copy.exists());
        let info = apply_with(&saved, &sync, &options, &id, &copy).unwrap();
        assert_eq!(info["readback_verified"], true);
        assert_eq!(info["generation"], 2);
        for name in NAMES {
            assert_eq!(
                fs::read(saved.join(name)).unwrap(),
                fs::read(copy.join(name)).unwrap()
            );
        }
    }
}

#[test]
fn readback_rejects_a_valid_but_changed_intermediate_index() {
    let (dir, src, base) = fixture();
    let dest = dir.path().join("updated");
    let opts = Options {
        incremental_interval: 1,
        ..Default::default()
    };
    updated(&base, &append(&src, "week"), &opts, &dest);
    let path = dest.join("data.tap");
    let mut dp = Partition::open(&path).unwrap();
    let delta = write_index(&dp.indexes[1]).unwrap();
    let full = write_index(&dp.indexes[2]).unwrap();
    dp.verify_written(std::slice::from_ref(&delta), &full)
        .unwrap();
    drop(dp);
    let mut bytes = fs::read(&path).unwrap();
    let start = bytes.windows(delta.len()).position(|s| s == delta).unwrap();
    let name = b"<name>first</name>";
    let offset = delta.windows(name.len()).position(|s| s == name).unwrap();
    bytes[start + offset + 6] = b'F';
    fs::write(&path, bytes).unwrap();
    let mut reopened = Volume::open(&dest).unwrap();
    assert!(reopened.consistent);
    assert!(reopened.parts[1].verify_written(&[delta], &full).is_err());
}
