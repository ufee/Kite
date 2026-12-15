//! Updates from GitHub Releases: `latest.json` of the latest published release, signed with the
//! project's updater key (the public half is in tauri.conf.json).
//!
//! The installed copy updates in place: on Windows the NSIS installer runs passive with `/UPDATE`,
//! which keeps the shortcuts and the taskbar pin, then starts Kite again; an AppImage is replaced and
//! restarted. A portable copy, the tar.gz and Kite.app on macOS only learn about the version and open the
//! release page: the installer would put a second Kite elsewhere, a tar.gz may live in a folder the user
//! cannot write to, and macOS gets the dmg only.

use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::{Update, UpdaterExt};

const RELEASES: &str = "https://github.com/ufee/Kite/releases";

/// The update the last check found; installing takes it.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Serialize)]
pub struct Found {
    pub version: String,
    /// The release notes (the CHANGELOG section).
    pub notes: String,
    /// This copy can install it; otherwise the UI offers the release page.
    pub install: bool,
}

/// Progress of the download, as the UI shows it.
#[derive(Serialize, Clone)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
}

/// An installed copy: on Windows not portable, on Linux an AppImage; never on macOS.
fn installable() -> bool {
    if crate::portable::dir().is_some() {
        return false;
    }
    cfg!(windows) || std::env::var_os("APPIMAGE").is_some()
}

fn updater<R: Runtime>(
    app: &AppHandle<R>,
) -> tauri_plugin_updater::Result<tauri_plugin_updater::Updater> {
    let mut b = app.updater_builder();
    // The AppImage file itself, not the binary inside its mount.
    if let Some(p) = std::env::var_os("APPIMAGE") {
        b = b.executable_path(p);
    }
    // Windows ends the process right after starting the installer: what RunEvent::Exit saves is saved here.
    let h = app.clone();
    b.on_before_exit(move || crate::before_exit(&h)).build()
}

pub async fn check<R: Runtime>(
    app: &AppHandle<R>,
    pending: &Pending,
) -> Result<Option<Found>, String> {
    let found = match updater(app).map_err(|e| e.to_string())?.check().await {
        Ok(found) => found,
        // A release may go out without the macOS build (scripts/updater.mjs): nothing new for a Mac then.
        Err(tauri_plugin_updater::Error::TargetNotFound(_) | tauri_plugin_updater::Error::TargetsNotFound(_))
            if cfg!(target_os = "macos") =>
        {
            None
        }
        Err(e) => return Err(e.to_string()),
    };
    let out = found.as_ref().map(|u| Found {
        version: u.version.clone(),
        notes: u.body.clone().unwrap_or_default(),
        install: installable(),
    });
    *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = found;
    Ok(out)
}

/// Downloads the update, checks its signature and installs it; Kite then starts again as the new version.
pub async fn install<R: Runtime>(
    app: &AppHandle<R>,
    pending: &Pending,
    progress: Channel<Progress>,
) -> Result<(), String> {
    if !installable() {
        return Err("this copy cannot install updates".into());
    }
    let update = pending
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or("no update to install")?;
    let mut done = 0u64;
    let mut sent = 0u64;
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                // About every 1% (or 256 KB without a size): the channel is not a stream of every chunk.
                let step = total.map_or(256 * 1024, |t| (t / 100).max(1));
                if done - sent >= step {
                    sent = done;
                    let _ = progress.send(Progress { done, total });
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    update.install(bytes).map_err(|e| e.to_string())?;
    // Windows does not get here: the installer is running and the process has ended.
    crate::before_exit(app);
    app.restart()
}

/// The page of the found release, in the browser: where a portable copy gets the new version.
pub fn open_page(pending: &Pending) -> Result<(), String> {
    let url = match pending.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(u) => format!("{RELEASES}/tag/v{}", u.version),
        None => format!("{RELEASES}/latest"),
    };
    open_url(&url).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub(crate) fn open_url(url: &str) -> std::io::Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (verb, url) = (wide("open"), wide(url));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call; no owner window.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if r as isize <= 32 {
        Err(std::io::Error::other(format!(
            "ShellExecuteW failed: {}",
            r as isize
        )))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub(crate) fn open_url(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let opener = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
    let mut child = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reaped in the background: xdg-open and open return once the browser has the page.
    std::thread::spawn(move || child.wait());
    Ok(())
}
