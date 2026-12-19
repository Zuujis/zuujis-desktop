//! Settings live in the app's menu (Zuujis > Settings…, ⌘,) in place of the page's own buttons.

use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::{AppHandle, Manager, WebviewWindow};
use url::Url;

use crate::location;

pub const MENU_ID: &str = "settings";
/// The settings window's own name.
pub const LABEL: &str = "settings";

const MEMBERS: &str = "https://zuujis.com/settings";
const GUESTS: &str = "https://zuujis.com/settings/appearance";

/// Hides the page's own Settings buttons: the dock's gear and the account menu's entry.
pub const HIDE_PAGE_BUTTONS: &str = r#"
if (location.hostname === "zuujis.com") {
    addEventListener("DOMContentLoaded", () => {
        for (const link of document.querySelectorAll('.desktop-dock > a[href^="/settings"], .desktop-account-menu a[href="/settings"]')) {
            link.style.display = "none";
        }
    });
}
"#;

/// Shows the page by itself in the settings window, without the desktop, its top bar or the radio
/// around it. That covers every page the window can reach, such as sign-in. A constructed style sheet
/// is allowed by the site's content security policy.
pub const PAGE_ALONE: &str = r#"
if (location.hostname === "zuujis.com" && location.pathname !== "/") {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`
        .desktop > .desktop-bar, .desktop-dock, .desktop-shortcuts,
        .desktop-workspace > :not(#desktop-page), #desktop-page > .desktop-titlebar { display: none !important; }
        #desktop-page {
            position: fixed !important; inset: 0 !important; width: auto !important; height: auto !important;
            max-height: none !important; border: 0 !important; border-radius: 0 !important;
        }
    `);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
}
"#;

/// Whether the hidden gear points at the page for guests.
const GUEST: &str = r#"document.querySelector('.desktop-dock > a[href^="/settings"]')?.getAttribute("href") === "/settings/appearance""#;

/// Brings the desktop up to date without reloading it, so anything playing carries on. The theme is
/// chosen through the desktop's own button and the look is copied from a fresh copy of the page. Only a
/// change of language needs a reload.
const REFRESH: &str = r#"
(async () => {
    const theme = localStorage.getItem("theme");
    if (["light", "dark", "system"].includes(theme)) document.querySelector(`.desktop [data-theme-set="${theme}"]`)?.click();
    const desktop = document.querySelector(".desktop");
    if (!desktop) return location.reload();
    const response = await fetch("/", { credentials: "same-origin" });
    if (!response.ok) return;
    const page = new DOMParser().parseFromString(await response.text(), "text/html");
    if (page.documentElement.lang !== document.documentElement.lang) return location.reload();
    const saved = page.querySelector(".desktop");
    if (!saved) return;
    for (const name of ["data-palette", "data-wallpaper", "data-icons", "data-blurred"]) {
        if (saved.hasAttribute(name)) desktop.setAttribute(name, saved.getAttribute(name));
        else desktop.removeAttribute(name);
    }
    for (const name of ["--desktop-accent", "--desktop-surface-alpha", "--desktop-blur", "--desktop-wall"]) {
        desktop.style.removeProperty(name);
    }
    const look = saved.querySelector("link[data-desktop-look]");
    const old = desktop.querySelector("link[data-desktop-look]");
    if (look && old) old.setAttribute("href", look.getAttribute("href"));
    else if (look) desktop.prepend(document.importNode(look));
    else old?.remove();
})();
"#;

/// The usual Mac menu with Settings… and the widgets' location under About.
pub fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(first)) = menu.items()?.into_iter().next() {
        let settings = MenuItem::with_id(app, MENU_ID, "Settings…", true, Some("CmdOrCtrl+,"))?;
        let separator = PredefinedMenuItem::separator(app)?;
        let location = MenuItem::with_id(
            app,
            location::MENU_ID,
            "Use My Location for Widgets…",
            cfg!(target_os = "macos"),
            None::<&str>,
        )?;
        let desktop = MenuItem::with_id(
            app,
            crate::back::MENU_ID,
            "Show Desktop",
            true,
            Some("CmdOrCtrl+Shift+D"),
        )?;
        let login = crate::shell::login_item(app)?;
        first.insert_items(&[&settings, &desktop, &location, &login, &separator], 2)?;
    }
    Ok(menu)
}

pub fn hub(app: &AppHandle) -> Option<WebviewWindow> {
    app.webview_windows().into_values().find(|window| {
        window.label() != LABEL && window.url().is_ok_and(|url| zuujis_desktop::signin::hub_origin(&url))
    })
}

/// Finds the address of the settings page for whoever is signed in, then passes it to `open`.
pub fn find_address(app: &AppHandle, open: impl Fn(Url) + Send + 'static) -> tauri::Result<()> {
    let Some(hub) = hub(app) else {
        if let Ok(url) = Url::parse(MEMBERS) {
            open(url);
        }
        return Ok(());
    };
    hub.eval_with_callback(GUEST, move |answer| {
        // The page only answers yes or no; it cannot choose the address.
        let address = if answer == "true" {
            GUESTS
        } else {
            MEMBERS
        };
        if let Ok(url) = Url::parse(address) {
            open(url);
        }
    })
}

/// Called when the settings window closes.
pub fn refresh_hub(app: &AppHandle) -> tauri::Result<()> {
    match hub(app) {
        Some(hub) => hub.eval(REFRESH),
        None => Ok(()),
    }
}
