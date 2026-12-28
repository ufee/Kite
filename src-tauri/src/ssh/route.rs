//! ProxyJump: only the first host is dialled locally. Each later handshake runs over a
//! direct-tcpip channel on the previous host; no remote shell, SFTP or agent forwarding there.
use super::*;

#[cfg(test)]
mod tests;

pub(super) struct Jump<H: client::Handler = Client> {
    pub code: String,
    pub handle: Handle<H>,
}

pub(super) enum Transport {
    Tcp(TcpStream),
    Channel(Box<russh::ChannelStream<client::Msg>>),
}

pub(super) async fn dial<H: client::Handler>(t: &Target, via: Option<&Jump<H>>) -> Result<Transport> {
    let addr = t.addr();
    let connect = async {
        if let Some(jump) = via {
            // Pass the name verbatim. Private DNS names belong to the jump host's network.
            let channel = jump.handle.channel_open_direct_tcpip(&t.host, u32::from(t.port), "127.0.0.1", 0).await
                .map_err(|e| Error::Net { addr: addr.clone(), reason: e.to_string() })?;
            return Ok(Transport::Channel(Box::new(channel.into_stream())));
        }
        let stream = TcpStream::connect((t.host.as_str(), t.port)).await
            .map_err(|e| Error::Net { addr: addr.clone(), reason: e.to_string() })?;
        let _ = stream.set_nodelay(true);
        #[cfg(windows)]
        let _ = socket2::SockRef::from(&stream).set_send_buffer_size(SEND_BUFFER);
        Ok(Transport::Tcp(stream))
    };
    let result = tokio::time::timeout(TCP_TIMEOUT, connect).await.unwrap_or_else(|_| Err(Error::Timeout { addr }));
    match via {
        Some(jump) => result.map_err(|e| Error::Jump { server: format!("{} → {}", jump.code, t.code), cause: Box::new(e) }),
        None => result,
    }
}

impl Ssh {
    /// A pending connection or an idle pool entry can outlive an edit to any ancestor.
    pub(crate) fn check_route(&self, id: &str, session: &Session) -> Result<()> {
        let store = self.app.state::<Arc<Store>>();
        if store.route_matches(id, &session.host, session.port, &session.route) { Ok(()) } else { Err(Error::RouteChanged) }
    }

    async fn jumps(&self, t: &Target) -> Result<Vec<Server>> {
        let Some(jump) = t.jump_server_id.clone() else { return Ok(Vec::new()) };
        let store = self.app.state::<Arc<Store>>().inner().clone();
        let (id, code) = (t.server.clone(), t.code.clone());
        tokio::task::spawn_blocking(move || {
            let routes = Routes::new(store.load_servers().ok_or(Error::ServerGone)?)?;
            Ok(routes.resolve(&id, &code, Some(&jump))?.into_iter().cloned().collect())
        }).await.map_err(Error::ssh)?
    }

    /// Each hop takes its own handshake permit and releases it before the next one starts.
    /// The new channel owns a sender to its parent, so dropping the last stream unwinds the
    /// entire private chain, including on cancellation. No pooled or visible jump sessions.
    pub(super) async fn handshake(self: &Arc<Self>, t: &Target, method: &Method, mode: HostMode) -> Result<(Shaken, Vec<Hop>)> {
        self.handshake_route(t, method, mode, self.jumps(t).await?).await
    }

    /// A tunnel uses the exact cards shown for approval, not a second resolution after the dialog.
    pub(super) async fn handshake_route(
        self: &Arc<Self>,
        t: &Target,
        method: &Method,
        mode: HostMode,
        hops: Vec<Server>,
    ) -> Result<(Shaken, Vec<Hop>)> {
        let mut via = None;
        let route: Vec<_> = hops.iter().map(Hop::from).collect();
        // A queued request may have been created before a direct card gained a jump.
        if !t.draft && !self.app.state::<Arc<Store>>().route_matches(&t.server, &t.host, t.port, &route) {
            return Err(Error::RouteChanged);
        }
        let mut verified = true;
        for server in hops {
            let mut hop = Self::target(&server, &server.default_user);
            // Prompts show the hop's code and address but belong to the destination for cancellation.
            hop.server.clone_from(&t.server);
            hop.tunnel.clone_from(&t.tunnel);
            self.log.ok(&t.code, "SSH", msg!("Промежуточный сервер: {server}", server = server.code));
            let step = async {
                let auth = Self::method_for(&server, &server.default_user).await?;
                let hop_mode = if mode == HostMode::Report { HostMode::ReportJump } else { mode };
                self.handshake_via(&hop, &auth, hop_mode, via.as_ref()).await
            }.await;
            let login = step.map_err(|cause| match cause {
                Error::Jump { .. } | Error::Cancelled => cause,
                _ => Error::Jump { server: server.code.clone(), cause: Box::new(cause) },
            })?;
            if matches!(login.seen, HostSeen::Unverified(_)) {
                return Err(Error::JumpRoute { server: server.code, problem: "unverified" });
            }
            verified &= matches!(login.seen, HostSeen::Known | HostSeen::Trusted);
            via = Some(Jump { code: server.code, handle: login.handle });
        }
        let mut login = self.handshake_via(t, method, mode, via.as_ref()).await?;
        if !verified && matches!(login.seen, HostSeen::Known | HostSeen::Trusted) {
            login.seen = HostSeen::Unchecked;
        }
        Ok((login, route))
    }
}
