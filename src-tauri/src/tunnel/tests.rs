use super::*;
use kite_agent_proto::Mode;
use serde_json::json;

fn fixture() -> Registry {
    let cfg = serde_json::from_value(json!({"servers":[
        {"id":"jump","host":"jump.invalid","defaultUser":"ops","users":[{"name":"ops"}],"group":"hidden"},
        {"id":"db","host":"db.invalid","jumpServerId":"jump","group":"local","defaultUser":"deploy","users":[{"name":"deploy"}],
         "tunnels":[{"id":"sql","name":"DB","type":"local","localHost":"127.0.0.1","localPort":0,"remoteHost":"db","remotePort":5432,"autoStart":true}]}
    ]})).unwrap();
    let mut policy = Policy { enabled: true, ..Default::default() };
    policy.groups.insert("local".into(), Mode::Ask);
    policy.tunnels.insert("local".into(), TunnelMode::Ask);
    Registry { cfg, policy, strict: Some(true), ..Default::default() }
}

fn request(r: &mut Registry) -> Result<Lease, String> {
    r.reserve("db", Source::Preset("sql"), Some(ClientKind::Mcp))
}

#[test]
fn no_revival_after_route_user_preset_or_policy_change() {
    for change in 0..7 {
        let mut r = fixture();
        let lease = request(&mut r).unwrap();
        assert_eq!(lease.plan.hops[0].id, "jump");
        let original = r.cfg.clone();
        let mut cfg = original.clone();
        match change {
            0 => cfg.servers[0].port += 1,
            1 => cfg.servers[1].default_user = "other".into(),
            2 => cfg.servers[1].jump_server_id = None,
            3 => cfg.servers[1].tunnels.clear(),
            4 => cfg.servers[1].group = "hidden".into(),
            5 => {
                r.set_strict(false);
                r.set_strict(true);
            }
            _ => {
                let allowed = r.policy.clone();
                r.set_policy(Policy::default());
                r.set_policy(allowed);
            }
        }
        r.apply(cfg);
        r.apply(original);
        assert!(lease.stop.is_cancelled(), "revived case {change}");
        assert!(request(&mut r).is_err(), "still draining");
    }
}

#[test]
fn auto_start_once_per_interactive_connection_not_per_panel() {
    let mut r = fixture();
    let token = r.begin_interactive("db").unwrap();
    assert!(r.auto_start("db", "other", token.clone(), 1).is_empty());
    let mut starts = r.auto_start("db", "deploy", token.clone(), 1);
    assert_eq!(starts.len(), 1);
    assert!(request(&mut r).is_err());
    let first = starts.pop().unwrap();
    first.stop.cancel();
    r.entries.remove(&first.plan.status.id);
    assert!(r.auto_start("db", "deploy", token.clone(), 1).is_empty());
    r.invalidate(&HashSet::from(["db".into()]));
    assert!(r.auto_start("db", "deploy", token, 1).is_empty(), "late login after disconnect");
    r.disconnecting.insert("db".into());
    assert!(r.begin_interactive("db").is_none());
    assert!(request(&mut r).is_err());
    r.disconnecting.remove("db");
    let token = r.begin_interactive("db").unwrap();
    let next = r.auto_start("db", "deploy", token.clone(), 1).pop().unwrap();
    assert_ne!(first.plan.status.id, next.plan.status.id);
    assert_ne!(next.plan.status.id, "sql");
}

#[test]
fn explicit_retry_after_exhausted_reconnects_uses_the_new_generation() {
    let mut r = fixture();
    let token = r.begin_interactive("db").unwrap();
    for epoch in [1, 9] {
        let started = r.auto_start("db", "deploy", token.clone(), epoch);
        assert_eq!(started.len(), 1);
        r.entries.clear();
        drop(started);
        // Another panel, a background reconnect, or a late result of the previous login.
        assert!(r.auto_start("db", "deploy", token.clone(), epoch).is_empty());
        assert!(r.auto_start("db", "deploy", token.clone(), 1).is_empty());
    }
}

#[test]
fn unsafe_preset_and_hidden_server_do_not_reserve_or_dial() {
    let mut r = fixture();
    let token = r.begin_interactive("db").unwrap();
    r.cfg.servers[1].tunnels[0].local_host = "0.0.0.0".into();
    assert!(request(&mut r).is_err());
    assert!(r.auto_start("db", "deploy", token.clone(), 1).is_empty());
    assert!(r.entries.is_empty());
    let mut r = fixture();
    r.strict = None;
    assert!(request(&mut r).is_err());
    r.set_strict(false);
    assert!(request(&mut r).is_err());
    r.set_strict(true);
    r.policy.groups.clear();
    assert!(request(&mut r).is_err());
    assert!(r.entries.is_empty());
}

#[test]
fn isolated_shutdown_never_detaches_a_blocking_os_call() {
    use std::sync::mpsc;
    let (ready, started) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let stop = CancellationToken::new();
    let token = stop.clone();
    let worker = std::thread::spawn(move || {
        forward::isolated(&token, async move {
            tokio::task::spawn_blocking(move || {
                ready.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(5)).unwrap();
            })
            .await
            .unwrap();
            Ok(())
        })
        .unwrap();
        done.send(()).unwrap();
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    stop.cancel();
    assert_eq!(finished.recv_timeout(Duration::from_millis(100)), Err(mpsc::RecvTimeoutError::Timeout));
    release.send(()).unwrap();
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.join().unwrap();
}

#[test]
fn late_login_cannot_start_after_parent_disconnect_or_route_change() {
    for disconnect in [true, false] {
        let mut r = fixture();
        let token = r.begin_interactive("db").unwrap();
        if disconnect {
            r.disconnecting.insert("jump".into());
            r.invalidate(&HashSet::from(["jump".into()]));
            assert!(r.begin_interactive("db").is_none());
            r.disconnecting.clear();
        } else {
            let original = r.cfg.clone();
            let mut cfg = original.clone();
            cfg.servers[0].port += 1;
            r.apply(cfg);
            r.apply(original);
        }
        let next = r.begin_interactive("db").unwrap();
        assert!(r.auto_start("db", "deploy", token, 1).is_empty());
        assert_eq!(r.auto_start("db", "deploy", next, 1).len(), 1);
    }
}
