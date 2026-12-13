//! The Kite agent gateway: what goes over the local channel between a running Kite and `kite-cli`.
//!
//! A frame is a 4-byte little-endian length and that many bytes of JSON, at most [`MAX_FRAME`].
//! The client opens with [`Request::Hello`] and one call; the gateway answers with events. One
//! connection carries one call, so closing it cancels the call.
//!
//! The channel is a named pipe on Windows and a Unix socket elsewhere, private to the user: see
//! [`endpoint`]. Both sides find it from the data folder Kite uses, so a portable copy and an
//! installed one never meet.

#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
pub mod win;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Wire version. The gateway takes this one and the one before it.
pub const PROTO: u32 = 1;
/// Largest frame either side sends or takes.
pub const MAX_FRAME: usize = 256 * 1024;
/// Largest command, in bytes.
pub const MAX_COMMAND: usize = 16 * 1024;
/// Largest stdin text, in bytes.
pub const MAX_STDIN: usize = 64 * 1024;
/// Output kept per stream; the rest is read and counted, never sent.
pub const MAX_STREAM: u64 = 16 << 20;
/// Output bytes per `out` frame (base64 makes them a third bigger).
pub const CHUNK: usize = 48 * 1024;
pub const DEFAULT_TIMEOUT: u32 = 60;
pub const MAX_TIMEOUT: u32 = 600;
/// Calls served at once; more connections are closed unanswered.
pub const MAX_CONNECTIONS: usize = 8;
/// The hello must arrive within this many milliseconds.
pub const HELLO_MS: u64 = 2000;

/// What an agent may do with the servers of a group.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Not shown to agents at all.
    #[default]
    Hidden,
    /// Shown in the list; commands are refused.
    List,
    /// Every command waits for the person.
    Ask,
    /// Asked, and the person may allow the server and user for 30 minutes.
    Ask30,
    /// Commands run without asking.
    Trusted,
}

impl Mode {
    pub fn visible(self) -> bool {
        self != Mode::Hidden
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    Cli,
    Mcp,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// First frame of every connection.
    Hello {
        proto: u32,
        client: ClientKind,
        /// What the agent calls itself; shown to the person as a claim, not checked.
        #[serde(default)]
        agent: String,
    },
    Servers,
    Groups,
    Run {
        /// Server code as Kite shows it.
        server: String,
        /// One of the server's users; its default user when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdin: Option<String>,
        /// Seconds, [`DEFAULT_TIMEOUT`] when absent, at most [`MAX_TIMEOUT`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout: Option<u32>,
    },
    /// Servers in Kite's import format, all new, into one existing group.
    Add { json: String, group: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub code: String,
    pub group: String,
    pub description: String,
    pub host: String,
    pub port: u16,
    pub users: Vec<String>,
    pub default_user: String,
    pub mode: Mode,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GroupInfo {
    pub name: String,
    pub mode: Mode,
    pub servers: usize,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Wire version or frame the gateway does not take.
    Proto,
    BadRequest,
    /// No such server or group among those the agent may see.
    NotFound,
    /// The group is shown to agents, but commands are off.
    ListOnly,
    /// The person said no.
    Denied,
    /// The person did not answer in time.
    NoAnswer,
    /// Host key checking is off in Kite: commands from agents are refused.
    HostCheckOff,
    /// The server's host key is not the one on record.
    HostkeyChanged,
    /// The open session goes to another address than the server card has now.
    AddressChanged,
    /// Too many commands at once.
    Busy,
    TooLarge,
    BadUser,
    BadGroup,
    /// A server with this code is already in Kite.
    Exists,
    /// The import text does not parse; `message` has the import error code.
    Import,
    /// Could not connect or log in.
    Connect,
    /// The command could not be started on the server.
    Exec,
    Cancelled,
    Internal,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Event {
    Hello {
        proto: u32,
        version: String,
    },
    Servers {
        servers: Vec<ServerInfo>,
    },
    Groups {
        groups: Vec<GroupInfo>,
    },
    /// Waiting for the person to answer in Kite.
    Pending,
    /// The command was sent to the server.
    Started,
    Out {
        stream: Stream,
        /// Base64.
        data: String,
    },
    Exit {
        /// Exit status; absent when the command died of a signal or the channel closed without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<String>,
        ms: u64,
        /// Stopped by the timeout.
        #[serde(default)]
        timed_out: bool,
        /// Stopped because the client went away or the person pressed "Stop all".
        #[serde(default)]
        stopped: bool,
        /// Stopped, but its process group was unknown: processes may still run on the server.
        #[serde(default)]
        orphaned: bool,
        /// Bytes over [`MAX_STREAM`] read and dropped: stdout, stderr.
        #[serde(default)]
        skipped: [u64; 2],
    },
    Added {
        codes: Vec<String>,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
}

impl Event {
    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Event::Error { code, message: message.into() }
    }
}

/* ---------- frames ---------- */

fn too_big() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "frame too large")
}

/// One frame as bytes, length first.
pub fn encode(v: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; 4];
    serde_json::to_writer(&mut buf, v)?;
    let len = buf.len() - 4;
    if len > MAX_FRAME {
        return Err(too_big());
    }
    buf[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(buf)
}

/// The length of a frame from its first 4 bytes, checked against the limit.
pub fn frame_len(head: [u8; 4]) -> io::Result<usize> {
    let len = u32::from_le_bytes(head) as usize;
    if len > MAX_FRAME { Err(too_big()) } else { Ok(len) }
}

pub fn decode<T: DeserializeOwned>(body: &[u8]) -> io::Result<T> {
    serde_json::from_slice(body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write_frame(w: &mut impl Write, v: &impl Serialize) -> io::Result<()> {
    w.write_all(&encode(v)?)?;
    w.flush()
}

/// The next frame; `None` when the other side closed between frames.
pub fn read_frame<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<Option<T>> {
    let mut head = [0u8; 4];
    match r.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut body = vec![0u8; frame_len(head)?];
    r.read_exact(&mut body)?;
    decode(&body).map(Some)
}

/* ---------- base64 for output ---------- */

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn b64_decode(text: &str) -> Option<Vec<u8>> {
    let s = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in s {
        let v = B64.iter().position(|&x| x == b)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/* ---------- where the channel is ---------- */

/// Kite's application id: the data folder of an installed copy is named after it.
pub const APP_ID: &str = "io.github.ufee.kite";
/// A portable copy keeps its data in this folder next to the executable…
pub const PORTABLE_DIR: &str = "data";
/// …when this file is in it.
pub const PORTABLE_MARKER: &str = ".kite-portable";

/// The portable data folder of executables in `exe_dir`, if that copy is portable.
pub fn portable_dir(exe_dir: &Path) -> Option<PathBuf> {
    let dir = exe_dir.join(PORTABLE_DIR);
    dir.join(PORTABLE_MARKER).is_file().then_some(dir)
}

/// The data folder of the Kite next to the running executable, found as Kite finds it.
pub fn data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if let Some(dir) = exe.parent().and_then(portable_dir) {
        return Some(dir);
    }
    Some(dirs::data_dir()?.join(APP_ID))
}

/// FNV-1a: a short stable name, not a secret. The channel is guarded by its access rules.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The user and data folder as one key: two users, or a portable and an installed copy, never share a channel.
pub fn channel_key(user: &str, data_dir: &Path) -> String {
    let dir = data_dir.to_string_lossy();
    #[cfg(windows)]
    let dir = dir.to_lowercase();
    format!("{:016x}", fnv(format!("{user}\0{dir}").as_bytes()))
}

/// The channel of the Kite that keeps its data in `data_dir`, for the current user.
pub fn endpoint(data_dir: &Path) -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let key = channel_key(&win::user_sid()?, data_dir);
        Ok(PathBuf::from(format!(r"\\.\pipe\kite-agent-{key}")))
    }
    #[cfg(unix)]
    {
        let uid = unix::uid();
        let key = channel_key(&uid.to_string(), data_dir);
        Ok(unix::socket_dir(uid).join(format!("agent-{key}.sock")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_stop_at_the_limit() {
        let req = Request::Run { server: "web1".into(), user: None, command: "uptime".into(), stdin: None, timeout: Some(5) };
        let bytes = encode(&req).unwrap();
        let back: Request = read_frame(&mut bytes.as_slice()).unwrap().unwrap();
        assert_eq!(back, req);
        assert!(read_frame::<Request>(&mut [].as_slice()).unwrap().is_none());
        let big = Request::Add { json: "x".repeat(MAX_FRAME), group: String::new() };
        assert!(encode(&big).is_err());
        assert!(frame_len((MAX_FRAME as u32 + 1).to_le_bytes()).is_err());
    }

    #[test]
    fn wire_names_stay_put() {
        let hello = serde_json::to_value(Request::Hello { proto: 1, client: ClientKind::Mcp, agent: "claude".into() }).unwrap();
        assert_eq!(hello, serde_json::json!({ "op": "hello", "proto": 1, "client": "mcp", "agent": "claude" }));
        let ev = serde_json::to_value(Event::error(ErrorCode::HostCheckOff, "x")).unwrap();
        assert_eq!(ev, serde_json::json!({ "ev": "error", "code": "host_check_off", "message": "x" }));
        assert_eq!(serde_json::to_value(Mode::Ask30).unwrap(), "ask30");
        let run: Request = serde_json::from_str(r#"{"op":"run","server":"a","command":"id"}"#).unwrap();
        assert!(matches!(run, Request::Run { user: None, stdin: None, timeout: None, .. }));
    }

    #[test]
    fn base64_matches_the_standard() {
        for (raw, enc) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(b64_encode(raw.as_bytes()), enc);
            assert_eq!(b64_decode(enc).unwrap(), raw.as_bytes());
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(b64_decode(&b64_encode(&all)).unwrap(), all);
        assert!(b64_decode("a*b").is_none());
    }

    #[test]
    fn channel_key_depends_on_user_and_folder() {
        let a = channel_key("u1", Path::new("/data/a"));
        assert_eq!(a.len(), 16);
        assert_eq!(a, channel_key("u1", Path::new("/data/a")));
        assert_ne!(a, channel_key("u2", Path::new("/data/a")));
        assert_ne!(a, channel_key("u1", Path::new("/data/b")));
    }
}
