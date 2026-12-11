//! Mini player: a small frameless window with the current track and the transport buttons.
//! While it is shown the main window is hidden (not closed, so the library view keeps its state).
//! Quitting from the mini player starts BeSide in the mini player next time.

use crate::library::Library;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub const LABEL: &str = "mini";
/// "1" while the mini player is the shown window.
const SETTING_ACTIVE: &str = "ui.mini_player";
const SETTING_ON_TOP: &str = "ui.mini_player.on_top";

fn setting(app: &AppHandle, key: &str) -> bool {
    app.try_state::<Library>().and_then(|lib| lib.setting(key)).as_deref() == Some("1")
}

fn set_setting(app: &AppHandle, key: &str, on: bool) {
    if let Some(lib) = app.try_state::<Library>() {
        let _ = lib.set_setting(key, if on { "1" } else { "0" });
    }
}

/// The mini player window, created hidden on first use.
fn window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Ok(w);
    }
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("BeSide")
        .inner_size(400.0, 132.0)
        .min_inner_size(320.0, 112.0)
        .decorations(false)
        .resizable(true)
        .always_on_top(setting(app, SETTING_ON_TOP))
        .background_color(tauri::window::Color(0x11, 0x11, 0x13, 0xff))
        .visible(false)
        .build()?;
    // Closing it some other way (Alt+F4, taskbar) quits like its own close button.
    let handle = app.clone();
    w.on_window_event(move |e| {
        if let WindowEvent::CloseRequested { api, .. } = e {
            api.prevent_close();
            handle.exit(0);
        }
    });
    Ok(w)
}

/// Shows the mini player instead of the main window.
pub fn show_mini(app: &AppHandle) -> tauri::Result<()> {
    let mini = window(app)?;
    mini.show()?;
    let _ = mini.unminimize();
    let _ = mini.set_focus();
    if let Some(main) = app.get_webview_window("main") {
        main.hide()?;
    }
    set_setting(app, SETTING_ACTIVE, true);
    Ok(())
}

/// Shows the main window again and hides the mini player.
pub fn show_main(app: &AppHandle) -> tauri::Result<()> {
    if let Some(main) = app.get_webview_window("main") {
        main.show()?;
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
    if let Some(mini) = app.get_webview_window(LABEL) {
        // Hidden, not destroyed: this runs on a request from the mini player itself, and
        // destroying the webview that waits for the answer freezes WebView2. Closing the main
        // window quits the app (see `quit_with_main`), so the hidden window does not linger.
        mini.hide()?;
    }
    set_setting(app, SETTING_ACTIVE, false);
    Ok(())
}

/// Closing the main window quits BeSide, even while the (hidden) mini player window exists.
pub fn quit_with_main(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let handle = app.clone();
        main.on_window_event(move |e| {
            if let WindowEvent::CloseRequested { .. } = e {
                handle.exit(0);
            }
        });
    }
}

/// At startup: whichever window was shown last.
pub fn show_initial(app: &AppHandle) -> tauri::Result<()> {
    if setting(app, SETTING_ACTIVE) { show_mini(app) } else { show_main(app) }
}

/// Brings the visible window to the front (a second start of the app).
pub fn focus(app: &AppHandle) {
    let mini = app.get_webview_window(LABEL).filter(|w| w.is_visible().unwrap_or(false));
    if let Some(w) = mini.or_else(|| app.get_webview_window("main")) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

// Async on purpose: creating a window from a synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn mini_player_open(app: AppHandle) -> Result<(), String> {
    show_mini(&app).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn mini_player_close(app: AppHandle) -> Result<(), String> {
    show_main(&app).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn mini_player_on_top(app: AppHandle) -> bool {
    setting(&app, SETTING_ON_TOP)
}

#[tauri::command]
pub async fn mini_player_set_on_top(on: bool, app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        w.set_always_on_top(on).map_err(|e| e.to_string())?;
    }
    set_setting(&app, SETTING_ON_TOP, on);
    Ok(())
}

/// Quits BeSide (the mini player's close button).
#[tauri::command]
pub fn app_quit(app: AppHandle) {
    app.exit(0);
}
