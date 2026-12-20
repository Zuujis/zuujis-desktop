//! The command line: what each command takes, and how answers are printed.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use zuujis_api::client::Transport;

use crate::session::signed_out;
use crate::{Fail, Session, clean, remote, signin, transfer, wait};

struct Command {
    name: &'static str,
    args: &'static str,
    scope: &'static str,
    flags: &'static [&'static str],
    about: &'static str,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "signin",
        args: "[--write storage] [--device]",
        scope: "none",
        flags: &["--write", "--device"],
        about: "Sign in through the browser, or with a code on a machine with no screen.",
    },
    Command {
        name: "signout",
        args: "",
        scope: "none",
        flags: &[],
        about: "End this sign-in.",
    },
    Command {
        name: "status",
        args: "",
        scope: "none",
        flags: &[],
        about: "Whether you are signed in, and with which permissions.",
    },
    Command {
        name: "account",
        args: "",
        scope: "account:profile",
        flags: &[],
        about: "Your name and handle.",
    },
    Command {
        name: "files list",
        args: "[CONNECTION[:FOLDER/]]",
        scope: "storage:read",
        flags: &[],
        about: "Your storage, or what is in a folder of it.",
    },
    Command {
        name: "files search",
        args: "CONNECTION[:FOLDER/] TEXT",
        scope: "storage:read",
        flags: &[],
        about: "Names holding TEXT, in a folder and below it.",
    },
    Command {
        name: "files info",
        args: "CONNECTION:PATH",
        scope: "storage:read",
        flags: &[],
        about: "One file or folder.",
    },
    Command {
        name: "files download",
        args: "CONNECTION:PATH LOCAL",
        scope: "storage:read",
        flags: &[],
        about: "Save a file. Never replaces a local file.",
    },
    Command {
        name: "files upload",
        args: "LOCAL CONNECTION:PATH [--replace]",
        scope: "storage:write",
        flags: &["--replace"],
        about: "Send a file. Replaces one already there only with --replace.",
    },
    Command {
        name: "files mkdir",
        args: "CONNECTION:FOLDER/",
        scope: "storage:write",
        flags: &[],
        about: "Make a folder.",
    },
    Command {
        name: "files move",
        args: "CONNECTION:PATH NEW-PATH --move",
        scope: "storage:write",
        flags: &["--move"],
        about: "Move within one storage. Needs --move.",
    },
    Command {
        name: "files rename",
        args: "CONNECTION:PATH NEW-NAME --move",
        scope: "storage:write",
        flags: &["--move"],
        about: "Rename. Needs --move.",
    },
    Command {
        name: "files delete",
        args: "CONNECTION:PATH --delete [--recursive]",
        scope: "storage:write",
        flags: &["--delete", "--recursive"],
        about: "Delete. Needs --delete; a folder with files also needs --recursive.",
    },
    Command {
        name: "mcp",
        args: "[--folder DIR]...",
        scope: "none",
        flags: &["--folder"],
        about: "Serve these commands to an AI app over standard input and output.",
    },
    Command {
        name: "help",
        args: "[--json]",
        scope: "none",
        flags: &[],
        about: "This list.",
    },
];

/// What the outside world does for a command.
pub struct World<'a> {
    /// Shows an address in the person's browser, and says whether it could.
    pub open: &'a dyn Fn(&str) -> bool,
    pub pause: &'a dyn Fn(Duration),
}

#[derive(Debug, Default)]
struct Args {
    json: bool,
    words: Vec<String>,
    flags: Vec<String>,
}

fn parse(arguments: &[String]) -> Result<Args, Fail> {
    let mut args = Args::default();
    let mut only_words = false;
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        if only_words || !argument.starts_with("--") {
            args.words.push(argument.clone());
            continue;
        }
        match argument.as_str() {
            // What follows is a name, even if it starts with dashes.
            "--" => only_words = true,
            "--json" => args.json = true,
            "--write" => {
                if rest.next().map(String::as_str) != Some("storage") {
                    return Err(Fail::usage("Write access is asked for by name: --write storage"));
                }
                args.flags.push(argument.clone());
            }
            _ => args.flags.push(argument.clone()),
        }
    }
    Ok(args)
}

fn help() -> Value {
    let commands: Vec<Value> = COMMANDS
        .iter()
        .map(|c| json!({ "name": c.name, "args": c.args, "scope": c.scope, "about": c.about }))
        .collect();
    json!({
        "commands": commands,
        "options": { "--json": "Answer as one JSON object." },
        "exit_codes": {
            "0": "done", "1": "failed", "2": "wrong usage", "3": "not signed in", "4": "not allowed",
            "5": "not found", "6": "exists or changed", "7": "network or server trouble"
        },
        "not_offered": "Sharing is not part of the API yet."
    })
}

pub(crate) fn status<T: Transport>(session: &Session<T>) -> Result<Value, Fail> {
    let scopes = session.scopes()?;
    Ok(json!({ "signed_in": scopes.is_some(), "scopes": scopes.unwrap_or_default() }))
}

pub(crate) fn account<T: Transport>(session: &Session<T>) -> Result<Value, Fail> {
    if session.scopes()?.is_none() {
        return Err(signed_out());
    }
    let token = session.access()?;
    let account = wait(session.client.account(&token))?;
    Ok(json!({ "name": account.name, "username": account.username }))
}

fn execute<T: Transport>(session: &Session<T>, args: &Args, world: &World) -> Result<Value, Fail> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let taken = if words.first() == Some(&"files") { 2 } else { 1 };
    let name = words.iter().take(taken).copied().collect::<Vec<_>>().join(" ");
    let command = COMMANDS
        .iter()
        .find(|command| command.name == name)
        .ok_or_else(|| Fail::usage("Unknown command. See: zuujis help"))?;
    if let Some(flag) = args.flags.iter().find(|flag| !command.flags.contains(&flag.as_str())) {
        return Err(Fail::usage(format!("{} does not take {}.", command.name, clean(flag))));
    }
    let has = |flag: &str| args.flags.iter().any(|one| one == flag);
    let needs = |flag: &str| {
        if has(flag) {
            Ok(())
        } else {
            Err(Fail::usage(format!("{name} needs {flag}, so nothing is changed by accident.")))
        }
    };
    let wrong = || Fail::usage(format!("Usage: zuujis {} {}", command.name, command.args));
    match (command.name, &words[taken.min(words.len())..]) {
        ("help", []) => Ok(help()),
        ("signin", []) => {
            if has("--device") {
                signin::device(session, has("--write"), world.pause)?;
            } else {
                signin::browser(session, has("--write"), world.open)?;
            }
            status(session)
        }
        ("signout", []) => Ok(json!({ "signed_in": false, "was_signed_in": session.sign_out()? })),
        ("status", []) => status(session),
        ("account", []) => account(session),
        ("files list", []) => remote::list(session, None),
        ("files list", [at]) => remote::list(session, Some(at)),
        ("files search", [at, text]) => remote::search(session, at, text),
        ("files info", [at]) => remote::info(session, at),
        ("files download", [at, local]) => transfer::download(session, at, Path::new(local)),
        ("files upload", [local, at]) => transfer::upload(session, Path::new(local), at, has("--replace")),
        ("files mkdir", [at]) => remote::mkdir(session, at),
        ("files move", [at, to]) => {
            needs("--move")?;
            remote::move_item(session, at, to)
        }
        ("files rename", [at, new]) => {
            needs("--move")?;
            remote::rename(session, at, new)
        }
        ("files delete", [at]) => {
            needs("--delete")?;
            remote::delete(session, at, has("--recursive"))
        }
        _ => Err(wrong()),
    }
}

/// An answer as lines of text. Everything that came from elsewhere is cleaned of control characters.
fn plain(value: &Value, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    let scalar = |value: &Value| match value {
        Value::String(text) => Some(clean(text)),
        Value::Object(_) | Value::Array(_) => None,
        other => Some(other.to_string()),
    };
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match scalar(value) {
                    Some(text) => out.push_str(&format!("{indent}{}: {text}\n", clean(key))),
                    None => {
                        out.push_str(&format!("{indent}{}:\n", clean(key)));
                        plain(value, depth + 1, out);
                    }
                }
            }
        }
        Value::Array(list) => {
            for value in list {
                match scalar(value) {
                    Some(text) => out.push_str(&format!("{indent}- {text}\n")),
                    None => {
                        out.push_str(&format!("{indent}-\n"));
                        plain(value, depth + 1, out);
                    }
                }
            }
        }
        other => out.push_str(&format!("{indent}{}\n", scalar(other).unwrap_or_default())),
    }
}

/// Runs one command. Returns the exit status, what to print, and whether it goes to standard error.
pub fn run<T: Transport>(session: &Session<T>, arguments: &[String], world: &World) -> (u8, String, bool) {
    let json_wanted = arguments.iter().any(|argument| argument == "--json");
    let result = parse(arguments).and_then(|args| execute(session, &args, world));
    match result {
        Ok(mut value) => {
            let mut text = String::new();
            if json_wanted {
                if let Value::Object(map) = &mut value {
                    map.insert("ok".to_owned(), Value::Bool(true));
                }
                text = format!("{value}\n");
            } else {
                plain(&value, 0, &mut text);
            }
            (0, text, false)
        }
        Err(fail) if json_wanted => {
            let value = json!({ "ok": false, "error": { "code": fail.code, "message": fail.message } });
            (fail.exit(), format!("{value}\n"), false)
        }
        Err(fail) => (fail.exit(), format!("zuujis: {}\n", clean(&fail.message)), true),
    }
}
