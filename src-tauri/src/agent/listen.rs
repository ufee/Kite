//! The channel: a named pipe on Windows, a Unix socket elsewhere, open to this user only.
//!
//! Windows: the first instance claims the name (a pipe of another account that got there first
//! makes the gateway fail instead of sharing), remote clients are refused, and the access list
//! names this user alone. Unix: the socket sits in a 0700 folder of the user, is 0600 itself, and
//! the peer's uid is checked on every connection.

use std::sync::Arc;
use std::time::Duration;

use kite_agent_proto::{self as proto, ErrorCode, Event, MAX_CONNECTIONS, PROTO, Request};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch},
};

use super::{Agent, Peer, Refusal, journal::Entry};

/// The call must follow the hello this soon.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) async fn serve(agent: Arc<Agent>) {
    let path = match proto::endpoint(&agent.dir) {
        Ok(p) => p,
        Err(e) => {
            agent.log.err("Kite", "AGENT", "Канал для ИИ-агентов не открылся", e.to_string());
            return;
        }
    };
    if let Err(e) = accept(agent.clone(), &path).await {
        agent.log.err("Kite", "AGENT", "Канал для ИИ-агентов не открылся", e.to_string());
    }
}

#[cfg(windows)]
async fn accept(agent: Arc<Agent>, path: &std::path::Path) -> std::io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let sd = proto::win::SecurityDescriptor::owner_only()?;
    let name = path.as_os_str();
    let create = |first: bool| {
        let mut sa = sd.attributes();
        // SAFETY: `sa` points at a descriptor that `sd` keeps alive for the whole call.
        unsafe { ServerOptions::new().first_pipe_instance(first).reject_remote_clients(true).create_with_security_attributes_raw(name, (&raw mut sa).cast()) }
    };
    let mut next = create(true)?;
    let slots = Slots::new();
    loop {
        next.connect().await?;
        let conn = std::mem::replace(&mut next, create(false)?);
        let exe = proto::win::client_pid(&conn).and_then(proto::win::exe_of);
        let Some(slot) = slots.take() else {
            slots.refuse(conn);
            continue;
        };
        let a = agent.clone();
        tauri::async_runtime::spawn(async move {
            handle(a, conn, exe).await;
            drop(slot);
        });
    }
}

#[cfg(unix)]
async fn accept(agent: Arc<Agent>, path: &std::path::Path) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    let dir = path.parent().ok_or_else(|| std::io::Error::other("no socket folder"))?;
    proto::unix::make_dir(dir)?;
    // Kite runs once per user (single instance), so a socket here is left from a crash.
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    let me = proto::unix::uid();
    let slots = Slots::new();
    loop {
        let (conn, _) = listener.accept().await?;
        if proto::unix::peer_uid(conn.as_raw_fd()).ok() != Some(me) {
            continue;
        }
        let exe = peer_exe(&conn);
        let Some(slot) = slots.take() else {
            slots.refuse(conn);
            continue;
        };
        let a = agent.clone();
        tauri::async_runtime::spawn(async move {
            handle(a, conn, exe).await;
            drop(slot);
        });
    }
}

#[cfg(unix)]
fn peer_exe(conn: &tokio::net::UnixStream) -> Option<String> {
    let pid = conn.peer_cred().ok()?.pid()?;
    std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| p.display().to_string())
}

async fn read_frame<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(r: &mut R) -> std::io::Result<Option<T>> {
    let mut head = [0u8; 4];
    match r.read_exact(&mut head).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut body = vec![0u8; proto::frame_len(head)?];
    r.read_exact(&mut body).await?;
    proto::decode(&body).map(Some)
}

/// Connection slots: [`MAX_CONNECTIONS`] calls at once. A connection over that gets a `busy`
/// answer, so the client tells a full gateway from a missing one; past as many of those it is
/// just closed.
struct Slots {
    calls: Arc<Semaphore>,
    refusals: Arc<Semaphore>,
}

impl Slots {
    fn new() -> Self {
        Self { calls: Arc::new(Semaphore::new(MAX_CONNECTIONS)), refusals: Arc::new(Semaphore::new(MAX_CONNECTIONS)) }
    }

    fn take(&self) -> Option<OwnedSemaphorePermit> {
        self.calls.clone().try_acquire_owned().ok()
    }

    fn refuse<S: AsyncRead + AsyncWrite + Send + 'static>(&self, conn: S) {
        let Ok(permit) = self.refusals.clone().try_acquire_owned() else { return };
        tauri::async_runtime::spawn(async move {
            let (mut rd, mut wr) = tokio::io::split(conn);
            // The answer comes after the hello, where a client waits for one.
            let hello = tokio::time::timeout(Duration::from_millis(proto::HELLO_MS), read_frame::<_, Request>(&mut rd)).await;
            if let Ok(Ok(Some(Request::Hello { .. }))) = hello {
                let ev = Event::error(ErrorCode::Busy, format!("{MAX_CONNECTIONS} agent calls are already open in Kite; try again later"));
                let _ = wr.write_all(&proto::encode(&ev).unwrap_or_default()).await;
                let _ = wr.flush().await;
            }
            drop(permit);
        });
    }
}

/// Raw output bytes on their way to the client before a `no_limit` command waits for it.
const OUT_BUDGET: usize = 8 << 20;
/// A `no_limit` command waits this long for the client to take its output, then stops.
const OUT_STALL: Duration = Duration::from_secs(30);
/// Streamed stdin pieces between the channel and the SSH channel: the reader waits beyond that.
const STDIN_QUEUE: usize = 4;

/// Streamed stdin as the reader passes it on.
pub(super) enum StdinMsg {
    Data(Vec<u8>),
    Eof,
    /// Over [`proto::MAX_STDIN_STREAM`]: the rest is dropped.
    TooLarge,
}

pub(super) enum Sent {
    Ok,
    /// The client did not take the output for [`OUT_STALL`].
    Stalled,
    /// The client is gone.
    Gone,
}

/// What a call needs of its connection: a way to send events, a flag for "the client went away",
/// and the streamed stdin of a `run` that asked for it.
pub(super) struct Conn {
    /// An event and the output bytes it holds of the budget.
    tx: mpsc::UnboundedSender<(Event, u32)>,
    budget: Arc<Semaphore>,
    pub cancel: watch::Receiver<bool>,
    stdin: Option<mpsc::Receiver<StdinMsg>>,
}

impl Conn {
    /// Never waits: a slow client must not hold up the SSH session the output comes from.
    pub fn send(&self, ev: Event) {
        let _ = self.tx.send((ev, 0));
    }

    /// Output without the cap: waits while [`OUT_BUDGET`] bytes are on their way, so memory stays
    /// flat whatever the client does. The wait holds the SSH channel, and with it the session.
    pub async fn send_held(&self, ev: Event, bytes: usize) -> Sent {
        let n = bytes.clamp(1, OUT_BUDGET) as u32;
        match tokio::time::timeout(OUT_STALL, self.budget.acquire_many(n)).await {
            Ok(Ok(p)) => {
                p.forget();
                if self.tx.send((ev, n)).is_ok() { Sent::Ok } else { Sent::Gone }
            }
            Ok(Err(_)) => Sent::Gone,
            Err(_) => Sent::Stalled,
        }
    }

    pub fn take_stdin(&mut self) -> Option<mpsc::Receiver<StdinMsg>> {
        self.stdin.take()
    }
}

async fn handle<S: AsyncRead + AsyncWrite + Send + 'static>(agent: Arc<Agent>, stream: S, exe: Option<String>) {
    let (mut rd, mut wr) = tokio::io::split(stream);
    let hello = tokio::time::timeout(Duration::from_millis(proto::HELLO_MS), read_frame::<_, Request>(&mut rd)).await;
    let Ok(Ok(Some(Request::Hello { proto: p, client, agent: name }))) = hello else { return };
    if !(1..=PROTO).contains(&p) {
        let v = env!("CARGO_PKG_VERSION");
        let msg = if p > PROTO {
            format!("Kite {v} speaks protocol {PROTO}, this kite-cli {p}: update Kite")
        } else {
            format!("Kite {v} speaks protocol {PROTO}, this kite-cli {p}: update kite-cli")
        };
        let _ = wr.write_all(&proto::encode(&Event::error(ErrorCode::Proto, msg)).unwrap_or_default()).await;
        return;
    }
    let peer = Peer { agent: name.chars().filter(|c| !c.is_control()).take(64).collect(), client, exe, proto: p };
    let (tx, mut rx) = mpsc::unbounded_channel::<(Event, u32)>();
    let (cancel_tx, cancel) = watch::channel(false);
    let budget = Arc::new(Semaphore::new(OUT_BUDGET));
    // Writer: frames out until the call is done; a failed write means the client is gone. It
    // starts first: the client waits for the hello before it sends its call.
    let (cancel_w, budget_w) = (cancel_tx.clone(), budget.clone());
    let writer = tokio::spawn(async move {
        while let Some((ev, held)) = rx.recv().await {
            let Ok(bytes) = proto::encode(&ev) else { continue };
            if wr.write_all(&bytes).await.is_err() || wr.flush().await.is_err() {
                let _ = cancel_w.send(true);
                budget_w.close();
                break;
            }
            budget_w.add_permits(held as usize);
        }
        let _ = wr.shutdown().await;
    });
    let _ = tx.send((Event::Hello { proto: PROTO, tunnels: true, version: env!("CARGO_PKG_VERSION").to_owned() }, 0));
    let call = match tokio::time::timeout(CALL_TIMEOUT, read_frame::<_, Request>(&mut rd)).await {
        Ok(Ok(Some(r))) => r,
        Ok(Err(e)) => {
            let _ = tx.send((Event::error(ErrorCode::BadRequest, e.to_string()), 0));
            Request::Hello { proto: 0, client, agent: String::new() }
        }
        _ => {
            drop(tx);
            let _ = writer.await;
            return;
        }
    };
    let tunnel = matches!(&call, Request::StartTunnel(_) | Request::ListTunnels(_) | Request::StopTunnel(_));
    let streams = matches!(&call, Request::Run(r) if r.stdin_stream) && peer.streams();
    let (stdin_tx, stdin) = if streams {
        let (t, r) = mpsc::channel(STDIN_QUEUE);
        (Some(t), Some(r))
    } else {
        (None, None)
    };
    let reader = tokio::spawn(read_rest(rd, stdin_tx, cancel_tx));
    let conn = Conn { tx, budget, cancel, stdin };
    dispatch(&agent, &peer, call, conn).await;
    if tunnel {
        let mut writer = writer;
        if tokio::time::timeout(Duration::from_secs(3), &mut writer).await.is_err() {
            writer.abort();
            let _ = writer.await;
        }
    } else {
        let _ = writer.await;
    }
    reader.abort();
    let _ = reader.await;
}

/// Reader after the call: streamed stdin goes on to the command, waiting while it does not take
/// it; anything else, or the end of the stream, cancels the call. Stdin over the limit, or past
/// the end of a command that stopped reading, is read and dropped, so the client never hangs.
async fn read_rest<R: AsyncRead + Unpin>(mut rd: R, mut stdin: Option<mpsc::Sender<StdinMsg>>, cancel: watch::Sender<bool>) {
    let streams = stdin.is_some();
    let mut total = 0u64;
    loop {
        match read_frame::<_, Request>(&mut rd).await {
            Ok(Some(Request::StdinData { data })) if streams => {
                let Some(bytes) = proto::b64_decode(&data) else { break };
                let Some(tx) = &stdin else { continue };
                total += bytes.len() as u64;
                if total > proto::MAX_STDIN_STREAM {
                    let _ = tx.send(StdinMsg::TooLarge).await;
                    stdin = None;
                } else if tx.send(StdinMsg::Data(bytes)).await.is_err() {
                    stdin = None;
                }
            }
            Ok(Some(Request::StdinEof)) if streams => {
                if let Some(tx) = stdin.take() {
                    let _ = tx.send(StdinMsg::Eof).await;
                }
            }
            _ => break,
        }
    }
    let _ = cancel.send(true);
}

async fn dispatch(agent: &Arc<Agent>, peer: &Peer, call: Request, mut conn: Conn) {
    match call {
        Request::Hello { proto: 0, .. } => {}
        Request::Hello { .. } => conn.send(Event::error(ErrorCode::BadRequest, "one hello per connection")),
        Request::StartTunnel(req) => {
            if let Err(r) = agent.start_tunnel(peer, req, &mut conn).await {
                conn.send(r.event());
            }
        }
        Request::ListTunnels(req) => conn.send(agent.list_tunnels(req)),
        Request::StopTunnel(req) => {
            // accept() authenticated the OS account. The caller's self-declared kind
            // is not an identity: check the stored owner kind, never the caller's label.
            if agent.tunnels.stop(&req.tunnel_id, true).await.is_ok() {
                conn.send(Event::TunnelStopped);
            } else {
                conn.send(Event::error(ErrorCode::NotFound, "no such CLI tunnel"));
            }
        }
        Request::Servers => {
            let servers = agent.servers();
            agent.journal.write(Entry { agent: &peer.agent, op: "servers", decision: "auto", ..Default::default() });
            conn.send(Event::Servers { servers });
        }
        Request::Groups => {
            let groups = agent.groups();
            agent.journal.write(Entry { agent: &peer.agent, op: "groups", decision: "auto", ..Default::default() });
            conn.send(Event::Groups { groups });
        }
        Request::Add { json, group } => {
            let mut cancel = conn.cancel.clone();
            match agent.add(peer, &json, &group, &mut cancel).await {
                Ok(servers) => conn.send(Event::Added { codes: servers.iter().map(|s| s.code.clone()).collect(), servers }),
                Err(r) => conn.send(r.event()),
            }
        }
        Request::Update(call) if peer.proto >= 2 => {
            let mut cancel = conn.cancel.clone();
            match agent.update(peer, call, &mut cancel).await {
                Ok((code, id, changed)) => conn.send(Event::Updated { code, id, changed }),
                Err(r) => conn.send(r.event()),
            }
        }
        Request::Run(req) => {
            if let Err(Refusal(code, message)) = agent.run(peer, req, &mut conn).await {
                conn.send(Event::error(code, message));
            }
        }
        Request::Update(_) | Request::StdinData { .. } | Request::StdinEof => {
            conn.send(Event::error(ErrorCode::BadRequest, "not a call"));
        }
    }
}
