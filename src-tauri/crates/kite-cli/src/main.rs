//! kite-cli: Kite for AI agents. Lists servers, runs commands on them and adds new ones through
//! the Kite that runs on this computer; keys and passwords never leave Kite. `kite-cli mcp` is the
//! same over MCP (stdio). Design and safety rules: docs/ai-agents.md.

mod conn;
mod mcp;

use std::io::{Read, Write};
use std::process::ExitCode;

use kite_agent_proto::{self as proto, ClientKind, ErrorCode, Event, GroupInfo, Request, RunCall, ServerInfo, Stream, UpdateCall};

use conn::{Conn, Fail};

const SKILL: &str = include_str!("skill.md");

const HELP: &str = "\
kite-cli — Kite for AI agents: servers and commands through the running Kite.

Usage:
  kite-cli tunnel list [--id <server-id>]
  kite-cli tunnel start --id <server-id> (--preset <id> | --local-port <0..65535> --remote-host <host> --remote-port <port> [--name <name>])
                           print JSON, then stay connected until stopped (Ctrl+C closes it)
  kite-cli tunnel stop <tunnel-id>
  kite-cli servers [--json]                 servers agents may see, with their groups and ids
  kite-cli groups [--json]                  groups agents may see
  kite-cli run (<server> | --id <id>) [options] -- <command…>
      --user <name>        one of the server's users (default: its default user)
      --timeout <seconds>  default 60; 0 for no limit (counted from the end of stdin)
      --stdin              stream this program's stdin to the command (binary, up to 1 GiB)
      --no-limit           all output, at the pace it is read (default: 16 MiB per stream)
      --ssh-exit           exit codes as ssh: the command's own, 255 for any failure of
                           Kite or the connection (reason on stderr as `kite: …`); implies --no-limit
      --wait-slot <sec>    wait this long for a free slot instead of failing with busy
      --fresh              a connection of its own for this command, closed after it
  kite-cli add --group <name> [--file <path>] [--json]
                           add servers (Kite's import JSON, from the file or stdin);
                           Kite shows them to the person before saving
  kite-cli update (<server> | --id <id>) [--host <host>] [--port <port>] [--add-user <name>] [--json]
                           change the address or port of a server, or add a user to it;
                           nothing else on the card changes

A server's id (servers --json) stays when its code is renamed.
  kite-cli mcp             MCP server over stdio
  kite-cli skill [--install [claude|agents]]
                           print the agent skill, or install it: claude (default) for
                           Claude Code, agents for ~/.agents/skills (Codex, Cursor, Gemini CLI)
  kite-cli --version

Global: --agent <name> says who is asking (default: $KITE_AGENT, else \"agent\").

Exit codes: run returns the command's own code (124 timeout, 130 stopped);
2 usage, 3 Kite not running, 4 refused or declined, 5 connect or channel error.";

/// Exit codes of our own, apart from a command's.
mod code {
    pub const USAGE: u8 = 2;
    pub const NOT_RUNNING: u8 = 3;
    pub const REFUSED: u8 = 4;
    pub const FAILED: u8 = 5;
    pub const TIMEOUT: u8 = 124;
    pub const STOPPED: u8 = 130;
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let named = take_opt(&mut args, "--agent").or_else(|| std::env::var("KITE_AGENT").ok()).filter(|a| !a.trim().is_empty());
    let agent = named.clone().unwrap_or_else(|| "agent".to_owned());
    let Some(cmd) = (!args.is_empty()).then(|| args.remove(0)) else {
        println!("{HELP}");
        return ExitCode::from(code::USAGE);
    };
    match cmd.as_str() {
        "tunnel" => tunnel(&agent, args),
        "servers" => list(&agent, args.iter().any(|a| a == "--json"), false),
        "groups" => list(&agent, args.iter().any(|a| a == "--json"), true),
        "run" => run(&agent, args),
        "add" => add(&agent, args),
        "update" => update(&agent, args),
        // Over MCP the client names itself in initialize, unless --agent says otherwise.
        "mcp" => mcp::serve(named),
        "skill" => skill(&args),
        "--version" | "-V" => {
            println!("kite-cli {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        other => usage(&format!("unknown command {other}")),
    }
}

fn tunnel(agent: &str, mut args: Vec<String>) -> ExitCode {
    if args.is_empty() {
        return usage("tunnel needs list, start or stop");
    }
    let cmd = args.remove(0);
    let request = match cmd.as_str() {
        "list" => Request::ListTunnels(proto::ListTunnels { server_id: take_opt(&mut args, "--id") }),
        "stop" if args.len() == 1 => Request::StopTunnel(proto::StopTunnel { tunnel_id: args.remove(0) }),
        "start" => {
            let Some(server_id) = take_opt(&mut args, "--id") else {
                return usage("tunnel start needs --id");
            };
            let mut r = proto::StartTunnel { server_id, preset_id: take_opt(&mut args, "--preset"), ..Default::default() };
            if r.preset_id.is_none() {
                r.local_port = take_opt(&mut args, "--local-port").and_then(|v| v.parse().ok());
                r.remote_host = take_opt(&mut args, "--remote-host");
                r.remote_port = take_opt(&mut args, "--remote-port").and_then(|v| v.parse().ok());
                r.name = take_opt(&mut args, "--name");
                if r.local_port.is_none() || r.remote_host.is_none() || r.remote_port.is_none_or(|v| v == 0) {
                    return usage("expected --preset or --local-port, --remote-host, --remote-port");
                }
            }
            Request::StartTunnel(r)
        }
        _ => return usage("expected tunnel list, start or stop <tunnel-id>"),
    };
    if !args.is_empty() {
        return usage("unexpected tunnel arguments");
    }
    let mut c = match Conn::open(ClientKind::Cli, agent) {
        Ok(c) => c,
        Err(e) => return fail(&e),
    };
    match c.request(&request) {
        Ok(Event::Tunnels { tunnels }) => print_json(&tunnels),
        Ok(Event::TunnelStopped) => ExitCode::SUCCESS,
        Ok(Event::TunnelReady { tunnel }) => {
            let mut out = std::io::stdout();
            if writeln!(out, "{}", serde_json::json!(tunnel)).and_then(|_| out.flush()).is_err() {
                return code::FAILED.into();
            }
            match c.next() {
                Ok(Some(Event::TunnelStopped)) => ExitCode::SUCCESS,
                Ok(Some(Event::Error { code, message })) => refused(code, &message),
                _ => code::FAILED.into(),
            }
        }
        Ok(Event::Error { code, message }) => refused(code, &message),
        Ok(_) => code::FAILED.into(),
        Err(e) => fail(&e),
    }
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("kite-cli: {msg}\nRun kite-cli --help for usage.");
    ExitCode::from(code::USAGE)
}

/// Removes `--name value` from the arguments (only before a `--`), returning the value.
fn take_opt(args: &mut Vec<String>, name: &str) -> Option<String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let at = args[..end].iter().position(|a| a == name)?;
    if at + 1 >= end {
        args.remove(at);
        return None;
    }
    let v = args.remove(at + 1);
    args.remove(at);
    Some(v)
}

fn fail(e: &Fail) -> ExitCode {
    eprintln!("kite-cli: {e}");
    ExitCode::from(fail_code(e))
}

fn fail_code(e: &Fail) -> u8 {
    match e {
        Fail::NotRunning => code::NOT_RUNNING,
        Fail::Refused(c, _) => refusal_code(*c),
        _ => code::FAILED,
    }
}

fn refusal_code(code: ErrorCode) -> u8 {
    let failed = matches!(code, ErrorCode::Connect | ErrorCode::Exec | ErrorCode::Internal | ErrorCode::Proto);
    if failed { code::FAILED } else { code::REFUSED }
}

fn refused(code: ErrorCode, message: &str) -> ExitCode {
    eprintln!("kite-cli: {}", conn::refusal(code, message));
    ExitCode::from(refusal_code(code))
}

fn call(agent: &str, r: &Request) -> Result<Event, Fail> {
    Conn::open(ClientKind::Cli, agent)?.call(r)
}

fn list(agent: &str, json: bool, groups: bool) -> ExitCode {
    let req = if groups { Request::Groups } else { Request::Servers };
    match call(agent, &req) {
        Ok(Event::Servers { servers }) if json => print_json(&servers),
        Ok(Event::Groups { groups }) if json => print_json(&groups),
        Ok(Event::Servers { servers }) => {
            print!("{}", servers_text(&servers));
            ExitCode::SUCCESS
        }
        Ok(Event::Groups { groups }) => {
            print!("{}", groups_text(&groups));
            ExitCode::SUCCESS
        }
        Ok(Event::Error { code, message }) => refused(code, &message),
        Ok(_) => fail(&Fail::Io(std::io::Error::other("unexpected answer"))),
        Err(e) => fail(&e),
    }
}

fn print_json(v: &impl serde::Serialize) -> ExitCode {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    ExitCode::SUCCESS
}

fn mode_name(m: proto::Mode) -> &'static str {
    match m {
        proto::Mode::Hidden => "hidden",
        proto::Mode::List => "list only",
        proto::Mode::Ask => "ask",
        proto::Mode::Ask30 => "ask, 30 min",
        proto::Mode::Trusted => "trusted",
    }
}

pub fn servers_text(servers: &[ServerInfo]) -> String {
    if servers.is_empty() {
        return "No servers are shown to agents. Choose groups in Kite: Settings → AI agents.\n".to_owned();
    }
    let mut out = String::new();
    let mut group: Option<&str> = None;
    for s in servers {
        if group != Some(&s.group) {
            group = Some(&s.group);
            out.push_str(&format!("[{}] {}\n", if s.group.is_empty() { "—" } else { &s.group }, mode_name(s.mode)));
        }
        let host = if s.host.contains(':') { format!("[{}]", s.host) } else { s.host.clone() };
        out.push_str(&format!("  {}  {}@{}:{}  users: {}", s.code, s.default_user, host, s.port, s.users.join(", ")));
        if !s.description.is_empty() {
            out.push_str(&format!("  — {}", s.description));
        }
        out.push('\n');
    }
    out
}

pub fn groups_text(groups: &[GroupInfo]) -> String {
    groups.iter().map(|g| format!("{}  {}  {} server{}\n", if g.name.is_empty() { "—" } else { &g.name }, mode_name(g.mode), g.servers, if g.servers == 1 { "" } else { "s" })).collect()
}

/// What came of a command.
pub struct Done {
    pub code: Option<u32>,
    pub signal: Option<String>,
    pub ms: u64,
    pub timed_out: bool,
    pub stopped: bool,
    pub orphaned: bool,
    pub skipped: [u64; 2],
    pub stalled: bool,
}

/// Runs a command, handing output to `out` as it comes.
pub fn run_call(conn: Conn, req: &Request, out: impl FnMut(Stream, &[u8])) -> Result<Result<Done, (ErrorCode, String)>, Fail> {
    run_events(conn, req, |_| {}, out)
}

/// [`run_call`] with a hook for the `started` event: the command runs, stdin may go.
fn run_events(
    mut conn: Conn,
    req: &Request,
    mut started: impl FnMut(&Conn),
    mut out: impl FnMut(Stream, &[u8]),
) -> Result<Result<Done, (ErrorCode, String)>, Fail> {
    conn.send(req)?;
    loop {
        match conn.next()? {
            Some(Event::Pending) => {}
            Some(Event::Started) => started(&conn),
            Some(Event::Out { stream, data }) => out(stream, &proto::b64_decode(&data).unwrap_or_default()),
            Some(Event::Exit { code, signal, ms, timed_out, stopped, orphaned, skipped, stalled }) => {
                return Ok(Ok(Done { code, signal, ms, timed_out, stopped, orphaned, skipped, stalled }));
            }
            Some(Event::Error { code, message }) => return Ok(Err((code, message))),
            Some(_) => {}
            None => return Err(Fail::Io(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "Kite closed the call"))),
        }
    }
}

/// This program's stdin to the command, as it comes, then its end. A read error ends the program
/// instead: an end of stdin would tell the command its input is whole when it is not.
fn pump_stdin(mut w: conn::Stream, ssh_exit: bool) {
    let mut buf = vec![0u8; proto::STDIN_CHUNK];
    let mut stdin = std::io::stdin().lock();
    loop {
        let n = match stdin.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = kite_fail(ssh_exit, &format!("stdin: {e}"), code::FAILED);
                std::process::exit(if ssh_exit { SSH_FAIL.into() } else { code::FAILED.into() });
            }
        };
        // Kite closed the call: the main thread reads why.
        if proto::write_frame(&mut w, &Request::StdinData { data: proto::b64_encode(&buf[..n]) }).is_err() {
            return;
        }
    }
    let _ = proto::write_frame(&mut w, &Request::StdinEof);
}

/// `--ssh-exit`: Kite's own failures end with 255, as ssh's do, the reason on one stderr line.
const SSH_FAIL: u8 = 255;

fn kite_fail(ssh_exit: bool, line: &str, code: u8) -> ExitCode {
    if ssh_exit {
        eprintln!("kite: {line}");
        ExitCode::from(SSH_FAIL)
    } else {
        eprintln!("kite-cli: {line}");
        ExitCode::from(code)
    }
}

/// Opens the call; with `--wait-slot` a full gateway is tried again until the time is up.
fn open_waiting(agent: &str, wait: Option<u32>) -> Result<Conn, Fail> {
    let until = wait.map(|s| std::time::Instant::now() + std::time::Duration::from_secs(s.into()));
    loop {
        match Conn::open(ClientKind::Cli, agent) {
            Err(e) if e.busy() && until.is_some_and(|u| std::time::Instant::now() < u) => {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            r => return r,
        }
    }
}

fn run(agent: &str, mut args: Vec<String>) -> ExitCode {
    let user = take_opt(&mut args, "--user");
    let timeout = match take_opt(&mut args, "--timeout").map(|t| t.parse::<u32>()) {
        None => None,
        Some(Ok(t)) => Some(t),
        Some(_) => return usage("--timeout takes seconds, 0 for no limit"),
    };
    let wait_slot = match take_opt(&mut args, "--wait-slot").map(|t| t.parse::<u32>()) {
        None => None,
        Some(Ok(t)) => Some(t),
        Some(_) => return usage("--wait-slot takes seconds"),
    };
    let card = take_opt(&mut args, "--id");
    let dashes = args.iter().position(|a| a == "--");
    const FLAGS: [&str; 4] = ["--stdin", "--no-limit", "--ssh-exit", "--fresh"];
    let flag = |name: &str| args[..dashes.unwrap_or(args.len())].iter().any(|a| a == name);
    let (with_stdin, ssh_exit, fresh) = (flag("--stdin"), flag("--ssh-exit"), flag("--fresh"));
    // ssh has no cap on output: with its exit codes, none here either.
    let no_limit = flag("--no-limit") || ssh_exit;
    let plain = |a: &&String| !FLAGS.contains(&a.as_str());
    let (head, command) = match dashes {
        Some(at) => (args[..at].to_vec(), args[at + 1..].join(" ")),
        None if card.is_some() => (Vec::new(), args.iter().filter(plain).cloned().collect::<Vec<_>>().join(" ")),
        None => (args.iter().take(1).cloned().collect(), args.iter().skip(1).filter(plain).cloned().collect::<Vec<_>>().join(" ")),
    };
    let server = head.iter().find(plain).cloned().unwrap_or_default();
    if server.is_empty() && card.is_none() {
        return usage("run needs a server or --id");
    }
    if command.trim().is_empty() {
        return usage("run needs a command after --");
    }
    let conn = match open_waiting(agent, wait_slot) {
        Ok(c) => c,
        Err(e) => return kite_fail(ssh_exit, &e.to_string(), fail_code(&e)),
    };
    let req = Request::Run(RunCall { server, id: card, user, command, timeout, stdin_stream: with_stdin, no_limit, wait_slot, fresh, ..Default::default() });
    let (mut so, mut se) = (std::io::stdout().lock(), std::io::stderr().lock());
    let mut pump = None;
    let res = run_events(
        conn,
        &req,
        |c| {
            if with_stdin && pump.is_none() {
                pump = c.writer().ok().map(|w| std::thread::spawn(move || pump_stdin(w, ssh_exit)));
            }
        },
        |s, data| {
            let _ = match s {
                Stream::Stdout => so.write_all(data).and_then(|_| so.flush()),
                Stream::Stderr => se.write_all(data).and_then(|_| se.flush()),
            };
        },
    );
    drop((so, se));
    // The pump may wait on stdin the command never read: it is left behind and ends with us.
    drop(pump);
    match res {
        Err(e) => kite_fail(ssh_exit, &e.to_string(), code::FAILED),
        Ok(Err((c, m))) if ssh_exit => kite_fail(true, &conn::refusal(c, &m), SSH_FAIL),
        Ok(Err((c, m))) => refused(c, &m),
        Ok(Ok(d)) => done_code(&d, ssh_exit),
    }
}

/// The exit code of a finished command, and a stderr line when Kite cut or ended it.
fn done_code(d: &Done, ssh_exit: bool) -> ExitCode {
    let mut cut = false;
    if d.stalled {
        cut = true;
        eprintln!("{}: output was not read for 30 s; Kite stopped the command", if ssh_exit { "kite" } else { "kite-cli" });
    } else if d.skipped.iter().any(|&n| n > 0) {
        cut = true;
        eprintln!("{}: output over 16 MiB per stream was dropped ({} + {} bytes)", if ssh_exit { "kite" } else { "kite-cli" }, d.skipped[0], d.skipped[1]);
    }
    let left = if d.orphaned { "; its processes may still run on the server" } else { "" };
    if d.timed_out || d.stopped {
        let why = if d.timed_out { "timed out" } else { "stopped" };
        return kite_fail(ssh_exit, &format!("the command {why}{left}"), if d.timed_out { code::TIMEOUT } else { code::STOPPED });
    }
    match (d.code, &d.signal) {
        // Under ssh's codes a cut output is a failure of the transport, not the command's result.
        (Some(_), _) if cut && ssh_exit => ExitCode::from(SSH_FAIL),
        (Some(c), _) => ExitCode::from(c.min(255) as u8),
        (None, Some(sig)) => kite_fail(ssh_exit, &format!("the command died of SIG{sig}"), code::FAILED),
        (None, None) => kite_fail(ssh_exit, "the command ended without an exit status (connection lost?)", code::FAILED),
    }
}

fn add(agent: &str, mut args: Vec<String>) -> ExitCode {
    let Some(group) = take_opt(&mut args, "--group") else { return usage("add needs --group") };
    let json = match take_opt(&mut args, "--file") {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => return usage(&format!("{path}: {e}")),
        },
        None => {
            let mut t = String::new();
            if std::io::stdin().take(proto::MAX_FRAME as u64).read_to_string(&mut t).is_err() {
                return usage("stdin is not UTF-8 text");
            }
            t
        }
    };
    let json_out = args.iter().any(|a| a == "--json");
    match call(agent, &Request::Add { json, group }) {
        Ok(Event::Added { servers, .. }) if json_out => print_json(&servers),
        Ok(Event::Added { codes, servers }) => {
            let list: Vec<String> = if servers.is_empty() { codes } else { servers.iter().map(|s| format!("{} (id {})", s.code, s.id)).collect() };
            println!("added: {}", list.join(", "));
            ExitCode::SUCCESS
        }
        Ok(Event::Error { code, message }) => refused(code, &message),
        Ok(_) => fail(&Fail::Io(std::io::Error::other("unexpected answer"))),
        Err(e) => fail(&e),
    }
}

/// The server a command names: `<code>` or `--id <id>`.
fn target(args: &mut Vec<String>) -> (String, Option<String>) {
    let id = take_opt(args, "--id");
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let at = if id.is_some() { None } else { args[..end].iter().position(|a| !a.starts_with("--")) };
    (at.map(|i| args.remove(i)).unwrap_or_default(), id)
}

fn update(agent: &str, mut args: Vec<String>) -> ExitCode {
    let json_out = args.iter().any(|a| a == "--json");
    let host = take_opt(&mut args, "--host");
    let port = match take_opt(&mut args, "--port").map(|p| p.parse::<u16>()) {
        None => None,
        Some(Ok(p)) if p > 0 => Some(p),
        Some(_) => return usage("--port takes 1 to 65535"),
    };
    let add_user = take_opt(&mut args, "--add-user");
    let (server, id) = target(&mut args);
    if server.is_empty() && id.is_none() {
        return usage("update needs a server or --id");
    }
    if let Some(extra) = args.iter().find(|a| *a != "--json") {
        return usage(&format!("update does not take {extra}"));
    }
    if host.is_none() && port.is_none() && add_user.is_none() {
        return usage("update needs --host, --port or --add-user");
    }
    let req = Request::Update(UpdateCall { server, id, host, port, add_user });
    match call(agent, &req) {
        Ok(Event::Updated { code, id, changed }) if json_out => print_json(&serde_json::json!({ "code": code, "id": id, "changed": changed })),
        Ok(Event::Updated { code, changed, .. }) if changed.is_empty() => {
            println!("unchanged: {code}");
            ExitCode::SUCCESS
        }
        Ok(Event::Updated { code, changed, .. }) => {
            println!("updated: {code} ({})", changed.join(", "));
            ExitCode::SUCCESS
        }
        Ok(Event::Error { code, message }) => refused(code, &message),
        Ok(_) => fail(&Fail::Io(std::io::Error::other("unexpected answer"))),
        Err(e) => fail(&e),
    }
}

/// The skill with this very `kite-cli` written out: the installer does not put it on PATH, so a
/// bare `kite-cli` would not be found. Forward slashes and no quotes when the path has no
/// blanks, so the same line runs in bash, zsh and PowerShell.
fn skill_text(exe: Option<&std::path::Path>) -> String {
    let Some(exe) = exe else { return SKILL.to_owned() };
    let path = exe.to_string_lossy().replace('\\', "/");
    let cmd = if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path.clone() };
    let mut out = String::with_capacity(SKILL.len() + 512);
    let mut code = false;
    for line in SKILL.split_inclusive('\n') {
        if line.starts_with("```") {
            code = !code;
        }
        if code {
            out.push_str(&line.replace("kite-cli ", &format!("{cmd} ")));
        } else {
            out.push_str(line);
        }
        if line.starts_with("# ") {
            let ps = if cmd != path { " In PowerShell put `&` before the quoted path." } else { "" };
            out.push_str(&format!("\n`kite-cli` here is `{path}`: it is not on PATH, call it by this full path.{ps}\n"));
        }
    }
    out
}

/// Where `skill --install` puts the skill: Claude Code reads its own folder, the other agents
/// (Codex, Cursor, Gemini CLI, OpenCode) share `~/.agents/skills`.
fn skill_dir(target: &str) -> Option<&'static [&'static str]> {
    match target {
        "claude" => Some(&[".claude", "skills", "kite"]),
        "agents" => Some(&[".agents", "skills", "kite"]),
        _ => None,
    }
}

fn skill(args: &[String]) -> ExitCode {
    let text = skill_text(std::env::current_exe().ok().as_deref());
    let Some(at) = args.iter().position(|a| a == "--install") else {
        print!("{text}");
        return ExitCode::SUCCESS;
    };
    let target = args.get(at + 1).map_or("claude", String::as_str);
    let Some(parts) = skill_dir(target) else {
        eprintln!("kite-cli: skill --install takes claude or agents, not {target}");
        return ExitCode::from(code::USAGE);
    };
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else {
        eprintln!("kite-cli: no home folder");
        return ExitCode::from(code::FAILED);
    };
    let dir = parts.iter().fold(std::path::PathBuf::from(home), |p, s| p.join(s));
    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("SKILL.md"), &text)) {
        Ok(()) => {
            println!("installed: {}", dir.join("SKILL.md").display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("kite-cli: {}: {e}", dir.display());
            ExitCode::from(code::FAILED)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_come_out_only_before_the_dashes() {
        let mut a: Vec<String> = ["web1", "--user", "root", "--", "ls", "--user"].map(String::from).to_vec();
        assert_eq!(take_opt(&mut a, "--user").as_deref(), Some("root"));
        assert_eq!(a, ["web1", "--", "ls", "--user"]);
        assert_eq!(take_opt(&mut a, "--user"), None);
    }

    #[test]
    fn skill_installs_for_claude_or_shared_agents() {
        assert_eq!(skill_dir("claude"), Some(&[".claude", "skills", "kite"][..]));
        assert_eq!(skill_dir("agents"), Some(&[".agents", "skills", "kite"][..]));
        assert_eq!(skill_dir("cursor"), None);
    }

    #[test]
    fn skill_names_the_full_path() {
        let s = skill_text(Some(std::path::Path::new(r"C:\Users\me\AppData\Local\Kite\kite-cli.exe")));
        assert!(s.contains("`kite-cli` here is `C:/Users/me/AppData/Local/Kite/kite-cli.exe`"));
        assert!(s.contains("\nC:/Users/me/AppData/Local/Kite/kite-cli.exe servers"));
        assert!(s.contains("| C:/Users/me/AppData/Local/Kite/kite-cli.exe run <server> --stdin"));
        assert!(s.contains("\nC:/Users/me/AppData/Local/Kite/kite-cli.exe tunnel start --id"));
        let code = s.split("```").nth(1).unwrap();
        assert!(!code.contains("\nkite-cli "), "every command uses the path");
        // A Windows checkout may turn the file's line ends into CRLF.
        assert_eq!(s.lines().take(2).collect::<Vec<_>>(), ["---", "name: kite"], "the front matter stays first");

        let s = skill_text(Some(std::path::Path::new("/home/a b/kite/kite-cli")));
        assert!(s.contains("\n\"/home/a b/kite/kite-cli\" servers"));
        assert_eq!(skill_text(None), SKILL);
    }

    #[test]
    fn servers_print_grouped() {
        let s = |code: &str, group: &str| ServerInfo {
            id: format!("id-{code}"),
            code: code.into(),
            group: group.into(),
            description: String::new(),
            host: "::1".into(),
            port: 22,
            users: vec!["root".into()],
            default_user: "root".into(),
            mode: proto::Mode::Ask,
        };
        let text = servers_text(&[s("a", "Web"), s("b", "Web")]);
        assert_eq!(text.matches("[Web]").count(), 1);
        assert!(text.contains("root@[::1]:22"));
    }

    #[test]
    fn ssh_exit_turns_kite_failures_into_255() {
        let done = |code: Option<u32>| Done { code, signal: None, ms: 1, timed_out: false, stopped: false, orphaned: false, skipped: [0, 0], stalled: false };
        let ec = ExitCode::from;
        // The command's own code passes through either way, 255 included.
        assert_eq!(done_code(&done(Some(4)), true), ec(4));
        assert_eq!(done_code(&done(Some(255)), false), ec(255));
        // Kite cut or ended the command: its own codes, or 255 like ssh.
        let timed = Done { timed_out: true, ..done(None) };
        assert_eq!(done_code(&timed, false), ec(code::TIMEOUT));
        assert_eq!(done_code(&timed, true), ec(SSH_FAIL));
        let stopped = Done { stopped: true, ..done(None) };
        assert_eq!(done_code(&stopped, false), ec(code::STOPPED));
        let killed = Done { signal: Some("KILL".into()), ..done(None) };
        assert_eq!(done_code(&killed, false), ec(code::FAILED));
        assert_eq!(done_code(&killed, true), ec(SSH_FAIL));
        // A cut output keeps the code in plain mode and fails the transport under ssh's codes.
        let cut = Done { skipped: [1, 0], ..done(Some(0)) };
        assert_eq!(done_code(&cut, false), ec(0));
        assert_eq!(done_code(&cut, true), ec(SSH_FAIL));
        let stalled = Done { stalled: true, ..done(Some(0)) };
        assert_eq!(done_code(&stalled, true), ec(SSH_FAIL));
    }

    #[test]
    fn busy_is_a_refusal_and_proto_a_failure() {
        assert_eq!(fail_code(&Fail::NotRunning), code::NOT_RUNNING);
        assert_eq!(fail_code(&Fail::Refused(ErrorCode::Busy, String::new())), code::REFUSED);
        assert_eq!(fail_code(&Fail::Refused(ErrorCode::Proto, String::new())), code::FAILED);
    }
}
