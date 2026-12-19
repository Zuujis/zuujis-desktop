//! The way back to the desktop from a page that fills a window: a button on the other sites' pages and a
//! menu item. The button only asks to go to an address; the page gets no access to the app.

use tauri::{AppHandle, Manager};
use url::Url;
use zuujis_desktop::navigation::HOME;

pub const MENU_ID: &str = "show-desktop";

/// The first window, which the app opens with the desktop in it.
const MAIN: &str = "window-1";

/// The address the button goes to. It is never loaded.
const ASK: &str = "https://zuujis.com/app-show-desktop";

/// Puts the button on a zuujis.com site's page that is a whole window, not on the desktop itself.
pub const SCRIPT: &str = r##"
if (window === window.top && location.protocol === "https:" && location.hostname.endsWith(".zuujis.com")) {
    addEventListener("DOMContentLoaded", () => {
        const link = document.createElement("a");
        link.href = "https://zuujis.com/app-show-desktop";
        link.textContent = "\u2039 Desktop";
        Object.assign(link.style, {
            position: "fixed", left: "12px", bottom: "96px", zIndex: "2147483647", padding: "8px 14px",
            borderRadius: "999px", background: "#1d2440", color: "#fff", border: "1px solid #ffffff40",
            font: "600 13px system-ui, sans-serif", textDecoration: "none", boxShadow: "0 4px 14px #0006",
        });
        document.body.append(link);
    });
}
"##;

pub fn asks(url: &Url) -> bool {
    url.as_str() == ASK
}

pub fn from_focused(app: &AppHandle) {
    let focused = app
        .webview_windows()
        .into_iter()
        .find(|(_, window)| window.is_focused().unwrap_or(false));
    to_desktop(app, focused.as_ref().map_or(MAIN, |(label, _)| label));
}

/// Another window is closed, to show the main one. The main window goes to the desktop. When the main
/// window is gone, the asking window goes to the desktop itself.
pub fn to_desktop(app: &AppHandle, source: &str) {
    let handle = app.clone();
    let source = source.to_owned();
    // Queued: a window cannot be closed or navigated from inside its own navigation callback.
    std::thread::spawn(move || {
        let app = handle.clone();
        let queued = handle.run_on_main_thread(move || {
            if let Err(error) = show(&app, &source) {
                eprintln!("could not show the desktop: {error}");
            }
        });
        if let Err(error) = queued {
            eprintln!("could not show the desktop: {error}");
        }
    });
}

fn show(app: &AppHandle, source: &str) -> tauri::Result<()> {
    let asking = app.get_webview_window(source);
    let main = app.get_webview_window(MAIN);
    let target = match (main, &asking) {
        (Some(main), Some(asking)) if source != MAIN => {
            asking.close()?;
            main
        }
        (Some(main), _) => main,
        (None, Some(asking)) => asking.clone(),
        (None, None) => return Ok(()),
    };
    let on_desktop = target
        .url()
        .is_ok_and(|url| zuujis_desktop::signin::hub_origin(&url));
    if !on_desktop && let Ok(home) = Url::parse(HOME) {
        target.navigate(home)?;
    }
    target.set_focus()
}
