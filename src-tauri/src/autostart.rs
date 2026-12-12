//! Launch at sign-in (Windows): a value in the user's Run key, the same one the uninstaller removes.
//!
//! Kite started from there gets `--autostart` and stays in the tray instead of showing the window.

use std::ffi::c_void;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Must stay the product name: the NSIS uninstaller deletes the value by it.
const NAME: &str = "Kite";
pub const ARG: &str = "--autostart";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The command line the Run value holds for this copy of Kite.
fn command() -> std::io::Result<String> {
    let exe: PathBuf = std::env::current_exe()?;
    Ok(format!("\"{}\" {ARG}", exe.display()))
}

fn read() -> Option<String> {
    let (key, name) = (wide(RUN), wide(NAME));
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the strings are NUL-terminated and `size` is the buffer length in bytes.
    let err = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast::<c_void>(), &mut size) };
    if err != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// On only when the value starts this very copy: a moved portable or another install counts as off.
pub fn enabled() -> bool {
    match (read(), command()) {
        (Some(v), Ok(c)) => v.eq_ignore_ascii_case(&c),
        _ => false,
    }
}

pub fn set(on: bool) -> Result<(), String> {
    let (key, name) = (wide(RUN), wide(NAME));
    let err = if on {
        let data = wide(&command().map_err(|e| e.to_string())?);
        // SAFETY: NUL-terminated strings; the size covers the data with its terminator, in bytes.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast::<c_void>(), (data.len() * 2) as u32) }
    } else {
        // SAFETY: NUL-terminated strings.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
            e => e,
        }
    };
    if err == ERROR_SUCCESS { Ok(()) } else { Err(std::io::Error::from_raw_os_error(err as i32).to_string()) }
}

/// This process was started by the Run value.
pub fn launched() -> bool {
    std::env::args().skip(1).any(|a| a == ARG)
}
