//! Runs the Finder helper (`Contents/Helpers/ZuujisFinder.app`) from the menu bar. Nothing happens
//! until the person signs in here, and pages cannot reach any of this. One thread runs the helper, one
//! command at a time.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Wry};
use zuujis_desktop::filemenu::{Entry, Press, State, press};

use crate::shell;

const HELPER: &str = "Helpers/ZuujisFinder.app/Contents/MacOS/ZuujisFinder";

pub struct Finder {
    presses: Sender<Press>,
    helper: PathBuf,
    /// Signed in with nothing in the sidebar, which quitting ends.
    unused: Arc<AtomicBool>,
}

/// Nothing when the app was built without the helper.
fn helper() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let program = std::env::current_exe().ok()?;
    let helper = program.parent()?.parent()?.join(HELPER);
    helper.is_file().then_some(helper)
}

fn run(helper: &Path, state: &mut State, arguments: &[&str]) -> bool {
    match Command::new(helper).args(arguments).output() {
        Ok(output) => state.read(&output.stdout),
        Err(error) => {
            eprintln!("could not run the Finder helper: {error}");
            state.read(b"")
        }
    }
}

/// Reads the sidebar's lines again, keeping what the last command said went wrong.
fn look(helper: &Path, state: &mut State) {
    let error = state.error.take();
    run(helper, state, &["state"]);
    if error.is_some() {
        state.error = error;
    }
}

fn refresh(helper: &Path, state: &mut State) {
    if !run(helper, state, &["refresh"]) {
        look(helper, state);
        return;
    }
    let repairs = state.repairs();
    for [command, connection] in &repairs {
        run(helper, state, &[command, connection]);
    }
    if !repairs.is_empty() {
        look(helper, state);
    }
}

fn act(helper: &Path, state: &mut State, press: Press) {
    match press {
        Press::SignIn => {
            run(helper, state, &["sign-in"]);
            look(helper, state);
        }
        Press::SignOut => {
            run(helper, state, &["sign-out"]);
            look(helper, state);
        }
        Press::Refresh => refresh(helper, state),
        Press::Line(connection) => {
            let command = if state.has_line(&connection) { "remove" } else { "add" };
            run(helper, state, &[command, &connection]);
            look(helper, state);
        }
        Press::ShowKept => {
            for folder in &state.kept {
                if let Err(error) = open::that_detached(folder) {
                    eprintln!("could not show a folder: {error}");
                }
            }
        }
    }
}

fn submenu(app: &AppHandle, entries: &[Entry]) -> tauri::Result<Submenu<Wry>> {
    let menu = Submenu::new(app, "Files in Finder", true)?;
    for entry in entries {
        match entry {
            Entry::Note(text) => menu.append(&MenuItem::new(app, text, false, None::<&str>)?)?,
            Entry::Button { id, text } => menu.append(&MenuItem::with_id(app, *id, *text, true, None::<&str>)?)?,
            Entry::Tick { id, text, on } => {
                menu.append(&CheckMenuItem::with_id(app, id, text, true, *on, None::<&str>)?)?;
            }
            Entry::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

fn show(app: &AppHandle, entries: Vec<Entry>) {
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        let shown = submenu(&handle, &entries).and_then(|finder| {
            let menu: Menu<Wry> = shell::tray_menu(&handle, Some(&finder))?;
            match handle.tray_by_id(shell::TRAY_ID) {
                Some(tray) => tray.set_menu(Some(menu)),
                None => Ok(()),
            }
        });
        if let Err(error) = shown {
            eprintln!("could not update the menu: {error}");
        }
    });
    if let Err(error) = queued {
        eprintln!("could not update the menu: {error}");
    }
}

/// Runs until the app quits. Does nothing without the helper.
pub fn start(app: &AppHandle) {
    let Some(helper) = helper() else {
        return;
    };
    let (presses, pressed) = channel::<Press>();
    let unused = Arc::new(AtomicBool::new(false));
    app.manage(Finder {
        presses,
        helper: helper.clone(),
        unused: unused.clone(),
    });
    let app = app.clone();
    std::thread::spawn(move || {
        let mut state = State::default();
        show(&app, state.menu(Some("Checking…")));
        run(&helper, &mut state, &["state"]);
        if state.unused() {
            run(&helper, &mut state, &["sign-out"]);
        } else if state.signed_in {
            refresh(&helper, &mut state);
        }
        loop {
            unused.store(state.unused(), Ordering::Relaxed);
            show(&app, state.menu(None));
            let Ok(press) = pressed.recv() else {
                return;
            };
            let busy = match press {
                Press::SignIn => "Waiting for sign-in in your browser…",
                _ => "Working…",
            };
            show(&app, state.menu(Some(busy)));
            act(&helper, &mut state, press);
        }
    });
}

/// Passes a click in the menu to the helper's thread. Other menu items are ignored.
pub fn clicked(app: &AppHandle, id: &str) {
    if let Some(press) = press(id)
        && let Some(finder) = app.try_state::<Finder>()
        && finder.presses.send(press).is_err()
    {
        eprintln!("the Finder menu has stopped");
    }
}

/// Ends a sign-in that was never used.
pub fn stop(app: &AppHandle) {
    if let Some(finder) = app.try_state::<Finder>()
        && finder.unused.load(Ordering::Relaxed)
    {
        run(&finder.helper, &mut State::default(), &["sign-out"]);
    }
}
