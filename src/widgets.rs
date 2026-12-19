//! Keeps the Radio and Player widgets up to date. They share a folder with the app (a macOS app group,
//! which needs a team signature): the app writes what is playing, a widget button writes what it wants.
//! The app asks the desktop page for both; pages still cannot call the app. When what is playing changes,
//! a small helper app (`helpers/redraw.swift`) has macOS redraw the widgets.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Manager, WebviewWindow};
use zuujis_desktop::nowplaying::{self, APPS, Command, Playing};

use crate::settings;

/// Listens to the desktop's media bars; added to every site window.
pub const SCRIPT: &str = include_str!("media.js");

const READ: &str = "window.zuujisApp ? window.zuujisApp.read() : null";
const TICK: Duration = Duration::from_secs(1);
/// How often the file is rewritten when nothing changes, to show the app is still here.
const ALIVE: Duration = Duration::from_secs(60);

/// What each hub window last said, by its label.
type Heard = Arc<Mutex<BTreeMap<String, Playing>>>;

struct Shared {
    /// The app group's name.
    group: String,
    /// The app group's folder.
    folder: PathBuf,
}

impl Shared {
    /// Nothing when the app was built without a team, as the widgets then have nowhere to read from.
    fn find(app: &AppHandle) -> Option<Self> {
        let resources = app.path().resource_dir().ok()?;
        let group = std::fs::read_to_string(resources.join("app-group")).ok()?;
        let group = group.trim().to_owned();
        let folder = group_folder(&group)?;
        std::fs::create_dir_all(&folder).ok()?;
        Some(Self { group, folder })
    }

    fn write(&self, playing: &Playing) {
        let part = self.folder.join("playing.json.part");
        let written = std::fs::write(&part, nowplaying::file(playing, now()))
            .and_then(|()| std::fs::rename(&part, self.folder.join("playing.json")));
        if let Err(error) = written {
            eprintln!("could not tell the widgets what is playing: {error}");
        }
    }

    fn pressed(&self) -> Option<Command> {
        take(&self.folder.join("command.json")).and_then(|text| nowplaying::command(&text, now()))
    }
}

#[cfg(target_os = "macos")]
fn group_folder(group: &str) -> Option<PathBuf> {
    use objc2_foundation::{NSFileManager, NSString};

    // macOS lets the app into the folder only once the app has asked for it this way.
    let folder = NSFileManager::defaultManager()
        .containerURLForSecurityApplicationGroupIdentifier(&NSString::from_str(group))?
        .path()?;
    Some(PathBuf::from(folder.to_string()))
}

// Only a Mac has these widgets.
#[cfg(not(target_os = "macos"))]
fn group_folder(_group: &str) -> Option<PathBuf> {
    None
}

/// The helper quits when the app does; without it the widgets only redraw on their own timeline.
#[cfg(target_os = "macos")]
fn start_redraw(group: &str) {
    use objc2_foundation::NSBundle;

    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    // Opened through macOS, as a new app of its own: a plain child process is not known to be allowed.
    let opened = std::process::Command::new("/usr/bin/open")
        .args(["-n", "-g"])
        .arg(format!("{bundle}/Contents/Helpers/ZuujisRedraw.app"))
        .arg("--args")
        .arg(group)
        .arg(std::process::id().to_string())
        .status();
    if !opened.is_ok_and(|status| status.success()) {
        eprintln!("could not start the helper that redraws the widgets");
    }
}

#[cfg(not(target_os = "macos"))]
fn start_redraw(_group: &str) {}

fn take(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    std::fs::remove_file(path).ok()?;
    Some(text)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn hubs(app: &AppHandle) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_values()
        .filter(|window| {
            window.label() != settings::LABEL
                && window
                    .url()
                    .is_ok_and(|url| zuujis_desktop::signin::hub_origin(&url))
        })
        .collect()
}

/// For each app, the window that is playing it, else the first that has it.
fn choose(heard: &BTreeMap<String, Playing>) -> (Playing, BTreeMap<&'static str, String>) {
    let mut playing = Playing::new();
    let mut windows = BTreeMap::new();
    for app in APPS {
        let found = heard
            .iter()
            .filter_map(|(label, all)| Some((label, all.get(app)?)))
            .min_by_key(|(_, track)| !track.playing);
        if let Some((label, track)) = found {
            playing.insert(app, track.clone());
            windows.insert(app, label.clone());
        }
    }
    (playing, windows)
}

/// Asks every hub window what it is playing; the answers arrive in `heard` shortly after.
fn ask(app: &AppHandle, heard: &Heard) {
    let windows = hubs(app);
    if let Ok(mut heard) = heard.lock() {
        heard.retain(|label, _| windows.iter().any(|window| window.label() == label));
    }
    for window in windows {
        let heard = heard.clone();
        let label = window.label().to_owned();
        let asked = window.eval_with_callback(READ, move |answer| {
            if let Ok(mut heard) = heard.lock() {
                heard.insert(label.clone(), nowplaying::read(&answer));
            }
        });
        if let Err(error) = asked {
            eprintln!("could not ask what is playing: {error}");
        }
    }
}

fn press(app: &AppHandle, label: &str, command: Command) {
    // Both words come from fixed lists, so they are safe to put in a script.
    let script = format!(
        "window.zuujisApp?.command(\"{}\", \"{}\")",
        command.app, command.action
    );
    if let Some(window) = app.get_webview_window(label)
        && let Err(error) = window.eval(script)
    {
        eprintln!("could not pass on the widget's button: {error}");
    }
}

/// Runs until the app quits.
pub fn start(app: AppHandle) {
    let Some(shared) = Shared::find(&app) else {
        return;
    };
    std::thread::spawn(move || {
        start_redraw(&shared.group);
        let heard = Heard::default();
        let mut shown: Option<Playing> = None;
        let mut written = Instant::now();
        loop {
            std::thread::sleep(TICK);
            ask(&app, &heard);
            let Ok((playing, windows)) = heard.lock().map(|heard| choose(&heard)) else {
                return;
            };
            if let Some(command) = shared.pressed()
                && let Some(label) = windows.get(command.app)
            {
                press(&app, label, command);
            }
            let changed = shown.as_ref() != Some(&playing);
            if changed || written.elapsed() >= ALIVE {
                shared.write(&playing);
                written = Instant::now();
            }
            if changed {
                shown = Some(playing);
            }
        }
    });
}

/// Nothing plays once the app has quit.
pub fn stop(app: &AppHandle) {
    if let Some(shared) = Shared::find(app) {
        shared.write(&Playing::new());
    }
}
