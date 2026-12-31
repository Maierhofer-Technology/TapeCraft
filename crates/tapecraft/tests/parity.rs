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
