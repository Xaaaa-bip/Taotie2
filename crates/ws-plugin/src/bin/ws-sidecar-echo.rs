//! Minimal external plugin sidecar (also the reference implementation for plugin
//! authors). It speaks line-delimited JSON-RPC on stdin/stdout:
//!
//!   -> {"id":1,"method":"call_tool","params":{"tool":"echo.echo","args":{"x":1}}}
//!   <- {"id":1,"result":{"success":true,"tool":"echo.echo","echo":{"x":1}}}
//!
//! It also demonstrates the host-callback protocol: while handling `echo.host_shell`,
//! the sidecar writes a `host.shell` request to stdout, waits for the host's reply on
//! stdin, and then returns the final result. This is how external plugins run
//! operations on the target shell session (like Godzilla jar plugins).

use std::io::{self, BufRead, BufReader, BufWriter, Write};

use serde_json::{json, Value};

fn handle(req: &Value, stdin: &mut impl BufRead, stdout: &mut impl Write) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    match method {
        "initialize" | "ping" => json!({
            "id": id,
            "result": { "api_version": 1, "plugin": "ws-sidecar-echo", "pong": true }
        }),
        "call_tool" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let tool = params.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("args").cloned().unwrap_or(Value::Null);
            let context = params.get("context").cloned().unwrap_or(Value::Null);
            match tool {
                "echo.echo" => json!({
                    "id": id,
                    "result": { "success": true, "tool": tool, "echo": args, "context": context }
                }),
                "echo.fail" => json!({ "id": id, "error": "requested failure" }),
                "echo.host_shell" => {
                    // args: {"shell_id": "s1", "op": {"file_list": {"path": "/opt"}}}
                    // The host.shell request is written to our stdout; the reply arrives
                    // on our stdin (the host writes it back while we are mid-call).
                    let host_req = json!({
                        "id": "host-1",
                        "method": "host.shell",
                        "params": args,
                    });
                    let reply =
                        if writeln!(stdout, "{host_req}").is_err() || stdout.flush().is_err() {
                            json!({ "error": "failed to write host request" })
                        } else {
                            let mut line = String::new();
                            match stdin.read_line(&mut line) {
                                Ok(0) => json!({ "error": "host closed stdin" }),
                                Ok(_) => serde_json::from_str::<Value>(&line).unwrap_or_else(
                                    |e| json!({ "error": format!("bad host reply: {e}") }),
                                ),
                                Err(e) => json!({ "error": format!("read host reply: {e}") }),
                            }
                        };
                    json!({
                        "id": id,
                        "result": { "success": reply.get("error").is_none(), "host": reply }
                    })
                }
                other => json!({ "id": id, "error": format!("unknown tool: {other}") }),
            }
        }
        other => json!({ "id": id, "error": format!("unknown method: {other}") }),
    }
}

fn main() {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    let mut buf = String::new();
    loop {
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buf.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(&buf) {
            Ok(req) => handle(&req, &mut reader, &mut writer),
            Err(e) => json!({ "id": Value::Null, "error": format!("invalid json: {e}") }),
        };
        if writeln!(writer, "{resp}").is_err() || writer.flush().is_err() {
            break;
        }
    }
}
