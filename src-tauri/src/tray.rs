//! The tray icon: closing the window hides Kite there while sessions and transfers keep running.
//!
//! The UI owns the setting and the words: it calls `tray_set` on start and whenever either changes.
//! Quitting goes back to the UI (`tray-quit`), which asks about running transfers and unsent edits.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Runtime};

const ID: &str = "main";

/// Shows the icon with these menu words, or removes it.
pub fn set<R: Runtime>(app: &AppHandle<R>, on: bool, open: &str, quit: &str) -> tauri::Result<()> {
    if !on {
        app.remove_tray_by_id(ID);
        return Ok(());
    }
    let menu = Menu::with_items(app, &[&MenuItem::with_id(app, "open", open, true, None::<&str>)?, &MenuItem::with_id(app, "quit", quit, true, None::<&str>)?])?;
    if let Some(tray) = app.tray_by_id(ID) {
        return tray.set_menu(Some(menu));
    }
    let mut builder = TrayIconBuilder::with_id(ID)
        .tooltip("Kite")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => crate::show_main(app),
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
