//! Resolve links against one snapshot before opening the first socket. No recursion, even for
//! a hand-edited file. A missing link is never permission to connect directly.
use std::collections::{HashMap, HashSet};

use super::{Server, ServerConfig};
use crate::error::{Error, Result};

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Hop {
    id: String,
    host: String,
    port: u16,
    user: String,
}

impl From<&Server> for Hop {
    fn from(s: &Server) -> Self {
        Self { id: s.id.clone(), host: s.host.trim().into(), port: s.port, user: s.default_user.clone() }
    }
}

pub struct Routes(HashMap<String, Server>);

impl Routes {
    pub fn new(cfg: ServerConfig) -> Result<Self> {
        let mut cards = HashMap::with_capacity(cfg.servers.len());
        for s in cfg.servers {
            if let Some(other) = cards.insert(s.id.clone(), s) {
                return Err(Error::JumpRoute { server: other.code, problem: "invalid" });
            }
        }
        Ok(Self(cards))
    }

    /// First hop first. The destination itself can be an unsaved draft, not the card on disk.
    pub fn resolve(&self, id: &str, code: &str, jump: Option<&str>) -> Result<Vec<&Server>> {
        self.walk(id, code, jump, &HashSet::new())
    }

    fn walk<'a>(&'a self, id: &str, code: &str, jump: Option<&str>, checked: &HashSet<&str>) -> Result<Vec<&'a Server>> {
        let mut hops = Vec::new();
        let mut visited = HashSet::from([id]);
        let (mut owner, mut next) = (code, jump);
        while let Some(key) = next {
            let Some(card) = self.0.get(key).filter(|_| !key.is_empty()) else {
                return Err(Error::JumpRoute { server: owner.into(), problem: "missing" });
            };
            if !visited.insert(key) {
                return Err(Error::JumpRoute { server: card.code.clone(), problem: "cycle" });
            }
            if checked.contains(key) {
                break;
            }
            if card.host.trim().is_empty() || card.port == 0 || card.default_user.trim().is_empty()
                || !card.users.iter().any(|u| u.name == card.default_user)
            {
                return Err(Error::JumpRoute { server: card.code.clone(), problem: "invalid" });
            }
            hops.push(card);
            owner = &card.code;
            next = card.jump_server_id.as_deref();
        }
        hops.reverse();
        Ok(hops)
    }

    pub fn validate(&self) -> Result<()> {
        let mut checked = HashSet::new();
        for s in self.0.values().filter(|s| s.jump_server_id.is_some()) {
            let hops = self.walk(&s.id, &s.code, s.jump_server_id.as_deref(), &checked)?;
            checked.extend(hops.into_iter().map(|h| h.id.as_str()));
        }
        Ok(())
    }

    /// Cheap, bounded check for existing sessions, including in-flight connects. Renaming a card
    /// is harmless. A different hop, address or login requires a new connection.
    pub fn matches(&self, id: &str, host: &str, port: u16, path: &[Hop]) -> bool {
        let Some(mut s) = self.0.get(id) else { return false };
        if s.host.trim() != host || s.port != port {
            return false;
        }
        for hop in path.iter().rev() {
            if s.jump_server_id.as_ref() != Some(&hop.id) {
                return false;
            }
            let Some(card) = self.0.get(&hop.id) else { return false };
            if card.host.trim() != hop.host || card.port != hop.port || card.default_user != hop.user {
                return false;
            }
            s = card;
        }
        s.jump_server_id.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, jump: Option<&str>) -> Server {
        Server {
            id: id.into(), code: id.into(), host: format!("{id}.example"), default_user: "ops".into(),
            users: vec![crate::store::ServerUser { name: "ops".into(), key: "auto".into() }],
            jump_server_id: jump.map(str::to_owned), ..Server::default()
        }
    }

    fn routes(cards: Vec<Server>) -> Routes {
        Routes::new(ServerConfig { servers: cards, groups: vec![] }).unwrap()
    }

    #[test]
    fn legacy_cards_and_stable_links() {
        let old: Server = serde_json::from_str(r#"{"id":"db"}"#).unwrap();
        assert_eq!(old.jump_server_id, None);
        assert!(serde_json::to_value(old).unwrap().get("jumpServerId").is_none());
        let db = card("db", Some("edge"));
        assert_eq!(serde_json::to_value(&db).unwrap()["jumpServerId"], "edge");
        let mut office = card("office", None);
        let edge = card("edge", Some("office"));
        let r = routes(vec![db.clone(), edge.clone(), office.clone()]);
        let hops = r.resolve("db", "db", Some("edge")).unwrap();
        assert_eq!(hops.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["office", "edge"]);
        let path: Vec<Hop> = hops.into_iter().map(Hop::from).collect();
        assert!(!r.matches("db", "db.example", 22, &[]));
        assert!(r.matches("office", "office.example", 22, &[]));
        assert!(!r.matches("db", "changed.example", 22, &path));
        assert!(r.resolve("db", "db", None).unwrap().is_empty());
        office.code = "gateway".into();
        assert!(routes(vec![db.clone(), edge.clone(), office.clone()]).matches("db", "db.example", 22, &path));
        office.port = 2200;
        assert!(!routes(vec![db.clone(), edge, office]).matches("db", "db.example", 22, &path));
        assert!(!routes(vec![db, card("edge", None)]).matches("db", "db.example", 22, &path));
    }

    #[test]
    fn broken_routes_fail_closed_including_drafts() {
        let r = routes(vec![card("a", Some("b")), card("b", None)]);
        assert!(matches!(r.resolve("b", "b", Some("a")), Err(Error::JumpRoute { problem: "cycle", .. })));
        assert!(r.resolve("a", "a", Some("a")).is_err());
        assert!(r.resolve("", "new", Some("")).is_err());
        assert!(r.resolve("", "new", Some("a")).is_ok());
        assert!(routes(vec![card("a", Some("b"))]).validate().is_err());
        let cycle = routes(vec![card("a", Some("b")), card("b", Some("a"))]);
        assert!(cycle.validate().is_err());
        assert!(cycle.resolve("c", "c", Some("a")).is_err());
    }
}
