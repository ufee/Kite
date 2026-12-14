//! `kite-cli mcp`: the same three calls as an MCP server over stdio (newline-delimited JSON-RPC).
//! Kept by hand on purpose: four methods do not need an SDK, an async runtime or a schema crate.
//! Every tools/call runs on its own thread with its own connection to Kite; a cancellation breaks
//! that connection, and Kite stops the command when its caller goes away.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kite_agent_proto::{self as proto, ClientKind, Event, Request, RunCall, Stream};
use serde_json::{json, Value};

use crate::conn::{self, Conn, Fail};

/// Protocol revisions this server speaks; nothing it uses differs between them.
const REVISIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_OUTPUT: usize = 64 * 1024;
const MAX_OUTPUT: usize = 1024 * 1024;

const INSTRUCTIONS: &str = "Kite is the person's SSH client. kite_servers lists the servers it lets you see; kite_run runs \
a command on one of them with Kite's saved keys (you never get the keys); kite_add_servers adds servers to a group. \
Depending on the group, the person may have to confirm a command or new servers in Kite, so the call can wait.";

type Out = Arc<Mutex<std::io::Stdout>>;
type Calls = Arc<Mutex<HashMap<String, Arc<Call>>>>;

fn send(out: &Out, msg: &Value) {
    let mut line = msg.to_string();
    line.push('\n');
    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
    let _ = o.write_all(line.as_bytes()).and_then(|_| o.flush());
}

fn reply(out: &Out, id: &Value, result: Value) {
    send(out, &json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

fn reply_error(out: &Out, id: &Value, code: i32, message: &str) {
    send(out, &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
}

pub fn serve(agent: Option<String>) -> ExitCode {
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    let calls: Calls = Arc::default();
    let mut agent = agent;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msgs = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(a)) => a,
            Ok(v) => vec![v],
            Err(e) => {
                reply_error(&out, &Value::Null, -32700, &format!("parse error: {e}"));
                continue;
            }
        };
        for msg in msgs {
            handle(msg, &out, &calls, &mut agent);
        }
    }
    // The client is gone: exiting closes every connection, and Kite stops what they ran.
    ExitCode::SUCCESS
}

fn handle(msg: Value, out: &Out, calls: &Calls, agent: &mut Option<String>) {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let Some(id) = msg.get("id").cloned() else {
        // Notifications: only cancellation matters.
        if method == "notifications/cancelled" {
            let key = params.get("requestId").map(Value::to_string).unwrap_or_default();
            if let Some(call) = calls.lock().unwrap_or_else(|e| e.into_inner()).remove(&key) {
                call.cancel();
            }
        }
        return;
    };
    match method {
        "initialize" => {
            if agent.is_none() {
                let name = params.pointer("/clientInfo/name").and_then(Value::as_str).unwrap_or("mcp client");
                *agent = Some(name.chars().filter(|c| !c.is_control()).take(64).collect());
            }
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            let revision = REVISIONS.iter().find(|r| **r == asked).unwrap_or(&REVISIONS[1]);
            reply(out, &id, json!({
                "protocolVersion": revision,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "kite", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            }));
        }
        "ping" => reply(out, &id, json!({})),
        "tools/list" => reply(out, &id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
            if !["kite_servers", "kite_run", "kite_add_servers"].contains(&name.as_str()) {
                return reply_error(out, &id, -32602, &format!("unknown tool {name}"));
            }
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let call = Arc::new(Call::default());
            let key = id.to_string();
            calls.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), call.clone());
            let (out, calls, agent) = (out.clone(), calls.clone(), agent.clone().unwrap_or_else(|| "mcp client".into()));
            std::thread::spawn(move || {
                #[cfg(windows)]
                call.arm(this_thread());
                let (text, is_error) = tool(&name, &args, &agent, &call);
                call.done.store(true, Ordering::SeqCst);
                let mine = calls.lock().unwrap_or_else(|e| e.into_inner()).remove(&key).is_some();
                // A cancelled request gets no answer.
                if mine && !call.cancelled() {
                    reply(&out, &id, json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }));
                }
            });
        }
        _ => reply_error(out, &id, -32601, &format!("method not found: {method}")),
    }
}

fn tools() -> Value {
    json!([
        {
            "name": "kite_servers",
            "description": "List the SSH servers Kite lets you see: code, user@host:port, users, group and its mode \
(list only: no commands; ask: the person confirms each command; trusted: runs at once). No secrets.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "kite_run",
            "description": "Run a shell command on a Kite server over SSH, without a terminal; Kite holds the keys. \
The person may have to confirm it in Kite first, and the call waits. Returns the exit status, stdout and stderr; \
long output keeps its start and end. No TTY: use non-interactive flags (sudo -n, apt-get -y, --no-pager).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Server code from kite_servers" },
                    "command": { "type": "string", "description": "Shell command, run by the user's login shell" },
                    "user": { "type": "string", "description": "One of the server's users; its default user if omitted" },
                    "stdin": { "type": "string", "description": "Text for the command's stdin, up to 64 KiB" },
                    "timeout": { "type": "integer", "minimum": 1, "maximum": 600, "description": "Seconds, default 60" },
                    "max_output": { "type": "integer", "minimum": 1024, "maximum": MAX_OUTPUT, "description": "Bytes of output to return, default 65536" },
                },
                "required": ["server", "command"],
            },
            "annotations": { "destructiveHint": true, "openWorldHint": true },
        },
        {
            "name": "kite_add_servers",
            "description": "Add new servers to an existing Kite group. Depending on the group, the person may review them in Kite \
before they are saved, and the call waits. Codes must not be taken. Keys and passwords are not set here.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "Existing group, as kite_servers shows it" },
                    "servers": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "code": { "type": "string", "description": "Short name: letters, digits, dashes" },
                                "host": { "type": "string" },
                                "port": { "type": "integer", "description": "Default 22" },
                                "description": { "type": "string" },
                                "users": {
                                    "type": "array",
                                    "description": "Default: root",
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "name": { "type": "string" },
                                            "key": { "type": "string", "description": "Key file name in ~/.ssh, or auto" },
                                            "default": { "type": "boolean" },
                                        },
                                        "required": ["name"],
                                    },
                                },
                            },
                            "required": ["code", "host"],
                        },
                    },
                },
                "required": ["group", "servers"],
            },
            "annotations": { "destructiveHint": false, "openWorldHint": false },
        },
    ])
}

/* ---------- one call ---------- */

#[cfg(windows)]
type Lever = std::os::windows::io::OwnedHandle;
#[cfg(unix)]
type Lever = std::os::unix::net::UnixStream;

/// A running tools/call and the way to break its blocking read.
#[derive(Default)]
struct Call {
    cancelled: AtomicBool,
    done: AtomicBool,
    /// Windows: the worker thread, for CancelSynchronousIo. Unix: a clone of its socket.
    lever: Mutex<Option<Lever>>,
}

impl Call {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn arm(&self, lever: Option<Lever>) {
        *self.lever.lock().unwrap_or_else(|e| e.into_inner()) = lever;
    }

    /// Breaks the call. The worker may be between two reads when the first pull lands, so it is
    /// pulled again until the worker is done; the flag stops it before its next read.
    fn cancel(self: Arc<Self>) {
        self.cancelled.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            for _ in 0..250 {
                if self.done.load(Ordering::SeqCst) {
                    break;
                }
                if let Some(l) = self.lever.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    pull(l);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
    }
}

#[cfg(windows)]
fn this_thread() -> Option<Lever> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
    let mut h = std::ptr::null_mut();
    // SAFETY: duplicates the pseudo handle of this thread into a real one that we own.
    let ok = unsafe { DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut h, 0, 0, DUPLICATE_SAME_ACCESS) };
    // SAFETY: on success `h` is a fresh handle nobody else closes.
    (ok != 0).then(|| unsafe { Lever::from_raw_handle(h) })
}

#[cfg(windows)]
fn pull(thread: &Lever) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: a live thread handle; with no I/O pending the call just fails.
    unsafe { windows_sys::Win32::System::IO::CancelSynchronousIo(thread.as_raw_handle()) };
}

#[cfg(unix)]
fn pull(socket: &Lever) {
    let _ = socket.shutdown(std::net::Shutdown::Both);
}

fn open(agent: &str, call: &Call) -> Result<Conn, String> {
    let conn = Conn::open(ClientKind::Mcp, agent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    call.arm(conn.stream.try_clone().ok());
    if call.cancelled() {
        return Err("cancelled".into());
    }
    Ok(conn)
}

fn failed(e: Fail, call: &Call) -> (String, bool) {
    if call.cancelled() {
        return ("cancelled".into(), true);
    }
    (e.to_string(), true)
}

/// Runs a tool; the text for the model and whether it is an error.
fn tool(name: &str, args: &Value, agent: &str, call: &Call) -> (String, bool) {
    let conn = match open(agent, call) {
        Ok(c) => c,
        Err(e) => return (e, true),
    };
    match name {
        "kite_servers" => match conn.call(&Request::Servers) {
            Ok(Event::Servers { servers }) => (crate::servers_text(&servers), false),
            Ok(Event::Error { code, message }) => (conn::refusal(code, &message), true),
            Ok(_) => ("unexpected answer from Kite".into(), true),
            Err(e) => failed(e, call),
        },
        "kite_add_servers" => {
            let Some(group) = args.get("group").and_then(Value::as_str) else { return ("group is required".into(), true) };
            let Some(servers) = args.get("servers").filter(|s| s.is_array()) else { return ("servers must be an array".into(), true) };
            let json = json!({ "version": 1, "servers": servers }).to_string();
            match conn.call(&Request::Add { json, group: group.to_owned() }) {
                Ok(Event::Added { codes, .. }) if codes.is_empty() => ("The person added none of them.".into(), false),
                Ok(Event::Added { codes, .. }) => (format!("Added to {group}: {}", codes.join(", ")), false),
                Ok(Event::Error { code, message }) => (conn::refusal(code, &message), true),
                Ok(_) => ("unexpected answer from Kite".into(), true),
                Err(e) => failed(e, call),
            }
        }
        _ => run(conn, args, call),
    }
}

fn run(conn: Conn, args: &Value, call: &Call) -> (String, bool) {
    let text = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_owned);
    let (Some(server), Some(command)) = (text("server"), text("command")) else {
        return ("server and command are required".into(), true);
    };
    let timeout = match args.get("timeout") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64().filter(|t| (1..=proto::MAX_TIMEOUT as u64).contains(t)) {
            Some(t) => Some(t as u32),
            None => return ("timeout takes 1 to 600 seconds".into(), true),
        },
    };
    let budget = args.get("max_output").and_then(Value::as_u64).map_or(DEFAULT_OUTPUT, |b| (b as usize).clamp(1024, MAX_OUTPUT));
    let req = Request::Run(RunCall { server, user: text("user"), command, stdin: text("stdin"), timeout, ..Default::default() });
    let (mut so, mut se) = (Keep::new(budget), Keep::new(budget));
    let done = match crate::run_call(conn, &req, |s, data| match s {
        Stream::Stdout => so.push(data),
        Stream::Stderr => se.push(data),
    }) {
        Ok(Ok(d)) => d,
        Ok(Err((code, message))) => return (conn::refusal(code, &message), true),
        Err(e) => return failed(e, call),
    };
    let mut head = match (done.code, &done.signal) {
        _ if done.timed_out => format!("timed out after {} ms", done.ms),
        _ if done.stopped => format!("stopped after {} ms", done.ms),
        (Some(c), _) => format!("exit {c} · {} ms", done.ms),
        (None, Some(sig)) => format!("killed by SIG{sig} · {} ms", done.ms),
        (None, None) => format!("no exit status (connection lost?) · {} ms", done.ms),
    };
    if done.orphaned {
        head.push_str(" · its processes may still run on the server");
    }
    for (name, n) in [("stdout", done.skipped[0]), ("stderr", done.skipped[1])] {
        if n > 0 {
            head.push_str(&format!(" · {name}: {n} bytes over 16 MiB dropped by Kite"));
        }
    }
    let (a, e) = split(budget, so.kept(), se.kept());
    for (name, keep, allot) in [("stdout", &so, a), ("stderr", &se, e)] {
        if keep.total > 0 {
            head.push_str(&format!("\n{name}:\n"));
            head.push_str(&keep.render(allot));
        }
    }
    (head, false)
}

/// Shares the output budget between stdout and stderr: a short stream keeps all of it.
fn split(budget: usize, out: usize, err: usize) -> (usize, usize) {
    let half = budget / 2;
    match () {
        _ if out + err <= budget => (out, err),
        _ if out < half => (out, budget - out),
        _ if err < half => (budget - err, err),
        _ => (budget - half, half),
    }
}

/// The start and the end of a stream: a quarter of the budget for the start, the rest for the end.
struct Keep {
    budget: usize,
    head: Vec<u8>,
    tail: VecDeque<u8>,
    total: usize,
}

impl Keep {
    fn new(budget: usize) -> Self {
        Keep { budget, head: Vec::new(), tail: VecDeque::new(), total: 0 }
    }

    fn push(&mut self, mut data: &[u8]) {
        self.total += data.len();
        let h = self.budget / 4;
        if self.head.len() < h {
            let n = (h - self.head.len()).min(data.len());
            self.head.extend_from_slice(&data[..n]);
            data = &data[n..];
        }
        let t = self.budget - h;
        if data.len() >= t {
            self.tail.clear();
            self.tail.extend(&data[data.len() - t..]);
        } else {
            self.tail.extend(data);
            let over = self.tail.len().saturating_sub(t);
            self.tail.drain(..over);
        }
    }

    /// Bytes held: all of the stream when it fit the budget.
    fn kept(&self) -> usize {
        self.head.len() + self.tail.len()
    }

    /// The stream in at most `allot` bytes, a mark where the middle was dropped.
    fn render(&self, allot: usize) -> String {
        let all: Vec<u8> = self.head.iter().copied().chain(self.tail.iter().copied()).collect();
        if self.total <= allot {
            return String::from_utf8_lossy(&all).into_owned();
        }
        let h = allot / 4;
        let t = allot - h;
        // When the stream fit the budget, `all` is the whole stream; otherwise head and tail are
        // each at least as long as asked.
        let (start, end) = if self.total == all.len() { (&all[..h], &all[all.len() - t..]) } else { (&self.head[..h], &all[all.len() - t..]) };
        format!("{}\n[… {} bytes skipped …]\n{}", String::from_utf8_lossy(start), self.total - allot, String::from_utf8_lossy(end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(n: usize) -> Vec<u8> {
        (0..n).map(|i| b'a' + (i % 26) as u8).collect()
    }

    #[test]
    fn short_output_stays_whole() {
        let mut k = Keep::new(1000);
        k.push(b"hello ");
        k.push(b"world");
        assert_eq!(k.render(1000), "hello world");
    }

    #[test]
    fn long_output_keeps_start_and_end() {
        let data = stream(10_000);
        let mut k = Keep::new(1000);
        for c in data.chunks(77) {
            k.push(c);
        }
        let text = k.render(1000);
        assert!(text.starts_with(std::str::from_utf8(&data[..250]).unwrap()));
        assert!(text.ends_with(std::str::from_utf8(&data[data.len() - 750..]).unwrap()));
        assert!(text.contains("[… 9000 bytes skipped …]"));
        // A smaller share cuts what was kept.
        let text = k.render(400);
        assert!(text.starts_with(std::str::from_utf8(&data[..100]).unwrap()));
        assert!(text.ends_with(std::str::from_utf8(&data[data.len() - 300..]).unwrap()));
    }

    #[test]
    fn whole_stream_cut_to_a_share() {
        let data = stream(900);
        let mut k = Keep::new(1000);
        k.push(&data);
        let text = k.render(400);
        assert!(text.starts_with(std::str::from_utf8(&data[..100]).unwrap()));
        assert!(text.ends_with(std::str::from_utf8(&data[600..]).unwrap()));
    }

    #[test]
    fn budget_goes_to_the_long_stream() {
        assert_eq!(split(1000, 300, 200), (300, 200));
        assert_eq!(split(1000, 5000, 100), (900, 100));
        assert_eq!(split(1000, 100, 5000), (100, 900));
        assert_eq!(split(1000, 5000, 5000), (500, 500));
    }

    #[test]
    fn tools_are_well_formed() {
        let t = tools();
        let names: Vec<_> = t.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["kite_servers", "kite_run", "kite_add_servers"]);
    }
}
