//! One runtime owns the entire private SSH chain, including russh's internal KEX tasks
//! (connect_stream does not expose their handles until the handshake completes).
use crate::store::Tunnel;
use russh::client::{Handle, Handler};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const CLIENTS: usize = 32;
#[cfg(not(test))]
const OPEN: Duration = Duration::from_secs(10);
#[cfg(test)]
const OPEN: Duration = Duration::from_millis(250);

pub(crate) fn isolated(stop: &CancellationToken, run: impl Future<Output = Result<(), String>>) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let result = rt.block_on(async {
        tokio::select! { biased; _ = stop.cancelled() => Ok(()), result = run => result }
    });
    // Dropping a current-thread scheduler synchronously drops every async task and its
    // sockets, even during KEX. Join blocking OS calls (e.g. DNS) too: the UI may
    // time out with "stopping", but must not see Stopped while work remains.
    #[cfg(test)]
    let metrics = rt.metrics();
    drop(rt);
    #[cfg(test)]
    assert_eq!(metrics.num_alive_tasks(), 0, "private SSH runtime leaked a task");
    result
}

pub(crate) fn bind(port: u16) -> Result<(TcpListener, u16), String> {
    let socket = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|e| if e.kind() == std::io::ErrorKind::AddrInUse { "port_busy".into() } else { e.to_string() })?;
    let port = socket.local_addr().map_err(|e| e.to_string())?.port();
    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
    Ok((TcpListener::from_std(socket).map_err(|e| e.to_string())?, port))
}

pub(crate) async fn serve<H: Handler + 'static>(
    listener: TcpListener,
    handle: Handle<H>,
    mut lost: watch::Receiver<bool>,
    preset: Tunnel,
    stop: CancellationToken,
    report: impl Fn(&'static str) + Send + Sync + 'static,
) -> Result<(), String> {
    let handle = Arc::new(handle);
    let report = Arc::new(report);
    let mut clients = JoinSet::new();
    let result = loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => break Ok(()),
            _ = lost.wait_for(|x| *x) => break Err("ssh_lost".into()),
            Some(outcome) = clients.join_next(), if !clients.is_empty() => {
                if !matches!(outcome, Ok(true)) { break Err("channel_stalled".into()); }
            }
            socket = listener.accept(), if clients.len() < CLIENTS => {
                let (stream, peer) = match socket { Ok(pair) => pair, Err(e) => break Err(e.to_string()) };
                clients.spawn(forward(stream, peer, handle.clone(), preset.clone(), report.clone()));
            }
        }
    };
    drop(listener);
    clients.shutdown().await;
    result
}

async fn forward<H: Handler>(
    mut stream: TcpStream,
    peer: SocketAddr,
    handle: Arc<Handle<H>>,
    preset: Tunnel,
    report: Arc<impl Fn(&'static str)>,
) -> bool {
    let open = handle.channel_open_direct_tcpip(preset.remote_host, preset.remote_port.into(), peer.ip().to_string(), peer.port().into());
    tokio::pin!(open);
    let channel = match timeout(OPEN, &mut open).await {
        Ok(Ok(channel)) => channel,
        Ok(Err(_)) => {
            report("channel_refused");
            return true;
        }
        Err(_) => {
            drop(stream);
            report("channel_timeout");
            // Never abandon a pending open on a live session. It still occupies a slot.
            return timeout(OPEN, async {
                match open.await {
                    Ok(channel) => channel.close().await.is_ok(),
                    Err(_) => true,
                }
            })
            .await
            .unwrap_or(false);
        }
    };
    let mut remote = channel.into_stream();
    if copy_bidirectional(&mut stream, &mut remote).await.is_err() {
        report("channel_failed");
    }
    true
}
