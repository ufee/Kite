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
    /// Kite answered the hello with a refusal: `busy` (all call slots taken), `proto`.
    Refused(ErrorCode, String),
    Io(io::Error),
}

impl Fail {
    pub fn busy(&self) -> bool {
        matches!(self, Fail::Refused(ErrorCode::Busy, _))
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::NotRunning => f.write_str("kite_not_running: start Kite and turn on AI agents in its settings"),
            Fail::Impostor => f.write_str("the agent channel does not belong to this user's Kite; refusing to talk to it"),
            Fail::Refused(ErrorCode::Proto, m) => {
                write!(f, "{} (kite-cli {} speaks protocol {})", refusal(ErrorCode::Proto, m), env!("CARGO_PKG_VERSION"), proto::PROTO)
            }
            Fail::Refused(code, m) => f.write_str(&refusal(*code, m)),
            Fail::Io(e) => write!(f, "channel error: {e}"),
        }
    }
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Fail::Io(e)
    }
}

/// The pipe to Kite. The CLI opens it for overlapped I/O, so streamed stdin goes out on one
/// thread while events come in on another: on a handle opened for synchronous I/O Windows runs
/// one operation at a time, and a pending read would hold every write. MCP keeps synchronous I/O
/// (its cancel is CancelSynchronousIo).
#[cfg(windows)]
pub struct Stream {
    file: std::sync::Arc<std::fs::File>,
    overlapped: bool,
}

#[cfg(windows)]
impl Stream {
    pub fn try_clone(&self) -> io::Result<Self> {
        let file = if self.overlapped { self.file.clone() } else { std::sync::Arc::new(self.file.try_clone()?) };
        Ok(Self { file, overlapped: self.overlapped })
    }

    /// One read or write on the overlapped handle, waited for on an event of its own.
    fn io(&self, buf: *mut u8, len: usize, write: bool) -> io::Result<usize> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, GetLastError};
        use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
        use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
        use windows_sys::Win32::System::Threading::CreateEventW;

        let h = self.file.as_raw_handle();
        let len = len.min(u32::MAX as usize) as u32;
        // SAFETY: `buf` is valid for `len` bytes until GetOverlappedResult returns, and `ov` and
        // the event live until then too; the event is closed after.
        unsafe {
            let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = event;
            let ok = if write { WriteFile(h, buf, len, std::ptr::null_mut(), &mut ov) } else { ReadFile(h, buf, len, std::ptr::null_mut(), &mut ov) };
            let mut n = 0u32;
            let res = if ok != 0 || GetLastError() == ERROR_IO_PENDING {
                if GetOverlappedResult(h, &ov, &mut n, 1) != 0 { Ok(n as usize) } else { Err(io::Error::last_os_error()) }
            } else {
                Err(io::Error::last_os_error())
            };
            CloseHandle(event);
            match res {
                Err(e) if !write && e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(0),
                r => r,
            }
        }
    }
}

#[cfg(windows)]
impl io::Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.overlapped { self.io(buf.as_mut_ptr(), buf.len(), false) } else { (&*self.file).read(buf) }
    }
}

#[cfg(windows)]
impl io::Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.overlapped { self.io(buf.as_ptr().cast_mut(), buf.len(), true) } else { (&*self.file).write(buf) }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;

pub struct Conn {
    pub stream: Stream,
    /// Kite's version from its hello.
    pub version: String,
    tunnels: bool,
}

impl Conn {
    /// Opens the channel of the Kite next to this executable and says hello.
    pub fn open(client: ClientKind, agent: &str) -> Result<Self, Fail> {
        Self::open_with_io(client, agent, client == ClientKind::Cli)
    }

    /// A tunnel lease reads terminal events while Stop writes on the same connection.
    pub fn open_with_io(client: ClientKind, agent: &str, duplex: bool) -> Result<Self, Fail> {
        let dir = proto::data_dir().ok_or(Fail::NotRunning)?;
        let path = proto::endpoint(&dir)?;
        let stream = connect(&path, duplex)?;
        let mut c = Conn { stream, version: String::new(), tunnels: false };
        c.send(&Request::Hello { proto: proto::PROTO, client, agent: agent.to_owned() })?;
        match c.next()? {
            Some(Event::Hello { version, tunnels, .. }) => {
                c.tunnels = tunnels;
                c.version = version;
                Ok(c)
            }
            Some(Event::Error { code, message }) => Err(Fail::Refused(code, message)),
            _ => Err(Fail::Io(io::Error::other("Kite did not answer the hello"))),
        }
    }

    /// The same channel for a second thread: one reads events, the other writes stdin.
    pub fn writer(&self) -> io::Result<Stream> {
        self.stream.try_clone()
    }

    pub fn send(&mut self, r: &Request) -> io::Result<()> {
        if !self.tunnels && matches!(r, Request::StartTunnel(_) | Request::ListTunnels(_) | Request::StopTunnel(_)) {
            return Err(io::Error::other("update Kite to use local tunnels"));
        }
        proto::write_frame(&mut self.stream, r)
    }

    /// The next event; `None` when Kite closed the call.
    pub fn next(&mut self) -> io::Result<Option<Event>> {
        proto::read_frame(&mut self.stream)
    }

    /// One request, one answer (servers, groups, add).
    pub fn call(mut self, r: &Request) -> Result<Event, Fail> {
        self.request(r)
    }

    pub fn request(&mut self, r: &Request) -> Result<Event, Fail> {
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
fn connect(path: &std::path::Path, overlapped: bool) -> Result<Stream, Fail> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};

    // Between two clients the gateway makes its next pipe instance: a short wait covers that gap.
    for _ in 0..20 {
        let mut opts = std::fs::OpenOptions::new();
        // Identification only: the gateway may learn who we are, never act as us.
        opts.read(true).write(true).security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION);
        if overlapped {
            opts.custom_flags(FILE_FLAG_OVERLAPPED);
        }
        match opts.open(path) {
            Ok(f) => {
                if !proto::win::owned_by_me(&f)? {
                    return Err(Fail::Impostor);
                }
                return Ok(Stream { file: std::sync::Arc::new(f), overlapped });
            }
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => return Err(Fail::NotRunning),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => return Err(e.into()),
        }
    }
    Err(Fail::Refused(ErrorCode::Busy, "Kite is busy: too many agent calls at once".into()))
}

#[cfg(unix)]
fn connect(path: &std::path::Path, _overlapped: bool) -> Result<Stream, Fail> {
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
