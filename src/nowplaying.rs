//! What the Radio and Player widgets show, and what their buttons may ask. Everything here comes from a
//! page or from a file, so it is checked and cut down before it is used.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Map, Value, json};

/// The apps that have a widget.
pub const APPS: [&str; 2] = ["radio", "player"];

/// The longest title or subtitle kept, in characters.
const MOST_TEXT: usize = 200;
/// The longest answer read from a page.
const MOST_ANSWER: usize = 8 * 1024;
/// A button press older than this is forgotten.
const COMMAND_LIFE: Duration = Duration::from_secs(10);

/// What one app is playing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub subtitle: String,
    pub playing: bool,
}

/// By app name. An app with nothing to show is left out.
pub type Playing = BTreeMap<&'static str, Track>;

/// A widget button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    pub app: &'static str,
    pub action: &'static str,
}

fn text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(MOST_TEXT)
        .collect()
}

/// Reads a page's answer. Anything unexpected is left out.
pub fn read(answer: &str) -> Playing {
    let mut playing = Playing::new();
    if answer.len() > MOST_ANSWER {
        return playing;
    }
    let Ok(Value::Object(mut apps)) = serde_json::from_str(answer) else {
        return playing;
    };
    for app in APPS {
        let Some(Value::Object(state)) = apps.remove(app) else {
            continue;
        };
        let title = text(state.get("title"));
        if title.is_empty() {
            continue;
        }
        let flag = |name: &str| state.get(name).and_then(Value::as_bool) == Some(true);
        let track = Track {
            title,
            subtitle: text(state.get("subtitle")),
            playing: flag("playing") || flag("loading"),
        };
        playing.insert(app, track);
    }
    playing
}

/// The file the widgets read. `at` is in seconds since 1970, so they can tell the app has gone.
pub fn file(playing: &Playing, at: u64) -> String {
    let mut all = Map::new();
    all.insert("at".to_owned(), at.into());
    for (app, track) in playing {
        let entry = json!({
            "title": track.title,
            "subtitle": track.subtitle,
            "playing": track.playing,
        });
        all.insert((*app).to_owned(), entry);
    }
    Value::Object(all).to_string()
}

/// Reads a button press written by a widget, `now` in seconds since 1970.
pub fn command(written: &str, now: u64) -> Option<Command> {
    let value: Value = serde_json::from_str(written).ok()?;
    let at = value.get("at")?.as_u64()?;
    if now.abs_diff(at) > COMMAND_LIFE.as_secs() {
        return None;
    }
    let name = value.get("app")?.as_str()?;
    let app = APPS.into_iter().find(|app| *app == name)?;
    let asked = value.get("action")?.as_str()?;
    let action = ["toggle", "next", "prev"]
        .into_iter()
        .find(|action| *action == asked)?;
    Some(Command { app, action })
}
