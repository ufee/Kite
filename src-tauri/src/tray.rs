//! The tray icon: closing the window hides Kite there while sessions and transfers keep running.
//!
//! The UI owns the setting and the words: it calls `tray_set` on start and whenever either changes.
//! Quitting goes back to the UI (`tray-quit`), which asks about running transfers and unsent edits.
//! The "launch at startup" check is Rust's alone: its state is the Run value (`autostart`).

use std::sync::Mutex;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};

const ID: &str = "main";

/// The check in the current menu: a click toggles it before the event, so it is set back to what the registry says.
struct Autostart<R: Runtime>(Mutex<Option<CheckMenuItem<R>>>);

/// Shows the icon with these menu words, or removes it.
pub fn set<R: Runtime>(app: &AppHandle<R>, on: bool, open: &str, autostart: &str, quit: &str) -> tauri::Result<()> {
    if !on {
        app.remove_tray_by_id(ID);
        return Ok(());
    }
    let check = CheckMenuItem::with_id(app, "autostart", autostart, true, crate::autostart::enabled(), None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", open, true, None::<&str>)?,
            &check,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", quit, true, None::<&str>)?,
        ],
    )?;
    match app.try_state::<Autostart<R>>() {
        Some(s) => *s.0.lock().unwrap() = Some(check),
        None => {
            app.manage(Autostart(Mutex::new(Some(check))));
        }
    }
    if let Some(tray) = app.tray_by_id(ID) {
        return tray.set_menu(Some(menu));
    }
    let mut builder = TrayIconBuilder::with_id(ID)
        .tooltip("Kite")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => crate::show_main(app),
            "autostart" => toggle_autostart(app),
            "quit" => {
                let _ = app.emit_to("main", "tray-quit", ());
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                crate::show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn toggle_autostart<R: Runtime>(app: &AppHandle<R>) {
    if let Err(e) = crate::autostart::set(!crate::autostart::enabled()) {
        eprintln!("kite: autostart: {e}");
    }
    if let Some(s) = app.try_state::<Autostart<R>>()
        && let Some(check) = s.0.lock().unwrap().as_ref()
    {
        let _ = check.set_checked(crate::autostart::enabled());
    }
}
