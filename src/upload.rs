//! Uploading files handed over by the file manager ("Open With", a drop on the Dock icon, "Send to").
//! Nothing is sent until the person has picked the destination and confirmed it, and nothing in
//! storage is replaced. Only the system can start this; no page can.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The most files taken at once.
const MOST_FILES: usize = 100;
/// The most names written out in a question.
const NAMED: usize = 10;

/// The questions put to the person.
pub trait Ask {
    /// The chosen option's number, or nothing when the person backs out.
    fn choose(&self, text: &str, options: &[String]) -> Option<usize>;
    fn confirm(&self, text: &str) -> bool;
    fn tell(&self, text: &str);
}

/// Runs a `zuujis` command with `--json` and gives the exit status and the answer.
pub type Run<'a> = dyn Fn(&[&str]) -> (u8, Value) + 'a;

/// Text safe to show: no control characters or direction marks.
fn shown(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(200)
        .collect()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

fn done(answer: (u8, Value)) -> Result<Value, String> {
    let (status, value) = answer;
    if status == 0 {
        return Ok(value);
    }
    Err(shown(text(&value["error"], "message")))
}

fn names(files: &[PathBuf]) -> String {
    let mut lines: Vec<String> = files
        .iter()
        .take(NAMED)
        .map(|file| shown(&file.file_name().unwrap_or_default().to_string_lossy()))
        .collect();
    if files.len() > NAMED {
        lines.push(format!("and {} more", files.len() - NAMED));
    }
    lines.join("\n")
}

/// Signs in first when this sign-in cannot write yet. `false` when the person says no.
fn signed_in(ask: &dyn Ask, run: &Run) -> Result<bool, String> {
    let status = done(run(&["status"]))?;
    let can_write = status["scopes"]
        .as_array()
        .is_some_and(|scopes| scopes.iter().any(|scope| scope == "storage:write"));
    if can_write {
        return Ok(true);
    }
    if !ask.confirm("To upload, Zuujis signs you in in your browser and asks to add and change your files.") {
        return Ok(false);
    }
    done(run(&["signin", "--write", "storage"]))?;
    Ok(true)
}

/// The storage and folder the person picks, as `id:folder/` and as words.
fn destination(ask: &dyn Ask, run: &Run) -> Result<Option<(String, String)>, String> {
    let listed = done(run(&["files", "list"]))?;
    let connections: Vec<&Value> = listed["connections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|one| one["can"]["write"] == true)
        .collect();
    if connections.is_empty() {
        return Err("You have no storage this sign-in can add files to.".to_owned());
    }
    let labels: Vec<String> = connections.iter().map(|one| shown(text(one, "name"))).collect();
    let Some(connection) = ask.choose("Which storage?", &labels).and_then(|at| connections.get(at)) else {
        return Ok(None);
    };
    let id = text(connection, "id");
    // A sign-in limited to some folders starts from those.
    let limits: Vec<&str> = connection["folders"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut folder = String::new();
    if !limits.is_empty() {
        let shown_limits: Vec<String> = limits.iter().map(|folder| shown(folder)).collect();
        match ask.choose("Which folder?", &shown_limits).and_then(|at| limits.get(at)) {
            Some(chosen) => folder = (*chosen).to_owned(),
            None => return Ok(None),
        }
    }
    loop {
        let listed = done(run(&["files", "list", "--", &format!("{id}:{folder}")]))?;
        let inside: Vec<&Value> = listed["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["kind"] == "folder")
            .collect();
        let here = format!("{}: /{}", shown(text(connection, "name")), shown(&folder));
        let mut options = vec![format!("Upload here ({here})")];
        options.extend(inside.iter().map(|item| format!("Open {}", shown(text(item, "name")))));
        match ask.choose("Where should the files go?", &options) {
            None => return Ok(None),
            Some(0) => return Ok(Some((format!("{id}:{folder}"), here))),
            Some(at) => match inside.get(at - 1) {
                // Only deeper, so a wrong answer cannot lead in circles.
                Some(item) if text(item, "path").len() > folder.len() => folder = text(item, "path").to_owned(),
                _ => return Ok(None),
            },
        }
    }
}

fn send(files: &[PathBuf], ask: &dyn Ask, run: &Run) -> Result<(), String> {
    if !signed_in(ask, run)? {
        return Ok(());
    }
    let Some((to, words)) = destination(ask, run)? else {
        return Ok(());
    };
    let question = format!("Upload to {words}?\n\n{}", names(files));
    if !ask.confirm(&question) {
        return Ok(());
    }
    let mut failed = Vec::new();
    for file in files {
        let name = shown(&file.file_name().unwrap_or_default().to_string_lossy());
        let Some(local) = file.to_str() else {
            failed.push(format!("{name}: its name is not readable text"));
            continue;
        };
        if let Err(message) = done(run(&["files", "upload", "--", local, &to])) {
            failed.push(format!("{name}: {message}"));
        }
    }
    let sent = files.len() - failed.len();
    let mut report = format!("Uploaded {sent} of {} to {words}.", files.len());
    for line in failed.iter().take(NAMED) {
        report.push_str(&format!("\n{line}"));
    }
    ask.tell(&report);
    Ok(())
}

/// Asks where the files should go, then uploads them.
pub fn upload(files: &[PathBuf], ask: &dyn Ask, run: &Run) {
    if files.is_empty() {
        return;
    }
    if files.len() > MOST_FILES || !files.iter().all(|file| file.is_absolute() && file.is_file()) {
        ask.tell(&format!("Zuujis uploads up to {MOST_FILES} files at a time, not folders."));
        return;
    }
    if let Err(message) = send(files, ask, run) {
        ask.tell(&format!("Nothing was uploaded. {message}"));
    }
}

/// The files after `--upload`, made absolute. The file manager's entries use this.
pub fn asked_for(arguments: &[std::ffi::OsString], from: &Path) -> Option<Vec<PathBuf>> {
    match arguments.split_first() {
        Some((first, files)) if first == "--upload" => Some(files.iter().map(|file| from.join(file)).collect()),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum System {
    Mac,
    Linux,
    Windows,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Question {
    Choose,
    Confirm,
    Tell,
}

/// The options as numbered lines, so the answer can be told apart from any name.
pub fn numbered(options: &[String]) -> Vec<String> {
    options
        .iter()
        .enumerate()
        .map(|(at, option)| format!("{}. {}", at + 1, shown(option)))
        .collect()
}

/// The number of the chosen line.
pub fn picked(answer: &str, count: usize) -> Option<usize> {
    let number: usize = answer.trim().split_once(". ")?.0.parse().ok()?;
    (1..=count).contains(&number).then(|| number - 1)
}

/// The system's own dialog. Text is passed as data, never as part of a script.
pub fn dialog(system: System, question: Question, text: &str, options: &[String]) -> Command {
    let options = numbered(options);
    match system {
        System::Mac => {
            let body = match question {
                Question::Choose => {
                    "set picked to choose from list (items 2 thru -1 of argv) with title \"Zuujis\" with prompt (item 1 of argv)\n\
                     if picked is false then error number -128\n\
                     return item 1 of picked"
                }
                Question::Confirm => {
                    "display dialog (item 1 of argv) with title \"Zuujis\" buttons {\"Cancel\", \"Continue\"} \
                     default button \"Cancel\" cancel button \"Cancel\""
                }
                Question::Tell => "display dialog (item 1 of argv) with title \"Zuujis\" buttons {\"OK\"} default button \"OK\"",
            };
            let mut command = Command::new("/usr/bin/osascript");
            command.args(["-e", &format!("on run argv\nactivate\n{body}\nend run"), text]);
            command.args(options);
            command
        }
        System::Linux => {
            let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            let mut command = Command::new("zenity");
            command.arg("--title=Zuujis");
            match question {
                Question::Choose => command.args(["--list", "--column=Choice", &format!("--text={text}")]).args(options),
                Question::Confirm => command.args(["--question", "--default-cancel", &format!("--text={text}")]),
                Question::Tell => command.args(["--info", &format!("--text={text}")]),
            };
            command
        }
        System::Windows => {
            const LOAD: &str = "Add-Type -AssemblyName System.Windows.Forms;";
            let script = match question {
                Question::Choose => {
                    "$env:ZUUJIS_OPTIONS -split \"`n\" | Out-GridView -Title $env:ZUUJIS_TEXT -OutputMode Single".to_owned()
                }
                Question::Confirm => format!(
                    "{LOAD}if ([System.Windows.Forms.MessageBox]::Show($env:ZUUJIS_TEXT,'Zuujis','OKCancel','Question','Button2') \
                     -ne 'OK') {{ exit 1 }}"
                ),
                Question::Tell => format!("{LOAD}[void][System.Windows.Forms.MessageBox]::Show($env:ZUUJIS_TEXT,'Zuujis')"),
            };
            let mut command = Command::new("powershell.exe");
            command.args(["-NoProfile", "-Command", &script]);
            command.env("ZUUJIS_TEXT", text).env("ZUUJIS_OPTIONS", options.join("\n"));
            command
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;

    struct Person {
        choices: RefCell<Vec<Option<usize>>>,
        agrees: bool,
        told: RefCell<Vec<String>>,
        asked: RefCell<Vec<String>>,
    }

    impl Ask for Person {
        fn choose(&self, _text: &str, options: &[String]) -> Option<usize> {
            self.asked.borrow_mut().extend_from_slice(options);
            self.choices.borrow_mut().remove(0)
        }

        fn confirm(&self, text: &str) -> bool {
            self.asked.borrow_mut().push(text.to_owned());
            self.agrees
        }

        fn tell(&self, text: &str) {
            self.told.borrow_mut().push(text.to_owned());
        }
    }

    fn person(choices: &[Option<usize>], agrees: bool) -> Person {
        Person {
            choices: RefCell::new(choices.to_vec()),
            agrees,
            told: RefCell::default(),
            asked: RefCell::default(),
        }
    }

    fn fake(calls: &RefCell<Vec<String>>) -> impl Fn(&[&str]) -> (u8, Value) {
        move |arguments| {
            let line = arguments.join(" ");
            calls.borrow_mut().push(line.clone());
            let answer = match line.as_str() {
                "status" => json!({ "scopes": ["storage:read", "storage:write"] }),
                "files list" => json!({ "connections": [
                    { "id": "c0", "name": "Old", "can": { "write": false } },
                    { "id": "c1", "name": "Photos\u{202e}", "can": { "write": true } } ] }),
                "files list -- c1:" => json!({ "items": [ { "kind": "folder", "name": "trips", "path": "trips/" } ] }),
                _ => json!({ "items": [] }),
            };
            (0, answer)
        }
    }

    fn one_file() -> Vec<PathBuf> {
        vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")]
    }

    #[test]
    fn uploads_only_after_the_destination_is_confirmed() {
        let calls = RefCell::default();
        let refused = person(&[Some(0), Some(1), Some(0)], false);
        upload(&one_file(), &refused, &fake(&calls));
        assert!(!calls.borrow().iter().any(|call| call.starts_with("files upload")));
        assert!(refused.asked.borrow().last().unwrap().starts_with("Upload to Photos: /trips/?"));

        let agreed = person(&[Some(0), Some(1), Some(0)], true);
        upload(&one_file(), &agreed, &fake(&calls));
        let last = calls.borrow().last().cloned().unwrap();
        assert!(last.starts_with("files upload -- ") && last.ends_with("Cargo.toml c1:trips/"), "{last}");
        assert!(agreed.told.borrow()[0].starts_with("Uploaded 1 of 1"));
    }

    #[test]
    fn backing_out_and_folders_send_nothing() {
        let calls = RefCell::default();
        upload(&one_file(), &person(&[None], true), &fake(&calls));
        let folder = person(&[], true);
        upload(&[PathBuf::from(env!("CARGO_MANIFEST_DIR"))], &folder, &fake(&calls));
        assert_eq!(folder.told.borrow().len(), 1);
        assert!(!calls.borrow().iter().any(|call| call.starts_with("files upload")));
    }

    #[test]
    fn only_the_upload_switch_takes_files() {
        let from = Path::new("/work");
        let words = |list: &[&str]| list.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        assert_eq!(asked_for(&words(&["--upload", "a", "/b"]), from), Some(vec![from.join("a"), PathBuf::from("/b")]));
        assert_eq!(asked_for(&words(&["a"]), from), None);
        assert_eq!(asked_for(&[], from), None);
    }

    #[test]
    fn names_stay_data_in_every_dialog() {
        let hostile = "\" & (do shell script \"x\") & \"";
        let options = vec![hostile.to_owned(), "--help\nsecond".to_owned()];
        for system in [System::Mac, System::Linux, System::Windows] {
            for question in [Question::Choose, Question::Confirm, Question::Tell] {
                let command = dialog(system, question, hostile, &options);
                let script = command.get_args().nth(if system == System::Windows { 2 } else { 1 });
                let script = script.map(|part| part.to_string_lossy().into_owned()).unwrap_or_default();
                assert!(!script.contains("do shell script"), "{system:?} {question:?}");
            }
        }
        assert_eq!(numbered(&options)[1], "2. --helpsecond");
        assert_eq!(picked("2. --helpsecond\n", 2), Some(1));
        assert_eq!(picked("false", 2), None);
        assert_eq!(picked("3. x", 2), None);
    }
}
