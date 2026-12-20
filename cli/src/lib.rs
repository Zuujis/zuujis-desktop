//! The `zuujis` command and its MCP server. Everything goes through the public API (`zuujis-api`).
#![forbid(unsafe_code)]

mod command;
mod mcp;
mod remote;
mod session;
mod signin;
mod store;
mod transfer;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

pub use command::{World, run};
pub use mcp::serve;
pub use session::Session;
pub use store::{FileStore, Store, config_dir, system_store};

use zuujis_api::ErrorCode;
use zuujis_api::client::Error;

/// A failure with a stable code, which decides the exit status.
#[derive(Debug)]
pub struct Fail {
    pub code: String,
    pub message: String,
}

impl Fail {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new("usage", message)
    }

    pub fn exit(&self) -> u8 {
        match self.code.as_str() {
            "usage" | "bad_request" | "invalid" => 2,
            "signed_out" | "unauthorized" => 3,
            "forbidden" | "paused" | "need_write" | "outside_folders" => 4,
            "not_found" => 5,
            "exists" | "changed" => 6,
            "network" | "unavailable" | "rate_limited" | "storage_error" | "server_error" => 7,
            _ => 1,
        }
    }
}

impl From<Error> for Fail {
    fn from(error: Error) -> Self {
        match error {
            Error::Api(_, body, delay) => {
                let code = String::from(body.error.code.clone());
                let mut message = clean(&body.error.message);
                if body.error.code == ErrorCode::Paused {
                    message.push_str(" Allow it on zuujis.com before trying again.");
                } else if let Some(seconds) = delay {
                    message.push_str(&format!(" Try again in {seconds} seconds."));
                }
                Self::new(&code, message)
            }
            Error::OAuth(_, error, _) => {
                let code = String::from(error.error);
                if code == "invalid_grant" {
                    Self::new("signed_out", "The sign-in has ended. Run: zuujis signin")
                } else {
                    Self::new(&code, "Sign-in failed.")
                }
            }
            Error::Storage(412) => Self::new("changed", "The file in storage changed. Nothing was replaced."),
            Error::Storage(status) => Self::new("storage_error", format!("The storage answered {status}.")),
            Error::Expired => Self::new("unavailable", "The signed step expired. Run the command again."),
            Error::Network => Self::new("network", "Could not reach the server."),
            Error::Protocol => Self::new("failed", "The server's answer was not understood."),
            Error::TooLarge => Self::new("failed", "The answer was larger than expected."),
            Error::Invalid => Self::usage("That request is not allowed."),
        }
    }
}

impl From<std::io::Error> for Fail {
    fn from(error: std::io::Error) -> Self {
        Self::new("failed", format!("File error: {}", error.kind()))
    }
}

/// Text from the server or a file name, made safe to print: no control characters or direction marks.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

/// Runs a client call. The native transport blocks, so its futures are ready at once.
pub(crate) fn wait<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}
