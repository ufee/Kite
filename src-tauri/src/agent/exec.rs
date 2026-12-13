//! A command for an agent: checks, the person's answer, the session, a channel of its own.
//!
//! The command runs as `ssh host 'command'` would: in the user's login shell, without a PTY. sshd
//! starts it as a session leader, so before it the shell prints its pid to stderr behind a one-time
//! mark (cut from the output); a stop kills that whole process group (TERM, 2 s, KILL) through a
//! second channel. The channel is read without pause whatever the client does: russh feeds every
//! channel from one loop, and a stalled one would stall the terminals and SFTP of the session.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use kite_agent_proto::{self as proto, ErrorCode, Event, Mode, Stream};
use russh::ChannelMsg;
use tokio::sync::watch;

use super::{Agent, Answer, AskView, Peer, Refusal, Running, code_name, fired, journal::Entry, listen::Conn, lock, now_ms, users_of};
use crate::{
    error::Error,
    fs::{login_line, sh_quote},
    log::State,
    msg,
    ssh::Session,
};

/// After a stop starts, the channel gets this long to close by itself before it is closed.
const STOP_GRACE: Duration = Duration::from_secs(4);
/// Stderr held back while looking for the pid mark.
const MARK_WINDOW: usize = 8 * 1024;

pub(super) struct RunRequest {
    pub server: String,
    pub user: Option<String>,
    pub command: String,
    pub stdin: Option<String>,
    pub timeout: Option<u32>,
}

/// Counts the agent's commands on one session; frees its place when dropped.
struct SessionSlot<'a> {
    agent: &'a Agent,
    pair: (String, String),
}

impl Drop for SessionSlot<'_> {
    fn drop(&mut self) {
        let mut m = lock(&self.agent.per_session);
        if let Some(n) = m.get_mut(&self.pair) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.pair);
            }
        }
    }
}

impl Agent {
    pub(super) async fn run(self: &Arc<Self>, peer: &Peer, req: RunRequest, conn: &mut Conn) -> Result<(), Refusal> {
        let RunRequest { server: code, user, command, stdin, timeout } = req;
        if command.trim().is_empty() {
            return Err(Refusal::new(ErrorCode::BadRequest, "empty command"));
        }
        if command.len() > proto::MAX_COMMAND || stdin.as_ref().is_some_and(|s| s.len() > proto::MAX_STDIN) {
            return Err(Refusal::new(ErrorCode::TooLarge, "command over 16 KiB or stdin over 64 KiB"));
        }
        let timeout = timeout.unwrap_or(proto::DEFAULT_TIMEOUT).clamp(1, proto::MAX_TIMEOUT);
        let (server, mode) = self.find(&code)?;
        let user = user.filter(|u| !u.is_empty()).unwrap_or_else(|| server.default_user.clone());
        let entry = |decision: &'static str| Entry {
            agent: &peer.agent,
            op: "run",
            server: &server.code,
            group: &server.group,
            user: &user,
            command: &command,
            decision,
            ..Default::default()
        };
        let refuse = |r: Refusal| {
            self.journal.write(entry(code_name(r.0)));
            Err(r)
        };
        if mode == Mode::List {
            return refuse(Refusal::new(ErrorCode::ListOnly, format!("commands are off for group {}", server.group)));
        }
        if user.is_empty() || !users_of(&server).contains(&user) {
            return refuse(Refusal::new(ErrorCode::BadUser, format!("{code} has no user {user}")));
        }
        if !self.ssh.strict() {
            return refuse(Refusal::new(ErrorCode::HostCheckOff, "host key checking is off in Kite"));
        }

        let decision = match mode {
            Mode::Trusted => "auto",
            Mode::Ask30 if self.granted(&server.id, &user) => "granted",
            _ => {
                conn.send(Event::Pending);
                let view = AskView {
                    id: 0,
                    kind: "run",
                    agent: peer.agent.clone(),
                    client: peer.client,
                    exe: peer.exe.clone(),
                    server: server.code.clone(),
                    group: server.group.clone(),
                    host: server.host.trim().to_owned(),
                    port: server.port,
                    user: user.clone(),
                    command: command.clone(),
                    stdin: stdin.as_ref().map_or(0, String::len),
                    allow30: mode == Mode::Ask30,
                    auto: false,
                    servers: Vec::new(),
                };
                let mut cancel = conn.cancel.clone();
                match self.ask(view, &mut cancel).await {
                    Ok(Answer::Run) => "run",
                    Ok(Answer::Allow30) if mode == Mode::Ask30 => {
                        lock(&self.grants).insert((server.id.clone(), user.clone()), Instant::now() + super::GRANT);
                        "allow30"
                    }
                    Ok(Answer::Allow30) => "run",
                    Ok(_) => return refuse(Refusal::new(ErrorCode::Denied, "declined in Kite")),
                    Err(r) => return refuse(r),
                }
            }
        };

        let Ok(_permit) = self.commands.clone().try_acquire_owned() else {
            return refuse(Refusal::new(ErrorCode::Busy, "4 agent commands already run; try again when one ends"));
        };
        let pair = (server.id.clone(), user.clone());
        {
            let mut m = lock(&self.per_session);
            let n = m.entry(pair.clone()).or_default();
            if *n >= super::PER_SESSION {
                return refuse(Refusal::new(ErrorCode::Busy, format!("2 agent commands already run on {code}")));
            }
            *n += 1;
        }
        let _slot = SessionSlot { agent: self, pair };

        let mut cancel = conn.cancel.clone();
        let session = tokio::select! {
            s = self.ssh.connect_for_agent(&server, &user) => s,
            _ = fired(&mut cancel) => return refuse(Refusal::new(ErrorCode::Cancelled, "cancelled")),
        };
        let session = match session {
            Ok(s) => s,
            Err(Error::HostkeyChanged { .. }) => return refuse(Refusal::new(ErrorCode::HostkeyChanged, "the host key is not the one on record")),
            Err(e) => return refuse(Refusal::new(ErrorCode::Connect, connect_text(&e))),
        };
        if !session.verified {
            return refuse(Refusal::new(ErrorCode::HostCheckOff, "the open session was made with host key checking off; reconnect it in Kite"));
        }
        if session.host != server.host.trim() || session.port != server.port {
            return refuse(Refusal::new(ErrorCode::AddressChanged, "the open session goes to an old address; reconnect it in Kite"));
        }

        let id = self.id();
        let (stop_tx, stop) = watch::channel(false);
        let info = Running { id, agent: peer.agent.clone(), server: server.code.clone(), user: user.clone(), command: command.clone(), since: now_ms() };
        lock(&self.running).insert(id, (info, stop_tx));
        self.emit_running();
        let row = self.log.run(&server.code, "AGENT", msg!("Команда ИИ-агента · {u}", u = user));
        let result = run_on(&session, &command, stdin, timeout, conn, stop).await;
        lock(&self.running).remove(&id);
        self.emit_running();

        match &result {
            Ok(Event::Exit { code, signal, ms, timed_out, stopped, orphaned, .. }) => {
                self.log.done(row, msg!("код {c} · {ms} мс", c = code.map_or("—".to_owned(), |c| c.to_string()), ms = ms), State::Ok);
                let end = match () {
                    _ if *orphaned => "orphaned".to_owned(),
                    _ if *timed_out => "timeout".to_owned(),
                    _ if *stopped => "stopped".to_owned(),
                    _ => signal.as_ref().map(|s| format!("signal:{s}")).unwrap_or_default(),
                };
                self.journal.write(Entry { code: *code, ms: Some(*ms), end: &end, ..entry(decision) });
            }
            Ok(_) => {}
            Err(r) => {
                self.log.done(row, r.1.clone(), State::Err);
                self.journal.write(entry(code_name(r.0)));
            }
        }
        conn.send(result?);
        Ok(())
    }
}

/// A connect error in words an agent can act on; secrets are never in it.
fn connect_text(e: &Error) -> String {
    match e {
        Error::NoSecret => "no password saved in Kite for this user".to_owned(),
        Error::HostkeyRejected => "the host key was not accepted in Kite".to_owned(),
        Error::AuthKey { .. } => "no key was accepted".to_owned(),
        Error::AuthPass => "the password was not accepted".to_owned(),
        e => e.to_string(),
    }
}

fn nonce() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut b = [0u8; 8];
    let _ = SystemRandom::new().fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Finds the `<mark><pid>\n` line in the first stderr bytes and cuts it out.
struct Mark {
    mark: Vec<u8>,
    held: Vec<u8>,
    done: bool,
}

impl Mark {
    fn new(mark: String) -> Self {
        Self { mark: mark.into_bytes(), held: Vec::new(), done: false }
    }

    /// Stderr to pass on, and the pid once seen.
    fn feed(&mut self, data: &[u8]) -> (Vec<u8>, Option<u32>) {
        if self.done {
            return (data.to_vec(), None);
        }
        self.held.extend_from_slice(data);
        if let Some(at) = self.held.windows(self.mark.len()).position(|w| w == self.mark) {
            let rest = &self.held[at + self.mark.len()..];
            if let Some(nl) = rest.iter().position(|&b| b == b'\n') {
                let pid = std::str::from_utf8(&rest[..nl]).ok().and_then(|s| s.trim().parse().ok());
                let mut pass = self.held[..at].to_vec();
                pass.extend_from_slice(&rest[nl + 1..]);
                self.done = true;
                self.held.clear();
                return (pass, pid);
            }
        }
        if self.held.len() > MARK_WINDOW {
            self.done = true;
            return (std::mem::take(&mut self.held), None);
        }
        (Vec::new(), None)
    }

    fn finish(&mut self) -> Vec<u8> {
        self.done = true;
        std::mem::take(&mut self.held)
    }
}

/// Output up to the per-stream limit, sent in chunks; the rest is counted.
#[derive(Default)]
struct Out {
    kept: [u64; 2],
    skipped: [u64; 2],
}

impl Out {
    fn push(&mut self, conn: &Conn, stream: Stream, data: &[u8]) {
        let i = stream as usize;
        let room = proto::MAX_STREAM.saturating_sub(self.kept[i]) as usize;
        let take = data.len().min(room);
        self.kept[i] += take as u64;
        self.skipped[i] += (data.len() - take) as u64;
        for c in data[..take].chunks(proto::CHUNK) {
            conn.send(Event::Out { stream, data: proto::b64_encode(c) });
        }
    }
}

fn signal_name(s: &russh::Sig) -> String {
    match s {
        russh::Sig::Custom(n) => n.clone(),
        s => format!("{s:?}"),
    }
}

/// Kills the process group of the command: TERM, then KILL after 2 s if it is still there.
fn kill_group(session: Arc<Session>, pid: u32) {
    tauri::async_runtime::spawn(async move {
        let Ok(mut k) = session.handle.channel_open_session().await else { return };
        let script = format!("kill -TERM -- -{pid} 2>/dev/null && {{ sleep 2; kill -KILL -- -{pid} 2>/dev/null; }}; true");
        if k.exec(true, login_line(&script)).await.is_err() {
            return;
        }
        let _ = k.eof().await;
        let _ = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(m) = k.wait().await {
                if matches!(m, ChannelMsg::Close) {
                    break;
                }
            }
        })
        .await;
    });
}

async fn run_on(
    session: &Arc<Session>,
    command: &str,
    stdin: Option<String>,
    timeout: u32,
    conn: &Conn,
    mut stop: watch::Receiver<bool>,
) -> Result<Event, Refusal> {
    let started = Instant::now();
    let exec_err = |e: russh::Error| Refusal::new(ErrorCode::Exec, Error::from(e).to_string());
    let mut ch = session.handle.channel_open_session().await.map_err(exec_err)?;
    let mark = format!("KITE-{} ", nonce());
    let script = format!("printf '{mark}%s\\n' \"$$\" >&2\nexec \"${{SHELL:-/bin/sh}}\" -c {}", sh_quote(command));
    ch.exec(true, login_line(&script)).await.map_err(exec_err)?;
    if let Some(text) = stdin {
        ch.data(text.as_bytes()).await.map_err(exec_err)?;
    }
    ch.eof().await.map_err(exec_err)?;
    conn.send(Event::Started);

    let mut mark = Mark::new(mark);
    let mut out = Out::default();
    let mut pid: Option<u32> = None;
    let (mut code, mut signal) = (None, None);
    let (mut timed_out, mut stopped, mut orphaned, mut confirmed) = (false, false, false, false);
    let mut cancel = conn.cancel.clone();
    let deadline = tokio::time::sleep(Duration::from_secs(timeout.into()));
    tokio::pin!(deadline);
    let mut grace: Option<tokio::time::Instant> = None;
    loop {
        let why = tokio::select! {
            m = ch.wait() => {
                match m {
                    Some(ChannelMsg::Data { data }) => out.push(conn, Stream::Stdout, &data),
                    Some(ChannelMsg::ExtendedData { data, ext: 1 }) => {
                        let (pass, seen) = mark.feed(&data);
                        pid = pid.or(seen);
                        out.push(conn, Stream::Stderr, &pass);
                    }
                    Some(ChannelMsg::Success) => confirmed = true,
                    Some(ChannelMsg::Failure) if !confirmed => {
                        let _ = ch.close().await;
                        return Err(Refusal::new(ErrorCode::Exec, "the server does not run commands for this user"));
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                    Some(ChannelMsg::ExitSignal { signal_name: s, .. }) => signal = Some(signal_name(&s)),
                    Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
                continue;
            }
            _ = &mut deadline, if grace.is_none() => 't',
            _ = fired(&mut cancel), if grace.is_none() => 's',
            _ = fired(&mut stop), if grace.is_none() => 's',
            _ = tokio::time::sleep_until(grace.unwrap_or_else(tokio::time::Instant::now)), if grace.is_some() => {
                let _ = ch.close().await;
                break;
            }
        };
        timed_out = why == 't';
        stopped = why == 's';
        match pid {
            Some(p) => kill_group(session.clone(), p),
            None => orphaned = true,
        }
        grace = Some(tokio::time::Instant::now() + if orphaned { Duration::ZERO } else { STOP_GRACE });
    }
    let rest = mark.finish();
    out.push(conn, Stream::Stderr, &rest);
    Ok(Event::Exit { code, signal, ms: started.elapsed().as_millis() as u64, timed_out, stopped, orphaned, skipped: out.skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pid_mark_is_cut_from_stderr() {
        let mut m = Mark::new("KITE-ab ".into());
        assert_eq!(m.feed(b"motd\nKITE-a"), (Vec::new(), None));
        let (pass, pid) = m.feed(b"b 4242\nerr");
        assert_eq!((pass.as_slice(), pid), (&b"motd\nerr"[..], Some(4242)));
        assert_eq!(m.feed(b"more").0, b"more");
    }

    #[test]
    fn stderr_without_a_mark_is_let_go() {
        let mut m = Mark::new("KITE-ab ".into());
        assert!(m.feed(&vec![b'x'; MARK_WINDOW]).0.is_empty());
        assert_eq!(m.feed(b"y").0.len(), MARK_WINDOW + 1);
        let mut m = Mark::new("KITE-ab ".into());
        m.feed(b"short");
        assert_eq!(m.finish(), b"short");
    }
}
