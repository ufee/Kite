//! Windows: the user's SID, the pipe's access rules and the checks of the other end.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    PSID, SECURITY_ATTRIBUTES, SetFileSecurityW, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

/// The TOKEN_USER of this process, in a buffer aligned for it.
struct TokenUserBuf(Vec<u64>);

impl TokenUserBuf {
    fn current() -> io::Result<Self> {
        let mut token: HANDLE = null_mut();
        // SAFETY: the pseudo handle of this process needs no closing; `token` is written on success.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0u32;
        // SAFETY: a size query with no buffer; fails with ERROR_INSUFFICIENT_BUFFER and sets `len`.
        unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len) };
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        // SAFETY: `buf` holds at least `len` bytes, 8-byte aligned.
        let ok = unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) };
        let err = io::Error::last_os_error();
        // SAFETY: `token` came from OpenProcessToken above.
        unsafe { CloseHandle(token) };
        if ok == 0 { Err(err) } else { Ok(Self(buf)) }
    }

    fn sid(&self) -> PSID {
        // SAFETY: the buffer was filled by GetTokenInformation(TokenUser).
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

/// The current user's SID as text (`S-1-5-21-…`).
pub fn user_sid() -> io::Result<String> {
    let tu = TokenUserBuf::current()?;
    let mut text = null_mut();
    // SAFETY: a valid SID; the string is allocated by the call and freed below.
    if unsafe { ConvertSidToStringSidW(tu.sid(), &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a NUL-terminated UTF-16 string from the call above.
    let s = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    // SAFETY: allocated with LocalAlloc by ConvertSidToStringSidW.
    unsafe { LocalFree(text.cast()) };
    Ok(s)
}

/// A security descriptor allocated by Windows, freed on drop.
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is immutable once built and only read by the pipe calls.
unsafe impl Send for SecurityDescriptor {}
unsafe impl Sync for SecurityDescriptor {}

impl SecurityDescriptor {
    /// Owned by the current user, open to that user only: no other account, no AppContainer.
    pub fn owner_only() -> io::Result<Self> {
        let sid = user_sid()?;
        let sddl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})").encode_utf16().chain(Some(0)).collect();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: a NUL-terminated SDDL string; the descriptor is allocated by the call.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(sd))
    }

    pub fn as_ptr(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }

    /// Attributes for CreateNamedPipe; valid while `self` lives.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0, bInheritHandle: 0 }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated with LocalAlloc by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}

/// Leaves a file to the current user only: the rules inherited from the folder go, one rule for
/// the user stays. The same as mode 0600 on unix.
pub fn restrict_to_me(path: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let sd = SecurityDescriptor::owner_only()?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path and a valid descriptor that lives through the call.
    let ok = unsafe { SetFileSecurityW(wide.as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, sd.as_ptr()) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The kernel object (the pipe the client opened) is owned by the current user. Another account
/// that took the name first cannot make its pipe ours: setting someone else as owner needs a
/// privilege that only an administrator has.
pub fn owned_by_me(h: &impl AsRawHandle) -> io::Result<bool> {
    let handle: HANDLE = h.as_raw_handle();
    let me = TokenUserBuf::current()?;
    let mut owner: PSID = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `handle` is open with READ_CONTROL (GENERIC_READ); `owner` points into `sd`.
    let rc = unsafe { GetSecurityInfo(handle, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut sd) };
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    // SAFETY: both SIDs are valid; `sd` is freed after the comparison.
    let same = unsafe { EqualSid(owner, me.sid()) } != 0;
    unsafe { LocalFree(sd) };
    Ok(same)
}

/// The process at the client end of a pipe the server holds.
pub fn client_pid(h: &impl AsRawHandle) -> Option<u32> {
    let pipe: HANDLE = h.as_raw_handle();
    let mut pid = 0u32;
    // SAFETY: `pipe` is the server end of a connected pipe.
    (unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) } != 0).then_some(pid)
}

/// The process at the server end of a pipe the client holds.
pub fn server_pid(h: &impl AsRawHandle) -> Option<u32> {
    let pipe: HANDLE = h.as_raw_handle();
    let mut pid = 0u32;
    // SAFETY: `pipe` is the client end of a connected pipe.
    (unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } != 0).then_some(pid)
}

/// The full path of a process's executable.
pub fn exe_of(pid: u32) -> Option<String> {
    // SAFETY: plain calls; the handle is closed below.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_and_descriptor_build() {
        let sid = user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert!(!SecurityDescriptor::owner_only().unwrap().as_ptr().is_null());
        assert!(exe_of(std::process::id()).unwrap().to_lowercase().ends_with(".exe"));
        let f = std::env::temp_dir().join(format!("kite-acl-{}", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        restrict_to_me(&f).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
        let _ = std::fs::remove_file(f);
    }
}
