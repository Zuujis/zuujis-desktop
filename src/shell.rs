//! What the app does around the pages: it stays in the menu bar when its window is closed, opens where
//! it was, can open at login and says when there is no network.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewWindow, Window};
use url::Url;
use zuujis_desktop::login;
use zuujis_desktop::placement::{Area, Placement};
use zuujis_desktop::reach;

use crate::settings;

pub const LOGIN_ID: &str = "open-at-login";
pub const OPEN_ID: &str = "tray-open";
pub const QUIT_ID: &str = "tray-quit";
/// The menu bar icon's own name.
pub const TRAY_ID: &str = "main";

/// Shown in the first, still blank window when the hub cannot be reached.
const OFFLINE: &str = r#"
if (location.href === "about:blank" && document.body) {
    document.body.style.cssText = "margin:0;height:100vh;display:grid;place-content:center;text-align:center;font:16px system-ui;color-scheme:light dark";
    document.body.textContent = "Can't reach Zuujis. Check your connection; this will keep trying.";
}
"#;

/// The window's last place, written to disk when the window is put away or the app quits.
#[derive(Default)]
pub struct Place(Mutex<Option<Placement>>);

fn place_file(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join("window.json"))
}

fn screens(window: &WebviewWindow) -> Vec<Area> {
    let Ok(monitors) = window.available_monitors() else {
        return Vec::new();
    };
    monitors
        .iter()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let position = monitor.position().to_logical::<f64>(scale);
            let size = monitor.size().to_logical::<f64>(scale);
            Area {
                x: position.x,
                y: position.y,
                width: size.width,
                height: size.height,
            }
        })
        .collect()
}

/// Puts a new window where the last one was, if that is still on a screen.
pub fn restore(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle();
    let Some(saved) = place_file(app).and_then(|file| Placement::load(&file)) else {
        return Ok(());
    };
    if !saved.fits(&screens(window)) {
        return Ok(());
    }
    window.set_size(LogicalSize::new(saved.area.width, saved.area.height))?;
    window.set_position(LogicalPosition::new(saved.area.x, saved.area.y))?;
    if saved.maximized {
        window.maximize()?;
    }
    if let Ok(mut place) = app.state::<Place>().0.lock() {
        *place = Some(saved);
    }
    Ok(())
}

fn measure(window: &Window, previous: Option<Placement>) -> tauri::Result<Option<Placement>> {
    if window.is_fullscreen()? || window.is_minimized()? {
        return Ok(previous);
    }
    // A maximized window keeps the size it goes back to.
    if window.is_maximized()?
        && let Some(previous) = previous
    {
        return Ok(Some(Placement {
            maximized: true,
            ..previous
        }));
    }
    let scale = window.scale_factor()?;
    let position = window.outer_position()?.to_logical::<f64>(scale);
    let size = window.inner_size()?.to_logical::<f64>(scale);
    Ok(Some(Placement {
        area: Area {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        },
        maximized: window.is_maximized()?,
    }))
}

/// Notes where a site window is after it moved or changed size.
pub fn moved(window: &Window) {
    if window.label() == settings::LABEL {
        return;
    }
    let state = window.state::<Place>();
    let Ok(mut place) = state.0.lock() else {
        return;
    };
    if let Ok(measured) = measure(window, *place) {
        *place = measured;
    }
}

pub fn save(app: &AppHandle) {
    let Ok(place) = app.state::<Place>().0.lock().map(|place| *place) else {
        return;
    };
    if let (Some(place), Some(file)) = (place, place_file(app))
        && let Err(error) = place.save(&file)
    {
        eprintln!("could not remember the window: {error}");
    }
}

fn sites(app: &AppHandle) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_values()
        .filter(|window| window.label() != settings::LABEL)
        .collect()
}

/// Closing the last site window only hides it, so that what is playing carries on and the widgets keep
/// working. Returns whether the close was taken over.
pub fn close(window: &Window) -> bool {
    let app = window.app_handle();
    if window.label() == settings::LABEL || sites(app).len() > 1 {
        return false;
    }
    save(app);
    // Hiding a full screen window leaves an empty screen behind, so the first close leaves full screen.
    let result = match window.is_fullscreen() {
        Ok(true) => window.set_fullscreen(false),
        _ => window.hide(),
    };
    if let Err(error) = result {
        eprintln!("could not hide the window: {error}");
    }
    true
}

/// Brings back the windows that were hidden or minimized.
pub fn show(app: &AppHandle) {
    for window in sites(app) {
        let shown = window
            .show()
            .and_then(|()| window.unminimize())
            .and_then(|()| window.set_focus());
        if let Err(error) = shown {
            eprintln!("could not show the window: {error}");
        }
    }
}

/// The menu bar icon's menu, with the Finder folder's part when there is one.
pub fn tray_menu(app: &AppHandle, finder: Option<&Submenu<tauri::Wry>>) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(app, OPEN_ID, "Open Zuujis", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT_ID, "Quit Zuujis", true, None::<&str>)?;
    let mut items: Vec<&dyn IsMenuItem<tauri::Wry>> = vec![&open];
    if let Some(finder) = finder {
        items.push(finder);
    }
    items.push(&quit);
    Menu::with_items(app, &items)
}

pub fn tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = tray_menu(app, None)?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID).tooltip("Zuujis").menu(&menu);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// The home folder and the app bundle, which open at login needs.
fn login_paths(app: &AppHandle) -> Option<(PathBuf, PathBuf)> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let program = std::env::current_exe().ok()?;
    let bundle = login::bundle_of(&program)?.to_owned();
    Some((app.path().home_dir().ok()?, bundle))
}

/// The menu item, ticked when it is on. It is greyed out when the app is not run from a bundle.
pub fn login_item(app: &AppHandle) -> tauri::Result<CheckMenuItem<tauri::Wry>> {
    let paths = login_paths(app);
    let on = paths
        .as_ref()
        .is_some_and(|(home, _)| login::agent_file(home).exists());
    CheckMenuItem::with_id(app, LOGIN_ID, "Open at Login", paths.is_some(), on, None::<&str>)
}

/// The menu has already flipped the tick, so the file says what it was before.
pub fn toggle_login(app: &AppHandle) {
    let Some((home, bundle)) = login_paths(app) else {
        return;
    };
    let on = !login::agent_file(&home).exists();
    if let Err(error) = login::set(&home, &bundle, on) {
        eprintln!("could not change open at login: {error}");
    }
}

/// Says so while there is no network at start, and loads the hub once there is.
pub fn watch_start(window: WebviewWindow, home: Url) {
    std::thread::spawn(move || {
        if reach::reachable(reach::HUB) {
            return;
        }
        while !reach::reachable(reach::HUB) {
            if window.eval(OFFLINE).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
        if let Err(error) = window.navigate(home) {
            eprintln!("could not open the hub: {error}");
        }
    });
}
