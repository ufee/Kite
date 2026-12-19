//! Logging in: which key or password, in which order, with what in the log.
//!
//! Keys: a user with a named key uses that file from `~/.ssh`; `auto` follows the server's mode:
//! `auto` is the agent, then `~/.ssh/id_ed25519`; `file` is the chosen file. An encrypted key is
//! used through the agent when it is there, else from this run's unlocked keys, else the user is
//! asked for the passphrase once. Passwords: `password`, or `keyboard-interactive` with one prompt
//! when the server only offers that (Ubuntu with PAM).

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use russh::{
    MethodKind, MethodSet,
    client::{AuthResult, Handle, KeyboardInteractiveAuthResponse},
    keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey},
};
use zeroize::Zeroizing;

use super::{
    Client, RunRow, Ssh,
    keys::{self, Agent, KeyFile},
    prompt::PassphraseRequest,
};
use crate::{
    error::{Error, Result},
    log::State,
    msg,
};

pub enum Method {
    Keys(KeySource),
    Password(Zeroizing<String>),
}

#[derive(Clone)]
pub enum KeySource {
    /// Agent, then `~/.ssh/id_ed25519`.
    Auto,
    File(PathBuf),
    /// Pin the control login to the file we read before writing authorized_keys.
    InstalledFile(Arc<KeyFile>),
    /// One key the agent holds (the control login after installing it).
    AgentKey(PublicKey),
}

/// Who is logging in, for the log and the passphrase dialog.
pub struct Who<'a> {
    pub server: &'a str,
    pub code: &'a str,
    pub user: &'a str,
    /// The handshake slot, given back while the passphrase dialog waits for the user.
    pub permit: Option<&'a tokio::sync::Mutex<Option<tokio::sync::OwnedSemaphorePermit>>>,
    /// Set when the login waited for a passphrase dialog: the server may have dropped us meanwhile.
    pub waited: Option<&'a AtomicBool>,
}

impl Who<'_> {
    /// Gives the handshake slot back while waiting for the user: other servers keep connecting.
    async fn pause(&self) {
        if let Some(w) = self.waited {
            w.store(true, Ordering::Relaxed);
        }
        if let Some(p) = self.permit {
            p.lock().await.take();
        }
    }

    /// Takes a slot again before going on with the login.
    async fn resume(&self, ssh: &Ssh) {
        if let Some(p) = self.permit {
            let mut slot = p.lock().await;
            if slot.is_none()
                && let Ok(permit) = ssh.handshakes.clone().acquire_owned().await
            {
                *slot = Some(permit);
            }
        }
    }
}

fn methods_text(m: &MethodSet) -> String {
    m.iter().map(<&str>::from).collect::<Vec<_>>().join(", ")
}

/// russh answers a login request on a connection that has ended with an empty failure, not an
/// error: that is a closed connection, not a refusal.
fn ended(h: &Handle<Client>, res: Result<AuthResult>) -> Result<AuthResult> {
    match res {
        Ok(AuthResult::Failure { remaining_methods, partial_success: false }) if remaining_methods.is_empty() && h.is_closed() => {
            Err(Error::Disconnected)
        }
        r => r,
    }
}

/// Asks the server which methods it takes; a server with `none` lets us in right away.
async fn methods(h: &mut Handle<Client>, user: &str) -> Result<Option<MethodSet>> {
    let res = h.authenticate_none(user).await?;
    match ended(h, Ok(res))? {
        AuthResult::Success => Ok(None),
        AuthResult::Failure { remaining_methods, .. } => Ok(Some(remaining_methods)),
    }
}

pub async fn login(ssh: &Ssh, h: &mut Handle<Client>, who: &Who<'_>, method: &Method) -> Result<()> {
    let Some(offered) = methods(h, who.user).await? else {
        ssh.log.ok(who.code, "AUTH", msg!("Вход без пароля · {u}", u = who.user));
        return Ok(());
    };
    match method {
        Method::Password(p) => password(ssh, h, who, p, &offered).await,
        Method::Keys(src) => {
            if !offered.contains(&MethodKind::PublicKey) {
                ssh.log.err(who.code, "AUTH", format!("publickey · {}", who.user), msg!("сервер не принимает ключи: {m}", m = methods_text(&offered)));
                return Err(Error::AuthKey { user: who.user.into(), server: who.code.into() });
            }
            keys_login(ssh, h, who, src).await
        }
    }?;
    ssh.log.ok(who.code, "AUTH", "Вход выполнен");
    Ok(())
}

/* ---------- Password ---------- */

async fn password(ssh: &Ssh, h: &mut Handle<Client>, who: &Who<'_>, pass: &Zeroizing<String>, offered: &MethodSet) -> Result<()> {
    // One attempt only: retrying the same password through the other method doubles the failures
    // the server counts (fail2ban).
    if offered.contains(&MethodKind::Password) {
        let row = RunRow::new(&ssh.log, ssh.log.run(who.code, "AUTH", format!("password · {}", who.user)));
        let res = h.authenticate_password(who.user, pass.as_str()).await?;
        let res = match ended(h, Ok(res)) {
            Ok(r) => r,
            Err(e) => {
                row.done("соединение закрыто", State::Err);
                return Err(e);
            }
        };
        return match res {
            AuthResult::Success => {
                row.done("", State::Ok);
                Ok(())
            }
            AuthResult::Failure { partial_success: true, .. } => {
                row.done("нужен второй фактор", State::Err);
                Err(Error::AuthMulti)
            }
            AuthResult::Failure { .. } => {
                row.done("пароль не принят", State::Err);
                Err(Error::AuthPass)
            }
        };
    }
    if offered.contains(&MethodKind::KeyboardInteractive) {
        return keyboard_interactive(ssh, h, who, pass).await;
    }
    ssh.log.err(who.code, "AUTH", format!("password · {}", who.user), msg!("сервер не принимает пароль: {m}", m = methods_text(offered)));
    Err(Error::AuthMethods { methods: methods_text(offered) })
}

async fn keyboard_interactive(ssh: &Ssh, h: &mut Handle<Client>, who: &Who<'_>, pass: &Zeroizing<String>) -> Result<()> {
    let row = RunRow::new(&ssh.log, ssh.log.run(who.code, "AUTH", format!("keyboard-interactive · {}", who.user)));
    let mut answered = false;
    let mut reply = h.authenticate_keyboard_interactive_start(who.user, None).await?;
    // Servers may send empty info requests around the real one; a bound keeps a broken one from looping.
    for _ in 0..6 {
        match reply {
            KeyboardInteractiveAuthResponse::Success => {
                row.done("", State::Ok);
                return Ok(());
            }
            KeyboardInteractiveAuthResponse::Failure { partial_success: true, .. } => {
                row.done("нужен второй фактор", State::Err);
                return Err(Error::AuthMulti);
            }
            KeyboardInteractiveAuthResponse::Failure { .. } => {
                row.done("пароль не принят", State::Err);
                return Err(Error::AuthPass);
            }
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers = match prompts.len() {
                    0 => Vec::new(),
                    // A second question after the password is PAM asking again: the password was wrong,
                    // or it is a second factor. Either way we do not send it twice.
                    1 if !answered => {
                        answered = true;
                        vec![pass.to_string()]
                    }
                    1 => {
                        row.done("пароль не принят", State::Err);
                        return Err(Error::AuthPass);
                    }
                    _ => {
                        row.done("сервер задаёт несколько вопросов", State::Err);
                        return Err(Error::AuthMulti);
                    }
                };
                reply = h.authenticate_keyboard_interactive_respond(answers).await?;
            }
        }
    }
    row.done("сервер не завершил вход", State::Err);
    Err(Error::AuthPass)
}

/* ---------- Keys ---------- */

struct Attempt {
    rsa: Option<HashAlg>,
    tried: Vec<PublicKey>,
}

impl Attempt {
    fn seen(&self, k: &PublicKey) -> bool {
        self.tried.iter().any(|t| t.key_data() == k.key_data())
    }
}

/// A server that drops us after several keys (MaxAuthTries) means none of them was accepted.
/// After the first key it is just a closed connection, which reconnect may retry.
fn key_error(e: russh::Error, who: &Who<'_>, a: &Attempt) -> Error {
    match Error::from(e) {
        Error::Disconnected if a.tried.len() > 1 => Error::AuthKey { user: who.user.into(), server: who.code.into() },
        e => e,
    }
}

/// The keys the agent holds. An agent that fails or hangs is dropped for the rest of the login.
async fn listed(agent: &mut Option<Agent>) -> Vec<PublicKey> {
    let Some(ag) = agent.as_mut() else { return Vec::new() };
    let keys = keys::agent_keys(ag).await;
    if keys.is_none() {
        *agent = None;
    }
    keys.unwrap_or_default()
}

async fn with_agent(ssh: &Ssh, h: &mut Handle<Client>, who: &Who<'_>, a: &mut Attempt, agent: &mut Agent, key: PublicKey, how: &str) -> Result<bool> {
    let row = RunRow::new(&ssh.log, ssh.log.run(who.code, "AUTH", format!("publickey · {} · {} · {how}", keys::algo_short(&key), keys::label(&key))));
    let hash = key.algorithm().is_rsa().then_some(a.rsa).flatten();
    a.tried.push(key.clone());
    let res = h.authenticate_publickey_with(who.user, key, hash, agent).await.map_err(|e| match e {
        russh::AgentAuthError::Send(_) => key_error(russh::Error::SendError, who, a),
        russh::AgentAuthError::Key(e) => Error::ssh(format!("agent: {e}")),
    });
    let res = ended(h, res).map_err(|e| if matches!(e, Error::Disconnected) { key_error(russh::Error::Disconnect, who, a) } else { e });
    finish(row, res)
}

async fn with_key(ssh: &Ssh, h: &mut Handle<Client>, who: &Who<'_>, a: &mut Attempt, key: Arc<PrivateKey>, name: &str) -> Result<bool> {
    let public = key.public_key().clone();
    let row = RunRow::new(&ssh.log, ssh.log.run(who.code, "AUTH", format!("publickey · {} · {name}", keys::algo_short(&public))));
    let hash = public.algorithm().is_rsa().then_some(a.rsa).flatten();
    a.tried.push(public);
    let res = h.authenticate_publickey(who.user, PrivateKeyWithHashAlg::new(key, hash)).await;
    let res = match res {
        Ok(r) => ended(h, Ok(r)).map_err(|_| key_error(russh::Error::Disconnect, who, a)),
        Err(e) => Err(key_error(e, who, a)),
    };
    finish(row, res)
}

fn finish(row: RunRow<'_>, res: Result<AuthResult>) -> Result<bool> {
    match res {
        Ok(AuthResult::Success) => {
            row.done("", State::Ok);
            Ok(true)
        }
        Ok(AuthResult::Failure { partial_success: true, .. }) => {
            row.done("нужен второй фактор", State::Err);
            Err(Error::AuthMulti)
        }
        Ok(AuthResult::Failure { .. }) => {
            row.done("ключ не принят", State::Err);
            Ok(false)
        }
        Err(e) => {
            row.done(e.to_string(), State::Err);
            Err(e)
        }
    }
}

async fn keys_login(ssh: &Ssh, h: &mut Handle<Client>, who: &Who<'_>, src: &KeySource) -> Result<()> {
    let rsa = h.best_supported_rsa_hash().await?.flatten();
    let mut a = Attempt { rsa, tried: Vec::new() };
    let mut agent = keys::agent().await;
    let running = agent.is_some();
    let in_agent = listed(&mut agent).await;
    let fail = || Error::AuthKey { user: who.user.into(), server: who.code.into() };

    let path = match src {
        KeySource::Auto => {
            if let Some(ag) = agent.as_mut() {
                for key in in_agent.iter().cloned() {
                    if with_agent(ssh, h, who, &mut a, ag, key, "агент").await? {
                        return Ok(());
                    }
                }
            } else if running {
                ssh.log.err(who.code, "KEY", "Агент OpenSSH не ответил", "нет ответа за 10 с");
            } else {
                ssh.log.ok(who.code, "KEY", "Агент OpenSSH не запущен");
            }
            let path = keys::ssh_dir().join("id_ed25519");
            if !path.is_file() { return Err(fail()); }
            path
        }
        KeySource::File(path) => path.clone(),
        KeySource::InstalledFile(kf) => {
            return file_login(ssh, h, who, &mut a, &mut agent, &in_agent, kf).await?.then_some(()).ok_or_else(fail);
        }
        KeySource::AgentKey(key) => {
            if let Some(ag) = agent.as_mut()
                && with_agent(ssh, h, who, &mut a, ag, key.clone(), "агент").await?
            {
                return Ok(());
            }
            return Err(fail());
        }
    };
    let kf = KeyFile::load(&path).inspect_err(|e| {
        ssh.log.err(who.code, "KEY", msg!("Ключ {k} не прочитан", k = path.display()), e.to_string());
    })?;
    file_login(ssh, h, who, &mut a, &mut agent, &in_agent, &kf).await?.then_some(()).ok_or_else(fail)
}

/// One key file: through the agent if it holds the key, as is if not encrypted, else unlocked.
async fn file_login(
    ssh: &Ssh,
    h: &mut Handle<Client>,
    who: &Who<'_>,
    a: &mut Attempt,
    agent: &mut Option<Agent>,
    in_agent: &[PublicKey],
    kf: &KeyFile,
) -> Result<bool> {
    let name = kf.name();
    if kf.public.clone().or_else(|| ssh.unlocked.public_of(&kf.path)).is_some_and(|p| a.seen(&p)) {
        return Ok(false);
    }
    let ready = match ready(&ssh.unlocked, kf, in_agent) {
        Some(r) => r,
        None => {
            // One dialog per key file. A connection that waited here usually finds the key open:
            // in the agent (asked again, the list above is stale) or in this run's memory.
            who.pause().await;
            let gate = ssh.unlocked.gate(&kf.path);
            let cancels = gate.cancels.load(Ordering::Acquire);
            let turn = gate.turn.lock().await;
            if agent.is_none() {
                *agent = keys::agent().await;
            }
            let now_in_agent = listed(agent).await;
            let r = match ready(&ssh.unlocked, kf, &now_in_agent) {
                Some(r) => r,
                // The user cancelled the dialog this connection waited for: no second one.
                None if gate.cancels.load(Ordering::Acquire) != cancels => {
                    ssh.log.err(who.code, "KEY", msg!("Ключ {k} не открыт", k = name), "отменено");
                    return Err(Error::Cancelled);
                }
                None => Ready::Key(unlock(ssh, who, kf, agent, &gate).await?),
            };
            drop(turn);
            who.resume(ssh).await;
            r
        }
    };
    match ready {
        Ready::Agent(public) => match agent.as_mut() {
            Some(ag) => with_agent(ssh, h, who, a, ag, public, &name).await,
            None => Ok(false),
        },
        Ready::Key(key) => with_key(ssh, h, who, a, key, &name).await,
    }
}

enum Ready {
    Agent(PublicKey),
    Key(Arc<PrivateKey>),
}

/// The key without asking anyone: through the agent, unlocked earlier in this run, or not encrypted.
fn ready(unlocked: &keys::Unlocked, kf: &KeyFile, in_agent: &[PublicKey]) -> Option<Ready> {
    if let Some(public) = kf.public.clone().or_else(|| unlocked.public_of(&kf.path)) {
        if in_agent.iter().any(|k| k.key_data() == public.key_data()) {
            return Some(Ready::Agent(public));
        }
        if let Some(key) = unlocked.find(&public) {
            return Some(Ready::Key(key));
        }
    }
    kf.plain.as_ref().map(|k| Ready::Key(Arc::new(k.clone())))
}

/// Asks for the passphrase until it opens the key or the user cancels. The phrase is wiped as soon
/// as the key is decrypted; the key goes to the agent or stays in memory until Kite closes.
async fn unlock(ssh: &Ssh, who: &Who<'_>, kf: &KeyFile, agent: &mut Option<Agent>, gate: &keys::Gate) -> Result<Arc<PrivateKey>> {
    let name = kf.name();
    let req = PassphraseRequest {
        req_id: 0,
        server: who.server.into(),
        code: who.code.into(),
        user: who.user.into(),
        file: keys::contract(&kf.path),
        agent: agent.is_some(),
    };
    ssh.log.ok(who.code, "KEY", msg!("Ключ {k} защищён паролем", k = name));
    let Some((ask, mut rx)) = ssh.prompts.passphrase(&ssh.app, req) else { return Err(Error::Cancelled) };
    let result = loop {
        // A closed channel is this connection going away, not the user's answer: the waiters ask.
        let Some(answer) = rx.recv().await else { break Err(Error::Cancelled) };
        let Some(phrase) = answer.phrase else {
            gate.cancels.fetch_add(1, Ordering::Release);
            let _ = answer.reply.send(Ok(()));
            ssh.log.err(who.code, "KEY", msg!("Ключ {k} не открыт", k = name), "отменено");
            break Err(Error::Cancelled);
        };
        let Some(key) = kf.decrypt(&phrase) else {
            drop(phrase);
            ssh.log.err(who.code, "KEY", msg!("Ключ {k} не открыт", k = name), "неверная фраза");
            let _ = answer.reply.send(Err(Error::Passphrase));
            continue;
        };
        drop(phrase);
        let key = Arc::new(key);
        ssh.unlocked.learn(&kf.path, key.public_key().clone());
        let mut in_agent = false;
        if answer.add_to_agent && agent.is_some() {
            match keys::agent_add(&key, &kf.path.to_string_lossy()).await {
                Ok(()) => {
                    in_agent = true;
                    ssh.log.ok(who.code, "KEY", msg!("Ключ {k} добавлен в агент OpenSSH", k = name));
                }
                Err(e) => {
                    ssh.log.err(who.code, "KEY", msg!("Ключ {k} не добавлен в агент", k = name), e.to_string());
                }
            }
        }
        if !in_agent {
            ssh.unlocked.add(key.clone());
            ssh.log.ok(who.code, "KEY", msg!("Ключ {k} открыт до закрытия Kite", k = name));
        }
        let _ = answer.reply.send(Ok(()));
        break Ok(key);
    };
    ask.done();
    result
}

/* ---------- Public key to install ---------- */

/// Only Auto may select an unrelated agent identity. Keep the same file for the control login.
pub async fn public_to_install(src: &KeySource) -> Result<(PublicKey, KeySource)> {
    let file = match src {
        KeySource::File(path) => Some(Arc::new(KeyFile::for_install(path)?)),
        KeySource::Auto => KeyFile::for_install(&keys::ssh_dir().join("id_ed25519")).ok().map(Arc::new),
        KeySource::InstalledFile(kf) => Some(kf.clone()),
        KeySource::AgentKey(k) => return Ok((k.clone(), src.clone())),
    };
    if let Some(kf) = file {
        let public = kf.public.clone().ok_or(Error::NoPubkey)?;
        return Ok((public, KeySource::InstalledFile(kf)));
    }
    if let Some(mut ag) = keys::agent().await
        && let Some(key) = keys::agent_keys(&mut ag).await.unwrap_or_default().into_iter().find(|k| k.algorithm() == russh::keys::Algorithm::Ed25519)
    {
        return Ok((key.clone(), KeySource::AgentKey(key)));
    }
    Err(Error::NoPubkey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::ssh_key::{Cipher, Kdf, LineEnding, private::Ed25519Keypair};

    #[tokio::test]
    async fn installation_uses_the_selected_openssh_file_not_its_sidecar() {
        let dir = std::env::temp_dir().join(format!("kite-install-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("selected");
        let src = KeySource::File(path.clone());
        let selected = PrivateKey::from(Ed25519Keypair::from_seed(&[1; 32]));
        let other = PrivateKey::from(Ed25519Keypair::from_seed(&[2; 32]));
        let kdf = Kdf::Bcrypt { salt: vec![3; 16], rounds: 1 };
        let encrypted = selected.encrypt_with(Cipher::Aes256Ctr, kdf, 42, b"test").unwrap();
        std::fs::write(&path, encrypted.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
        let sidecar = keys::pub_path(&path);
        std::fs::write(&sidecar, other.public_key().to_openssh().unwrap()).unwrap();
        let stale = public_to_install(&src).await.unwrap().0;
        std::fs::remove_file(&sidecar).unwrap();
        assert_eq!(stale.key_data(), selected.public_key().key_data());
        let (installed, check) = public_to_install(&src).await.unwrap();
        assert_eq!(installed.key_data(), selected.public_key().key_data());
        std::fs::write(&path, "not a private key").unwrap();
        let invalid = public_to_install(&src).await;
        std::fs::remove_dir_all(dir).unwrap();
        let KeySource::InstalledFile(kf) = check else { panic!("expected a pinned file") };
        assert_eq!(kf.path, path);
        assert_eq!(kf.public.as_ref().unwrap().key_data(), installed.key_data());
        let unlocked = keys::Unlocked::default();
        assert!(ready(&unlocked, &kf, std::slice::from_ref(other.public_key())).is_none());
        let agent = [other.public_key().clone(), installed.clone()];
        assert!(matches!(ready(&unlocked, &kf, &agent), Some(Ready::Agent(k)) if k.key_data() == installed.key_data()));
        assert!(matches!(invalid, Err(Error::KeyFile { .. })));
    }
}
