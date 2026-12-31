//! Local MCP stdio transport. No network listener and no UI dependency.
//! Protocol reference https://modelcontextprotocol.io/specification/2025-11-25
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};
use tapecraft_core::{self as core, Access};

const LIMIT: usize = 1024 * 1024;
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn reply(request: Value, access: &Access, initialized: &mut bool) -> Option<Value> {
    let Some(method) = request["method"]
        .as_str()
        .filter(|_| request["jsonrpc"] == "2.0")
    else {
        return Some(error(&Value::Null, -32600, "Invalid JSON-RPC request"));
    };
    let id = request.get("id")?;
    if !id.is_string() && !id.is_number() {
        return Some(error(&Value::Null, -32600, "Expected a request ID"));
    }
    let params = &request["params"];
    let result = match method {
        "initialize" => {
            let Some(version) = params["protocolVersion"].as_str() else {
                return Some(error(id, -32602, "Missing protocolVersion"));
            };
            let version = if PROTOCOLS.contains(&version) {
                version
            } else {
                PROTOCOLS[0]
            };
            *initialized = true;
            json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"tapecraft","version":core::VERSION},
                "instructions":"Folder operations use the configured local roots. Cartridge checks are explicit. Reading an LTFS tape moves it. Formatting a blank tape requires a drive authorized at server startup and explicit confirmation. No Veeam recovery."})
        }
        "ping" => json!({}),
        _ if !*initialized => return Some(error(id, -32002, "Initialize the server first")),
        "tools/list" => json!({"tools":core::tools()}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(error(id, -32602, "Missing tool name"));
            };
            if !core::COMMANDS.iter().any(|spec| spec.name == name) {
                return Some(error(id, -32602, "Unknown tool"));
            }
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match core::execute(name, args, access) {
                Ok(outcome) => {
                    let data = json!(outcome);
                    json!({"isError":false,"content":[{"type":"text","text":data.to_string()}],"structuredContent":data})
                }
                Err(message) => json!({"isError":true,"content":[{"type":"text","text":message}]}),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

/// One bounded message per line. Only JSON-RPC responses go to stdout.
pub fn serve(mut input: impl BufRead, mut output: impl Write, access: Access) -> io::Result<()> {
    let mut initialized = false;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if input
            .by_ref()
            .take((LIMIT + 1) as u64)
            .read_until(b'\n', &mut buf)?
            == 0
        {
            break;
        }
        let result = if buf.len() > LIMIT {
            if !buf.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            Some(error(&Value::Null, -32600, "Message exceeds 1 MiB"))
        } else {
            match serde_json::from_slice(&buf) {
                Ok(msg) => reply(msg, &access, &mut initialized),
                Err(_) => Some(error(&Value::Null, -32700, "Invalid JSON")),
            }
        };
        if let Some(response) = result {
            serde_json::to_writer(&mut output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}
