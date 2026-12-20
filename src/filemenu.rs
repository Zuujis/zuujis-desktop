//! What the "Files in Finder" menu shows and does, from what the helper (`finder/Host`) last said.
//! No windows or processes here, so it can be tested.

use serde_json::Value;

/// Longest storage name shown in the menu.
const LONGEST: usize = 60;

pub const SIGN_IN: &str = "finder:sign-in";
pub const SIGN_OUT: &str = "finder:sign-out";
pub const REFRESH: &str = "finder:refresh";
pub const KEPT: &str = "finder:kept";
const LINE: &str = "finder:line:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub connection: String,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Default, Clone)]
pub struct State {
    pub signed_in: bool,
    pub storage: Vec<Storage>,
    pub lines: Vec<Line>,
    /// Folders holding files that were never uploaded.
    pub kept: Vec<String>,
    /// The helper's short code for what went wrong last.
    pub error: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Entry {
    Note(String),
    Button { id: &'static str, text: &'static str },
    Tick { id: String, text: String, on: bool },
    Separator,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Press {
    SignIn,
    SignOut,
    Refresh,
    ShowKept,
    Line(String),
}

pub fn press(id: &str) -> Option<Press> {
    match id {
        SIGN_IN => Some(Press::SignIn),
        SIGN_OUT => Some(Press::SignOut),
        REFRESH => Some(Press::Refresh),
        KEPT => Some(Press::ShowKept),
        _ => id.strip_prefix(LINE).map(|connection| Press::Line(connection.to_owned())),
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

fn list<T>(value: &Value, key: &str, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    Some(value.get(key)?.as_array()?.iter().filter_map(read).collect())
}

impl State {
    /// Takes in one answer of the helper. What the answer leaves out stays as it was, except that
    /// signing out empties the lists. Kept folders add up, so none is forgotten.
    pub fn read(&mut self, answer: &[u8]) -> bool {
        let Ok(answer) = serde_json::from_slice::<Value>(answer) else {
            self.error = Some("unavailable".to_owned());
            return false;
        };
        let ok = answer.get("ok").and_then(Value::as_bool).unwrap_or(false);
        self.error = text(&answer, "error");
        if let Some(signed_in) = answer.get("signedIn").and_then(Value::as_bool) {
            self.signed_in = signed_in;
            if !signed_in {
                self.storage.clear();
                self.lines.clear();
            }
        }
        let storage = list(&answer, "connections", |one| {
            Some(Storage {
                id: text(one, "id")?,
                name: text(one, "name")?,
            })
        });
        if let Some(storage) = storage {
            self.storage = storage;
        }
        let lines = list(&answer, "domains", |one| {
            Some(Line {
                connection: text(one, "connection")?,
                name: text(one, "name")?,
                enabled: one.get("enabled")?.as_bool()?,
            })
        });
        // Signing out reports no lines at all, which the lines above already say.
        if let Some(lines) = lines {
            self.lines = lines;
        }
        for folder in list(&answer, "preserved", |one| one.as_str().map(str::to_owned)).unwrap_or_default() {
            if !self.kept.contains(&folder) {
                self.kept.push(folder);
            }
        }
        ok
    }

    pub fn has_line(&self, connection: &str) -> bool {
        self.lines.iter().any(|line| line.connection == connection)
    }

    /// Signed in with nothing in the sidebar. The sign-in only moves to the keychain with the first
    /// line, so it is ended rather than left behind when the app quits or starts.
    pub fn unused(&self) -> bool {
        self.signed_in && self.lines.is_empty()
    }

    /// The helper commands that bring the sidebar in line with a fresh list of storage.
    pub fn repairs(&self) -> Vec<[String; 2]> {
        if !self.signed_in {
            return Vec::new();
        }
        self.lines
            .iter()
            .filter_map(|line| match self.storage.iter().find(|one| one.id == line.connection) {
                None => Some(["remove".to_owned(), line.connection.clone()]),
                Some(one) if one.name != line.name => Some(["add".to_owned(), one.id.clone()]),
                Some(_) => None,
            })
            .collect()
    }

    /// The menu, or what it says while the helper is at work.
    pub fn menu(&self, busy: Option<&str>) -> Vec<Entry> {
        if let Some(busy) = busy {
            return vec![Entry::Note(busy.to_owned())];
        }
        let mut entries = Vec::new();
        if self.signed_in {
            if self.storage.is_empty() {
                entries.push(Entry::Note("No storage yet. Add some on zuujis.com.".to_owned()));
            } else {
                entries.push(Entry::Note("Show in Finder:".to_owned()));
                entries.extend(self.storage.iter().map(|one| Entry::Tick {
                    id: format!("{LINE}{}", one.id),
                    text: label(&one.name),
                    on: self.has_line(&one.id),
                }));
            }
            if self.lines.iter().any(|line| !line.enabled) {
                entries.push(Entry::Note("Click Enable in Finder to finish.".to_owned()));
            }
            entries.push(Entry::Separator);
            entries.push(Entry::Button {
                id: REFRESH,
                text: "Refresh List",
            });
            entries.push(Entry::Button {
                id: SIGN_OUT,
                text: "Sign Out",
            });
        } else {
            entries.push(Entry::Button {
                id: SIGN_IN,
                text: "Sign In…",
            });
        }
        if let Some(error) = &self.error {
            entries.push(Entry::Note(explain(error).to_owned()));
        }
        if !self.kept.is_empty() {
            entries.push(Entry::Separator);
            entries.push(Entry::Button {
                id: KEPT,
                text: "Show Files That Were Not Uploaded",
            });
        }
        entries
    }
}

/// A name from the server, fit for a menu: one short line, with `&` not read as a shortcut mark.
fn label(name: &str) -> String {
    let mut clean: String = name.chars().filter(|c| !c.is_control()).take(LONGEST).collect();
    if name.chars().count() > LONGEST {
        clean.push('…');
    }
    clean.replace('&', "&&")
}

fn explain(error: &str) -> &'static str {
    match error {
        "cancelled" => "Sign-in was canceled.",
        "unauthorized" => "Sign in again: sign out, then sign in.",
        "busy" => "Still busy. Try again in a moment.",
        "not_found" => "That storage is gone. Refresh the list.",
        _ => "That did not work. Try again.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNED_IN: &[u8] = br#"{"ok":true,"signedIn":true,"preserved":[],
        "connections":[{"id":"a","name":"Photos & more","can":{},"folders":null},{"id":"b","name":"Work"}]}"#;

    fn ticks(state: &State) -> Vec<(String, bool)> {
        state
            .menu(None)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Tick { text, on, .. } => Some((text, on)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn signing_in_lists_storage_with_nothing_ticked() {
        let mut state = State::default();
        assert!(matches!(state.menu(None)[..], [Entry::Button { id: SIGN_IN, .. }]));
        assert!(state.read(SIGNED_IN));
        assert!(state.unused());
        assert_eq!(ticks(&state), [("Photos && more".to_owned(), false), ("Work".to_owned(), false)]);
    }

    #[test]
    fn lines_are_ticked_and_repaired() {
        let mut state = State::default();
        state.read(SIGNED_IN);
        state.read(
            br#"{"ok":true,"signedIn":true,"preserved":[],"domains":[
                {"connection":"a","name":"Old name","enabled":false},{"connection":"gone","name":"x","enabled":true}]}"#,
        );
        assert!(!state.unused());
        assert!(ticks(&state)[0].1);
        assert!(state.menu(None).contains(&Entry::Note("Click Enable in Finder to finish.".to_owned())));
        assert_eq!(state.repairs(), [["add".to_owned(), "a".to_owned()], ["remove".to_owned(), "gone".to_owned()]]);
    }

    #[test]
    fn signing_out_keeps_the_folders_to_show() {
        let mut state = State::default();
        state.read(SIGNED_IN);
        state.read(br#"{"ok":true,"signedIn":false,"preserved":["/kept"]}"#);
        state.read(br#"{"ok":true,"signedIn":false,"preserved":["/kept"]}"#);
        assert_eq!(state.kept, ["/kept"]);
        assert!(state.storage.is_empty());
        assert!(state.menu(None).iter().any(|entry| matches!(entry, Entry::Button { id: KEPT, .. })));
    }

    #[test]
    fn errors_and_nonsense_are_explained() {
        let mut state = State::default();
        assert!(!state.read(br#"{"ok":false,"error":"cancelled","preserved":[]}"#));
        assert!(state.menu(None).contains(&Entry::Note("Sign-in was canceled.".to_owned())));
        assert!(!state.read(b"crash"));
        assert!(state.menu(None).contains(&Entry::Note("That did not work. Try again.".to_owned())));
    }

    #[test]
    fn menu_ids_and_long_names() {
        assert_eq!(press("finder:line:a:b"), Some(Press::Line("a:b".to_owned())));
        assert_eq!(press(SIGN_OUT), Some(Press::SignOut));
        assert_eq!(press("tray-quit"), None);
        assert_eq!(label(&"é".repeat(80)).chars().count(), LONGEST + 1);
        assert_eq!(label("a\nb"), "ab");
        assert_eq!(State::default().menu(Some("Working…")), [Entry::Note("Working…".to_owned())]);
    }
}
