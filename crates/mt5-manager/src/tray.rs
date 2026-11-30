//! The tray: Show and Quit. Closing the window hides to this tray, so Quit is the way out.
//!
//! Ported from crates/desktop/src/tray.rs (the shell's worked example): the same menu shape with
//! the manager's window label and product name. The tray is built only here — tauri.conf.json
//! carries no `trayIcon` block on purpose, because the config path builds a second, menu-less
//! icon beside the one wired below (tauri-2.12.7/src/app.rs:2589 builds it verbatim from config).

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub const TRAY_ID: &str = "main";
const ITEM_SHOW: &str = "show";
const ITEM_QUIT: &str = "quit";

pub fn build(app: &AppHandle, branding: &crate::branding::Branding) -> tauri::Result<TrayIcon> {
    let show = MenuItem::with_id(app, ITEM_SHOW, "Show", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, ITEM_QUIT, "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    // The icon: the config's tray_icon path when it decodes (runtime decode needs the image-png
    // feature, enabled for exactly this), the bundled mark otherwise — include_image! decodes at
    // compile time and cannot fail. The default is the white pack's square icon: the taskbar is
    // dark, and the white tile + dark V is the variant that reads there (at taskbar size the
    // wordmark is unreadable, the mark alone is not).
    let icon = match &branding.tray_path {
        Some(p) => std::fs::read(p)
            .ok()
            .and_then(|bytes| tauri::image::Image::from_bytes(&bytes).ok())
            .unwrap_or_else(|| tauri::include_image!("ui/logo-icon-white.png")),
        None => tauri::include_image!("ui/logo-icon-white.png"),
    };

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .icon_as_template(true)
        .tooltip(&branding.app_name)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            ITEM_SHOW => show_window(app),
            ITEM_QUIT => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // A left click raises the window, the behaviour every tray app on this platform has.
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)
}

fn show_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}
