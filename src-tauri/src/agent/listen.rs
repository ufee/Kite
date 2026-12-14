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
    sync::{Semaphore, mpsc, watch},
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
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        next.connect().await?;
        let conn = std::mem::replace(&mut next, create(false)?);
        let exe = proto::win::client_pid(&conn).and_then(proto::win::exe_of);
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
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
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (conn, _) = listener.accept().await?;
        if proto::unix::peer_uid(conn.as_raw_fd()).ok() != Some(me) {
            continue;
        }
        let exe = peer_exe(&conn);
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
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

/// What a call needs of its connection: a way to send events and a flag for "the client went away".
pub(super) struct Conn {
    tx: mpsc::UnboundedSender<Event>,
    pub cancel: watch::Receiver<bool>,
}

impl Conn {
    /// Never waits: a slow client must not hold up the SSH session the output comes from.
    pub fn send(&self, ev: Event) {
        let _ = self.tx.send(ev);
    }
}

async fn handle<S: AsyncRead + AsyncWrite + Send + 'static>(agent: Arc<Agent>, stream: S, exe: Option<String>) {
    let (mut rd, mut wr) = tokio::io::split(stream);
    let hello = tokio::time::timeout(Duration::from_millis(proto::HELLO_MS), read_frame::<_, Request>(&mut rd)).await;
    let Ok(Ok(Some(Request::Hello { proto: p, client, agent: name }))) = hello else { return };
    if p != PROTO && p + 1 != PROTO {
        let ev = Event::error(ErrorCode::Proto, format!("Kite speaks protocol {PROTO}; update kite-cli or Kite"));
        let _ = wr.write_all(&proto::encode(&ev).unwrap_or_default()).await;
        return;
    }
    let peer = Peer { agent: name.chars().filter(|c| !c.is_control()).take(64).collect(), client, exe, proto: p };
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let (cancel_tx, cancel) = watch::channel(false);
    // Writer: frames out until the call is done; a failed write means the client is gone. It
    // starts first: the client waits for the hello before it sends its call.
    let cancel_w = cancel_tx.clone();
    let writer = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let Ok(bytes) = proto::encode(&ev) else { continue };
            if wr.write_all(&bytes).await.is_err() || wr.flush().await.is_err() {
                let _ = cancel_w.send(true);
                break;
            }
        }
        let _ = wr.shutdown().await;
    });
    let _ = tx.send(Event::Hello { proto: PROTO, version: env!("CARGO_PKG_VERSION").to_owned() });
    let call = match tokio::time::timeout(CALL_TIMEOUT, read_frame::<_, Request>(&mut rd)).await {
        Ok(Ok(Some(r))) => r,
        Ok(Err(e)) => {
            let _ = tx.send(Event::error(ErrorCode::BadRequest, e.to_string()));
            Request::Hello { proto: 0, client, agent: String::new() }
        }
        _ => {
            drop(tx);
            let _ = writer.await;
            return;
        }
    };
    // Reader: anything after the call, or the end of the stream, cancels it.
    let reader = tokio::spawn(async move {
        let mut buf = [0u8; 256];
        loop {
            match rd.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        let _ = cancel_tx.send(true);
    });
    let conn = Conn { tx, cancel };
    dispatch(&agent, &peer, call, conn).await;
    let _ = writer.await;
    reader.abort();
}

async fn dispatch(agent: &Arc<Agent>, peer: &Peer, call: Request, mut conn: Conn) {
    match call {
        Request::Hello { proto: 0, .. } => {}
        Request::Hello { .. } => conn.send(Event::error(ErrorCode::BadRequest, "one hello per connection")),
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
