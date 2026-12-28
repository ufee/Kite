//! AI agents: a local gateway that `kite-cli` (CLI and MCP) talks to. Design in `docs/ai-agents.md`.
//!
//! The gateway lists servers and groups without secrets, runs a command on a server over the
//! session Kite already has (keys, passwords and the agent never leave Kite), and hands servers
//! to the import dialog. What an agent may do is set per group; a command in an "ask" group waits
//! for the person in a dialog. The channel is private to the user: see `listen`.

mod exec;
mod journal;
mod listen;
mod tunnels;

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use kite_agent_proto::{CardId, ClientKind, ErrorCode, Event, GroupInfo, Mode, ServerInfo, UpdateCall};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::sync::{Semaphore, oneshot, watch};

use crate::{
    log::Log,
    ssh::Ssh,
    store::{Hop, Routes, Server, ServerConfig, Store, import},
};

/// Commands running at once, over all servers.
const COMMANDS: usize = 4;
/// Commands running at once on one session.
const PER_SESSION: usize = 2;
/// How long a request may wait for the person; the dialog itself gives up after 2 minutes shown.
const ASK_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// "Allow for 30 minutes".
const GRANT: Duration = Duration::from_secs(30 * 60);
const POLICY_FILE: &str = "agent.json";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TunnelMode {
    #[default]
    Deny,
    Ask,
    Allow,
}

/// What agents may do, per group. Groups not listed are hidden; so is everything while off.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Policy {
    pub enabled: bool,
    /// Off: the asking groups run commands without the dialog, as trusted ones do.
    pub confirm: bool,
    pub groups: BTreeMap<String, Mode>,
    pub tunnels: BTreeMap<String, TunnelMode>,
}

impl Default for Policy {
    fn default() -> Self {
        Self { enabled: false, confirm: true, groups: BTreeMap::new(), tunnels: BTreeMap::new() }
    }
}

impl Policy {
    // A name that disappeared cannot confer access on a future, unrelated group.
    fn reconcile(&mut self, old: &[String], new: &[String], rename: Option<(String, String)>) {
        let keep = |g: &String| old.contains(g) && new.contains(g);
        let mut next = self.clone();
        next.groups.retain(|g, _| keep(g));
        next.tunnels.retain(|g, _| keep(g));
        if let Some((from, to)) = rename
            && old.contains(&from)
            && !new.contains(&from)
            && !old.contains(&to)
            && new.contains(&to)
        {
            if let Some(m) = self.groups.get(&from) {
                next.groups.insert(to.clone(), *m);
            }
            if let Some(m) = self.tunnels.get(&from) {
                next.tunnels.insert(to, *m);
            }
        }
        *self = next;
    }

    // Revoke stale names before changing the cards on disk. A crash between the
    // two renames may lose a grant, but must never grant it to a recreated group.
    fn save_with_cards(&self, path: &std::path::Path, next: &Self, save: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<()> {
        if self == next {
            return save();
        }
        let old = serde_json::to_vec_pretty(self)?;
        crate::store::write_atomic(path, &serde_json::to_vec_pretty(next)?)?;
        if let Err(error) = save() {
            crate::store::write_atomic(path, &old)
                .map_err(|rollback| std::io::Error::other(format!("{error}; restoring agent policy failed: {rollback}")))?;
            return Err(error);
        }
        Ok(())
    }

    pub fn tunnel_mode(&self, group: &str) -> TunnelMode {
        if matches!(self.mode(group), Mode::Hidden | Mode::List) {
            return TunnelMode::Deny;
        }
        self.tunnels.get(group).copied().unwrap_or_default()
    }

    pub fn mode(&self, group: &str) -> Mode {
        if !self.enabled {
            return Mode::Hidden;
        }
        match self.groups.get(group).copied().unwrap_or_default() {
            Mode::Ask | Mode::Ask30 if !self.confirm => Mode::Trusted,
            m => m,
        }
    }
}

/// Who is at the other end of a connection: what it calls itself and the program that opened it.
#[derive(Clone, Debug)]
pub struct Peer {
    pub agent: String,
    pub client: ClientKind,
    pub exe: Option<String>,
    /// The wire version it spoke.
    pub proto: u32,
}

impl Peer {
    /// The CLI on proto 2: streamed stdin, output without the cap, `timeout: 0`, waiting for a slot.
    fn streams(&self) -> bool {
        self.client == ClientKind::Cli && self.proto >= 2
    }
}

/// A request waiting for the person, as the dialog shows it.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AskView {
    pub id: u64,
    /// `run`, `add`, `update` or `tunnel`.
    pub kind: &'static str,
    pub agent: String,
    pub client: ClientKind,
    pub exe: Option<String>,
    pub server: String,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub command: String,
    /// Bytes of stdin text the command gets.
    pub stdin: usize,
    /// The command gets a stream on stdin, its size unknown.
    pub stdin_stream: bool,
    /// The group allows "for 30 minutes".
    pub allow30: bool,
    /// `add` or `update` without a question: the window saves by itself and answers.
    pub auto: bool,
    /// `add`: the servers, already checked.
    pub servers: Vec<import::Parsed>,
    /// `update`: the card, its address before, and what changes (`host`, `port`, `user`); `host`,
    /// `port` and `user` above hold the new values.
    pub server_id: String,
    pub old_host: String,
    pub old_port: u16,
    pub changed: Vec<String>,
    pub tunnel: Option<kite_agent_proto::TunnelInfo>,
    pub route: Vec<String>,
}

impl AskView {
    fn new(kind: &'static str, peer: &Peer) -> Self {
        Self {
            id: 0,
            kind,
            agent: peer.agent.clone(),
            client: peer.client,
            exe: peer.exe.clone(),
            server: String::new(),
            group: String::new(),
            host: String::new(),
            port: 0,
            user: String::new(),
            command: String::new(),
            stdin: 0,
            stdin_stream: false,
            allow30: false,
            auto: false,
            servers: Vec::new(),
            server_id: String::new(),
            old_host: String::new(),
            old_port: 0,
            changed: Vec::new(),
            tunnel: None,
            route: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "answer")]
pub enum Answer {
    Run,
    Allow30,
    Deny,
    /// `add`: what the import dialog saved.
    Added { codes: Vec<String> },
    /// `update`: the window saved the card.
    Updated,
}

/// A command running for an agent: the status bar shows these, "Stop all" stops them.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub id: u64,
    pub agent: String,
    pub server: String,
    pub user: String,
    pub command: String,
    /// Unix time in ms.
    pub since: u64,
}

struct Open {
    view: AskView,
    tx: oneshot::Sender<Answer>,
}

struct Grant {
    until: Instant,
    host: String,
    port: u16,
    route: Vec<Hop>,
}

impl Grant {
    fn new(server: &Server, route: &[Hop]) -> Self {
        Self { until: Instant::now() + GRANT, host: server.host.trim().to_owned(), port: server.port, route: route.to_vec() }
    }

    fn allows(&self, server: &Server, route: &[Hop]) -> bool {
        self.until > Instant::now() && self.host == server.host.trim() && self.port == server.port && self.route == route
    }
}

pub struct Agent {
    app: AppHandle,
    ssh: Arc<Ssh>,
    store: Arc<Store>,
    log: Arc<Log>,
    dir: PathBuf,
    policy: Mutex<Policy>,
    pub tunnels: Arc<crate::tunnel::TunnelManager>,
    /// "Allow for 30 minutes": server id and user, until.
    grants: Mutex<HashMap<(String, String), Grant>>,
    asks: Mutex<HashMap<u64, Open>>,
    running: Mutex<HashMap<u64, (Running, watch::Sender<bool>)>>,
    per_session: Mutex<HashMap<(String, String), usize>>,
    commands: Arc<Semaphore>,
    next: AtomicU64,
    listener: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    journal: journal::Journal,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Resolves once the flag turns true (or its sender is gone). Holds no borrow of the value
/// across an await, so the future stays `Send`.
async fn fired(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|c| *c).await;
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A refusal on its way to the client.
pub(super) struct Refusal(pub ErrorCode, pub String);

impl Refusal {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self(code, message.into())
    }

    fn event(self) -> Event {
        Event::error(self.0, self.1)
    }
}

impl Agent {
    pub fn new(app: AppHandle, ssh: Arc<Ssh>, store: Arc<Store>, log: Arc<Log>, dir: PathBuf) -> Arc<Self> {
        let policy: Policy = std::fs::read(dir.join(POLICY_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let tunnels = crate::tunnel::TunnelManager::new(ssh.clone(), store.load_servers().unwrap_or_default(), policy.clone());
        let me = Arc::new(Self {
            tunnels,
            app,
            ssh,
            store,
            log,
            journal: journal::Journal::new(dir.clone()),
            dir,
            policy: Mutex::new(policy),
            grants: Mutex::default(),
            asks: Mutex::default(),
            running: Mutex::default(),
            per_session: Mutex::default(),
            commands: Arc::new(Semaphore::new(COMMANDS)),
            next: AtomicU64::new(0),
            listener: Mutex::new(None),
        });
        if lock(&me.policy).enabled {
            me.start();
        }
        me
    }

    fn id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn start(self: &Arc<Self>) {
        let mut l = lock(&self.listener);
        if l.is_none() {
            let me = self.clone();
            *l = Some(tauri::async_runtime::spawn(async move { listen::serve(me).await }));
        }
    }

    fn stop(&self) {
        if let Some(h) = lock(&self.listener).take() {
            h.abort();
        }
    }

    /* ----- what the settings see ----- */

    pub fn policy(&self) -> Policy {
        lock(&self.policy).clone()
    }

    pub fn save_servers(&self, cfg: ServerConfig, rename: Option<(String, String)>) -> std::io::Result<()> {
        let mut current = lock(&self.policy);
        let mut next = current.clone();
        next.reconcile(&Self::group_names(&self.config()), &Self::group_names(&cfg), rename);
        self.tunnels.save(cfg, &next, |cards| {
            current.save_with_cards(&self.dir.join(POLICY_FILE), &next, || self.store.save_servers(cards))
        })?;
        if next != *current {
            lock(&self.grants).clear();
            *current = next;
        }
        Ok(())
    }

    /// Saves the policy and applies it now. Any change drops the 30-minute permissions; turning
    /// agents off also withdraws the dialogs and stops what runs.
    pub fn set_policy(self: &Arc<Self>, mut p: Policy) -> std::io::Result<()> {
        let mut current = lock(&self.policy);
        let names = Self::group_names(&self.config());
        p.reconcile(&names, &names, None);
        crate::store::write_atomic(&self.dir.join(POLICY_FILE), &serde_json::to_vec_pretty(&p)?)?;
        let on = p.enabled;
        self.tunnels.policy(p.clone());
        *current = p;
        drop(current);
        lock(&self.grants).clear();
        if on {
            self.start();
        } else {
            self.stop();
            let gone: Vec<u64> = lock(&self.asks).drain().map(|(id, _)| id).collect();
            if !gone.is_empty() {
                let _ = self.app.emit("agent://gone", &gone);
            }
            self.stop_all();
        }
        Ok(())
    }

    /* ----- dialogs ----- */

    /// Open requests, for a window that was reloaded or just shown from the tray.
    pub fn pending(&self) -> Vec<AskView> {
        let mut v: Vec<AskView> = lock(&self.asks).values().map(|o| o.view.clone()).collect();
        v.sort_by_key(|a| a.id);
        v
    }

    pub fn answer(&self, id: u64, a: Answer) {
        if let Some(o) = lock(&self.asks).remove(&id) {
            let _ = o.tx.send(a);
        }
    }

    /// Waits for the person; `None` when the client went away or nobody answered in time.
    async fn ask(&self, view: AskView, cancel: &mut watch::Receiver<bool>) -> Result<Answer, Refusal> {
        self.ask_until(view, cancel, &tokio_util::sync::CancellationToken::new()).await
    }

    async fn ask_until(
        &self,
        mut view: AskView,
        cancel: &mut watch::Receiver<bool>,
        stop: &tokio_util::sync::CancellationToken,
    ) -> Result<Answer, Refusal> {
        view.id = self.id();
        let id = view.id;
        let (tx, rx) = oneshot::channel();
        lock(&self.asks).insert(id, Open { view: view.clone(), tx });
        let _ = self.app.emit("agent://ask", &view);
        if !view.auto {
            crate::show_main(&self.app);
        }
        let res = tokio::select! {
            _ = stop.cancelled() => Err(Refusal::new(ErrorCode::Cancelled,"cancelled")),
            a = rx => a.map_err(|_| Refusal::new(ErrorCode::Cancelled, "the request was withdrawn")),
            _ = fired(cancel) => Err(Refusal::new(ErrorCode::Cancelled, "cancelled")),
            _ = tokio::time::sleep(ASK_TIMEOUT) => Err(Refusal::new(ErrorCode::NoAnswer, "no answer in Kite")),
        };
        if lock(&self.asks).remove(&id).is_some() {
            let _ = self.app.emit("agent://gone", [id]);
        }
        res
    }

    /* ----- running commands ----- */

    pub fn running(&self) -> Vec<Running> {
        let mut v: Vec<Running> = lock(&self.running).values().map(|(r, _)| r.clone()).collect();
        v.sort_by_key(|r| r.id);
        v
    }

    fn emit_running(&self) {
        let _ = self.app.emit("agent://running", self.running());
    }

    pub fn stop_all(&self) {
        for (_, stop) in lock(&self.running).values() {
            let _ = stop.send(true);
        }
    }

    /* ----- calls ----- */

    fn config(&self) -> ServerConfig {
        self.store.load_servers().unwrap_or_default()
    }

    /// Group names in sidebar order, then any a server names that the order lacks.
    fn group_names(cfg: &ServerConfig) -> Vec<String> {
        let mut names = cfg.groups.clone();
        for s in &cfg.servers {
            if !names.contains(&s.group) {
                names.push(s.group.clone());
            }
        }
        names
    }

    pub(super) fn servers(&self) -> Vec<ServerInfo> {
        let cfg = self.config();
        let p = self.policy();
        let order = Self::group_names(&cfg);
        let mut list: Vec<ServerInfo> = cfg
            .servers
            .iter()
            .filter(|s| p.mode(&s.group).visible())
            .map(|s| ServerInfo {
                id: s.id.clone(),
                code: s.code.clone(),
                group: s.group.clone(),
                description: s.description.clone(),
                host: s.host.trim().to_owned(),
                port: s.port,
                users: users_of(s),
                default_user: s.default_user.clone(),
                mode: p.mode(&s.group),
            })
            .collect();
        list.sort_by_key(|s| order.iter().position(|g| *g == s.group));
        list
    }

    pub(super) fn groups(&self) -> Vec<GroupInfo> {
        let cfg = self.config();
        let p = self.policy();
        Self::group_names(&cfg)
            .into_iter()
            .filter(|g| p.mode(g).visible())
            .map(|g| GroupInfo { servers: cfg.servers.iter().filter(|s| s.group == g).count(), mode: p.mode(&g), name: g })
            .collect()
    }

    /// The server an agent named by its code or its card id, if it may see it.
    fn find(&self, code: &str, id: Option<&str>) -> Result<(Server, Mode, Vec<Hop>), Refusal> {
        let cfg = self.config();
        let p = self.policy();
        let (server, mode) = cfg.servers
            .iter()
            .find(|s| match id {
                Some(id) => s.id == id,
                None => s.code == code,
            })
            .map(|s| {
                let m = p.mode(&s.group);
                (s, m)
            })
            .filter(|(_, m)| m.visible())
            .ok_or_else(|| Refusal::new(ErrorCode::NotFound, format!("no server {}", id.unwrap_or(code))))?;
        let server = server.clone();
        let mut path = Vec::new();
        if let Some(jump) = &server.jump_server_id {
            let invalid = |_| Refusal::new(ErrorCode::Connect, "invalid jump route; check it in Kite");
            let routes = Routes::new(cfg).map_err(invalid)?;
            let hops = routes.resolve(&server.id, &server.code, Some(jump)).map_err(invalid)?;
            path.extend(hops.into_iter().map(Hop::from));
        }
        Ok((server, mode, path))
    }

    fn granted(&self, server: &Server, user: &str, route: &[Hop]) -> bool {
        let mut g = lock(&self.grants);
        let key = (server.id.clone(), user.to_owned());
        match g.get(&key) {
            Some(grant) if grant.allows(server, route) => true,
            Some(_) => {
                g.remove(&key);
                false
            }
            None => false,
        }
    }

    /// Servers for the import dialog: all new, into a group the agent may see.
    pub(super) async fn add(&self, peer: &Peer, json: &str, group: &str, cancel: &mut watch::Receiver<bool>) -> Result<Vec<CardId>, Refusal> {
        let mut parsed = import::parse_for_agent(json).map_err(|e| {
            let code = serde_json::to_value(&e).ok().and_then(|v| v["code"].as_str().map(str::to_owned)).unwrap_or_default();
            Refusal::new(ErrorCode::Import, code)
        })?;
        if parsed.is_empty() {
            return Err(Refusal::new(ErrorCode::BadRequest, "no servers in the text"));
        }
        let cfg = self.config();
        let mode = self.policy().mode(group);
        if !Self::group_names(&cfg).iter().any(|g| g == group) || !mode.visible() {
            return Err(Refusal::new(ErrorCode::BadGroup, format!("no group {group}")));
        }
        if let Some(p) = parsed.iter().find(|p| cfg.servers.iter().any(|s| s.code.eq_ignore_ascii_case(&p.code))) {
            return Err(Refusal::new(ErrorCode::Exists, format!("server {} is already in Kite", p.code)));
        }
        for p in &mut parsed {
            p.group = group.to_owned();
        }
        let codes: Vec<String> = parsed.iter().map(|p| p.code.clone()).collect();
        let view = AskView {
            server: codes.join(", "),
            group: group.to_owned(),
            // Trusted, or asking with confirmations off (mode() already maps that to Trusted).
            auto: mode == Mode::Trusted,
            servers: parsed,
            ..AskView::new("add", peer)
        };
        let answer = self.ask(view, cancel).await;
        let res = match answer {
            Ok(Answer::Added { codes: saved }) => {
                let saved: Vec<String> = saved.into_iter().filter(|c| codes.contains(c)).collect();
                if saved.is_empty() {
                    Err(Refusal::new(ErrorCode::Denied, "nothing was added"))
                } else {
                    // The window saved the list before it answered: the ids are on disk now.
                    let cfg = self.config();
                    Ok(saved
                        .into_iter()
                        .map(|code| {
                            let id = cfg.servers.iter().find(|s| s.code == code).map(|s| s.id.clone()).unwrap_or_default();
                            CardId { code, id }
                        })
                        .collect())
                }
            }
            Ok(_) => Err(Refusal::new(ErrorCode::Denied, "declined in Kite")),
            Err(r) => Err(r),
        };
        let decision = match &res {
            Ok(_) => "added",
            Err(r) => code_name(r.0),
        };
        self.journal.write(journal::Entry { agent: &peer.agent, op: "add", server: &codes.join(","), group, decision, ..Default::default() });
        res
    }

    /// Changes the address, the port or adds a user to one card, through the window like `add`.
    /// A new address drops the open sessions and the 30-minute permissions of the card; its host
    /// key is checked at the next login as for a new server.
    pub(super) async fn update(&self, peer: &Peer, call: UpdateCall, cancel: &mut watch::Receiver<bool>) -> Result<(String, String, Vec<String>), Refusal> {
        let (server, mode, _) = self.find(&call.server, call.id.as_deref())?;
        let host = call.host.map(|h| h.trim().to_owned());
        if host.as_ref().is_some_and(|h| h.is_empty() || h.len() > 255 || h.chars().any(|c| c.is_whitespace() || c.is_control())) {
            return Err(Refusal::new(ErrorCode::BadRequest, "bad host"));
        }
        if call.port == Some(0) {
            return Err(Refusal::new(ErrorCode::BadRequest, "bad port"));
        }
        if call.add_user.as_ref().is_some_and(|u| !crate::fs::valid_account(u)) {
            return Err(Refusal::new(ErrorCode::BadUser, "bad user name"));
        }
        let old_host = server.host.trim().to_owned();
        let new_host = host.filter(|h| *h != old_host);
        let new_port = call.port.filter(|p| *p != server.port);
        let new_user = call.add_user.filter(|u| !users_of(&server).contains(u));
        let mut changed = Vec::new();
        let mut what = Vec::new();
        if let Some(h) = &new_host {
            changed.push("host".to_owned());
            what.push(format!("host {old_host} -> {h}"));
        }
        if let Some(p) = new_port {
            changed.push("port".to_owned());
            what.push(format!("port {} -> {p}", server.port));
        }
        if let Some(u) = &new_user {
            changed.push("user".to_owned());
            what.push(format!("user +{u}"));
        }
        let what = what.join("; ");
        let entry = |decision: &'static str| journal::Entry { agent: &peer.agent, op: "update", server: &server.code, group: &server.group, command: &what, decision, ..Default::default() };
        if changed.is_empty() {
            self.journal.write(entry("unchanged"));
            return Ok((server.code, server.id, changed));
        }
        let view = AskView {
            server: server.code.clone(),
            group: server.group.clone(),
            host: new_host.clone().unwrap_or_else(|| old_host.clone()),
            port: new_port.unwrap_or(server.port),
            user: new_user.unwrap_or_default(),
            command: what.clone(),
            auto: mode == Mode::Trusted,
            server_id: server.id.clone(),
            old_host,
            old_port: server.port,
            changed: changed.clone(),
            ..AskView::new("update", peer)
        };
        let res = match self.ask(view, cancel).await {
            Ok(Answer::Updated) => Ok(()),
            Ok(_) => Err(Refusal::new(ErrorCode::Denied, "declined in Kite")),
            Err(r) => Err(r),
        };
        if let Err(r) = res {
            self.journal.write(entry(code_name(r.0)));
            return Err(r);
        }
        if new_host.is_some() || new_port.is_some() {
            lock(&self.grants).retain(|(id, _), _| *id != server.id);
            self.ssh.disconnect(&server.id, None).await;
        }
        self.journal.write(entry("updated"));
        // The code may have been changed by hand meanwhile: answer with the card as saved.
        let code = self.config().servers.into_iter().find(|s| s.id == server.id).map_or(server.code, |s| s.code);
        Ok((code, server.id, changed))
    }
}

/// Users of a server: the default first, then the others it lists.
fn users_of(s: &Server) -> Vec<String> {
    let mut v = Vec::new();
    if !s.default_user.is_empty() {
        v.push(s.default_user.clone());
    }
    for u in &s.users {
        if !u.name.is_empty() && !v.contains(&u.name) {
            v.push(u.name.clone());
        }
    }
    v
}

fn code_name(c: ErrorCode) -> &'static str {
    match c {
        ErrorCode::Denied => "denied",
        ErrorCode::NoAnswer => "no_answer",
        ErrorCode::Cancelled => "cancelled",
        ErrorCode::NotFound => "not_found",
        ErrorCode::ListOnly => "list_only",
        ErrorCode::HostCheckOff => "host_check_off",
        ErrorCode::HostkeyChanged => "hostkey_changed",
        ErrorCode::AddressChanged => "address_changed",
        ErrorCode::Busy => "busy",
        ErrorCode::BadUser => "bad_user",
        ErrorCode::BadGroup => "bad_group",
        ErrorCode::Exists => "exists",
        ErrorCode::Import => "import",
        ErrorCode::Connect => "connect",
        ErrorCode::Exec => "exec",
        ErrorCode::TooLarge => "too_large",
        ErrorCode::BadRequest => "bad_request",
        ErrorCode::Proto => "proto",
        ErrorCode::Internal => "internal",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_lifecycle_carries_both_policies_only_on_a_real_rename() {
        let mut p: Policy =
            serde_json::from_str(r#"{"enabled":true,"groups":{"a":"trusted","b":"ask"},"tunnels":{"a":"allow","b":"ask"}}"#).unwrap();
        let old = ["a".into(), "b".into()];
        let new = ["c".into(), "b".into()];
        p.reconcile(&old, &new, Some(("a".into(), "c".into())));
        assert_eq!(p.tunnel_mode("c"), TunnelMode::Allow);
        p.reconcile(&new, &["b".into()], Some(("c".into(), "b".into())));
        assert_eq!(p.mode("b"), Mode::Ask);
        assert_eq!(p.tunnel_mode("b"), TunnelMode::Ask);
        p.reconcile(&["b".into()], &[], None);
        p.reconcile(&[], &old, None);
        assert!(p.groups.is_empty() && p.tunnels.is_empty());
    }

    #[test]
    fn failed_card_save_restores_policy_on_disk() {
        let path = std::env::temp_dir().join(format!("kite-policy-{}.json", std::process::id()));
        let old: Policy = serde_json::from_str(r#"{"enabled":true,"groups":{"a":"ask"},"tunnels":{"a":"allow"}}"#).unwrap();
        let next = Policy::default();
        let read = || serde_json::from_slice::<Policy>(&std::fs::read(&path).unwrap()).unwrap();
        crate::store::write_atomic(&path, &serde_json::to_vec_pretty(&old).unwrap()).unwrap();
        let result = old.save_with_cards(&path, &next, || {
            assert_eq!(read(), next);
            Err(std::io::Error::other("card save failed"))
        });
        assert!(result.is_err());
        assert_eq!(read(), old);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn grant_requires_the_approved_destination_and_route() {
        let mut db = Server { host: "db.internal".into(), port: 22, ..Default::default() };
        let route = [Hop::from(&Server { id: "edge".into(), ..Default::default() })];
        let grant = Grant::new(&db, &route);
        assert!(grant.allows(&db, &route));
        assert!(!grant.allows(&db, &[]));
        db.port = 2222;
        assert!(!grant.allows(&db, &route));
        db.port = 22;
        db.host = "other.internal".into();
        assert!(!grant.allows(&db, &route));
    }

    #[test]
    fn policy_hides_unknown_groups_and_everything_when_off() {
        let mut p = Policy { enabled: true, confirm: true, tunnels: BTreeMap::new(), groups: BTreeMap::from([("Web".into(), Mode::Ask)]) };
        assert_eq!(p.mode("Web"), Mode::Ask);
        assert_eq!(p.mode("DB"), Mode::Hidden);
        p.enabled = false;
        assert_eq!(p.mode("Web"), Mode::Hidden);
        let back: Policy = serde_json::from_str(r#"{"enabled":true,"groups":{"Web":"trusted"},"extra":1}"#).unwrap();
        assert_eq!(back.mode("Web"), Mode::Trusted);
        assert!(back.confirm, "an older file keeps the dialog");
    }

    #[test]
    fn confirm_off_trusts_the_asking_groups_only() {
        let groups = BTreeMap::from([("A".into(), Mode::Ask), ("B".into(), Mode::Ask30), ("L".into(), Mode::List), ("H".into(), Mode::Hidden)]);
        let p = Policy { enabled: true, confirm: false, groups, ..Default::default() };
        assert_eq!(p.mode("A"), Mode::Trusted);
        assert_eq!(p.mode("B"), Mode::Trusted);
        assert_eq!(p.mode("L"), Mode::List);
        assert_eq!(p.mode("H"), Mode::Hidden);
        assert_eq!(p.mode("other"), Mode::Hidden);
    }

    #[test]
    fn answers_parse_from_the_ui() {
        let a: Answer = serde_json::from_str(r#"{"answer":"allow30"}"#).unwrap();
        assert_eq!(a, Answer::Allow30);
        let a: Answer = serde_json::from_str(r#"{"answer":"added","codes":["web1"]}"#).unwrap();
        assert_eq!(a, Answer::Added { codes: vec!["web1".into()] });
        let a: Answer = serde_json::from_str(r#"{"answer":"updated"}"#).unwrap();
        assert_eq!(a, Answer::Updated);
    }

    #[test]
    fn users_start_with_the_default() {
        let mut s = Server { default_user: "deploy".into(), ..Default::default() };
        s.users = vec![
            crate::store::ServerUser { name: "root".into(), key: "auto".into() },
            crate::store::ServerUser { name: "deploy".into(), key: "auto".into() },
        ];
        assert_eq!(users_of(&s), ["deploy", "root"]);
    }
}
