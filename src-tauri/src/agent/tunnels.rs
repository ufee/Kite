//! The gateway never accepts a bind address, credentials or a user override. Only
//! destination policy applies; hop details are for the local confirmation window.
use super::*;
use crate::{
    store::Tunnel,
    tunnel::{Source, Status},
};
use kite_agent_proto::{ListTunnels, StartTunnel, TunnelInfo};

fn info(server: &str, preset: &Tunnel, run: Option<&Status>) -> TunnelInfo {
    TunnelInfo {
        server_id: server.into(),
        preset_id: match run {
            Some(r) => r.preset_id.clone(),
            None => Some(preset.id.clone()),
        },
        tunnel_id: run.map(|r| r.id.clone()),
        name: preset.name.clone(),
        local_host: "127.0.0.1".into(),
        local_port: run.and_then(|r| r.port).unwrap_or(preset.local_port),
        remote_host: preset.remote_host.clone(),
        remote_port: preset.remote_port,
        state: run.map_or("stopped", |r| r.state).into(),
        owner: run.and_then(|r| r.agent),
    }
}

fn source(req: &StartTunnel) -> Result<Source<'_>, Refusal> {
    let bad = || Refusal::new(ErrorCode::BadRequest, "use preset_id or local_port, remote_host and remote_port");
    match (&req.preset_id, req.local_port, &req.remote_host, req.remote_port) {
        (Some(id), None, None, None) if req.name.is_none() => Ok(Source::Preset(id)),
        (None, Some(local_port), Some(host), Some(remote_port)) => {
            let t = Tunnel {
                id: "temporary".into(),
                name: req.name.clone().unwrap_or_else(|| format!("{host}:{remote_port}")),
                local_host: "127.0.0.1".into(),
                local_port,
                remote_host: host.clone(),
                remote_port,
                auto_start: false,
                kind: "local".into(),
            };
            t.validate().map_err(|_| bad())?;
            Ok(Source::Temporary(t))
        }
        _ => Err(bad()),
    }
}

impl Agent {
    pub(super) fn list_tunnels(&self, req: ListTunnels) -> Event {
        let (cards, active) = self.tunnels.visible(req.server_id.as_deref());
        let mut tunnels = Vec::new();
        for server in cards {
            for preset in server.tunnels {
                tunnels.push(info(&server.id, &preset, None));
            }
        }
        for status in active {
            tunnels.push(info(&status.server_id, &status.preset, Some(&status)));
        }
        let event = Event::Tunnels { tunnels };
        if kite_agent_proto::encode(&event).is_err() {
            return Event::error(ErrorCode::TooLarge, "filter by server_id");
        }
        event
    }

    pub(super) async fn start_tunnel(&self, peer: &Peer, req: StartTunnel, conn: &mut listen::Conn) -> Result<(), Refusal> {
        let unavailable = || Refusal::new(ErrorCode::Denied, "tunnel unavailable or access denied");
        let mut lease = self
            .tunnels
            .start(&req.server_id, source(&req)?, Some(peer.client))
            .map_err(|e| if e == "busy" { Refusal::new(ErrorCode::Busy, "tunnel busy") } else { unavailable() })?
            .ok_or_else(unavailable)?;
        let plan = &lease.plan;
        let s = &plan.server;
        let t = &plan.status.preset;
        let address = format!("127.0.0.1:{} -> {}:{}; until disconnect", t.local_port, t.remote_host, t.remote_port);
        let log = |decision| {
            self.journal.write(journal::Entry {
                agent: &peer.agent,
                op: "start_tunnel",
                server: &s.code,
                user: &s.default_user,
                command: &address,
                decision,
                ..Default::default()
            })
        };
        if plan.mode == TunnelMode::Ask {
            let mut view = AskView::new("tunnel", peer);
            view.server_id = s.id.clone();
            view.server = s.code.clone();
            view.group = s.group.clone();
            view.host = s.host.clone();
            view.port = s.port;
            view.user = s.default_user.clone();
            view.route = plan.hops.iter().map(|h| format!("{}@{}:{}", h.default_user, h.host, h.port)).collect();
            view.tunnel = Some(info(&s.id, t, Some(&plan.status)));
            conn.send(Event::Pending);
            match self.ask_until(view, &mut conn.cancel, &lease.stop).await {
                Ok(Answer::Run) => log("once"),
                Err(r) => {
                    log("cancelled");
                    return Err(r);
                }
                _ => {
                    log("denied");
                    return Err(unavailable());
                }
            }
        } else {
            log("auto");
        }
        if *conn.cancel.borrow() || lease.stop.is_cancelled() {
            return Err(unavailable());
        }
        lease.approve.take().ok_or_else(unavailable)?.send(()).map_err(|_| unavailable())?;
        let mut sent = false;
        loop {
            tokio::select! {
                biased;
                _ = fired(&mut conn.cancel) => { lease.stop.cancel();
                    while lease.changes.changed().await.is_ok() {}
                    // A Stop frame on this lease cancels only this run. Acknowledge only
                    // after the transport is gone and the port can be bound again.
                    if sent { conn.send(Event::TunnelStopped); }
                    return Ok(()); }
                changed = lease.changes.changed() => {
                    if changed.is_err() { return Err(unavailable()); }
                    let row = lease.changes.borrow_and_update().clone();
                    match row.state {
                        "active" if !sent && !lease.stop.is_cancelled() => {
                            conn.send(Event::TunnelReady { tunnel:info(&s.id,t,Some(&row)) });
                            sent = true;
                        }
                        "stopped" if sent => { conn.send(Event::TunnelStopped); return Ok(()); }
                        "error" | "stopped" => return Err(unavailable()),
                        _ => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_never_grant_tunnels() {
        let mut policy: Policy = serde_json::from_str(r#"{"enabled":true,"confirm":false,"groups":{"a":"trusted"}}"#).unwrap();
        assert_eq!(policy.tunnel_mode("a"), TunnelMode::Deny);
        policy.tunnels.insert("a".into(), TunnelMode::Ask);
        for mode in [Mode::Trusted, Mode::Ask, Mode::Ask30, Mode::Hidden, Mode::List] {
            policy.groups.insert("a".into(), mode);
            assert_eq!(policy.tunnel_mode("a"), if matches!(mode, Mode::Hidden | Mode::List) { TunnelMode::Deny } else { TunnelMode::Ask });
        }
        policy.enabled = false;
        policy.groups.insert("a".into(), Mode::Trusted);
        assert_eq!(policy.tunnel_mode("a"), TunnelMode::Deny);
    }
    #[test]
    fn presets_never_take_overrides() {
        let mut req = StartTunnel { server_id: "a".into(), preset_id: Some("p".into()), ..Default::default() };
        assert!(source(&req).is_ok());
        req.local_port = Some(0);
        assert!(source(&req).is_err());
        req.preset_id = None;
        assert!(source(&req).is_err());
        req.remote_host = Some("db".into());
        req.remote_port = Some(5432);
        assert!(matches!(source(&req),Ok(Source::Temporary(t)) if t.local_host == "127.0.0.1"));
    }
}
