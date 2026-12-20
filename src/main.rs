#![forbid(unsafe_code)]

//! zuujis.com in its own window. No Tauri command is registered and no capability is granted,
//! so the pages get no access to the computer.

mod back;
mod browser;
mod finder;
mod handover;
mod location;
mod settings;
mod shell;
mod widgets;

use std::sync::atomic::{AtomicU32, Ordering};

use tauri::webview::{Cookie, DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use url::Url;
use zuujis_desktop::downloads::free_path;
use zuujis_desktop::navigation::{Decision, HOME, decide};
use zuujis_desktop::upload;

/// Stops a page from opening windows without end.
const MOST_WINDOWS: usize = 8;

/// The sites that show a cookie notice. It is not needed in the app, so it starts out dismissed.
const NOTICE_HOSTS: [&str; 3] = ["zuujis.com", "tarot.zuujis.com", "visions.zuujis.com"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // "Open With" on Linux and "Send to" on Windows start the program with the files, and no window.
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(files) = upload::asked_for(&arguments, &std::env::current_dir()?) {
        handover::now(&files);
        return Ok(());
    }
    let home = Url::parse(HOME)?;
    tauri::Builder::default()
        .manage(browser::Browser::new()?)
        .manage(shell::Place::default())
        .menu(settings::menu)
        .on_menu_event(|app, event| {
            finder::clicked(app, &event.id().0);
            if event.id() == shell::OPEN_ID {
                shell::show(app);
            }
            if event.id() == shell::QUIT_ID {
                app.exit(0);
            }
            if event.id() == shell::LOGIN_ID {
                shell::toggle_login(app);
            }
            if event.id() == back::MENU_ID {
                back::from_focused(app);
            }
            if event.id() == settings::MENU_ID
                && let Err(error) = show_settings(app)
            {
                eprintln!("could not open settings: {error}");
            }
            if event.id() == location::MENU_ID
                && let Err(error) = location::ask()
            {
                eprintln!("could not ask for the location: {error:?}");
            }
        })
        .on_window_event(|window, event| {
            match event {
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => shell::moved(window),
                WindowEvent::CloseRequested { api, .. } if shell::close(window) => api.prevent_close(),
                _ => {}
            }
            if window.label() == settings::LABEL && matches!(event, WindowEvent::Destroyed) {
                window
                    .app_handle()
                    .state::<browser::Browser>()
                    .settings_closed();
                if let Err(error) = settings::refresh_hub(window.app_handle()) {
                    eprintln!("could not refresh the desktop: {error}");
                }
            }
        })
        .setup(move |app| {
            // The first window starts blank, so the cookies are in place before a site is asked.
            if let Some(window) = open_window(app.handle(), Kind::Site, Url::parse("about:blank")?)?
            {
                shell::restore(&window)?;
                dismiss_cookie_notices(&window)?;
                window.navigate(home.clone())?;
                shell::watch_start(window, home);
            }
            shell::tray(app.handle())?;
            finder::start(app.handle());
            widgets::start(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())?
        .run(|app, event| match event {
            RunEvent::Exit => {
                shell::save(app);
                widgets::stop(app);
                finder::stop(app);
            }
            // A click on the Dock icon.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => shell::show(app),
            // "Open With" and files dropped on the Dock icon. Only files on this Mac are taken.
            #[cfg(target_os = "macos")]
            RunEvent::Opened { urls } => {
                handover::later(urls.iter().filter_map(|url| url.to_file_path().ok()).collect());
            }
            _ => {}
        });
    Ok(())
}

fn show_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(settings::LABEL) {
        return window.set_focus();
    }
    let handle = app.clone();
    settings::find_address(app, move |url| {
        open_later(handle.clone(), Kind::Settings, url)
    })
}

fn dismiss_cookie_notices(window: &WebviewWindow) -> tauri::Result<()> {
    for host in NOTICE_HOSTS {
        let cookie = Cookie::build(("cookies_ok", "1"))
            .domain(host)
            .path("/")
            .secure(true)
            .http_only(true)
            .build();
        window.set_cookie(cookie)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Kind {
    Site,
    Settings,
}

fn open_window(app: &AppHandle, kind: Kind, url: Url) -> tauri::Result<Option<WebviewWindow>> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if app.webview_windows().len() >= MOST_WINDOWS {
        return Ok(None);
    }
    let (label, title, width, height, script) = match kind {
        Kind::Site => (
            format!("window-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            "Zuujis",
            1280.0,
            800.0,
            settings::HIDE_PAGE_BUTTONS,
        ),
        Kind::Settings => (
            settings::LABEL.to_owned(),
            "Settings",
            920.0,
            660.0,
            settings::PAGE_ALONE,
        ),
    };
    let handle = app.clone();
    let navigation = app.clone();
    let source = label.clone();
    let browser = app.state::<browser::Browser>();
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .title(title)
        .inner_size(width, height)
        // Lets the pages handle files dropped on them.
        .disable_drag_drop_handler()
        .initialization_script(script)
        .initialization_script(widgets::SCRIPT)
        .initialization_script(back::SCRIPT)
        .initialization_script_for_all_frames(browser.panel())
        .on_navigation(move |url| {
            if back::asks(url) {
                back::to_desktop(&navigation, &source);
                return false;
            }
            navigation
                .state::<browser::Browser>()
                .navigate(&navigation, &source, url)
        })
        .on_new_window(move |url, _features| {
            match decide(&url) {
                Decision::Stay if !browser::Browser::reserved(&url) => open_later(handle.clone(), Kind::Site, url),
                Decision::Browser => open_in_browser(&url),
                Decision::Stay | Decision::Block => {}
            }
            NewWindowResponse::Deny
        })
        .on_download(|webview, event| {
            let DownloadEvent::Requested { destination, .. } = event else {
                return true;
            };
            let Ok(folder) = webview.path().download_dir() else {
                return false;
            };
            match free_path(&folder, destination) {
                Some(path) => {
                    *destination = path;
                    true
                }
                None => false,
            }
        })
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let app = window.app_handle().clone();
                app.state::<browser::Browser>()
                    .loaded(window, payload.url());
                if cfg!(debug_assertions) {
                    eprintln!("loaded {}", payload.url().host_str().unwrap_or(""));
                }
            }
        })
        .build()?;
    Ok(Some(window))
}

/// A window cannot be built from inside the web view's own callback, so it is queued.
fn open_later(app: AppHandle, kind: Kind, url: Url) {
    std::thread::spawn(move || {
        let handle = app.clone();
        let queued = app.run_on_main_thread(move || {
            if let Err(error) = open_window(&handle, kind, url) {
                eprintln!("could not open a window: {error}");
            }
        });
        if let Err(error) = queued {
            eprintln!("could not open a window: {error}");
        }
    });
}

fn open_in_browser(url: &Url) {
    if let Err(error) = open::that_detached(url.as_str()) {
        eprintln!("could not open the browser: {error}");
    }
}
