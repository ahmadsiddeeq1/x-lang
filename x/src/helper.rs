//! Helpers: programs in other languages that implement `extern fn`s, named by an `extern "command"`
//! block. Each worker thread starts its own copy on first use and keeps it. They talk in JSON lines:
//! X writes `{"id": 1, "fn": "name", "args": [...]}` and reads back `{"id": 1, "result": ...}` or
//! `{"id": 1, "error": "text"}` (or `{"code", "message", "status"}` for an app error).

use serde_json::{json, Value as J};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::OnceLock;
use std::time::Duration;

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// The folder helpers run in: the app's folder (beside `src/`), or the built binary's.
pub fn set_root(p: PathBuf) {
    let _ = ROOT.set(p);
}

fn root() -> PathBuf {
    ROOT.get().cloned().unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

pub fn timeout() -> Duration {
    let secs = std::env::var("X_HELPER_TIMEOUT").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(30);
    Duration::from_secs(secs.max(1))
}

struct Helper {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next: u64,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

thread_local! {
    static HELPERS: RefCell<HashMap<String, Helper>> = RefCell::new(HashMap::new());
}

/// Why a call failed.
pub enum Fail {
    /// The helper couldn't start, died or broke the protocol: a bug to fix, 500.
    Broken(String),
    /// No reply in time; the helper is stopped and starts again on the next call.
    Timeout,
    /// The helper's own error: `{"code", "message", "status"}` or a text.
    App { code: String, message: String, status: u16 },
}

/// `python3 helpers.py` → the program and its arguments; double quotes group words.
fn split(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in cmd.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn start(cmd: &str) -> Result<Helper, String> {
    let parts = split(cmd);
    let (prog, args) = parts.split_first().ok_or("the helper command is empty")?;
    let mut child = Command::new(prog)
        .args(args)
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .env("X_HELPER", "1")
        .spawn()
        .map_err(|e| format!("can't start the helper '{}': {}", cmd, e))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    Ok(Helper { child, stdin, rx, next: 1 })
}

/// Calls `name(args)` in the helper that `cmd` starts.
pub fn call(cmd: &str, name: &str, args: Vec<J>) -> Result<J, Fail> {
    HELPERS.with(|hs| {
        let mut hs = hs.borrow_mut();
        if !hs.contains_key(cmd) {
            let h = start(cmd).map_err(Fail::Broken)?;
            hs.insert(cmd.to_string(), h);
        }
        let h = hs.get_mut(cmd).unwrap();
        let id = h.next;
        h.next += 1;
        let line = json!({"id": id, "fn": name, "args": args}).to_string();
        if writeln!(h.stdin, "{}", line).and_then(|_| h.stdin.flush()).is_err() {
            hs.remove(cmd);
            return Err(Fail::Broken(format!("the helper '{}' stopped", cmd)));
        }
        let deadline = std::time::Instant::now() + timeout();
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let reply = match h.rx.recv_timeout(left) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => {
                    hs.remove(cmd);
                    return Err(Fail::Timeout);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    hs.remove(cmd);
                    return Err(Fail::Broken(format!("the helper '{}' stopped before replying to {}", cmd, name)));
                }
            };
            let j: J = match serde_json::from_str(reply.trim()) {
                Ok(j) => j,
                // anything else it prints goes to the log
                Err(_) => {
                    eprintln!("helper: {}", reply);
                    continue;
                }
            };
            if j.get("id").and_then(|x| x.as_u64()) != Some(id) {
                continue;
            }
            if let Some(e) = j.get("error").filter(|e| !e.is_null()) {
                return Err(match e {
                    J::String(s) => Fail::Broken(format!("{} failed in the helper: {}", name, s)),
                    J::Object(o) => Fail::App {
                        code: o.get("code").and_then(|x| x.as_str()).unwrap_or("helper_error").to_string(),
                        message: o.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        status: o.get("status").and_then(|x| x.as_u64()).map(|s| s as u16).unwrap_or(422),
                    },
                    other => Fail::Broken(format!("{} failed in the helper: {}", name, other)),
                });
            }
            return Ok(j.get("result").cloned().unwrap_or(J::Null));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn splits_commands() {
        assert_eq!(split("python3 helpers.py"), vec!["python3", "helpers.py"]);
        assert_eq!(split("node \"my helpers/index.js\" --fast"), vec!["node", "my helpers/index.js", "--fast"]);
        assert_eq!(split("  deno  run  x.ts "), vec!["deno", "run", "x.ts"]);
    }
}
