//! Local forwards are independent of pooled SSH sessions. The registry lock linearizes
//! reservation, policy/card changes, Stop and bind. No SSH or user interaction under it.
pub(crate) mod forward;

use crate::{
    agent::{Policy, TunnelMode},
    ssh::Ssh,
    store::{Hop, Routes, Server, ServerConfig, Tunnel},
};
use kite_agent_proto::ClientKind;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tauri::Emitter;
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;

pub enum Source<'a> {
    Preset(&'a str),
    Temporary(Tunnel),
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: String,
    pub server_id: String,
    pub preset_id: Option<String>,
    pub preset: Tunnel,
    pub agent: Option<ClientKind>,
    pub state: &'static str,
    pub port: Option<u16>,
    pub error: Option<String>,
    pub channel_error: Option<&'static str>,
}

#[derive(Clone)]
pub struct Plan {
    pub server: Server,
    pub hops: Vec<Server>,
    pub status: Status,
    pub mode: TunnelMode,
}

impl Plan {
    fn current(&self, cfg: &ServerConfig) -> bool {
        let same = |old: &Server| {
            cfg.servers.iter().any(|new| {
                new.id == old.id
                    && Hop::from(new) == Hop::from(old)
                    && new.jump_server_id == old.jump_server_id
                    && new.key_mode == old.key_mode
                    && new.key_file == old.key_file
                    && new.auth_pass == old.auth_pass
                    && new.users == old.users
            })
        };
        same(&self.server)
            && self.hops.iter().all(same)
            && cfg.servers.iter().any(|s| {
                s.id == self.server.id
                    && (self.status.agent.is_none() || s.group == self.server.group)
                    && (self.status.preset_id.is_none() || s.tunnels.contains(&self.status.preset))
            })
    }
}

struct Entry {
    plan: Plan,
    stop: CancellationToken,
    changes: watch::Sender<Status>,
}

/// The gateway owns this lease until EOF; GUI starts have no such owner.
pub struct Lease {
    pub plan: Plan,
    pub approve: Option<oneshot::Sender<()>>,
    pub stop: CancellationToken,
    pub changes: watch::Receiver<Status>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct Login {
    token: CancellationToken,
    parents: Vec<String>,
    last: Option<u64>,
}

#[derive(Default)]
struct Registry {
    cfg: ServerConfig,
    policy: Policy,
    strict: Option<bool>,
    exiting: bool,
    entries: HashMap<String, Entry>,
    errors: HashMap<String, Status>,
    // Acquired before an interactive login, invalidated before taking the Stop snapshot.
    generations: HashMap<String, Login>,
    disconnecting: HashSet<String>,
}

pub struct TunnelManager {
    ssh: Arc<Ssh>,
    registry: Mutex<Registry>,
}

fn run_id() -> Result<String, String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0; 16];
    SystemRandom::new().fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(format!("run-{:032x}", u128::from_be_bytes(bytes)))
}

impl TunnelManager {
    pub fn new(ssh: Arc<Ssh>, cfg: ServerConfig, policy: Policy) -> Arc<Self> {
        Arc::new(Self { ssh, registry: Mutex::new(Registry { cfg, policy, ..Default::default() }) })
    }
    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn emit(&self) {
        let _ = self.ssh.app.emit("tunnel://changed", ());
    }

    pub fn list(&self) -> Vec<Status> {
        let r = self.lock();
        r.entries.values().map(|e| e.changes.borrow().clone()).chain(r.errors.values().cloned()).collect()
    }

    pub fn save(
        &self,
        cfg: ServerConfig,
        policy: &Policy,
        persist: impl FnOnce(&ServerConfig) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let mut r = self.lock();
        for entry in r.entries.values() {
            let p = &entry.plan;
            if p.status.preset_id.is_some()
                && cfg
                    .servers
                    .iter()
                    .any(|s| s.id == p.server.id && s.tunnels.iter().any(|t| t.id == p.status.preset.id && *t != p.status.preset))
            {
                return Err(std::io::Error::other("stop the tunnel before editing its preset"));
            }
        }
        persist(&cfg)?;
        r.set_policy(policy.clone());
        r.apply(cfg);
        Ok(())
    }

    pub fn policy(&self, policy: Policy) {
        let mut r = self.lock();
        r.set_policy(policy);
    }

    pub fn strict(&self, on: bool) {
        let mut r = self.lock();
        r.set_strict(on);
        self.ssh.set_strict(on);
    }

    pub fn visible(&self, server: Option<&str>) -> (Vec<Server>, Vec<Status>) {
        let r = self.lock();
        if r.strict != Some(true) || r.cfg.check_tunnels().is_err() {
            return Default::default();
        }
        let cards: Vec<_> = r
            .cfg
            .servers
            .iter()
            .filter(|s| server.is_none_or(|id| id == s.id) && r.policy.tunnel_mode(&s.group) != TunnelMode::Deny)
            .cloned()
            .collect();
        let runs = r
            .entries
            .values()
            .filter(|e| !e.stop.is_cancelled() && cards.iter().any(|s| s.id == e.plan.server.id))
            .map(|e| e.changes.borrow().clone())
            .collect();
        (cards, runs)
    }

    pub fn start(self: &Arc<Self>, server: &str, preset: Source<'_>, agent: Option<ClientKind>) -> Result<Option<Lease>, String> {
        let lease = self.lock().reserve(server, preset, agent)?;
        Ok(self.launch(lease))
    }

    fn launch(self: &Arc<Self>, mut lease: Lease) -> Option<Lease> {
        let (tx, rx) = oneshot::channel();
        let (manager, plan, stop) = (self.clone(), lease.plan.clone(), lease.stop.clone());
        self.emit();
        tauri::async_runtime::spawn(async move {
            let id = plan.status.id.clone();
            let worker = manager.clone();
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => Ok(()),
                approved = rx => if approved.is_ok() {
                    tokio::task::spawn_blocking(move || forward::isolated(&stop, worker.run(plan,stop.clone()))).await.unwrap_or_else(|e| Err(e.to_string()))
                } else { Ok(()) }
            };
            manager.finish(&id, result.err());
        });
        if lease.plan.status.agent.is_some() {
            lease.approve = Some(tx);
            Some(lease)
        } else {
            // No gateway lease: GUI runs live until explicit Stop or invalidation.
            lease.stop = CancellationToken::new();
            let _ = tx.send(());
            None
        }
    }

    fn check(&self, r: &Registry, p: &Plan) -> Result<(), String> {
        if r.exiting
            || !p.current(&r.cfg)
            || r.entries.get(&p.status.id).is_none_or(|e| e.stop.is_cancelled())
            || (p.status.agent.is_some() && (r.strict != Some(true) || r.policy.tunnel_mode(&p.server.group) != p.mode))
        {
            return Err("cancelled".into());
        }
        Ok(())
    }

    async fn run(self: Arc<Self>, plan: Plan, stop: CancellationToken) -> Result<(), String> {
        self.check(&self.lock(), &plan)?;
        let login = self.ssh.open_tunnel(&plan.server, &plan.hops, plan.status.agent.is_some(), stop.clone());
        let (handle, lost) =
            tokio::time::timeout(Duration::from_secs(300), login).await.map_err(|_| "ssh_timeout")?.map_err(|e| e.to_string())?;
        let id = plan.status.id.clone();
        let listener = {
            let r = self.lock();
            self.check(&r, &plan)?;
            if *lost.borrow() || handle.is_closed() {
                return Err("ssh_lost".into());
            }
            let (socket, port) = forward::bind(plan.status.preset.local_port)?;
            r.entries[&id].changes.send_modify(|s| {
                s.port = Some(port);
                s.state = "active";
            });
            socket
        };
        self.emit();
        forward::serve(listener, handle, lost, plan.status.preset, stop, move |reason| {
            if let Some(e) = self.lock().entries.get(&id) {
                e.changes.send_modify(|s| s.channel_error = Some(reason));
            }
            self.emit();
        })
        .await
    }

    fn finish(&self, id: &str, error: Option<String>) {
        let mut r = self.lock();
        let Some(entry) = r.entries.remove(id) else {
            return;
        };
        let mut status = entry.plan.status;
        status.error = error.filter(|_| !entry.stop.is_cancelled());
        status.state = if status.error.is_some() { "error" } else { "stopped" };
        if status.error.is_some() && status.agent.is_none() {
            r.errors.insert(status.preset.id.clone(), status.clone());
        }
        entry.changes.send_replace(status);
        drop(entry.changes);
        drop(r);
        self.emit();
    }

    pub async fn stop(&self, id: &str, cli: bool) -> Result<(), String> {
        let mut done = {
            let r = self.lock();
            let e = r.entries.get(id).filter(|e| !cli || e.plan.status.agent == Some(ClientKind::Cli)).ok_or("unavailable")?;
            e.stop.cancel();
            e.changes.subscribe()
        };
        tokio::time::timeout(Duration::from_secs(5), async { while done.changed().await.is_ok() {} })
            .await
            .map_err(|_| "stopping".to_owned())
    }

    pub fn begin_interactive(&self, id: &str) -> Option<CancellationToken> {
        self.lock().begin_interactive(id)
    }

    pub fn interactive(self: &Arc<Self>, id: &str, user: &str, generation: CancellationToken, epoch: u64) {
        let starts = self.lock().auto_start(id, user, generation, epoch);
        for lease in starts {
            self.launch(lease);
        }
    }

    pub async fn disconnect(&self, server: Option<&str>) -> Result<(), crate::error::Error> {
        let waits: Vec<_> = {
            let mut r = self.lock();
            if let Some(id) = server {
                if !r.disconnecting.insert(id.into()) {
                    return Err(crate::error::Error::Cancelled);
                }
                r.invalidate(&HashSet::from([id.to_owned()]));
            } else {
                r.exiting = true;
            }
            r.entries
                .values()
                .filter(|e| server.is_none_or(|id| e.plan.server.id == id || e.plan.hops.iter().any(|s| s.id == id)))
                .map(|e| {
                    e.stop.cancel();
                    e.changes.subscribe()
                })
                .collect()
        };
        // Forced cancellation is already in effect. An OS resolver may still be
        // returning; keep that worker tracked and its reservation until it joins.
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            if let Some(id) = server {
                self.ssh.disconnect(id, None).await;
            }
            for mut done in waits {
                while done.changed().await.is_ok() {}
            }
        })
        .await;
        if let Some(id) = server {
            self.lock().disconnecting.remove(id);
        }
        result.map_err(|_| crate::error::Error::Timeout { addr: server.unwrap_or_default().into() })
    }
}

impl Registry {
    fn set_strict(&mut self, on: bool) {
        if self.strict.replace(on).is_some_and(|prev| prev != on) {
            for e in self.entries.values() {
                e.stop.cancel();
            }
        }
    }

    fn set_policy(&mut self, policy: Policy) {
        for e in self.entries.values() {
            if e.plan.status.agent.is_some() && policy.tunnel_mode(&e.plan.server.group) != e.plan.mode {
                e.stop.cancel();
            }
        }
        self.policy = policy;
    }

    fn apply(&mut self, cfg: ServerConfig) {
        let r = self;
        for e in r.entries.values() {
            if !e.plan.current(&cfg) {
                e.stop.cancel();
            }
        }
        r.errors.retain(|_, row| cfg.servers.iter().any(|s| s.id == row.server_id && s.tunnels.contains(&row.preset)));
        let by_id: HashMap<_, _> = cfg.servers.iter().map(|n| (&n.id, n)).collect();
        let changed: HashSet<_> = r
            .cfg
            .servers
            .iter()
            .filter(|s| by_id.get(&s.id).is_none_or(|n| Hop::from(*s) != Hop::from(*n) || s.jump_server_id != n.jump_server_id))
            .map(|s| s.id.clone())
            .collect();
        r.invalidate(&changed);
        r.cfg = cfg;
    }

    // A login through a changed or disconnected parent is stale too, even if the
    // destination card itself hasn't changed. Use the pre-change route snapshot.
    fn invalidate(&mut self, changed: &HashSet<String>) {
        if changed.is_empty() {
            return;
        }
        self.generations.retain(|id, login| {
            if changed.contains(id) || login.parents.iter().any(|p| changed.contains(p)) {
                login.token.cancel();
                return false;
            }
            true
        });
    }

    fn begin_interactive(&mut self, id: &str) -> Option<CancellationToken> {
        if self.exiting || self.disconnecting.contains(id) {
            return None;
        }
        if let Some(login) = self.generations.get(id) {
            return Some(login.token.clone());
        }
        let card = self.cfg.servers.iter().find(|s| s.id == id)?;
        let routes = Routes::new(self.cfg.clone()).ok()?;
        let parents: Vec<_> =
            routes.resolve(id, &card.code, card.jump_server_id.as_deref()).ok()?.into_iter().map(|s| s.id.clone()).collect();
        if parents.iter().any(|p| self.disconnecting.contains(p)) {
            return None;
        }
        let token = CancellationToken::new();
        self.generations.insert(id.into(), Login { token: token.clone(), parents, last: None });
        Some(token)
    }

    // Reserve in the same critical section as marking this explicit connection.
    fn auto_start(&mut self, id: &str, user: &str, generation: CancellationToken, epoch: u64) -> Vec<Lease> {
        if generation.is_cancelled() || self.exiting {
            return vec![];
        }
        let Some(card) = self.cfg.servers.iter().find(|s| s.id == id && s.default_user == user) else {
            return vec![];
        };
        let Some(login) = self.generations.get_mut(id) else { return vec![] };
        if login.last.is_some_and(|last| last >= epoch) {
            return vec![];
        }
        login.last = Some(epoch);
        let presets: Vec<_> = card.tunnels.iter().filter(|t| t.auto_start).map(|t| t.id.clone()).collect();
        presets.iter().filter_map(|key| self.reserve(id, Source::Preset(key), None).ok()).collect()
    }

    fn reserve(&mut self, id: &str, preset: Source<'_>, agent: Option<ClientKind>) -> Result<Lease, String> {
        let r = self;
        let server = r.cfg.servers.iter().find(|s| s.id == id).ok_or("unavailable")?.clone();
        let mode = r.policy.tunnel_mode(&server.group);
        if r.exiting || r.disconnecting.contains(id) || (agent.is_some() && (r.strict != Some(true) || mode == TunnelMode::Deny)) {
            return Err("unavailable".into());
        }
        if server.host.trim().is_empty()
            || server.port == 0
            || server.default_user.trim().is_empty()
            || !server.users.iter().any(|u| u.name == server.default_user)
        {
            return Err("invalid server".into());
        }
        r.cfg.check_tunnels()?;
        let routes = Routes::new(r.cfg.clone()).map_err(|e| e.to_string())?;
        let hops: Vec<_> =
            routes.resolve(id, &server.code, server.jump_server_id.as_deref()).map_err(|e| e.to_string())?.into_iter().cloned().collect();
        if hops.iter().any(|s: &Server| r.disconnecting.contains(&s.id)) {
            return Err("unavailable".into());
        }
        let (preset_id, preset) = match preset {
            Source::Preset(key) => (Some(key.to_owned()), server.tunnels.iter().find(|t| t.id == key).ok_or("unknown preset")?.clone()),
            Source::Temporary(t) => (None, t),
        };
        preset.validate()?;
        if r.entries.len() >= 64
            || (agent.is_some() && r.entries.values().filter(|e| e.plan.status.agent.is_some()).count() >= 5)
            || (preset_id.is_some() && r.entries.values().any(|e| e.plan.status.preset_id == preset_id))
        {
            return Err("busy".into());
        }
        let status = Status {
            id: run_id()?,
            server_id: id.into(),
            preset_id,
            preset,
            agent,
            state: "starting",
            port: None,
            error: None,
            channel_error: None,
        };
        if status.preset_id.is_some() {
            r.errors.remove(&status.preset.id);
        }
        let (tx, changes) = watch::channel(status.clone());
        let stop = CancellationToken::new();
        let plan = Plan { server, hops, status, mode };
        r.entries.insert(plan.status.id.clone(), Entry { plan: plan.clone(), stop: stop.clone(), changes: tx });
        Ok(Lease { plan, approve: None, changes, stop })
    }
}

#[cfg(test)]
mod tests;
