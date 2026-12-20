//! Files handed to the app by the system: shows the system's dialogs and uploads with the app's own
//! sign-in, kept apart from the command line's.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;

use serde_json::{Value, json};
use zuujis_api::client::Native;
use zuujis_api::signin::ClientId;
use zuujis_cli::{Session, World, config_dir, run, system_store};
use zuujis_desktop::upload::{Ask, Question, System, dialog, picked, upload};

/// One set of questions at a time, however many times files are handed over.
static ONE: Mutex<()> = Mutex::new(());

struct Dialogs;

impl Dialogs {
    /// The dialog's answer, or nothing when it was closed or could not be shown.
    fn show(question: Question, text: &str, options: &[String]) -> Option<String> {
        let system = if cfg!(target_os = "macos") {
            System::Mac
        } else if cfg!(windows) {
            System::Windows
        } else {
            System::Linux
        };
        let output = dialog(system, question, text, options).stdin(Stdio::null()).output();
        match output {
            Ok(output) if output.status.success() => Some(String::from_utf8_lossy(&output.stdout).into_owned()),
            Ok(_) => None,
            Err(error) => {
                eprintln!("could not show a dialog: {error}");
                None
            }
        }
    }
}

impl Ask for Dialogs {
    fn choose(&self, text: &str, options: &[String]) -> Option<usize> {
        picked(&Self::show(Question::Choose, text, options)?, options.len())
    }

    fn confirm(&self, text: &str) -> bool {
        Self::show(Question::Confirm, text, &[]).is_some()
    }

    fn tell(&self, text: &str) {
        let _ = Self::show(Question::Tell, text, &[]);
    }
}

fn session() -> Option<Session<Native>> {
    let dir = config_dir()?.join("desktop");
    let store = system_store("com.zuujis.desktop.upload", &dir);
    Session::new(Native::default(), store, dir, ClientId::ZuujisDesktop).ok()
}

/// Asks and uploads, returning when done.
pub fn now(files: &[PathBuf]) {
    let _one = ONE.lock();
    let Some(session) = session() else {
        Dialogs.tell("Zuujis could not open its settings folder.");
        return;
    };
    let command = |arguments: &[&str]| {
        let mut words: Vec<String> = vec!["--json".to_owned()];
        words.extend(arguments.iter().map(|word| (*word).to_owned()));
        let world = World {
            open: &|address| open::that_detached(address).is_ok(),
            pause: &std::thread::sleep,
        };
        let (status, text, _) = run(&session, &words, &world);
        (status, serde_json::from_str::<Value>(&text).unwrap_or_else(|_| json!({})))
    };
    upload(files, &Dialogs, &command);
}

/// The same on a thread of its own, so the app stays usable.
#[cfg(target_os = "macos")]
pub fn later(files: Vec<PathBuf>) {
    std::thread::spawn(move || now(&files));
}
