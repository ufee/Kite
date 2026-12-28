//! Commands the UI calls. Thin: they move the work off the async runtime and map errors to text.

pub mod agent;
pub mod edit;
pub mod fs;
pub mod ssh;
pub mod term;
pub mod transfer;

use std::sync::Arc;

use serde_json::Value;
use tauri::State;

use crate::store::{Doc, ServerConfig, Store, import};

type Res<T> = Result<T, String>;

/// File work runs on the blocking pool: a slow disk must not stall the IPC runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn state_load(store: State<'_, Arc<Store>>, doc: Doc) -> Res<Option<Value>> {
    let store = store.inner().clone();
    blocking(move || Ok(store.load_doc(doc))).await
}

#[tauri::command]
pub async fn state_save(store: State<'_, Arc<Store>>, doc: Doc, data: Value) -> Res<()> {
    let store = store.inner().clone();
    blocking(move || store.save_doc(doc, &data)).await
}

#[tauri::command]
pub async fn servers_load(store: State<'_, Arc<Store>>) -> Res<Option<ServerConfig>> {
    let store = store.inner().clone();
    blocking(move || Ok(store.load_servers())).await
}

#[tauri::command]
pub async fn servers_save(agent: State<'_, Arc<crate::agent::Agent>>, cfg: ServerConfig, rename: Option<(String, String)>) -> Res<()> {
    let agent = agent.inner().clone();
    blocking(move || agent.save_servers(cfg, rename)).await
}

type Tunnels<'a> = State<'a, Arc<crate::tunnel::TunnelManager>>;

#[tauri::command]
pub fn tunnel_list(tunnels: Tunnels<'_>) -> Vec<crate::tunnel::Status> {
    tunnels.list()
}

#[tauri::command]
pub fn tunnel_start(tunnels: Tunnels<'_>, server: String, preset: String) -> Res<()> {
    tunnels.start(&server, crate::tunnel::Source::Preset(&preset), None).map(|_| ())
}

#[tauri::command]
pub async fn tunnel_stop(tunnels: Tunnels<'_>, id: String) -> Res<()> {
    tunnels.stop(&id, false).await
}

/// The tray icon on or off, with the menu in the UI's language. Sync: the tray lives on the main thread.
/// Windows only for now; elsewhere the UI does not offer it and this does nothing.
#[tauri::command]
pub fn tray_set(app: tauri::AppHandle, on: bool, open: String, autostart: String, quit: String) -> Res<()> {
    #[cfg(windows)]
    return crate::tray::set(&app, on, &open, &autostart, &quit).map_err(|e| e.to_string());
    #[cfg(not(windows))]
    {
        let _ = (app, on, open, autostart, quit);
        Ok(())
    }
}

/// Kite was started at sign-in: the UI then leaves the window in the tray.
#[tauri::command]
pub fn autostarted() -> bool {
    #[cfg(windows)]
    return crate::autostart::launched();
    #[cfg(not(windows))]
    false
}

/// Asks GitHub Releases for a newer version; None when this one is the latest.
#[tauri::command]
pub async fn update_check(app: tauri::AppHandle, pending: tauri::State<'_, crate::update::Pending>) -> Res<Option<crate::update::Found>> {
    crate::update::check(&app, &pending).await
}

/// Installs the version the last check found; Kite restarts as it.
#[tauri::command]
pub async fn update_install(
    app: tauri::AppHandle,
    pending: tauri::State<'_, crate::update::Pending>,
    progress: tauri::ipc::Channel<crate::update::Progress>,
) -> Res<()> {
    crate::update::install(&app, &pending, progress).await
}

/// The release page of the found version in the browser (a portable copy updates by hand).
#[tauri::command]
pub fn update_page(pending: tauri::State<'_, crate::update::Pending>) -> Res<()> {
    crate::update::open_page(&pending)
}

/// A server list from a file, a drop or the clipboard, checked; the UI diffs it with its own.
#[tauri::command]
pub fn import_read(text: String) -> Result<Vec<import::Parsed>, import::ImportError> {
    import::parse(&text)
}

/// The export goes where the user picks; None when the dialog was closed.
#[tauri::command]
pub async fn export_write(app: tauri::AppHandle, json: String) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_file_name("servers.json").add_filter("JSON", &["json"]).save_file(move |f| {
        let _ = tx.send(f.and_then(|f| f.into_path().ok()));
    });
    let Some(path) = rx.await.ok().flatten() else { return Ok(None) };
    let shown = path.display().to_string();
    blocking(move || crate::store::write_atomic(&path, json.as_bytes())).await?;
    Ok(Some(shown))
}

#[tauri::command]
pub async fn term_load(store: State<'_, Arc<Store>>, id: u32) -> Res<Option<String>> {
    let store = store.inner().clone();
    blocking(move || Ok(store.load_term(id))).await
}

#[tauri::command]
pub async fn term_save(store: State<'_, Arc<Store>>, id: u32, data: String) -> Res<()> {
    let store = store.inner().clone();
    blocking(move || store.save_term(id, &data)).await
}

/// The folder with the saved terminal history, in the system file manager.
#[tauri::command]
pub async fn term_reveal(store: State<'_, Arc<Store>>) -> Res<()> {
    let dir = store.terms_dir();
    blocking(move || {
        std::fs::create_dir_all(&dir)?;
        crate::update::open_url(&dir.to_string_lossy())
    })
    .await
}

#[tauri::command]
pub async fn term_prune(store: State<'_, Arc<Store>>, keep: Vec<u32>) -> Res<()> {
    let store = store.inner().clone();
    blocking(move || store.prune_terms(&keep)).await
}
