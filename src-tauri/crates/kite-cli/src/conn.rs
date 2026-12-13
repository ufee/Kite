//! One call to the running Kite: connect, check the other end, hello, the call, events.

use std::io;

use kite_agent_proto::{self as proto, ClientKind, ErrorCode, Event, Request};

/// Why a call did not get through to Kite.
#[derive(Debug)]
pub enum Fail {
    /// No Kite with agents on is running for this user and copy.
    NotRunning,
    /// Something holds the channel name that is not this user's Kite.
    Impostor,
    Io(io::Error),
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::NotRunning => f.write_str("kite_not_running: start Kite and turn on AI agents in its settings"),
            Fail::Impostor => f.write_str("the agent channel does not belong to this user's Kite; refusing to talk to it"),
            Fail::Io(e) => write!(f, "channel error: {e}"),
        }
    }
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Fail::Io(e)
    }
}

#[cfg(windows)]
pub type Stream = std::fs::File;
#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;

pub struct Conn {
    pub stream: Stream,
}

impl Conn {
    /// Opens the channel of the Kite next to this executable and says hello.
    pub fn open(client: ClientKind, agent: &str) -> Result<Self, Fail> {
        let dir = proto::data_dir().ok_or(Fail::NotRunning)?;
        let path = proto::endpoint(&dir)?;
        let stream = connect(&path)?;
        let mut c = Conn { stream };
        c.send(&Request::Hello { proto: proto::PROTO, client, agent: agent.to_owned() })?;
        match c.next()? {
            Some(Event::Hello { .. }) => Ok(c),
            Some(Event::Error { message, .. }) => Err(Fail::Io(io::Error::other(message))),
            _ => Err(Fail::Io(io::Error::other("Kite did not answer the hello"))),
        }
    }

    pub fn send(&mut self, r: &Request) -> io::Result<()> {
        proto::write_frame(&mut self.stream, r)
    }

    /// The next event; `None` when Kite closed the call.
    pub fn next(&mut self) -> io::Result<Option<Event>> {
        proto::read_frame(&mut self.stream)
    }

    /// One request, one answer (servers, groups, add).
    pub fn call(mut self, r: &Request) -> Result<Event, Fail> {
        self.send(r)?;
        loop {
            match self.next()? {
                Some(Event::Pending) => continue,
                Some(ev) => return Ok(ev),
                None => return Err(Fail::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "Kite closed the call"))),
            }
        }
    }
}

#[cfg(windows)]
fn connect(path: &std::path::Path) -> Result<Stream, Fail> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY};
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};

    // Between two clients the gateway makes its next pipe instance: a short wait covers that gap.
    for _ in 0..20 {
        // Identification only: the gateway may learn who we are, never act as us.
        match std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION).open(path) {
            Ok(f) => {
                if !proto::win::owned_by_me(&f)? {
                    return Err(Fail::Impostor);
                }
                return Ok(f);
            }
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => return Err(Fail::NotRunning),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => return Err(e.into()),
        }
    }
    Err(Fail::Io(io::Error::other("Kite is busy: too many agent calls at once")))
}

#[cfg(unix)]
fn connect(path: &std::path::Path) -> Result<Stream, Fail> {
    use std::os::fd::AsRawFd;
    let Some(dir) = path.parent() else { return Err(Fail::NotRunning) };
    match proto::unix::check_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Fail::NotRunning),
        Err(_) => return Err(Fail::Impostor),
    }
    let s = match std::os::unix::net::UnixStream::connect(path) {
        Ok(s) => s,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => return Err(Fail::NotRunning),
        Err(e) => return Err(e.into()),
    };
    if proto::unix::peer_uid(s.as_raw_fd())? != proto::unix::uid() {
        return Err(Fail::Impostor);
    }
    Ok(s)
}

/// A refusal as one line for a person or an agent.
pub fn refusal(code: ErrorCode, message: &str) -> String {
    let code = serde_json::to_value(code).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    format!("{code}: {message}")
}
