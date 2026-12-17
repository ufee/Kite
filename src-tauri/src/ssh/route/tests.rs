//! Three actual SSH handshakes in memory. No sockets, system keys, agents or known_hosts.
use super::*;
use russh::{keys::ssh_key::private::Ed25519Keypair, server};
use tokio::io::{DuplexStream, copy_bidirectional, duplex};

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
        &mut self, channel: russh::Channel<server::Msg>, host: &str, port: u32, _: &str, _: u32,
        reply: server::ChannelOpenHandle, _: &mut server::Session,
    ) -> std::result::Result<(), Self::Error> {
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
    }).await.unwrap();
}
