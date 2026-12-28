//! Three actual SSH handshakes in memory. No system keys, agents or known_hosts.
use super::*;
use crate::tunnel::forward;
use russh::{keys::ssh_key::private::Ed25519Keypair, server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::io::{DuplexStream, copy_bidirectional, duplex};
use tokio_util::sync::CancellationToken;

struct Gateway {
    user: &'static str,
    next: Option<(&'static str, DuplexStream)>,
}

impl server::Handler for Gateway {
    type Error = russh::Error;

    async fn auth_none(&mut self, user: &str) -> std::result::Result<server::Auth, Self::Error> {
        assert_eq!(user, self.user);
        Ok(server::Auth::Accept)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: russh::Channel<server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> std::result::Result<(), Self::Error> {
        if host == "pending.internal" {
            tokio::spawn(async move {
                let _keep = (reply, channel);
                std::future::pending::<()>().await;
            });
            return Ok(());
        }
        if host == "delay.internal" && self.user == "first" {
            self.user = "second";
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(350)).await;
                reply.accept().await;
                drop(channel);
            });
            return Ok(());
        }
        if matches!(host, "service.internal" | "delay.internal") && port == 5432 {
            let node = self.user;
            reply.accept().await;
            tokio::spawn(async move {
                let mut remote = channel.into_stream();
                remote.write_all(node.as_bytes()).await.unwrap();
                let mut request = Vec::new();
                if remote.read_to_end(&mut request).await.is_ok() && !request.is_empty() {
                    remote.write_all(&request).await.unwrap();
                    remote.shutdown().await.unwrap();
                }
            });
            return Ok(());
        }
        let Some((expected, mut peer)) = self.next.take() else { return Ok(()) };
        assert_eq!((host, port), (expected, 2222));
        reply.accept().await;
        tokio::spawn(async move {
            let _ = copy_bidirectional(&mut channel.into_stream(), &mut peer).await;
        });
        Ok(())
    }
}

struct Peer;
impl client::Handler for Peer {
    type Error = russh::Error;
    async fn check_server_key(&mut self, _: &PublicKeyOrCertificate) -> std::result::Result<bool, Self::Error> {
        Ok(true)
    }
}

fn serve(user: &'static str, next: Option<(&'static str, DuplexStream)>) -> DuplexStream {
    let (a, b) = duplex(64 * 1024);
    let mut seed = [0; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut seed).unwrap();
    let config = server::Config { keys: vec![Ed25519Keypair::from_seed(&seed).into()], ..Default::default() };
    tokio::spawn(async move {
        let session = server::run_stream(Arc::new(config), b, Gateway { user, next }).await.unwrap();
        let _ = session.await;
    });
    a
}

async fn login(stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static, user: &str) -> Jump<Peer> {
    let mut handle = client::connect_stream(Arc::default(), stream, Peer).await.unwrap();
    assert!(handle.authenticate_none(user).await.unwrap().success());
    Jump { code: user.into(), handle }
}

#[tokio::test]
async fn nested_transports_keep_parents_alive_and_never_fall_back() {
    tokio::time::timeout(Duration::from_secs(8), async {
        let db = serve("deploy", None);
        let edge = serve("ops", Some(("db.invalid", db)));
        let office = serve("admin", Some(("edge.invalid", edge)));
        let mut via = login(office, "admin").await;
        for (host, user) in [("edge.invalid", "ops"), ("db.invalid", "deploy")] {
            let t = Ssh::target(&Server { host: host.into(), port: 2222, ..Default::default() }, user);
            let Transport::Channel(stream) = dial(&t, Some(&via)).await.unwrap() else { panic!("direct route") };
            // Production does not retain parent handles after opening the next channel either.
            drop(via);
            via = login(stream, user).await;
        }
        let t = Ssh::target(&Server { code: "blocked".into(), host: "blocked.invalid".into(), ..Default::default() }, "root");
        assert!(matches!(dial(&t, Some(&via)).await, Err(Error::Jump { server, .. }) if server == "deploy → blocked"));
        via.handle.disconnect(Disconnect::ByApplication, "", "en").await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn local_forward_uses_only_last_node_and_drains_all_clients() {
    tokio::time::timeout(Duration::from_secs(12), async {
        for (jump,disconnect) in [(true,false),(false,true),(true,true),(false,false)] {
            let stop = CancellationToken::new();
            let running = stop.clone();
            let (ready, address) = tokio::sync::oneshot::channel();
            let (lost, rx) = watch::channel(false);
            let worker = tokio::task::spawn_blocking(move || forward::isolated(&running, async {
                let db = serve("deploy", None);
                let destination = if jump {
                    let via = login(serve("bastion", Some(("db.invalid",db))),"bastion").await;
                    let t = Ssh::target(&Server { host:"db.invalid".into(),port:2222,..Default::default() },"deploy");
                    let Transport::Channel(stream) = dial(&t, Some(&via)).await.unwrap() else { panic!("direct route") };
                    login(stream,"deploy").await
                } else { login(db,"deploy").await };
                let preset = serde_json::from_value(serde_json::json!({"id":"db","name":"DB","type":"local","localHost":"127.0.0.1","localPort":0,"remoteHost":"service.internal","remotePort":5432})).unwrap();
                let (listener,port) = forward::bind(0).unwrap();
                assert!(port > 0);
                assert!(forward::bind(port).is_err());
                ready.send(listener.local_addr().unwrap()).unwrap();
                forward::serve(listener,destination.handle,rx,preset,running.clone(),|e| panic!("{e}")).await
            }));
            let addr = address.await.unwrap();
            assert_eq!(addr.ip(),std::net::Ipv4Addr::LOCALHOST);
            let mut clients = Vec::new();
            for _ in 0..3 {
                let mut socket = TcpStream::connect(addr).await.unwrap();
                let mut answer = [0;6];
                socket.read_exact(&mut answer).await.unwrap();
                assert_eq!(&answer,b"deploy");
                clients.push(socket);
            }
            let mut one = clients.pop().unwrap();
            one.write_all(b"test").await.unwrap();
            one.shutdown().await.unwrap();
            let mut response = Vec::new();
            one.read_to_end(&mut response).await.unwrap();
            assert_eq!(response,b"test");
            clients[0].write_all(&[1; 8192]).await.unwrap();
            if disconnect { lost.send_replace(true); } else { stop.cancel(); }
            assert_eq!(worker.await.unwrap().is_err(),disconnect);
            for mut stream in clients { assert!(!matches!(stream.read(&mut [0]).await,Ok(1))); }
            let _again = forward::bind(addr.port()).unwrap();
        }
    }).await.unwrap();
}

#[tokio::test]
async fn cancellation_drops_internal_kex_and_only_its_own_prompt_and_permit() {
    struct Waiting(tokio::sync::oneshot::Sender<()>, OwnedSemaphorePermit);
    struct Pending(Option<Waiting>);
    impl client::Handler for Pending {
        type Error = russh::Error;
        async fn check_server_key(&mut self, _: &PublicKeyOrCertificate) -> std::result::Result<bool, Self::Error> {
            let Waiting(ready, _permit) = self.0.take().unwrap();
            ready.send(()).unwrap();
            std::future::pending().await
        }
    }
    let sem = Arc::new(Semaphore::new(2));
    let _neighbor = sem.clone().acquire_owned().await.unwrap();
    let permit = sem.clone().acquire_owned().await.unwrap();
    let (ready, started) = tokio::sync::oneshot::channel();
    let stop = CancellationToken::new();
    let running = stop.clone();
    let worker = tokio::task::spawn_blocking(move || {
        forward::isolated(&running, async {
            let _ = client::connect_stream(Arc::default(), serve("deploy", None), Pending(Some(Waiting(ready, permit)))).await;
            panic!("KEX completed");
        })
    });
    tokio::time::timeout(Duration::from_secs(4), started).await.unwrap().unwrap();
    assert_eq!(sem.available_permits(), 0);
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(3), worker).await.unwrap().unwrap().unwrap();
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test]
async fn late_channel_does_not_capture_the_next_request() {
    tokio::time::timeout(Duration::from_secs(3),async {
        let server = login(serve("first",None),"first").await;
        let (listener,port) = forward::bind(0).unwrap();
        let preset = serde_json::from_value(serde_json::json!({"id":"a","name":"A","type":"local","localHost":"127.0.0.1","localPort":0,"remoteHost":"delay.internal","remotePort":5432})).unwrap();
        let (_tx,rx) = watch::channel(false);
        let (error,mut errors) = tokio::sync::mpsc::unbounded_channel();
        let stop = CancellationToken::new();
        let task = tokio::spawn(forward::serve(listener,server.handle,rx,preset,stop.clone(),move |e| { error.send(e).unwrap(); }));
        let addr = (std::net::Ipv4Addr::LOCALHOST,port);
        let mut first = TcpStream::connect(addr).await.unwrap();
        assert_eq!(errors.recv().await,Some("channel_timeout"));
        assert_eq!(first.read(&mut [0]).await.unwrap(),0);
        let mut second = TcpStream::connect(addr).await.unwrap();
        let mut text = [0;6];
        second.read_exact(&mut text).await.unwrap();
        assert_eq!(&text,b"second");
        tokio::time::sleep(Duration::from_millis(150)).await;
        stop.cancel();
        task.await.unwrap().unwrap();
    }).await.unwrap();
}

#[tokio::test]
async fn stop_during_pending_open_or_stalled_open_releases_socket() {
    tokio::time::timeout(Duration::from_secs(6), async {
        for cancel in [true,false] {
            let stop = CancellationToken::new();
            let running = stop.clone();
            let (ready,address) = tokio::sync::oneshot::channel();
            let (signal,mut errors) = tokio::sync::mpsc::unbounded_channel();
            let worker = tokio::task::spawn_blocking(move || forward::isolated(&running, async {
                let destination = login(serve("deploy",None),"deploy").await;
                let (listener,port) = forward::bind(0).unwrap();
                let preset = serde_json::from_value(serde_json::json!({"id":"a","name":"A","type":"local","localHost":"127.0.0.1","localPort":0,"remoteHost":"pending.internal","remotePort":5432})).unwrap();
                let (_tx,rx) = watch::channel(false);
                ready.send(port).unwrap();
                forward::serve(listener,destination.handle,rx,preset,running.clone(),move |e| { signal.send(e).unwrap(); }).await
            }));
            let port = address.await.unwrap();
            let mut socket = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,port)).await.unwrap();
            assert_eq!(errors.recv().await,Some("channel_timeout"));
            assert_eq!(socket.read(&mut [0]).await.unwrap(),0);
            if cancel { stop.cancel(); }
            assert_eq!(worker.await.unwrap(),if cancel { Ok(()) } else { Err("channel_stalled".into()) });
            let _again = forward::bind(port).unwrap();
        }
    }).await.unwrap();
}
