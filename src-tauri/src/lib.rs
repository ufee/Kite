//! Kite: SSH and SFTP in one window.
//!
//! The shell (one window, plugins, WebView hardening), the file store, SSH sessions with their
//! host keys, keys and secrets, local and server files. The rest still runs in the UI's
//! `MockBackend`; the core modules arrive stage by stage.

mod agent;
#[cfg(windows)]
mod autostart;
mod edit;
mod error;
mod fs;
mod ipc;
mod log;
#[cfg(target_os = "macos")]
mod menu;
mod portable;
mod secrets;
mod ssh;
mod store;
mod term;
mod transfer;
#[cfg(windows)]
mod tray;
mod tunnel;
mod update;
mod webview;

use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_window_state::StateFlags;

/// Brings the main window back: from the tray or on a second launch.
pub(crate) fn show_main<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn run() {
    let portable = portable::dir();
    if let Some(dir) = &portable
        && let Err(e) = portable::writable(dir)
    {
        portable::fail(dir, &e);
    }
    // The plugin joins this name onto the config folder; an absolute path replaces that folder.
    let window_state = match &portable {
        Some(dir) => dir.join("window-state.json").to_string_lossy().into_owned(),
        None => tauri_plugin_window_state::DEFAULT_FILENAME.to_owned(),
    };

    // Kept alive for the whole `run`; Tauri commands and SSH tasks spawn on this handle.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(ssh::ASYNC_WORKERS)
        .enable_all()
        .build()
        .expect("failed to build the async runtime");
    tauri::async_runtime::set(runtime.handle().clone());

    let builder = tauri::Builder::default()
        // Must be the first plugin: a second launch raises the first window,
        // otherwise two processes would overwrite the session file. It also brings Kite back from the tray.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        // Size, position and maximized state; the UI shows the window itself once it is painted.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                .with_filename(window_state)
                .build(),
        )
        // Used from Rust only (the key file picker); the UI has no dialog permissions.
        .plugin(tauri_plugin_dialog::init())
        // Driven from Rust only (src/update.rs); the UI has no updater permissions.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Pending::default());
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::build).on_menu_event(menu::on_event);
    builder
        .setup(move |app| {
            let dir = match &portable {
                Some(dir) => dir.clone(),
                None => app.path().app_data_dir()?,
            };
            let store = Arc::new(store::Store::new(dir.clone())?);
            app.manage(store.clone());
            let log = Arc::new(log::Log::new(Some(app.handle().clone())));
            app.manage(log.clone());
            let ssh = ssh::Ssh::new(app.handle().clone(), log.clone());
            app.manage(ssh.clone());
            let agent = agent::Agent::new(app.handle().clone(), ssh.clone(), store.clone(), log.clone(), dir);
            app.manage(agent.tunnels.clone());
            app.manage(agent);
            app.manage(Arc::new(term::Terms::default()));
            let q = transfer::Transfers::new(app.handle().clone(), ssh.clone(), log.clone(), store);
            app.manage(q.clone());
            let copies = match &portable {
                Some(dir) => dir.join("edit"),
                None => app.path().app_local_data_dir()?.join("edit"),
            };
            app.manage(edit::Edits::new(app.handle().clone(), ssh, q, log, copies));
            // The window is built here, not from the config: a portable copy keeps the WebView data too.
            let mut conf = app.config().app.windows.iter().find(|w| w.label == "main").cloned().ok_or("no main window in the config")?;
            // WebKitGTK and WKWebView keep the paths of dropped files from the page: only Tauri's handler sees them.
            conf.drag_drop_enabled = cfg!(not(windows));
            // macOS keeps its own traffic lights over the UI's title bar; the UI drops its caption buttons there.
            #[cfg(target_os = "macos")]
            {
                conf.decorations = true;
                conf.title_bar_style = tauri::TitleBarStyle::Overlay;
                conf.hidden_title = true;
                // Centred in the 40 px title bar.
                conf.traffic_light_position = Some(tauri::utils::config::LogicalPosition { x: 14.0, y: 20.0 });
            }
            let mut builder = tauri::WebviewWindowBuilder::from_config(app, &conf)?.on_navigation(webview::own_url);
            if let Some(dir) = &portable {
                builder = builder.data_directory(dir.join("webview"));
            }
            let w = builder.build()?;
            webview::harden(&w);
            webview::explorer_drop(&w);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ipc::state_load,
            ipc::state_save,
            ipc::servers_load,
            ipc::servers_save,
            ipc::tunnel_list,
            ipc::tunnel_start,
            ipc::tunnel_stop,
            ipc::tray_set,
            ipc::autostarted,
            ipc::update_check,
            ipc::update_install,
            ipc::update_page,
            ipc::import_read,
            ipc::agent::agent_policy_get,
            ipc::agent::agent_policy_set,
            ipc::agent::agent_pending,
            ipc::agent::agent_answer,
            ipc::agent::agent_running,
            ipc::agent::agent_stop_all,
            ipc::agent::agent_cli_path,
            ipc::export_write,
            ipc::term_load,
            ipc::term_save,
            ipc::term_prune,
            ipc::term_reveal,
            ipc::ssh::ssh_connect,
            ipc::ssh::ssh_disconnect,
            ipc::ssh::ssh_test,
            ipc::ssh::ssh_install_key,
            ipc::ssh::hostkey_respond,
            ipc::ssh::passphrase_respond,
            ipc::ssh::prompts_reset,
            ipc::ssh::hostkey_known,
            ipc::ssh::hostkey_forget,
            ipc::ssh::set_strict_host,
            ipc::ssh::ssh_sessions,
            ipc::ssh::log_tail,
            ipc::ssh::secret_set,
            ipc::ssh::secret_delete,
            ipc::ssh::secrets_available,
            ipc::ssh::agent_status,
            ipc::ssh::keys_list,
            ipc::ssh::pick_key_file,
            ipc::fs::fs_home,
            ipc::fs::fs_resolve,
            ipc::fs::fs_list,
            ipc::fs::fs_mkdir,
            ipc::fs::fs_rename,
            ipc::fs::fs_delete,
            ipc::fs::fs_trash,
            ipc::fs::fs_chmod,
            ipc::fs::fs_read_text,
            ipc::fs::fs_drives,
            ipc::fs::fs_dropped,
            ipc::term::pty_open,
            ipc::term::pty_write,
            ipc::term::pty_resize,
            ipc::term::pty_pause,
            ipc::term::pty_close,
            ipc::term::pty_prewarm,
            ipc::transfer::transfer_enqueue,
            ipc::transfer::transfer_list,
            ipc::transfer::transfer_resync,
            ipc::transfer::transfer_pause,
            ipc::transfer::transfer_resume,
            ipc::transfer::transfer_cancel,
            ipc::transfer::transfer_pause_all,
            ipc::transfer::transfer_retry,
            ipc::transfer::transfer_clear_done,
            ipc::transfer::transfer_set_parallel,
            ipc::transfer::transfer_keep_time,
            ipc::transfer::transfer_direct,
            ipc::transfer::transfer_relay,
            ipc::transfer::transfer_detach,
            ipc::edit::edit_open,
            ipc::edit::view_open,
            ipc::edit::edit_upload,
            ipc::edit::edit_reload,
            ipc::edit::edit_editors,
            ipc::edit::edit_unsent,
            ipc::edit::edit_autosave,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Kite")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                before_exit(app);
            }
        });
}

/// What has to be on disk before the process ends: on exit, and before an update replaces Kite.
pub(crate) fn before_exit<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(t) = app.try_state::<Arc<tunnel::TunnelManager>>() {
        let manager = t.inner().clone();
        let (tx, rx) = std::sync::mpsc::channel();
        tauri::async_runtime::spawn(async move {
            let _ = manager.disconnect(None).await;
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(std::time::Duration::from_secs(6));
    }
    // The queue is saved at most every 2 s: what changed since must not be lost on closing.
    if let Some(q) = app.try_state::<Arc<transfer::Transfers>>() {
        q.save_now();
    }
    if let Some(t) = app.try_state::<Arc<term::Terms>>() {
        t.close_spare();
    }
    // Edit copies go, except those an unfinished upload still reads.
    if let Some(e) = app.try_state::<Arc<edit::Edits>>() {
        e.close();
    }
}
