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

use kite_agent_proto::{self as proto, ErrorCode, Event, Mode, RunCall, Stream};
use russh::ChannelMsg;
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    sync::{mpsc, watch},
};

use super::{
    Agent, Answer, AskView, Peer, Refusal, Running, code_name, fired,
    journal::Entry,
    listen::{Conn, Sent, StdinMsg},
    lock, now_ms, users_of,
};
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
/// How often a `wait_slot` call looks again for a place on a busy session.
const SLOT_POLL: Duration = Duration::from_millis(250);
/// A `--fresh` connection stays this long after a stop, so the kill of the process group ends.
const FRESH_LINGER: Duration = Duration::from_secs(12);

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
    pub(super) async fn run(self: &Arc<Self>, peer: &Peer, req: RunCall, conn: &mut Conn) -> Result<(), Refusal> {
        let RunCall { server: code, id: card, user, command, stdin, timeout, stdin_stream, no_limit, wait_slot, fresh } = req;
        if command.trim().is_empty() {
            return Err(Refusal::new(ErrorCode::BadRequest, "empty command"));
        }
        if command.len() > proto::MAX_COMMAND || stdin.as_ref().is_some_and(|s| s.len() > proto::MAX_STDIN) {
            return Err(Refusal::new(ErrorCode::TooLarge, "command over 16 KiB or stdin over 64 KiB"));
        }
        if !peer.streams() && (stdin_stream || no_limit || wait_slot.is_some() || fresh) {
            return Err(Refusal::new(ErrorCode::BadRequest, "streams, no_limit, wait_slot and fresh are for kite-cli on protocol 2"));
        }
        if stdin_stream && stdin.is_some() {
            return Err(Refusal::new(ErrorCode::BadRequest, "stdin text and stdin_stream together"));
        }
        // The CLI on proto 2 may run without a limit (0) or past 10 minutes; MCP keeps the old range.
        let timeout = match timeout {
            Some(0) if peer.streams() => None,
            t if peer.streams() => Some(t.unwrap_or(proto::DEFAULT_TIMEOUT)),
            t => Some(t.unwrap_or(proto::DEFAULT_TIMEOUT).clamp(1, proto::MAX_TIMEOUT)),
        }
        .map(|s| Duration::from_secs(s.into()));
        let stdin = match (stdin, stdin_stream) {
            (Some(t), _) => Stdin::Text(t),
            (None, true) => Stdin::Stream(conn.take_stdin().ok_or_else(|| Refusal::new(ErrorCode::Internal, "no stdin stream"))?),
            (None, false) => Stdin::None,
        };
        let (server, mode, route) = self.find(&code, card.as_deref())?;
        let code = server.code.clone();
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
            Mode::Ask30 if self.granted(&server.id, &user, &route) => "granted",
            _ => {
                conn.send(Event::Pending);
                let view = AskView {
                    server: server.code.clone(),
                    group: server.group.clone(),
                    host: server.host.trim().to_owned(),
                    port: server.port,
                    user: user.clone(),
                    command: command.clone(),
                    stdin: if let Stdin::Text(t) = &stdin { t.len() } else { 0 },
                    stdin_stream: matches!(stdin, Stdin::Stream(_)),
                    allow30: mode == Mode::Ask30,
                    ..AskView::new("run", peer)
                };
                let mut cancel = conn.cancel.clone();
                match self.ask(view, &mut cancel).await {
                    Ok(Answer::Run) => "run",
                    Ok(Answer::Allow30) if mode == Mode::Ask30 => {
                        let grant = super::Grant { until: Instant::now() + super::GRANT, route: route.clone() };
                        lock(&self.grants).insert((server.id.clone(), user.clone()), grant);
                        "allow30"
                    }
                    Ok(Answer::Allow30) => "run",
                    Ok(_) => return refuse(Refusal::new(ErrorCode::Denied, "declined in Kite")),
                    Err(r) => return refuse(r),
                }
            }
        };

        // A busy gateway answers `busy` at once, or within `wait_slot` seconds the slot frees.
        let mut cancel = conn.cancel.clone();
        let until = wait_slot.map(|s| tokio::time::Instant::now() + Duration::from_secs(s.into()));
        let busy = |what: String| Refusal::new(ErrorCode::Busy, what);
        let _permit = match self.commands.clone().try_acquire_owned() {
            Ok(p) => p,
            Err(_) => {
                let all_busy = || busy(format!("{} agent commands already run; try again when one ends", super::COMMANDS));
                let Some(until) = until else { return refuse(all_busy()) };
                tokio::select! {
                    p = self.commands.clone().acquire_owned() => match p {
                        Ok(p) => p,
                        Err(_) => return refuse(all_busy()),
                    },
                    _ = tokio::time::sleep_until(until) => return refuse(all_busy()),
                    _ = fired(&mut cancel) => return refuse(Refusal::new(ErrorCode::Cancelled, "cancelled")),
                }
            }
        };
        // A separate connection has its own channels: the limit per session is not about it.
        let _slot = if fresh {
            None
        } else {
            let pair = (server.id.clone(), user.clone());
            loop {
                {
                    let mut m = lock(&self.per_session);
                    let n = m.entry(pair.clone()).or_default();
                    if *n < super::PER_SESSION {
                        *n += 1;
                        break;
                    }
                }
                let session_busy = || busy(format!("{} agent commands already run on {code}", super::PER_SESSION));
                match until {
                    Some(u) if tokio::time::Instant::now() < u => {}
                    _ => return refuse(session_busy()),
                }
                tokio::select! {
                    _ = tokio::time::sleep(SLOT_POLL) => {}
                    _ = fired(&mut cancel) => return refuse(Refusal::new(ErrorCode::Cancelled, "cancelled")),
                }
            }
            Some(SessionSlot { agent: self, pair })
        };

        let session = tokio::select! {
            s = async {
                if fresh { self.ssh.open_for_agent(&server, &user).await } else { self.ssh.connect_for_agent(&server, &user).await }
            } => s,
            _ = fired(&mut cancel) => return refuse(Refusal::new(ErrorCode::Cancelled, "cancelled")),
        };
        let session = match session {
            Ok(s) => s,
            Err(e) if matches!(e.root(), Error::HostkeyChanged { .. }) => {
                return refuse(Refusal::new(ErrorCode::HostkeyChanged, "a host key on the SSH route is not the one on record"));
            }
            Err(Error::Jump { .. } | Error::JumpRoute { .. }) => {
                // A gateway can belong to a group the agent is not allowed to see.
                return refuse(Refusal::new(ErrorCode::Connect, "a jump host failed; check the route in Kite"));
            }
            Err(Error::HostkeyRejected) => {
                let (host, port) = (server.host.trim(), server.port);
                let addr = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
                let wait = crate::ssh::AGENT_HOSTKEY_WAIT.as_secs();
                return refuse(Refusal::new(
                    ErrorCode::Connect,
                    format!("host key of {addr} was not accepted in Kite (new and not confirmed within {wait} s, declined or revoked); connect to the server in Kite to check it"),
                ));
            }
            Err(e) => return refuse(Refusal::new(ErrorCode::Connect, connect_text(&e))),
        };
        if !session.verified {
            return refuse(Refusal::new(ErrorCode::HostCheckOff, "the open session was made with host key checking off; reconnect it in Kite"));
        }
        if session.route != route {
            return refuse(Refusal::new(ErrorCode::AddressChanged, "the route changed; reconnect in Kite"));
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
        let result = run_on(&session, &command, stdin, timeout, no_limit, conn, stop).await;
        lock(&self.running).remove(&id);
        self.emit_running();
        if fresh {
            // After a stop the kill of the process group runs on this connection: it gets time.
            let linger = matches!(result, Ok(Event::Exit { timed_out: true, .. } | Event::Exit { stopped: true, .. }) | Err(_));
            let s = session.clone();
            tauri::async_runtime::spawn(async move {
                if linger {
                    tokio::time::sleep(FRESH_LINGER).await;
                }
                s.close().await;
            });
        }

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

/// The command's stdin: none, a short text (MCP, protocol 1) or a stream from kite-cli.
pub(super) enum Stdin {
    None,
    Text(String),
    Stream(mpsc::Receiver<StdinMsg>),
}

/// How the stdin stream ended.
enum Fed {
    Eof,
    TooLarge,
    /// The client or the channel went away: the cancel or the channel's end says the rest.
    Gone,
}

/// Streamed stdin into the channel. The channel's writer waits for the SSH window, so a command
/// that reads slowly holds the client back instead of filling memory.
async fn feed_stdin(w: impl AsyncWrite + Send + 'static, mut rx: mpsc::Receiver<StdinMsg>) -> Fed {
    let mut w = Box::pin(w);
    while let Some(m) = rx.recv().await {
        match m {
            StdinMsg::Data(b) => {
                if w.write_all(&b).await.is_err() {
                    return Fed::Gone;
                }
            }
            StdinMsg::Eof => {
                let _ = w.shutdown().await;
                return Fed::Eof;
            }
            StdinMsg::TooLarge => return Fed::TooLarge,
        }
    }
    Fed::Gone
}

/// Output sent in chunks. With the cap, up to [`proto::MAX_STREAM`] a stream and the rest counted;
/// without it, everything, at the pace the client takes it (see [`Conn::send_held`]).
#[derive(Default)]
struct Out {
    kept: [u64; 2],
    skipped: [u64; 2],
    no_limit: bool,
    /// The client stopped taking output: the rest is counted, the command is stopped.
    stalled: bool,
    gone: bool,
}

impl Out {
    async fn push(&mut self, conn: &Conn, stream: Stream, data: &[u8]) {
        let i = stream as usize;
        if !self.no_limit {
            let room = proto::MAX_STREAM.saturating_sub(self.kept[i]) as usize;
            let take = data.len().min(room);
            self.kept[i] += take as u64;
            self.skipped[i] += (data.len() - take) as u64;
            for c in data[..take].chunks(proto::CHUNK) {
                conn.send(Event::Out { stream, data: proto::b64_encode(c) });
            }
            return;
        }
        let mut sent = 0;
        if !self.stalled && !self.gone {
            for c in data.chunks(proto::CHUNK) {
                match conn.send_held(Event::Out { stream, data: proto::b64_encode(c) }, c.len()).await {
                    Sent::Ok => sent += c.len(),
                    Sent::Stalled => {
                        self.stalled = true;
                        break;
                    }
                    Sent::Gone => {
                        self.gone = true;
                        break;
                    }
                }
            }
        }
        self.kept[i] += sent as u64;
        self.skipped[i] += (data.len() - sent) as u64;
    }

    fn halted(&self) -> bool {
        self.stalled || self.gone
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
    stdin: Stdin,
    timeout: Option<Duration>,
    no_limit: bool,
    conn: &Conn,
    mut stop: watch::Receiver<bool>,
) -> Result<Event, Refusal> {
    let started = Instant::now();
    let exec_err = |e: russh::Error| Refusal::new(ErrorCode::Exec, Error::from(e).to_string());
    let mut ch = session.handle.channel_open_session().await.map_err(exec_err)?;
    let mark = format!("KITE-{} ", nonce());
    let script = format!("printf '{mark}%s\\n' \"$$\" >&2\nexec \"${{SHELL:-/bin/sh}}\" -c {}", sh_quote(command));
    ch.exec(true, login_line(&script)).await.map_err(exec_err)?;
    // A stream is fed from a task of its own while the output is read here: a command that writes
    // as it reads (`tee`) never waits on itself. The timeout counts from the end of stdin.
    let mut feed = match stdin {
        Stdin::Stream(rx) => Some(tokio::spawn(feed_stdin(ch.make_writer(), rx))),
        other => {
            if let Stdin::Text(text) = other {
                ch.data(text.as_bytes()).await.map_err(exec_err)?;
            }
            ch.eof().await.map_err(exec_err)?;
            None
        }
    };
    let _feed = feed.as_ref().map(|f| AbortOnDrop(f.abort_handle()));
    conn.send(Event::Started);

    let mut mark = Mark::new(mark);
    let mut out = Out { no_limit, ..Default::default() };
    let mut pid: Option<u32> = None;
    let (mut code, mut signal) = (None, None);
    let (mut timed_out, mut stopped, mut orphaned, mut confirmed, mut too_large) = (false, false, false, false, false);
    let mut cancel = conn.cancel.clone();
    let deadline = tokio::time::sleep(timeout.unwrap_or(Duration::ZERO));
    tokio::pin!(deadline);
    let mut armed = timeout.is_some() && feed.is_none();
    let mut grace: Option<tokio::time::Instant> = None;
    loop {
        let why = tokio::select! {
            fed = async { feed.as_mut().expect("guarded").await }, if feed.is_some() => {
                feed = None;
                match fed.unwrap_or(Fed::Gone) {
                    Fed::Eof => {
                        if let Some(t) = timeout {
                            deadline.as_mut().reset(tokio::time::Instant::now() + t);
                            armed = true;
                        }
                        continue;
                    }
                    Fed::TooLarge if grace.is_none() => {
                        too_large = true;
                        'b'
                    }
                    _ => continue,
                }
            }
            m = ch.wait() => {
                match m {
                    Some(ChannelMsg::Data { data }) => out.push(conn, Stream::Stdout, &data).await,
                    Some(ChannelMsg::ExtendedData { data, ext: 1 }) => {
                        let (pass, seen) = mark.feed(&data);
                        pid = pid.or(seen);
                        out.push(conn, Stream::Stderr, &pass).await;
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
                // The client stopped taking output: the command stops, the exit says `stalled`.
                if out.halted() && grace.is_none() { 'l' } else { continue }
            }
            _ = &mut deadline, if armed && grace.is_none() => 't',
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
    drop(_feed);
    if too_large {
        return Err(Refusal::new(ErrorCode::TooLarge, "stdin over 1 GiB; the command was stopped"));
    }
    let rest = mark.finish();
    out.push(conn, Stream::Stderr, &rest).await;
    let ms = started.elapsed().as_millis() as u64;
    Ok(Event::Exit { code, signal, ms, timed_out, stopped, orphaned, skipped: out.skipped, stalled: out.stalled })
}

/// Aborts a task when dropped: a stdin feed must not outlive its command, whatever way it ends.
struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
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
