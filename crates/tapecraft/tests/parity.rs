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
                Action::Discover | Action::Simulate => json!({}),
                Action::Compatibility => json!({"drive":7,"medium":"5"}),
                Action::Create => json!({"source":src,"destination":archive}),
                Action::Inspect | Action::Verify => json!({"archive":archive}),
                Action::Restore => {
                    json!({"archive":archive,"destination":root.join(format!("{prefix}-restore"))})
                }
            }
        };
        let cli = binary()
            .args(["run", spec.name, &args("cli").to_string()])
            .output()
            .unwrap();
        assert!(
            cli.status.success(),
            "{}: {}",
            spec.name,
            String::from_utf8_lossy(&cli.stderr)
        );
        let data: Value = serde_json::from_slice(&cli.stdout).unwrap();
        assert!(data["summary"].is_string());
        expected.push(data);
        batch.push(call(i + 2, spec.name, args("mcp")));
    }
    let responses = messages(root, &batch);
    assert_eq!(responses.len(), expected.len() + 2);
    assert_eq!(responses[1]["result"]["tools"], catalog);
    for (i, data) in expected.iter().enumerate() {
        let actual = &responses[i + 2];
        assert_eq!(actual["id"], i + 2);
        assert_eq!(actual["result"]["isError"], false, "{actual}");
        assert_eq!(actual["result"]["structuredContent"], *data);
    }
    for prefix in ["cli", "mcp"] {
        assert_eq!(
            fs::read(root.join(format!("{prefix}-restore/payload"))).unwrap(),
            b"synthetic data"
        );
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
