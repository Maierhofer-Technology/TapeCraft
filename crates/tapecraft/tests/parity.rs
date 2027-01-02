//! Exercise the distributed executable, including its line-delimited transport.
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use tapecraft_core::{self as core, Action};
fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tapecraft"))
}
fn messages(root: &std::path::Path, queries: &[Value]) -> Vec<Value> {
    let mut child = binary()
        .arg("mcp")
        .arg("--automation-read-root")
        .arg(root)
        .arg("--automation-write-root")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut bytes = Vec::new();
    for q in queries {
        writeln!(bytes, "{q}").unwrap();
    }
    let writer = std::thread::spawn(move || input.write_all(&bytes).unwrap());
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}
fn init() -> Value {
    json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"check","version":"1"}}})
}
fn call(id: usize, name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
}

#[test]
fn desktop_registry_cli_and_mcp_agree_on_every_operation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("input");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("payload"), b"synthetic data").unwrap();
    let xml = root.join("export.xml");
    fs::write(
        &xml,
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <ltfsindex version="2.5.0"><generationnumber>5</generationnumber>
        <directory><name>Test</name><contents>
        <file><name>payload</name><length>14</length></file>
        </contents></directory></ltfsindex>"#,
    )
    .unwrap();
    let cli = binary().arg("commands").output().unwrap();
    assert!(cli.status.success());
    let catalog: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(catalog, json!(core::tools()));
    let mut batch = vec![
        init(),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","method":"tools/list","id":1}),
    ];
    let mut expected = Vec::new();
    for (i, spec) in core::COMMANDS.iter().enumerate() {
        let args = |prefix: &str| {
            let archive = root.join(format!("{prefix}-archive"));
            match spec.action {
                Action::Discover | Action::Diagnose => json!({}),
                Action::ReadCartridge | Action::IndexTape => json!({"drive_id":""}),
                Action::WriteTape => {
                    json!({"drive_id":"","source":src,"volume_id":"ARC001","volume_name":"Archive","compression":"off","confirmation":""})
                }
                Action::SearchCatalog => json!({"catalog":root,"query":"","page":1}),
                Action::ExportCatalog => {
                    json!({"catalog":root,"volume_uuid":"invalid","destination":root.join("never")})
                }
                Action::RestoreItem => {
                    json!({"drive_id":"","reference":root.join("ref.tapecraft"),"destination":root.join("never")})
                }
                Action::ReadTape => json!({"drive_id":"","destination":root.join("never")}),
                Action::Compatibility => json!({"drive":7,"medium":"5"}),
                Action::IndexVolume => {
                    json!({"source":src,"destination":root.join(format!("{prefix}-index"))})
                }
                Action::InspectLtfs => json!({"index_file":xml}),
                // Creation assigns a fresh UUID. Exercise real images separately below.
                Action::BrowseLtfs
                | Action::RestoreLtfs
                | Action::RestoreSpannedLtfs
                | Action::CreateLtfs
                | Action::CreateSpannedLtfs
                | Action::PlanLtfs
                | Action::ApplyLtfs => json!({"format":true}),
                Action::CopyFiles => {
                    json!({"source":src,"destination":root.join(format!("{prefix}-copy"))})
                }
                Action::Create => json!({"source":src,"destination":archive}),
                Action::Inspect | Action::Verify => json!({"archive":archive}),
                Action::Restore => {
                    json!({"archive":archive,"destination":root.join(format!("{prefix}-restore"))})
                }
                // Exercise both transports without contacting a release server.
                Action::CheckUpdate => json!({"unexpected":true}),
                Action::InstallUpdate => json!({"version":"1.2.3"}),
            }
        };
        let cli = binary()
            .args(["run", spec.name, &args("cli").to_string()])
            .output()
            .unwrap();
        let rejection = match spec.action {
            Action::BrowseLtfs
            | Action::RestoreLtfs
            | Action::RestoreSpannedLtfs
            | Action::CreateLtfs
            | Action::CreateSpannedLtfs
            | Action::PlanLtfs
            | Action::ApplyLtfs => Some("Expected exactly these fields"),
            Action::ExportCatalog => Some("full LTFS UUID"),
            Action::ReadCartridge
            | Action::IndexTape
            | Action::WriteTape
            | Action::ReadTape
            | Action::RestoreItem => Some("Select a tape drive"),
            Action::CheckUpdate => Some("takes no arguments"),
            Action::InstallUpdate => Some("desktop app"),
            _ => None,
        };
        let stderr = String::from_utf8(cli.stderr).unwrap();
        if let Some(reason) = rejection {
            assert!(!cli.status.success());
            assert!(stderr.contains(reason), "{stderr}");
            expected.push(Err(stderr
                .trim()
                .strip_prefix("TapeCraft: ")
                .unwrap()
                .to_owned()));
        } else {
            assert!(cli.status.success(), "{}: {stderr}", spec.name);
            let data: Value = serde_json::from_slice(&cli.stdout).unwrap();
            assert_eq!(
                String::from_utf8_lossy(&cli.stdout).trim_end(),
                data.to_string()
            );
            assert!(data["summary"].is_string());
            if matches!(
                spec.action,
                Action::InspectLtfs | Action::IndexVolume | Action::CopyFiles
            ) {
                assert_eq!(data["details"]["file_count"], 1);
                assert_eq!(data["details"]["total_bytes"], 14);
                assert_eq!(data["details"]["preview"][0]["path"], "payload");
                assert_eq!(spec.writes(), spec.action != Action::InspectLtfs);
                assert_eq!(
                    data["evidence"],
                    match spec.action {
                        Action::InspectLtfs => "ltfs_index_xml",
                        Action::IndexVolume => "filesystem_catalog",
                        _ => "filesystem_copy",
                    }
                );
            }
            if spec.action == Action::Diagnose {
                assert_eq!(data["evidence"], "adapter_inventory");
                assert_eq!(data["details"]["physical_io"], false);
                assert!(data["details"]["adapters"].is_array());
                assert!(data["details"]["guide"]["driver"].is_string());
                assert_eq!(data["details"]["platform"], std::env::consts::OS);
            }
            expected.push(Ok(data));
        }
        batch.push(call(i + 2, spec.name, args("mcp")));
    }
    let responses = messages(root, &batch);
    assert_eq!(responses.len(), expected.len() + 2);
    assert_eq!(responses[1]["result"]["tools"], catalog);
    for (i, data) in expected.iter().enumerate() {
        let actual = &responses[i + 2];
        assert_eq!(actual["id"], i + 2);
        assert_eq!(actual["result"]["isError"], data.is_err(), "{actual}");
        match data {
            Ok(content) => {
                assert_eq!(&actual["result"]["structuredContent"], content);
                assert_eq!(actual["result"]["content"][0]["text"], content.to_string());
            }
            Err(message) => assert_eq!(actual["result"]["content"][0]["text"], message.as_str()),
        }
    }
    for prefix in ["cli", "mcp"] {
        let index = root.join(format!("{prefix}-index/catalog.json"));
        let saved: Value = serde_json::from_slice(&fs::read(index).unwrap()).unwrap();
        assert_eq!(saved["files"][0], json!({"path":"payload","bytes":14}));
        assert_eq!(
            fs::read(root.join(format!("{prefix}-copy/payload"))).unwrap(),
            b"synthetic data"
        );
        assert_eq!(
            fs::read(root.join(format!("{prefix}-restore/payload"))).unwrap(),
            b"synthetic data"
        );
    }
}

#[test]
fn export_catalog_cli_and_mcp_create_identical_offline_references() {
    use tapecraft_ltfs::{Payload, plan};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("allowed");
    fs::create_dir(&root).unwrap();
    let uuid = "98557ca8-5e1b-46fa-a009-534e02e012d4";
    // An index-only catalog is sufficient. There is no source file or device.
    let layout = plan(
        uuid,
        "2026-03-01T10:30:01.000000000Z",
        &["data".into(), "data/docs".into(), "data/docs/empty".into()],
        &[
            Payload {
                path: "manifest.json".into(),
                bytes: 320,
            },
            Payload {
                path: "data/docs/Note.txt".into(),
                bytes: 14,
            },
            Payload {
                path: "data/zero".into(),
                bytes: 0,
            },
        ],
        false,
        "ARC001",
        "Bücher & Maps",
    )
    .unwrap();
    tapecraft_catalog::save(&root, &layout, None).unwrap();
    let cli_dir = temp.path().join("cli");
    let mcp_dir = root.join("mcp");
    let args = |destination: &std::path::Path| json!({"catalog":root, "volume_uuid":uuid, "destination":destination});
    let cli = binary()
        .args(["run", "export_catalog", &args(&cli_dir).to_string()])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let expected: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(expected["evidence"], "catalog_export");
    assert_eq!(expected["details"]["reference_count"], 5);
    assert_eq!(expected["details"]["directory_count"], 2);
    assert_eq!(expected["details"]["file_count"], 2);
    assert_eq!(expected["details"]["physical_io"], false);
    let replies = messages(&root, &[init(), call(1, "export_catalog", args(&mcp_dir))]);
    assert_eq!(replies[1]["result"]["isError"], false, "{replies:?}");
    assert_eq!(replies[1]["result"]["structuredContent"], expected);
    assert_eq!(
        replies[1]["result"]["content"][0]["text"],
        expected.to_string()
    );
    for (link, path, directory) in [
        ("Restore this folder.tapecraft", "", true),
        ("docs/Restore this folder.tapecraft", "docs", true),
        (
            "docs/empty/Restore this folder.tapecraft",
            "docs/empty",
            true,
        ),
        ("docs/Note.txt.tapecraft", "docs/Note.txt", false),
        ("zero.tapecraft", "zero", false),
    ] {
        let document = mcp_dir.join(link);
        assert_eq!(
            fs::read(cli_dir.join(link)).unwrap(),
            fs::read(&document).unwrap()
        );
        assert_eq!(
            core::reference_info(document.to_str().unwrap()).unwrap(),
            json!({"volume_id":"ARC001", "volume_uuid":uuid, "volume_name":"Bücher & Maps",
                "generation":1, "path":path, "directory":directory})
        );
    }
    for tree in [&cli_dir, &mcp_dir] {
        assert!(!tree.join("docs/Note.txt").exists());
        assert!(!tree.join("zero").exists());
        assert!(!tree.join("manifest.json").exists());
    }
}

#[test]
fn catalog_exports_and_item_references_obey_automation_roots() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("allowed");
    fs::create_dir(&root).unwrap();
    let outside = temp.path().join("outside");
    let destination = root.join("unused");
    let uuid = "98557ca8-5e1b-46fa-a009-534e02e012d4";
    // This must be rejected by the read root before parsing or discovering drives.
    let reference = temp.path().join("outside.tapecraft");
    fs::write(&reference, b"not JSON").unwrap();
    let responses = messages(
        &root,
        &[
            init(),
            call(
                1,
                "export_catalog",
                json!({"catalog":temp.path(), "volume_uuid":uuid, "destination":destination}),
            ),
            call(
                2,
                "export_catalog",
                json!({"catalog":root, "volume_uuid":uuid, "destination":outside}),
            ),
            call(
                3,
                "restore_item",
                json!({"drive_id":"synthetic", "reference":reference, "destination":destination}),
            ),
            call(
                4,
                "restore_item",
                json!({"drive_id":"synthetic", "reference":root.join("../outside.tapecraft"), "destination":destination}),
            ),
        ],
    );
    assert_eq!(responses.len(), 5);
    for (response, reason) in
        responses[1..]
            .iter()
            .zip(["read root", "write root", "read root", "read root"])
    {
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(
            response["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{response}"
        );
    }
    assert!(!outside.exists() && !destination.exists());
}

#[test]
fn volume_commands_enforce_roots_and_refuse_device_instructions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("allowed");
    fs::create_dir(&root).unwrap();
    let outside = temp.path().join("new");
    let xml = root.join("invalid.xml");
    fs::write(&xml, b"<ltfsincrementalindex/>").unwrap();
    let mut batch = vec![
        init(),
        call(
            1,
            "index_volume",
            json!({"source":root, "destination":outside}),
        ),
        call(
            2,
            "copy_files",
            json!({"source":temp.path(), "destination":root.join("copy")}),
        ),
        call(
            3,
            "inspect_ltfs_index",
            json!({"index_file":temp.path().join("file.xml")}),
        ),
        call(4, "inspect_ltfs_index", json!({"index_file":xml})),
        call(
            5,
            "index_volume",
            json!({"source":root, "destination":outside, "format":true}),
        ),
    ];
    #[cfg(unix)]
    {
        let link = root.join("link.xml");
        std::os::unix::fs::symlink(&xml, &link).unwrap();
        batch.push(call(6, "inspect_ltfs_index", json!({"index_file": link})));
    }
    batch.push(call(7, "inspect_ltfs_index", json!({"index_file":root})));
    batch.push(call(
        8,
        "search_catalog",
        json!({"catalog":temp.path(),"query":"","page":1}),
    ));
    batch.push(call(
        9,
        "search_catalog",
        json!({"catalog":root,"query":"","page":0}),
    ));
    let responses = messages(&root, &batch);
    assert_eq!(responses.len(), batch.len());
    for r in &responses[1..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
    for (i, reason) in [
        "write root",
        "read root",
        "read root",
        "Incremental",
        "Expected exactly",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            responses[i + 1]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains(reason)
        );
    }
    assert!(!outside.exists() && !root.join("copy").exists());
}

#[test]
fn diagnosis_rejects_install_and_arbitrary_tool_arguments() {
    let tools = core::tools();
    let tool = tools
        .iter()
        .find(|t| t["name"] == "diagnose_adapters")
        .unwrap();
    assert_eq!(
        tool["annotations"],
        json!({"readOnlyHint":true,"destructiveHint":false,"openWorldHint":false})
    );
    assert_eq!(
        tool["inputSchema"],
        json!({"type":"object","properties":{},"required":[],"additionalProperties":false})
    );
    let dir = tempfile::tempdir().unwrap();
    let args = json!({"install":true,"tool":"unexpected"});
    let cli = binary()
        .args(["run", "diagnose_adapters", &args.to_string()])
        .output()
        .unwrap();
    assert!(!cli.status.success());
    let replies = messages(dir.path(), &[init(), call(1, "diagnose_adapters", args)]);
    assert_eq!(replies[1]["result"]["isError"], true);
    let message = replies[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(message.contains("takes no arguments"));
    assert!(String::from_utf8_lossy(&cli.stderr).contains(message));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn release_catalog_exposes_only_the_version_and_no_approval_argument() {
    let tools = core::tools();
    assert!(
        !tools
            .iter()
            .any(|tool| tool["name"] == "simulate_round_trip")
    );
    for (name, install) in [("check_update", false), ("install_update", true)] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(
            tool["annotations"],
            json!({
                "readOnlyHint": !install,
                "openWorldHint": true,
                "destructiveHint": install
            })
        );
        let schema = &tool["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        if install {
            assert_eq!(schema["properties"]["version"]["type"], "string");
            assert_eq!(schema["required"], json!(["version"]));
        } else {
            assert_eq!(schema["required"], json!([]));
        }
    }
    for args in [
        json!({"version":"1.2.3","approved":true}),
        json!({"version":123}),
    ] {
        assert!(core::execute("install_update", args, &core::Access::local()).is_err());
    }
}
#[test]
fn automation_denies_escape_malformed_input_and_unknown_tools() {
    assert!(!binary().arg("mcp").output().unwrap().status.success());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("allowed");
    fs::create_dir(&root).unwrap();
    let dest = dir.path().join("outside");
    let answers = messages(
        &root,
        &[
            init(),
            call(
                1,
                "create_archive",
                json!({"source":root,"destination":dest}),
            ),
            call(
                2,
                "create_archive",
                json!({"source":dir.path(),"destination":root.join("should-not-exist")}),
            ),
            call(3, "check_media", json!({"drive":6,"medium":"7","file":"x"})),
            call(4, "not_a_tool", json!({})),
            call(5, "check_media", json!({"drive":8,"medium":"M8"})),
        ],
    );
    for response in &answers[1..4] {
        assert_eq!(response["result"]["isError"], true);
    }
    assert!(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("write root")
    );
    assert!(
        answers[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("read root")
    );
    assert!(!dest.exists());
    assert_eq!(answers[4]["error"]["code"], -32602);
    assert_eq!(
        answers[5]["result"]["structuredContent"]["details"]["write"],
        true
    );
}

mod ltfs_files {
    use super::*;
    use std::path::Path;

    // An MCP call gets a fresh process. A plan must be usable across transports
    // without hidden session state, and independent of the output directory.
    fn invoke(mcp_root: Option<&Path>, name: &str, args: Value) -> Value {
        let response: Value = if let Some(root) = mcp_root {
            let replies = messages(root, &[init(), call(1, name, args)]);
            assert_eq!(replies.len(), 2);
            let result = &replies[1]["result"];
            assert_eq!(result["isError"], false, "{name}: {result}");
            assert_eq!(
                result["content"][0]["text"],
                result["structuredContent"].to_string()
            );
            result["structuredContent"].clone()
        } else {
            let cli = binary()
                .args(["run", name, &args.to_string()])
                .output()
                .unwrap();
            assert!(
                cli.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&cli.stderr)
            );
            serde_json::from_slice(&cli.stdout).unwrap()
        };
        assert_eq!(
            response["details"]["physical_io"], false,
            "{name}: {response}"
        );
        assert_eq!(
            response["evidence"],
            match name {
                "browse_ltfs" => "ltfs_image",
                "create_ltfs" => "ltfs_create",
                "restore_ltfs" => "ltfs_restore",
                "restore_spanned_ltfs" => "ltfs_spanned_restore",
                "create_spanned_ltfs" => "ltfs_spanned_create",
                "plan_ltfs" => "ltfs_plan",
                "apply_ltfs" => "ltfs_apply",
                _ => panic!("Unexpected LTFS image command {name}"),
            }
        );
        response
    }

    fn browse(image: &Path, generation: &str) -> Value {
        json!({"image":image,"generation":generation,"query":"","page":1})
    }

    fn restore(image: &Path, generation: &str, destination: &Path) -> Value {
        json!({"image":image,"generation":generation,"item_path":"","destination":destination})
    }

    fn create(source: &Path, destination: &Path) -> Value {
        json!({"source":source,"destination":destination,"volume_id":"ARC001","volume_name":"Weekly archive"})
    }

    fn append(image: &Path, source: &Path) -> Value {
        json!({"image":image,"source":source,"change":"append","item_path":"week-02","new_path":""})
    }

    fn no_paths(image: &Path, change: &str) -> Value {
        json!({"image":image,"source":"","change":change,"item_path":"","new_path":""})
    }

    fn split_file(source: &Path, destination: &Path) -> Value {
        let mut args = create(source, destination);
        args["item_path"] = json!(ITEM);
        args["segment_bytes"] = json!(2);
        args
    }

    fn rejected(root: &Path, tool: &str, args: Value) {
        let cli = binary()
            .args(["run", tool, &args.to_string()])
            .output()
            .unwrap();
        assert!(!cli.status.success(), "{tool}: {args}");
        let replies = messages(root, &[init(), call(1, tool, args)]);
        let error = &replies[1]["result"];
        assert_eq!(error["isError"], true, "{error}");
        let reason = error["content"][0]["text"].as_str().unwrap();
        let stderr = String::from_utf8_lossy(&cli.stderr);
        assert!(
            !reason.is_empty() && stderr.contains(reason),
            "{tool}: {stderr} vs {reason}"
        );
    }

    // Independent SIMH framing for small synthetic partitions. A file mark
    // is a single zero word. Odd records have one pad byte before the trailer.
    fn record(tape: &mut Vec<u8>, bytes: &[u8]) {
        let word = (bytes.len() as u32).to_le_bytes();
        tape.extend(word);
        if !bytes.is_empty() {
            tape.extend(bytes);
            if bytes.len() % 2 == 1 {
                tape.push(0);
            }
            tape.extend(word);
        }
    }

    const ITEM: &str = "docs/letter.txt";

    fn spanned_pair(set: &Path, corrupt: bool) {
        use tapecraft_ltfs::{
            Payload, plan,
            standard::{Entry, Xattr, parse_index, write_index},
        };

        // Reverse directory order to ensure ordering comes from the index.
        // The hashes are fixed answers for "a" and "bc", irrespective of
        // any corruption injected into the second data partition.
        for (n, folder, offset, data, hash) in [
            (
                1,
                "z",
                b'0',
                b"a".as_slice(),
                "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb",
            ),
            (
                2,
                "a",
                b'1',
                if corrupt { b"bx" } else { b"bc" },
                "1e0bbd6c686ba050b8eb03ffeedc64fdc9d80947fce821abbe5d6dc8d252c5ac",
            ),
        ] {
            let dir = set.join(folder);
            fs::create_dir_all(&dir).unwrap();
            let segment = format!("{ITEM}-LTFSseg{n}");
            let image = plan(
                &format!("c600a783-0516-4f2e-916b-057689bf99e{n}"),
                "2024-02-29T13:14:15.123456789Z",
                &["docs".into()],
                &[Payload {
                    path: segment.clone(),
                    bytes: data.len() as u64,
                }],
                false,
                &format!("ARC00{n}"),
                "Spanned archive",
            )
            .unwrap();
            for (file, label, xml) in [
                ("index.tap", image.label_a, image.index_a),
                ("data.tap", image.label_b, image.index_b),
            ] {
                let mut index = parse_index(&xml).unwrap();
                let entry = index
                    .entries
                    .iter_mut()
                    .find(|e| e.path == segment)
                    .unwrap();
                entry.xattrs = vec![
                    Xattr {
                        key: "ltfs.spannedFileOffset".into(),
                        value: vec![offset],
                        binary: false,
                    },
                    Xattr {
                        key: "ltfs.hash.sha256sum".into(),
                        value: hash.as_bytes().to_vec(),
                        binary: false,
                    },
                ];
                let other = 3 - n;
                let path = format!("{ITEM}-LTFSseg{other}");
                let target = format!("/ARC00{other}/{path}");
                index.highest_uid += 1;
                index.entries.push(Entry {
                    path,
                    uid: index.highest_uid,
                    length: target.len() as u64,
                    symlink: Some(target),
                    ..Entry::default()
                });
                let mut tape = Vec::new();
                record(&mut tape, &image.vol1);
                record(&mut tape, &[]);
                record(&mut tape, &label);
                record(&mut tape, &[]);
                if file == "data.tap" {
                    record(&mut tape, data);
                }
                record(&mut tape, &[]);
                record(&mut tape, &write_index(&index).unwrap());
                record(&mut tape, &[]);
                fs::write(dir.join(file), tape).unwrap();
            }
        }
    }

    #[test]
    fn cli_and_mcp_restore_the_same_verified_spanned_file_and_refuse_corruption() {
        const TOOL: &str = "restore_spanned_ltfs";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let set = root.join("set");
        spanned_pair(&set, false);
        let request = |name| json!({"image":set,"item_path":ITEM,"destination":root.join(name)});
        let cli = invoke(None, TOOL, request("cli"));
        let mcp = invoke(Some(root), TOOL, request("mcp"));
        assert_eq!(cli, mcp);
        let info = &cli["details"];
        assert!(info["media_pool_uuid"].is_null());
        assert_eq!(info["segment_count"], 2);
        assert_eq!(info["volume_count"], 2);
        assert_eq!(info["restored_bytes"], 3);
        assert_eq!(info["restored_files"], 1);
        assert_eq!(info["verified_index_hashes"], 2);
        assert_eq!(info["readback_verified"], true);
        assert_eq!(
            info["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(info["warning"].as_str().is_some_and(|s| !s.is_empty()));
        for name in ["cli", "mcp"] {
            let destination = root.join(name);
            assert_eq!(fs::read(destination.join("letter.txt")).unwrap(), b"abc");
            assert_eq!(fs::read_dir(destination).unwrap().count(), 1);
        }
        spanned_pair(&set, true);
        let args = request("never");
        let cli = binary()
            .args(["run", TOOL, &args.to_string()])
            .output()
            .unwrap();
        assert!(!cli.status.success() && !root.join("never").exists());
        let replies = messages(root, &[init(), call(1, TOOL, args)]);
        let reply = &replies[1]["result"];
        assert_eq!(reply["isError"], true, "{reply}");
        let reason = reply["content"][0]["text"].as_str().unwrap();
        assert!(
            reason.contains("SHA-256") && reason.contains("LTFSseg2"),
            "{reason}"
        );
        assert!(String::from_utf8_lossy(&cli.stderr).contains(reason));
        assert!(!root.join("never").exists());
    }

    #[test]
    fn spanned_creation_reassembles_across_transports_and_checks_series_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("original.txt");
        fs::write(&source, b"abcde").unwrap();
        let tool = "create_spanned_ltfs";
        for (writer, reader, version) in [(None, Some(root), "2.4.0"), (Some(root), None, "2.5.0")]
        {
            let set = root.join(version);
            let mut args = split_file(&source, &set);
            if writer.is_some() {
                args["xml_version"] = json!(version);
            }
            let created = invoke(writer, tool, args.clone());
            let info = &created["details"];
            assert_eq!(info["xml_version"], version);
            assert_eq!(info["written_bytes"], 5);
            assert_eq!(info["segment_count"], 3);
            assert_eq!(info["verified_index_hashes"], 3);
            assert_eq!(info["readback_verified"], true);
            assert_eq!(info["media_pool_uuid"].as_str().unwrap().len(), 36);
            for (i, id) in ["ARC001", "ARC002", "ARC003"].into_iter().enumerate() {
                let part = &info["segments"][i];
                assert_eq!(part["volume_id"], id);
                assert_eq!(part["offset"], 2 * i);
                let current = invoke(reader, "browse_ltfs", browse(&set.join(id), ""));
                assert_eq!(current["details"]["volume_uuid"], part["uuid"]);
                assert_eq!(current["details"]["version"], version);
                assert_eq!(
                    current["details"]["ltfs"]["ltfs.mediaPool.uuid"],
                    info["media_pool_uuid"]
                );
            }
            rejected(root, tool, args);
            let dest = root.join(format!("out-{version}"));
            let restored = invoke(
                reader,
                "restore_spanned_ltfs",
                json!({"image":set,"item_path":ITEM,"destination":dest}),
            );
            assert_eq!(restored["details"]["sha256"], info["sha256"]);
            assert_eq!(
                restored["details"]["media_pool_uuid"],
                info["media_pool_uuid"]
            );
            assert_eq!(fs::read(dest.join("letter.txt")).unwrap(), b"abcde");
        }
        let never = root.join("never");
        for (key, bad) in [
            ("volume_id", json!("ARC998")),
            ("volume_id", json!("ARCXYZ")),
            ("item_path", json!("../bad")),
            ("item_path", json!("letter-LTFSseg1")),
            ("source", json!(root.join("2.4.0"))),
            ("segment_bytes", json!(0)),
            ("segment_bytes", json!("2")),
            ("segment_bytes", json!(10)),
            ("xml_version", json!("2.5.1")),
        ] {
            let mut args = split_file(&source, &never);
            args[key] = bad;
            rejected(root, tool, args);
            assert!(!never.exists());
        }
    }

    #[test]
    fn cli_and_mcp_share_optional_create_xml_versions_and_reject_invalid_values() {
        const TOOL: &str = "create_ltfs";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = root.join("tree");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("payload"), b"LTFS XML").unwrap();

        let cli = binary().arg("commands").output().unwrap();
        assert!(cli.status.success());
        let catalog: Value = serde_json::from_slice(&cli.stdout).unwrap();
        let replies = messages(
            root,
            &[
                init(),
                json!({"jsonrpc":"2.0","method":"tools/list","id":1}),
            ],
        );
        assert_eq!(catalog, replies[1]["result"]["tools"]);
        for tool in catalog.as_array().unwrap() {
            let schema = &tool["inputSchema"];
            if matches!(tool["name"].as_str(), Some("plan_ltfs" | "apply_ltfs")) {
                let fields = &schema["properties"];
                for (key, default) in [
                    ("comment", json!("")),
                    ("placement", json!("data")),
                    ("incremental_interval", json!(0)),
                ] {
                    assert_eq!(fields[key]["default"], default);
                    assert!(!schema["required"].as_array().unwrap().contains(&json!(key)));
                }
                assert_eq!(fields["incremental_interval"]["maximum"], 32);
                assert_eq!(fields["placement"]["enum"], json!(["data", "index"]));
                assert_eq!(fields["comment"]["maxLength"], 65_536);
                for action in ["commit", "sync", "lock", "unlock", "permlock"] {
                    assert!(
                        fields["change"]["enum"]
                            .as_array()
                            .unwrap()
                            .contains(&json!(action))
                    );
                }
            }
            let field = schema["properties"].get("xml_version");
            if tool["name"] == TOOL || tool["name"] == "create_spanned_ltfs" {
                let field = field.unwrap();
                assert_eq!(field["type"], "string");
                assert_eq!(field["default"], "2.4.0");
                assert_eq!(field["enum"], json!(["2.4.0", "2.5.0"]));
                assert_eq!(
                    schema["required"],
                    if tool["name"] == TOOL {
                        json!(["source", "volume_id", "volume_name", "destination"])
                    } else {
                        json!([
                            "source",
                            "item_path",
                            "volume_id",
                            "volume_name",
                            "segment_bytes",
                            "destination"
                        ])
                    }
                );
            } else {
                assert!(field.is_none());
            }
        }

        for (prefix, client) in [("cli", None), ("mcp", Some(root))] {
            for requested in [None, Some("2.4.0"), Some("2.5.0")] {
                let image = root.join(format!("{prefix}-{}", requested.unwrap_or("default")));
                let mut args = create(&src, &image);
                if let Some(v) = requested {
                    args["xml_version"] = json!(v);
                }
                let expected = requested.unwrap_or("2.4.0");
                let output = invoke(client, TOOL, args);
                assert_eq!(output["details"]["version"], expected);
                let view = invoke(client, "browse_ltfs", browse(&image, "1"));
                assert_eq!(view["details"]["ltfs"]["ltfs.labelVersion"], expected);
                assert_eq!(view["details"]["ltfs"]["ltfs.indexVersion"], expected);
            }
        }
        let dest = root.join("never");
        for invalid in [
            json!(""),
            json!("2.3.0"),
            json!("2.5.1"),
            json!(2.4),
            Value::Null,
        ] {
            let mut args = create(&src, &dest);
            args["xml_version"] = invalid;
            rejected(root, TOOL, args);
            assert!(!dest.exists());
        }
    }

    #[test]
    fn cli_and_mcp_create_browse_plan_copy_and_restore_by_generation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let initial = root.join("first");
        let weekly = root.join("weekly");
        fs::create_dir(&initial).unwrap();
        fs::create_dir(&weekly).unwrap();
        fs::write(initial.join("report.txt"), b"first week").unwrap();
        fs::write(weekly.join("report.txt"), b"second week").unwrap();
        let original = root.join("cli-image");
        let alternate = root.join("mcp-image");
        let clients = [("cli", None), ("mcp", Some(root))];
        for ((_, client), image) in clients.into_iter().zip([&original, &alternate]) {
            let created = invoke(client, "create_ltfs", create(&initial, image));
            for name in ["index.tap", "data.tap"] {
                assert!(image.join(name).is_file());
            }
            let listing = invoke(None, "browse_ltfs", browse(image, ""));
            assert_eq!(
                listing,
                invoke(Some(root), "browse_ltfs", browse(image, "1"))
            );
            let info = &listing["details"];
            assert_eq!(info["volume_uuid"], created["details"]["volume_uuid"]);
            assert_eq!(info["volume_id"], "ARC001");
            assert_eq!(info["volume_name"], "Weekly archive");
            assert_eq!(info["generation"], 1);
            assert_eq!(info["preview"][0]["path"], "report.txt");
            assert_eq!(info["consistent"], true);
        }
        let bytes = || ["index.tap", "data.tap"].map(|name| fs::read(original.join(name)).unwrap());
        let before = bytes();
        let change = append(&original, &weekly);
        let planned = invoke(None, "plan_ltfs", change.clone());
        assert_eq!(planned, invoke(Some(root), "plan_ltfs", change.clone()));
        let plan_id = planned["details"]["plan_id"].as_str().unwrap();
        assert_eq!(plan_id.len(), 64);
        assert_eq!(planned["details"]["previous_generation"], 1);
        assert_eq!(planned["details"]["added_bytes"], b"second week".len());
        assert_eq!(bytes(), before);
        for (prefix, client) in clients {
            let copy = root.join(format!("{prefix}-copy"));
            let mut request = change.clone();
            request["destination"] = json!(copy);
            request["plan_id"] = json!(plan_id);
            let applied = invoke(client, "apply_ltfs", request);
            assert_eq!(applied["details"]["generation"], 2);
            let listing = invoke(client, "browse_ltfs", browse(&copy, ""));
            let info = &listing["details"];
            for key in ["generation", "file_count", "directory_count", "total_bytes"] {
                assert_eq!(
                    planned["details"][key], info[key],
                    "The reviewed {key} must describe the new generation"
                );
            }
            assert_eq!(info["generation"], 2);
            assert_eq!(info["volume_uuid"], applied["details"]["volume_uuid"]);
            assert_eq!(info["file_count"], 2);
            let history = info["generations"].as_array().unwrap();
            assert_eq!(history.len(), 2);
            assert!(history.contains(&json!(1)) && history.contains(&json!(2)));
            for generation in ["1", "2"] {
                let output = root.join(format!("{prefix}-generation-{generation}"));
                let restored = invoke(client, "restore_ltfs", restore(&copy, generation, &output));
                assert_eq!(
                    restored["details"]["generation"],
                    generation.parse::<u64>().unwrap()
                );
                assert_eq!(fs::read(output.join("report.txt")).unwrap(), b"first week");
                if generation == "1" {
                    assert!(!output.join("week-02").exists());
                } else {
                    assert_eq!(
                        fs::read(output.join("week-02/report.txt")).unwrap(),
                        b"second week"
                    );
                }
            }
        }
        assert_eq!(
            bytes(),
            before,
            "Updating a copy modified the input partitions"
        );
    }

    #[test]
    fn advanced_append_reviews_options_and_restores_incremental_and_full_indexes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let original = root.join("original");
        let weekly = root.join("weekly");
        fs::create_dir(&weekly).unwrap();
        fs::write(weekly.join("a"), b"a").unwrap();
        fs::write(weekly.join("b"), b"b").unwrap();
        let mut create_request = create(&weekly, &original);
        create_request["xml_version"] = json!("2.5.0");
        invoke(None, "create_ltfs", create_request);
        let mut args = append(&original, &weekly);
        args["comment"] = json!("January · 2");
        args["placement"] = json!("index");
        args["incremental_interval"] = json!(1);
        let plan = invoke(None, "plan_ltfs", args.clone());
        assert_eq!(plan, invoke(Some(root), "plan_ltfs", args.clone()));
        assert_eq!(plan["details"]["incremental_count"], 2);
        assert_eq!(plan["details"]["generation"], 5);
        let copy = root.join("copy");
        args["destination"] = json!(copy);
        args["plan_id"] = plan["details"]["plan_id"].clone();
        for (field, value) in [
            ("comment", json!("January · 3")),
            ("placement", json!("data")),
            ("incremental_interval", json!(2)),
        ] {
            let mut altered = args.clone();
            altered[field] = value;
            rejected(root, "apply_ltfs", altered);
            assert!(!copy.exists());
        }
        let applied = invoke(Some(root), "apply_ltfs", args.clone());
        for key in ["placement", "comment", "incremental_interval"] {
            assert_eq!(applied["details"][key], args[key]);
            assert_eq!(plan["details"][key], args[key]);
        }
        let latest = invoke(None, "browse_ltfs", browse(&copy, ""));
        let info = &latest["details"];
        assert_eq!(info["ltfs"]["ltfs.commitMessage"], args["comment"]);
        assert_eq!(info["generations"], json!([1, 2, 3, 4, 5]));
        let rows = info["preview"].as_array().unwrap();
        for item in ["week-02/a", "week-02/b"] {
            let row = rows.iter().find(|row| row["path"] == item).unwrap();
            assert_eq!(row["ltfs"]["ltfs.partition"], info["index_partition"]);
        }
        for (generation, kind, expected) in [
            ("2", "Incr", 1),
            ("3", "Full", 1),
            ("4", "Incr", 2),
            ("5", "Full", 2),
        ] {
            let view = invoke(Some(root), "browse_ltfs", browse(&copy, generation));
            assert_eq!(view["details"]["ltfs"]["ltfs.indexType"], kind);
            let dest = root.join(generation);
            invoke(None, "restore_ltfs", restore(&copy, generation, &dest));
            assert_eq!(
                fs::read_dir(dest.join("week-02")).unwrap().count(),
                expected
            );
        }
    }

    #[test]
    fn mcp_commit_limit_counts_utf8_bytes_and_rejects_malformed_requests() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("tree");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("sample"), b"sample").unwrap();
        let image = root.join("original");
        invoke(None, "create_ltfs", create(&source, &image));
        // Avoid platform-specific limits on the length of a CLI argument.
        let mut request = no_paths(&image, "commit");
        request["comment"] = json!("é".repeat(32_768));
        let plan = invoke(Some(root), "plan_ltfs", request.clone());
        assert_eq!(plan["details"]["comment"], request["comment"]);
        request["comment"] = json!("é".repeat(32_769));
        let replies = messages(root, &[init(), call(1, "plan_ltfs", request)]);
        assert_eq!(replies[1]["result"]["isError"], true);
        for (field, bad) in [
            ("comment", json!("  ")),
            ("comment", json!("invalid\rbreak")),
            ("comment", json!(false)),
            ("new_path", json!("rename")),
            ("source", json!(source)),
            ("placement", json!("index")),
            ("incremental_interval", json!(1)),
        ] {
            let mut request = no_paths(&image, "commit");
            request["comment"] = json!("Comment");
            request[field] = bad;
            rejected(root, "plan_ltfs", request);
        }
    }

    #[test]
    fn comment_sync_and_lock_copy_transitions_leave_the_original_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("tree");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("sample"), b"sample").unwrap();
        let original = root.join("original");
        invoke(None, "create_ltfs", create(&source, &original));
        let bytes = |dir: &Path| ["index.tap", "data.tap"].map(|p| fs::read(dir.join(p)).unwrap());
        let before = bytes(&original);
        for (field, value) in [
            ("placement", json!("unknown")),
            ("comment", Value::Null),
            ("incremental_interval", json!(1)),
            ("incremental_interval", json!(33)),
            ("incremental_interval", json!(-1)),
            ("incremental_interval", json!("1")),
        ] {
            let mut args = append(&original, &source);
            args[field] = value;
            rejected(root, "plan_ltfs", args);
        }
        rejected(root, "plan_ltfs", no_paths(&original, "commit"));
        let mut current = original.clone();
        for (operation, generation, state) in [
            ("commit", 2, "unlocked"),
            ("sync", 2, "unlocked"),
            ("lock", 3, "locked"),
            ("unlock", 4, "unlocked"),
            ("permlock", 5, "permlocked"),
        ] {
            let mut request = no_paths(&current, operation);
            request["comment"] = json!("Review ✓");
            if operation != "commit" {
                rejected(root, "plan_ltfs", request.clone());
                request = no_paths(&current, operation);
            }
            let mut bad = request.clone();
            bad["item_path"] = json!("sample");
            rejected(root, "plan_ltfs", bad);
            let preview = invoke(Some(root), "plan_ltfs", request.clone());
            assert_eq!(preview, invoke(None, "plan_ltfs", request.clone()));
            let dest = root.join(operation);
            request["destination"] = json!(dest);
            request["plan_id"] = preview["details"]["plan_id"].clone();
            let result = invoke(None, "apply_ltfs", request);
            assert_eq!(result["details"]["readback_verified"], true);
            let listing = invoke(Some(root), "browse_ltfs", browse(&dest, ""));
            for entry in [&preview, &result, &listing] {
                assert_eq!(entry["details"]["generation"], generation);
                assert_eq!(entry["details"]["lock_state"], state);
                assert_eq!(entry["details"]["locked"], state != "unlocked");
            }
            if generation == 2 {
                assert_eq!(listing["details"]["ltfs"]["ltfs.commitMessage"], "Review ✓");
            }
            if operation == "sync" {
                assert_eq!(bytes(&current), bytes(&dest));
            }
            if state != "unlocked" {
                rejected(root, "plan_ltfs", append(&dest, &source));
            }
            current = dest;
        }
        rejected(root, "plan_ltfs", no_paths(&current, "unlock"));
        assert_eq!(bytes(&original), before);
    }

    #[test]
    fn file_edits_keep_earlier_selections_restorable_under_their_original_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("tree");
        fs::create_dir_all(source.join("docs")).unwrap();
        fs::write(source.join("kept"), b"keep me").unwrap();
        let payload = root.join("input.txt");
        let mut image = root.join("original");
        invoke(Some(root), "create_ltfs", create(&source, &image));
        for (kind, item, new_path, input) in [
            ("add", "docs/note", "", "draft"),
            ("rename", "docs/note", "docs/letter", ""),
            ("replace", "docs/letter", "", "final"),
            ("delete", "docs/letter", "", ""),
        ] {
            let file = if input.is_empty() {
                json!("")
            } else {
                fs::write(&payload, input).unwrap();
                json!(payload)
            };
            let mut args = json!({
                "image":image,"change":kind,"source":file,"item_path":item,"new_path":new_path
            });
            let plan = invoke(Some(root), "plan_ltfs", args.clone());
            image = root.join(kind);
            args["destination"] = json!(image);
            args["plan_id"] = plan["details"]["plan_id"].clone();
            invoke(None, "apply_ltfs", args);
        }
        let latest = invoke(Some(root), "browse_ltfs", browse(&image, ""));
        assert_eq!(latest["details"]["generation"], 5);
        assert_eq!(latest["details"]["file_count"], 1);
        for (generation, item, relative, contents) in [
            ("2", "docs/note", "note", "draft"),
            ("3", "docs/letter", "letter", "draft"),
            ("4", "docs", "docs/letter", "final"),
        ] {
            let folder = root.join(format!("restored-{generation}"));
            let mut request = restore(&image, generation, &folder);
            request["item_path"] = json!(item);
            invoke(Some(root), "restore_ltfs", request);
            assert_eq!(fs::read_to_string(folder.join(relative)).unwrap(), contents);
            assert!(!folder.join("kept").exists());
        }
    }

    #[test]
    fn image_source_and_destination_must_stay_inside_automation_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("allowed");
        fs::create_dir(&root).unwrap();
        let source = root.join("files");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("sample"), b"sample").unwrap();
        let image = root.join("image");
        invoke(None, "create_ltfs", create(&source, &image));
        let outside = dir.path().join("outside");
        let allowed = root.join("unused");
        let mut apply = append(&image, &source);
        let plan = invoke(None, "plan_ltfs", apply.clone());
        apply["plan_id"] = plan["details"]["plan_id"].clone();
        apply["destination"] = json!(outside);
        let replies = messages(
            &root,
            &[
                init(),
                call(1, "browse_ltfs", browse(dir.path(), "")),
                call(2, "create_ltfs", create(dir.path(), &allowed)),
                call(3, "restore_ltfs", restore(&image, "", &outside)),
                call(4, "plan_ltfs", append(&image, dir.path())),
                call(5, "apply_ltfs", apply),
                call(
                    6,
                    "plan_ltfs",
                    json!({
                        "image":image,"source":dir.path().join("private.txt"),"change":"add",
                        "item_path":"file.txt","new_path":""
                    }),
                ),
                call(
                    7,
                    "restore_spanned_ltfs",
                    json!({
                        "image":dir.path(), "item_path":ITEM, "destination":allowed
                    }),
                ),
                call(
                    8,
                    "restore_spanned_ltfs",
                    json!({
                        "image":image, "item_path":ITEM, "destination":outside
                    }),
                ),
                call(
                    9,
                    "create_spanned_ltfs",
                    split_file(&dir.path().join("private.txt"), &allowed),
                ),
                call(
                    10,
                    "create_spanned_ltfs",
                    split_file(&source.join("sample"), &outside),
                ),
            ],
        );
        assert_eq!(replies.len(), 11);
        for (reply, reason) in replies[1..].iter().zip([
            "read root",
            "read root",
            "write root",
            "read root",
            "write root",
            "read root",
            "read root",
            "write root",
            "read root",
            "write root",
        ]) {
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            assert!(
                reply["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains(reason),
                "{reply}"
            );
        }
        assert!(!outside.exists() && !allowed.exists());
    }

    #[test]
    fn recovery_requires_a_reviewed_plan_for_the_exact_interrupted_copy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("tree");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("test"), b"sample").unwrap();
        let pair = root.join("pair");
        invoke(None, "create_ltfs", create(&source, &pair));
        let path = pair.join("data.tap");
        let original = fs::read(&path).unwrap();
        let mut interrupted = original.clone();
        interrupted.extend_from_slice(&[0, 0, 0, 0, 0x11]);
        fs::write(&path, &interrupted).unwrap();
        let mut request =
            json!({"image":pair,"change":"recover","source":"","item_path":"","new_path":""});
        let preview = invoke(Some(root), "plan_ltfs", request.clone());
        assert_eq!(preview, invoke(None, "plan_ltfs", request.clone()));
        assert_eq!(preview["details"]["excluded_bytes"], 5);
        assert_eq!(preview["details"]["consistent"], false);
        request["plan_id"] = preview["details"]["plan_id"].clone();
        let dest = root.join("verified");
        request["destination"] = json!(dest);
        *interrupted.last_mut().unwrap() ^= 1;
        fs::write(&path, &interrupted).unwrap();
        assert!(
            !binary()
                .args(["run", "apply_ltfs", &request.to_string()])
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!dest.exists());
        *interrupted.last_mut().unwrap() ^= 1;
        fs::write(&path, &interrupted).unwrap();
        let report = invoke(Some(root), "apply_ltfs", request);
        assert_eq!(report["details"]["generation"], 1);
        assert_eq!(report["details"]["consistent"], true);
        assert_eq!(fs::read(dest.join("data.tap")).unwrap(), original);
        assert_eq!(fs::read(path).unwrap(), interrupted);
    }

    #[test]
    fn both_transports_refuse_a_plan_after_an_equal_length_source_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = root.join("source");
        fs::create_dir(&source).unwrap();
        let file = source.join("report.txt");
        fs::write(&file, b"before").unwrap();
        let image = root.join("original");
        invoke(None, "create_ltfs", create(&source, &image));
        let mut request = append(&image, &source);
        let plan = invoke(Some(root), "plan_ltfs", request.clone());
        let output = root.join("never");
        request["plan_id"] = plan["details"]["plan_id"].clone();
        request["destination"] = json!(output);
        fs::write(&file, b"abcdef").unwrap();
        let cli = binary()
            .args(["run", "apply_ltfs", &request.to_string()])
            .output()
            .unwrap();
        assert!(!cli.status.success() && !output.exists());
        let stderr = String::from_utf8(cli.stderr).unwrap();
        let replies = messages(root, &[init(), call(1, "apply_ltfs", request)]);
        let reply = &replies[1]["result"];
        assert_eq!(reply["isError"], true, "{reply}");
        let reason = reply["content"][0]["text"].as_str().unwrap();
        assert!(
            !reason.is_empty() && stderr.contains(reason),
            "{stderr} vs {reply}"
        );
        assert!(!output.exists());
    }
}

#[test]
fn label_full_and_incremental_previews_are_distinct_in_both_transports() {
    use tapecraft_ltfs::{
        plan,
        standard::{parse_index, parse_label, write_index, write_label},
    };
    let dir = tempfile::tempdir().unwrap();
    let xml = dir.path().join("metadata.xml");
    let pair = plan(
        "ac808bf1-86a8-4865-8a8e-6da698f8597d",
        "2026-01-02T03:04:05.000000000Z",
        &[],
        &[],
        false,
        "LAB001",
        "Lab",
    )
    .unwrap();
    let mut delta = parse_index(&pair.index_b).unwrap();
    delta.generation = 3;
    delta.incremental = true;
    delta.allow_policy_update = None;
    delta.previous = Some(delta.location);
    delta.location.block += 3;
    let mut label = parse_label(&pair.label_a).unwrap();
    let mut full = parse_index(&pair.index_a).unwrap();
    full.comment = Some("Reviewed".into());
    let mut documents = Vec::new();
    for version in ["2.2.0", "2.3.0", "2.4.0", "2.5.0"] {
        label.version = version.into();
        full.version = version.into();
        full.locked = version != "2.2.0";
        full.permanently_locked = version == "2.5.0";
        documents.push((
            version,
            "ltfs_label_xml",
            false,
            write_label(&label).unwrap(),
        ));
        documents.push((
            version,
            "ltfs_index_xml",
            false,
            write_index(&full).unwrap(),
        ));
    }
    documents.push((
        "2.5.0",
        "ltfs_index_xml",
        true,
        write_index(&delta).unwrap(),
    ));
    for (version, evidence, incremental, document) in documents {
        fs::write(&xml, document).unwrap();
        let args = json!({"index_file":xml});
        let cli = binary()
            .args(["run", "inspect_ltfs_index", &args.to_string()])
            .output()
            .unwrap();
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        let reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
        let answers = messages(dir.path(), &[init(), call(1, "inspect_ltfs_index", args)]);
        assert_eq!(answers[1]["result"]["structuredContent"], reply);
        assert_eq!(reply["details"]["volume_uuid"], delta.uuid);
        assert_eq!(reply["details"]["physical_io"], false);
        assert_eq!(reply["details"]["version"], version);
        assert_eq!(reply["evidence"], evidence);
        if evidence == "ltfs_index_xml" {
            assert_eq!(reply["details"]["incremental"], incremental);
            assert_eq!(reply["details"]["total_bytes"].is_null(), incremental);
            if !incremental {
                assert_eq!(reply["details"]["comment"], "Reviewed");
                let expected = match version {
                    "2.2.0" => "unlocked",
                    "2.5.0" => "permlocked",
                    _ => "locked",
                };
                assert_eq!(reply["details"]["lock_state"], expected);
            }
        }
    }
}
