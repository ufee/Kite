//! `agent-log.jsonl`: what agents asked for and what came of it, one JSON line each. Commands are
//! kept as written so the person can see later what ran; output is never kept. Over 8 MiB the
//! file moves to `.1` (and `.1` to `.2`). The files are for the user only (0600, or one access
//! rule on Windows).

use std::{
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

const FILE: &str = "agent-log.jsonl";
/// A deploy writes a few lines; 8 MiB × 3 keeps months of them.
const MAX: u64 = 8 << 20;

#[derive(Serialize, Default)]
pub struct Entry<'a> {
    pub agent: &'a str,
    pub op: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub server: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub group: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub user: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub command: &'a str,
    /// `auto`, `run`, `allow30`, `granted`, `added`, or the refusal code.
    pub decision: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// How a command ended when not by itself: `timeout`, `stopped`, `orphaned`, `signal:<NAME>`.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub end: &'a str,
}

#[derive(Serialize)]
struct Line<'a> {
    ts: u64,
    #[serde(flatten)]
    e: Entry<'a>,
}

pub struct Journal {
    dir: PathBuf,
    write: Mutex<()>,
}

impl Journal {
    pub fn new(dir: PathBuf) -> Self {
        let j = Self { dir, write: Mutex::new(()) };
        j.restrict_existing();
        j
    }

    /// Best effort: a full disk must not stop a command.
    pub fn write(&self, e: Entry<'_>) {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let Ok(mut line) = serde_json::to_vec(&Line { ts, e }) else { return };
        line.push(b'\n');
        let _g = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.dir.join(FILE);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() + line.len() as u64 > MAX) {
            let _ = std::fs::rename(self.dir.join(format!("{FILE}.1")), self.dir.join(format!("{FILE}.2")));
            let _ = std::fs::rename(&path, self.dir.join(format!("{FILE}.1")));
        }
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        #[cfg(windows)]
        let new = !path.exists();
        if let Ok(mut f) = opts.open(&path) {
            let _ = f.write_all(&line);
        }
        #[cfg(windows)]
        if new {
            restrict(&path);
        }
    }

    /// Files of an older Kite, made with the folder's rules: once at start.
    fn restrict_existing(&self) {
        #[cfg(windows)]
        for name in [FILE.to_owned(), format!("{FILE}.1"), format!("{FILE}.2")] {
            let p = self.dir.join(name);
            if p.exists() {
                restrict(&p);
            }
        }
    }
}

/// The journal holds commands as written: on Windows it is for the user only, as 0600 on unix.
#[cfg(windows)]
fn restrict(path: &std::path::Path) {
    if let Err(e) = kite_agent_proto::win::restrict_to_me(path) {
        eprintln!("agent journal: access rules not set on {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_append_and_rotate() {
        let dir = std::env::temp_dir().join(format!("kite-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let j = Journal::new(dir.clone());
        j.write(Entry { agent: "claude", op: "run", server: "web1", command: "uptime", decision: "auto", code: Some(0), ..Default::default() });
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains(r#""server":"web1""#) && text.contains(r#""code":0"#) && !text.contains("group"));
        std::fs::write(dir.join(FILE), vec![b'x'; MAX as usize]).unwrap();
        j.write(Entry { agent: "a", op: "servers", decision: "auto", ..Default::default() });
        assert!(dir.join(format!("{FILE}.1")).exists());
        assert!(std::fs::metadata(dir.join(FILE)).unwrap().len() < 200);
        let _ = std::fs::remove_dir_all(dir);
    }
}
