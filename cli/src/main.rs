//! The `zuujis` command.
#![forbid(unsafe_code)]

use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use zuujis_api::client::Native;
use zuujis_api::signin::ClientId;
use zuujis_cli::{Fail, Session, World, config_dir, run, serve, system_store};

fn session() -> Result<Session<Native>, Fail> {
    let dir = config_dir().ok_or_else(|| Fail::new("failed", "No folder for settings."))?;
    let store = system_store("com.zuujis.cli", &dir);
    Session::new(Native::default(), store, dir, ClientId::ZuujisCli)
}

/// The folders after `mcp`, each written `--folder DIR`.
fn folders(arguments: &[String]) -> Result<Vec<PathBuf>, Fail> {
    arguments
        .chunks(2)
        .map(|pair| match pair {
            [flag, folder] if flag == "--folder" => Ok(PathBuf::from(folder)),
            _ => Err(Fail::usage("Usage: zuujis mcp [--folder DIR]...")),
        })
        .collect()
}

fn main() -> ExitCode {
    let mut arguments = Vec::new();
    for argument in std::env::args_os().skip(1) {
        let Ok(argument) = argument.into_string() else {
            eprintln!("zuujis: an argument is not readable text");
            return ExitCode::from(2);
        };
        arguments.push(argument);
    }
    if arguments.is_empty() || arguments == ["--help"] {
        arguments = vec!["help".to_owned()];
    }
    let session = match session() {
        Ok(session) => session,
        Err(fail) => {
            eprintln!("zuujis: {}", fail.message);
            return ExitCode::from(fail.exit());
        }
    };
    if arguments[0] == "mcp" {
        let served = folders(&arguments[1..]).and_then(|folders| {
            let mut input = BufReader::new(std::io::stdin().lock());
            serve(&session, &folders, &mut input, &mut std::io::stdout().lock())
        });
        return match served {
            Ok(()) => ExitCode::SUCCESS,
            Err(fail) => {
                eprintln!("zuujis: {}", fail.message);
                ExitCode::from(fail.exit())
            }
        };
    }
    let world = World {
        open: &|address| open::that_detached(address).is_ok(),
        pause: &std::thread::sleep,
    };
    let (status, text, to_error) = run(&session, &arguments, &world);
    // A closed pipe, as with `| head`, is not a failure.
    if to_error {
        let _ = std::io::stderr().write_all(text.as_bytes());
    } else {
        let _ = std::io::stdout().write_all(text.as_bytes());
    }
    ExitCode::from(status)
}
