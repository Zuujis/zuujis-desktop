//! Coordinates trusted browser clicks across all windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, WebviewWindow};
use url::Url;
use zuujis_desktop::navigation::{Decision, decide};
use zuujis_desktop::signin::{self, Action, Attempt, hub_origin};

use crate::settings;

#[derive(Default)]
struct Openings {
    last: Option<Instant>,
    active: Option<Arc<AtomicBool>>,
    settings_finish_target: Option<String>,
}

pub struct Browser {
    nonce: String,
    openings: Mutex<Openings>,
    listener_slot: Mutex<()>,
}

impl Browser {
    pub fn new() -> std::io::Result<Self> {
        Ok(Self {
            nonce: signin::token()?,
            openings: Mutex::default(),
            listener_slot: Mutex::default(),
        })
    }

    pub fn panel(&self) -> String {
        include_str!("panel.js").replace("__NONCE__", &self.nonce)
    }

    pub fn reserved(url: &Url) -> bool {
        url.origin().ascii_serialization() == "https://zuujis.com" && url.path().starts_with("/app-shell/")
    }

    pub fn navigate(&self, app: &AppHandle, source: &str, url: &Url) -> bool {
        if !Self::reserved(url) {
            let decision = decide(url);
            if decision == Decision::Browser {
                crate::open_in_browser(url);
            }
            return decision == Decision::Stay;
        }
        if let Some(action) = signin::panel_action(url, &self.nonce) {
            match action {
                Action::SignIn => self.sign_in(app.clone(), source.to_owned()),
                Action::Open(address) => self.open(address),
            }
        }
        false
    }

    fn click(&self) -> Option<std::sync::MutexGuard<'_, Openings>> {
        let mut openings = self.openings.lock().ok()?;
        let now = Instant::now();
        if openings
            .last
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(3))
        {
            return None;
        }
        openings.last = Some(now);
        Some(openings)
    }

    fn open(&self, address: &str) {
        if self.click().is_some() && open::that_detached(address).is_err() {
            eprintln!("could not open the browser");
        }
    }

    // Closing Settings refreshes the hub. Wait until the finish POST has landed.
    pub fn loaded(&self, window: WebviewWindow, url: &Url) {
        if !hub_origin(url) || !matches!(url.path(), "/dashboard" | "/" | "/app-sign-in/finish") {
            return;
        }
        let Ok(mut openings) = self.openings.lock() else {
            return;
        };
        if openings.settings_finish_target.as_deref() != Some(window.label()) {
            return;
        }
        openings.settings_finish_target = None;
        drop(openings);
        let app = window.app_handle().clone();
        if window.label() != settings::LABEL {
            if let Some(settings) = app.get_webview_window(settings::LABEL) {
                let _ = settings.close();
            }
        } else if url.path() != "/app-sign-in/finish" {
            // Settings received the session itself. Open a desktop before closing the last hub window.
            std::thread::spawn(move || {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let home = Url::parse(zuujis_desktop::navigation::HOME).expect("hub address");
                    if let Ok(Some(hub)) = crate::open_window(&handle, crate::Kind::Site, home) {
                        let _ = hub.set_focus();
                        let _ = window.close();
                    }
                });
            });
        }
    }

    pub fn settings_closed(&self) {
        if let Ok(mut openings) = self.openings.lock() {
            openings.settings_finish_target = None;
        }
    }

    fn sign_in(&self, app: AppHandle, source: String) {
        let Some(mut openings) = self.click() else {
            return;
        };
        openings.settings_finish_target = None;
        let cancelled = Arc::new(AtomicBool::new(false));
        if let Some(previous) = openings.active.replace(cancelled.clone()) {
            previous.store(true, Ordering::Release);
        }
        std::thread::spawn(move || {
            if run_attempt(app, source, cancelled).is_err() {
                eprintln!("could not finish browser sign-in");
            }
        });
    }
}

fn run_attempt(app: AppHandle, source: String, cancelled: Arc<AtomicBool>) -> std::io::Result<()> {
    let browser = app.state::<Browser>();
    let slot = browser
        .listener_slot
        .lock()
        .map_err(|_| std::io::Error::other("listener lock"))?;
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    let attempt = Attempt::bind()?;
    open::that_detached(attempt.address().as_str())?;
    let script = attempt.wait(&cancelled)?;
    drop(slot);
    if let Some(script) = script {
        let handle = app.clone();
        app.run_on_main_thread(move || {
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let requester = handle.get_webview_window(&source);
            let target = settings::hub(&handle).or_else(|| requester.clone());
            if let Some(window) = target
                && window.url().is_ok_and(|url| hub_origin(&url))
            {
                if source == settings::LABEL
                    && requester.is_some()
                    && let Ok(mut openings) = handle.state::<Browser>().openings.lock()
                {
                    openings.settings_finish_target = Some(window.label().to_owned());
                }
                if window.eval(script).is_ok() {
                    // The window may have been closed while the person was in their browser.
                    let _ = window.show();
                    let _ = window.set_focus();
                } else {
                    handle.state::<Browser>().settings_closed();
                }
            }
        })
        .map_err(std::io::Error::other)?;
    }
    Ok(())
}
