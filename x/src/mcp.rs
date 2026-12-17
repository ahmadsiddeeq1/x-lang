// x mcp: the x commands as MCP tools, over stdio (JSON-RPC, one message per line).
// Each tool runs this same x as a child process, so only protocol messages reach stdout.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

const INSTRUCTIONS: &str = "Tools for the X app in this folder. Run check after every edit and fix what it reports first.";

pub fn tools() -> Value {
    let folder = json!({"type": "string", "description": "the app folder (default: this one)"});
    json!([
        {
            "name": "check",
            "description": "Every problem in the X app, one line each: file:line: code message (hint). Run it after every edit.",
            "inputSchema": {"type": "object", "properties": {"folder": folder}}
        },
        {
            "name": "test",
            "description": "Runs the app's test blocks, each on a fresh database.",
            "inputSchema": {"type": "object", "properties": {"folder": folder, "filter": {"type": "string", "description": "only tests whose name contains this"}}}
        },
        {
            "name": "outline",
            "description": "Names and signatures of the app's models, fns, endpoints, jobs and tests: read this instead of whole files.",
            "inputSchema": {"type": "object", "properties": {"folder": folder}}
        },
        {
            "name": "docs",
            "description": "The X language guide, or one topic of it: files app config types enum model queries code api auth jobs ai admin ui messages test cli example.",
            "inputSchema": {"type": "object", "properties": {"topic": {"type": "string"}}}
        },
        {
            "name": "build",
            "description": "Builds the API as one standalone server binary in dist/.",
            "inputSchema": {"type": "object", "properties": {"folder": folder}}
        }
    ])
}

/// The x command line a tool call runs, or an error for an unknown tool.
pub fn argv(name: &str, args: &Value) -> Result<Vec<String>, String> {
    let s = |k: &str| args.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(|v| v.to_string());
    let folder = s("folder").unwrap_or_else(|| ".".into());
    Ok(match name {
        "check" => vec!["check".into(), folder],
        "test" => {
            let mut v = vec!["test".into(), folder];
            v.extend(s("filter"));
            v
        }
        "outline" => vec!["outline".into(), folder],
        "docs" => {
            let mut v = vec!["docs".to_string()];
            v.extend(s("topic"));
            v
        }
        "build" => vec!["build".into(), "api".into(), folder],
        _ => return Err(format!("no tool '{}' (tools: check test outline docs build)", name)),
    })
}

fn call(params: &Value) -> Value {
    let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let text = |t: String, err: bool| json!({"content": [{"type": "text", "text": t}], "isError": err});
    let argv = match argv(name, &args) {
        Ok(a) => a,
        Err(e) => return text(e, true),
    };
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return text(e.to_string(), true),
    };
    match std::process::Command::new(exe).args(&argv).stdin(std::process::Stdio::null()).output() {
        Ok(o) => {
            let mut t = String::from_utf8_lossy(&o.stdout).into_owned();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                if !t.is_empty() && !t.ends_with('\n') {
                    t.push('\n');
                }
                t.push_str(&err);
            }
            text(t.trim_end().to_string(), !o.status.success())
        }
        Err(e) => text(format!("can't run x: {}", e), true),
    }
}

/// The reply to one message, or None for a notification (or a reply from the client).
pub fn handle(m: &Value, version: &str) -> Option<Value> {
    let id = m.get("id").cloned()?;
    let method = m.get("method").and_then(|v| v.as_str())?;
    let result = match method {
        "initialize" => {
            // the tools work the same in every protocol version, so take the client's
            let pv = m.pointer("/params/protocolVersion").and_then(|v| v.as_str()).unwrap_or("2025-06-18");
            json!({
                "protocolVersion": pv,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "x", "version": version},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => call(m.get("params").unwrap_or(&Value::Null)),
        _ => {
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("no method '{}'", method)}}));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

pub fn serve(version: &str) {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let replies: Vec<Value> = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => batch.iter().filter_map(|m| handle(m, version)).collect(),
            Ok(m) => handle(&m, version).into_iter().collect(),
            Err(_) => vec![json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "not JSON"}})],
        };
        for r in replies {
            let _ = writeln!(out, "{}", r);
            let _ = out.flush();
        }
    }
}
