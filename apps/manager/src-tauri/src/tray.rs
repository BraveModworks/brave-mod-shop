//! Closing the window keeps the manager running in the notification area.
//! Native mods last only while this process holds their control pipe, so the
//! manager has to outlive its window. Quit ends both.
use crate::{prompt, reveal, signal, Res};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, CloseRequestApi, Manager, Window, Wry,
};

const ID: &str = "manager";

struct Items {
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

/// Until this succeeds, closing the window quits the manager.
pub(crate) fn create(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let shown = app.clone();
    signal::on_show(&app.config().identifier, move || reveal(&shown))?;
    let ended = app.clone();
    signal::listen(&signal::quit_name(std::process::id()), move || {
        ended.exit(0)
    })?;
    // The page replaces these with the chosen language once it has loaded.
    let open = MenuItem::with_id(app, "open", "Open BraveModworks", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    app.manage(Items { open, quit });
    TrayIconBuilder::with_id(ID)
        .icon(app.default_window_icon().ok_or("no icon")?.clone())
        .tooltip("BraveModworks")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => reveal(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                reveal(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub(crate) fn set_labels(app: &AppHandle, open: &str, quit: &str) -> Res<()> {
    let Some(items) = app.try_state::<Items>() else {
        return Ok(());
    };
    items
        .open
        .set_text(open)
        .and_then(|()| items.quit.set_text(quit))
        .map_err(|e| e.to_string())
}

/// Hides the manager instead of closing it. An open confirmation belongs to
/// the window and has to be answered first.
pub(crate) fn close(window: &Window, api: &CloseRequestApi) {
    let app = window.app_handle();
    if window.label() != prompt::MAIN || app.tray_by_id(ID).is_none() {
        return;
    }
    api.prevent_close();
    if !prompt::is_open(app) {
        let _ = window.hide();
    }
}
